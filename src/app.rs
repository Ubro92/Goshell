//! Stato dell'applicazione e risposta ai comandi. Niente chiamate che rientrino nella
//! wndproc: quelle passano da `Effect`, eseguiti dopo aver rilasciato lo stato.
use crate::gyro;
use crate::input;
use crate::radio;
use crate::library::{self, data::Data, scan::Game};
use crate::optiscaler;
use crate::keys;
use crate::lenovo::{self, Lenovo};
use crate::lights::{self, Lights};
use crate::settings::Settings;
use crate::sys;
use crate::ui::{self, Id, Item, Kind, Layout, Part};
use std::time::{Duration, Instant};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub enum Effect {
    /// Fra un attimo chiamare `flush`.
    ApplySoon,
    Hide,
    Redraw,
    /// Chiude la tendina e poi invia la scorciatoia.
    KeysAfterClose(Vec<VIRTUAL_KEY>),
    CheckUpdate,
    Library,
    /// Installa o aggiorna OptiScaler: (gioco, cartella, nome del proxy).
    OptiInstall(String, std::path::PathBuf, &'static str),
    /// Chiede quale eseguibile avvia il gioco.
    OptiFolder(String),
    /// Chiede l'immagine di sfondo.
    Wallpaper,
    /// Riavvia il programma come amministratore.
    Elevate,
    /// Invia le luci fra poco (il trascinamento genera molti eventi).
    Lights,
    Quit,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Sub {
    None,
    Res,
    Hz,
    /// Conferma del nuovo modo video: (larghezza, altezza, hz) precedenti e nuovi.
    Keep { old: (u32, u32, u32), new: (u32, u32, u32), until: Instant },
    Customize,
    Fan,
    Map,
    /// Tasto del controller, tasto di tastiera o funzione per la voce `Short`.
    PickPad(usize),
    PickKeys(usize),
    PickFuncs(usize),
    /// Scelta del gioco per OptiScaler.
    OptiGame,
    /// Che genere di azione dare a un tasto.
    Short(usize),
}

#[derive(Clone, Copy)]
pub enum Nav {
    Up,
    Down,
    Left,
    Right,
    Ok,
    Back,
    PrevTab,
    NextTab,
    Edit,
    /// Usato dalla libreria.
    Refresh,
    /// Tasto Menu: opzioni della libreria.
    Options,
}

const GYRO_MODES: [&str; 3] = ["Mouse", "Levetta S", "Levetta D"];
/// Ognuno dei tre giroscopi ha le sue impostazioni.
const GYRO_SOURCES: [&str; 3] = ["Sinistro", "Destro", "Tablet"];
const TABLET: usize = 2;

const MAP_PAGES: [&str; 4] = ["Dietro", "Legion", "Combo", "Prova"];

const QUICK: [(&str, &str, bool); 10] = [
    ("lib", "Libreria giochi", true),
    ("stats", "Valori in tempo reale", true),
    ("keys", "Tasti rapidi", true),
    ("rec", "Registrazione", true),
    ("mode", "Modalità energetica", true),
    ("bri", "Luminosità", true),
    ("vol", "Volume", true),
    ("res", "Risoluzione", false),
    ("hz", "Frequenza", false),
    ("batt", "Disegno e batteria", true),
];

/// Tasti rapidi della Home: (chiave, nome, presente all'inizio).
const TILES: [(&str, &str, bool); 14] = [
    ("mute", "Muto", true),
    ("mic", "Microfono", true),
    ("wifi", "Wi-Fi", true),
    ("bt", "Bluetooth", true),
    ("gyro", "Mouse gyro", true),
    ("keyboard", "Tastiera", true),
    ("shot", "Schermata", true),
    ("clip", "Ritaglio", true),
    ("desktop", "Desktop", true),
    ("tasks", "Attività", true),
    ("notif", "Notifiche", false),
    ("project", "Proietta", false),
    ("winset", "Impostazioni", false),
    ("close", "Chiudi app", false),
];

/// Ordine e visibilità da "chiave:1,chiave:0,..."; le voci mai salvate vanno in fondo.
fn ordered(saved: &str, list: &[(&str, &str, bool)]) -> Vec<(usize, bool)> {
    let mut out: Vec<(usize, bool)> = vec![];
    for part in saved.split(',') {
        let Some((id, on)) = part.split_once(':') else { continue };
        if let Some(i) = list.iter().position(|q| q.0 == id) {
            if !out.iter().any(|o| o.0 == i) {
                out.push((i, on == "1"));
            }
        }
    }
    for (i, q) in list.iter().enumerate() {
        if !out.iter().any(|o| o.0 == i) {
            out.push((i, q.2));
        }
    }
    out
}

fn joined(q: &[(usize, bool)], list: &[(&str, &str, bool)]) -> String {
    q.iter().map(|&(i, on)| format!("{}:{}", list[i].0, on as u8)).collect::<Vec<_>>().join(",")
}

fn windows_mode() -> Item {
    Item::new(Id::PowerMode, Kind::Seg { options: sys::POWER_MODES.iter().map(|m| m.0).collect(), sel: sys::power_mode() }, "Modalità energetica Windows").icon(crate::icons::LEAF)
}

/// Larghezza x altezza come la vede chi tiene lo schermo in orizzontale
/// (il pannello della Legion Go è verticale).
/// Ultime due parti di un percorso: basta a riconoscere la cartella.
fn tail(p: &std::path::Path) -> String {
    let parts: Vec<String> = p.iter().map(|x| x.to_string_lossy().into_owned()).collect();
    parts[parts.len().saturating_sub(2)..].join("\\")
}

/// Risoluzioni proposte come tasti: (larghezza, altezza, etichetta, scelta all'inizio).
const SIZES: [(u32, u32, &str, bool); 7] = [
    (2560, 1600, "2560×1600", true),
    (2240, 1400, "2240×1400", false),
    (1920, 1200, "1920×1200", true),
    (1680, 1050, "1680×1050", false),
    (1600, 1000, "1600×1000", true),
    (1440, 900, "1440×900", false),
    (1280, 800, "1280×800", true),
];
/// Oltre, le etichette non ci stanno.
const MAX_SIZES: usize = 4;

/// Scelte salvate come "2560x1600,1280x800"; senza nulla, quelle iniziali.
fn chosen_sizes(saved: Option<&str>) -> Vec<usize> {
    let key = |i: usize| format!("{}x{}", SIZES[i].0, SIZES[i].1);
    match saved {
        Some(s) => (0..SIZES.len()).filter(|&i| s.split(',').any(|p| p == key(i))).take(MAX_SIZES).collect(),
        None => (0..SIZES.len()).filter(|&i| SIZES[i].3).collect(),
    }
}

/// Vero se lo schermo offre la misura, comunque sia orientato.
fn offered(modes: &[(u32, u32)], w: u32, h: u32) -> bool {
    modes.iter().any(|&(a, b)| (a.max(b), a.min(b)) == (w, h))
}

fn screen_sizes() -> Vec<(u32, u32)> {
    sys::modes().iter().map(|m| (m.dmPelsWidth, m.dmPelsHeight)).collect()
}

fn size_label(w: u32, h: u32) -> String {
    format!("{} × {}", w.max(h), w.min(h))
}

pub struct App {
    pub settings: Settings,
    pub effects: Vec<Effect>,
    pub open: bool,
    pub tab: usize,
    pub sub: Sub,
    pub focus: usize,
    pub scroll: f32,
    pub items: Vec<Item>,
    pub layout: Layout,
    pub cpu: sys::Cpu,
    pub message: Option<(String, Instant)>,
    pub follow_focus: bool,
    /// Presente solo a tendina aperta, da amministratore, su modello supportato.
    pub lenovo: Option<Lenovo>,
    fan: Option<[u32; 10]>,
    /// Valore di un cursore non ancora scritto.
    pending: Option<(Id, u32)>,
    /// Aperto alla prima visita della scheda Luci, chiuso con la tendina.
    pub lights: Option<Lights>,
    pub light: lights::Config,
    pub controls: lights::Controls,
    /// Giroscopio del controller scelto (0 sinistro, 1 destro), se risponde.
    gyro: Option<lights::Gyro>,
    gyro_side: usize,
    /// Colore puntato nella scelta di "I miei".
    mine_cursor: usize,
    /// Giochi fra cui scegliere nella scheda OptiScaler e quello scelto.
    opti_games: Vec<Game>,
    opti_game: usize,
    opti_proxy: usize,
    /// Cartella trovata per il gioco scelto e installazione presente.
    opti_dir: Option<std::path::PathBuf>,
    opti_installed: Option<optiscaler::Install>,
    pub opti_busy: bool,
    /// Riga e scorrimento della mappatura, per ritrovarli dopo una scelta.
    map_at: (usize, f32),
    /// Pagina della mappatura (indice in `MAP_PAGES`) e modificatori scelti.
    map_page: usize,
    mods: u8,
}

impl App {
    pub fn new(settings: Settings) -> Self {
        let gyro_side = settings.get("gyro_side").and_then(|v| v.parse().ok()).filter(|&s| s < 3).unwrap_or(1);
        App {
            settings,
            effects: vec![],
            open: false,
            tab: 0,
            sub: Sub::None,
            focus: 0,
            scroll: 0.0,
            items: vec![],
            layout: Layout::default(),
            cpu: Default::default(),
            message: None,
            follow_focus: false,
            lenovo: None,
            fan: None,
            pending: None,
            lights: None,
            light: Default::default(),
            controls: Default::default(),
            gyro: None,
            gyro_side,
            mine_cursor: 0,
            opti_games: vec![],
            opti_game: 0,
            opti_proxy: 0,
            opti_dir: None,
            opti_installed: None,
            opti_busy: false,
            map_at: (0, 0.0),
            map_page: 0,
            mods: 0,
        }
    }

    pub fn redraw(&mut self) {
        self.effects.push(Effect::Redraw);
    }

    pub fn say(&mut self, m: impl Into<String>) {
        self.message = Some((m.into(), Instant::now() + Duration::from_secs(4)));
        self.redraw();
    }

    pub fn title(&self) -> &'static str {
        match self.sub {
            Sub::None => ui::TABS[self.tab].1,
            Sub::Res => "Risoluzione",
            Sub::Hz => "Frequenza",
            Sub::Keep { .. } => "Schermo",
            Sub::Customize => "Personalizza Home",
            Sub::Map => "Mappatura tasti",
            Sub::Fan => "Curva ventola",
            Sub::OptiGame => "Scegli il gioco",
            Sub::Short(i) | Sub::PickPad(i) | Sub::PickKeys(i) | Sub::PickFuncs(i) => keys::SHORTCUTS[i].1,
        }
    }

    /// Ordine e visibilità delle voci della Home.
    fn quick(&self) -> Vec<(usize, bool)> {
        let saved = self.settings.get("quick").unwrap_or("");
        let mut out = ordered(saved, &QUICK);
        // chi ha un ordine salvato senza la libreria la ritrova in cima
        if !saved.is_empty() && !saved.split(',').any(|p| p.starts_with("lib:")) {
            out.retain(|o| o.0 != 0);
            out.insert(0, (0, true));
        }
        // la registrazione, nuova, compare sotto i tasti rapidi e non in fondo
        if !saved.is_empty() && !saved.split(',').any(|p| p.starts_with("rec:")) {
            let rec = QUICK.iter().position(|q| q.0 == "rec").unwrap_or(0);
            out.retain(|o| o.0 != rec);
            let at = out.iter().position(|o| QUICK[o.0].0 == "keys").map_or(out.len(), |p| p + 1);
            out.insert(at, (rec, true));
        }
        out
    }
    fn save_quick(&mut self, q: &[(usize, bool)]) {
        self.settings.set("quick", joined(q, &QUICK));
    }
    fn tiles(&self) -> Vec<(usize, bool)> {
        ordered(self.settings.get("tiles").unwrap_or(""), &TILES)
    }

    fn tile(&self, key: &str) -> Option<(Id, ui::Icon, &'static str, bool)> {
        use crate::icons as ic;
        Some(match key {
            "mute" => {
                let m = sys::muted(false)?;
                (Id::Mute, if m { ic::MUTE } else { ic::SPEAKER }, "Muto", m)
            }
            "mic" => {
                let m = sys::muted(true)?;
                (Id::Mic, if m { ic::MIC_OFF } else { ic::MIC }, "Microfono", !m)
            }
            "gyro" => (Id::GyroMouse, ic::CURSOR, "Mouse gyro", self.gyro_mode() == Some(0)),
            "keyboard" => (Id::Keyboard, ic::KEYBOARD, "Tastiera", false),
            "shot" => (Id::Screenshot, ic::CAMERA, "Schermata", false),
            "clip" => (Id::Clip, ic::CUT, "Ritaglio", false),
            "desktop" => (Id::Desktop, ic::FULLSCREEN, "Desktop", false),
            "tasks" => (Id::Tasks, ic::WINDOWS, "Attività", false),
            "wifi" => (Id::Wifi, ic::WIFI, "Wi-Fi", radio::state(radio::WIFI)?),
            "bt" => (Id::Bluetooth, ic::BLUETOOTH, "Bluetooth", radio::state(radio::BLUETOOTH)?),
            "notif" => (Id::Notifications, ic::ALERT, "Notifiche", false),
            "project" => (Id::Project, ic::PROJECT, "Proietta", false),
            "winset" => (Id::WinSettings, ic::SETTINGS, "Impostazioni", false),
            "close" => (Id::CloseApp, ic::CLOSE, "Chiudi app", false),
            _ => return None,
        })
    }

    fn shown_sizes(&self) -> Vec<usize> {
        let modes = screen_sizes();
        chosen_sizes(self.settings.get("res_list")).into_iter().filter(|&i| offered(&modes, SIZES[i].0, SIZES[i].1)).collect()
    }

    fn toggle_size(&mut self, i: usize) {
        let mut chosen = chosen_sizes(self.settings.get("res_list"));
        if chosen.contains(&i) {
            chosen.retain(|&c| c != i);
        } else if chosen.len() < MAX_SIZES {
            chosen.push(i);
        } else {
            self.say(format!("Al massimo {MAX_SIZES}: spegnine una"));
            return;
        }
        let list: Vec<String> = chosen.iter().map(|&c| format!("{}x{}", SIZES[c].0, SIZES[c].1)).collect();
        self.settings.set("res_list", list.join(","));
    }

    fn quick_item(&self, key: &str, out: &mut Vec<Item>) {
        use crate::icons as ic;
        match key {
            "lib" => out.push(Item::new(Id::Library, Kind::Button("›".into()), "Libreria giochi").icon(ic::GAMES)),
            "stats" => {
                let mut s = vec![(format!("{}%", self.cpu.percent), "CPU"), (format!("{}%", sys::ram_percent()), "RAM")];
                if let Some((p, _)) = sys::battery() {
                    s.push((format!("{p}%"), "Batteria"));
                }
                out.push(Item::new(Id::None, Kind::Stats(s), ""));
            }
            "mode" => out.push(match &self.lenovo {
                Some(l) => Item::new(Id::LenovoMode, Kind::Seg { options: lenovo::MODES.iter().map(|m| m.0).collect(), sel: l.mode() }, "Modalità").icon(ic::SPEED),
                None => windows_mode(),
            }),
            "bri" => {
                if let Some(v) = sys::brightness() {
                    out.push(Item::new(Id::Brightness, Kind::Slider { v, min: 0, max: 100, unit: "%" }, "Luminosità").icon(ic::SUN));
                }
            }
            "vol" => {
                if let Some(v) = sys::volume() {
                    out.push(Item::new(Id::Volume, Kind::Slider { v, min: 0, max: 100, unit: "%" }, "Volume").icon(ic::SPEAKER));
                }
            }
            "keys" => {
                let tiles: Vec<_> = self.tiles().into_iter().filter(|t| t.1).filter_map(|t| self.tile(TILES[t.0].0)).collect();
                for row in tiles.chunks(4) {
                    out.push(Item::new(Id::None, Kind::Tiles(row.to_vec()), ""));
                }
            }
            "rec" => {
                out.push(Item::header("Registrazione"));
                if sys::gamebar_disabled() {
                    out.push(Item::info("Game Bar disattivata", "Riattivala dalla scheda Sistema per registrare"));
                } else {
                    out.push(Item::new(
                        Id::None,
                        Kind::Tiles(vec![
                            (Id::Record, ic::RECORD, "Avvia/ferma", false),
                            (Id::RecordLast, ic::HISTORY, "Ultimi 30 s", false),
                            (Id::RecordShot, ic::CAMERA, "Cattura", false),
                            (Id::RecordFolder, ic::FOLDER, "Video", false),
                        ]),
                        "",
                    ));
                }
            }
            "res" => {
                if let Some(m) = sys::current_mode() {
                    let cur = (m.dmPelsWidth.max(m.dmPelsHeight), m.dmPelsWidth.min(m.dmPelsHeight));
                    let shown = self.shown_sizes();
                    if !shown.is_empty() {
                        let options = shown.iter().map(|&i| SIZES[i].2).collect();
                        let sel = shown.iter().position(|&i| (SIZES[i].0, SIZES[i].1) == cur);
                        out.push(Item::new(Id::ResQuick, Kind::Seg { options, sel }, "Risoluzione").icon(ic::DESKTOP));
                    } else {
                        out.push(Item::new(Id::Res, Kind::Button(format!("{} ›", size_label(cur.0, cur.1))), "Risoluzione").icon(ic::DESKTOP));
                    }
                }
            }
            "hz" => {
                if let Some(m) = sys::current_mode() {
                    out.push(Item::new(Id::Hz, Kind::Button(format!("{} Hz ›", m.dmDisplayFrequency)), "Frequenza").icon(ic::SYNC));
                }
            }
            "batt" => {
                let pads = input::state().unwrap_or_default();
                out.push(Item::new(Id::None, Kind::Battery { console: sys::battery(), left: pads.left, right: pads.right }, ""));
            }
            _ => {}
        }
    }

    fn build(&self) -> Vec<Item> {
        use crate::icons as ic;
        let mut v = vec![];
        match self.sub {
            Sub::Customize => {
                v.push(Item::info("A: mostra o nascondi", "Frecce, o sinistra e destra: sposta"));
                for (n, (i, on)) in self.quick().into_iter().enumerate() {
                    v.push(Item::new(Id::Quick(n), Kind::Order(on), QUICK[i].1));
                }
                v.push(Item::header("Tasti rapidi"));
                for (n, (i, on)) in self.tiles().into_iter().enumerate() {
                    v.push(Item::new(Id::Tile(n), Kind::Order(on), TILES[i].1));
                }
                v.push(Item::header("Risoluzioni in Home"));
                v.push(Item::info(format!("Fino a {MAX_SIZES} tasti"), "Compaiono con la voce «Risoluzione» accesa"));
                let modes = screen_sizes();
                let chosen = chosen_sizes(self.settings.get("res_list"));
                for (i, &(w, h, label, _)) in SIZES.iter().enumerate() {
                    if offered(&modes, w, h) {
                        v.push(Item::new(Id::SizeOn(i), Kind::Toggle(chosen.contains(&i)), label));
                    }
                }
            }
            Sub::Res | Sub::Hz => {
                let cur = sys::current_mode().map(|m| (m.dmPelsWidth, m.dmPelsHeight, m.dmDisplayFrequency)).unwrap_or_default();
                let modes = sys::modes();
                if self.sub == Sub::Res {
                    let mut list: Vec<(u32, u32)> = modes.iter().map(|m| (m.dmPelsWidth, m.dmPelsHeight)).collect();
                    list.sort_by(|a, b| b.cmp(a));
                    list.dedup();
                    for (w, h) in list {
                        let mark = if (w, h) == (cur.0, cur.1) { "✓" } else { "" };
                        v.push(Item::new(Id::PickRes(w, h), Kind::Button(mark.into()), size_label(w, h)));
                    }
                } else {
                    let mut list: Vec<u32> = modes.iter().filter(|m| (m.dmPelsWidth, m.dmPelsHeight) == (cur.0, cur.1)).map(|m| m.dmDisplayFrequency).collect();
                    list.sort_by(|a, b| b.cmp(a));
                    list.dedup();
                    for hz in list {
                        let mark = if hz == cur.2 { "✓" } else { "" };
                        v.push(Item::new(Id::PickHz(hz), Kind::Button(mark.into()), format!("{hz} Hz")));
                    }
                }
            }
            Sub::Keep { new, until, .. } => {
                let left = until.saturating_duration_since(Instant::now()).as_secs() + 1;
                v.push(Item::info("Mantenere le modifiche?", format!("{} a {} Hz · ripristino fra {left} s", size_label(new.0, new.1), new.2)));
                v.push(Item::new(Id::Keep, Kind::Button(String::new()), "Mantieni"));
                v.push(Item::new(Id::Revert, Kind::Button(String::new()), "Ripristina"));
            }
            Sub::OptiGame => {
                for (n, g) in self.opti_games.iter().enumerate() {
                    let mark = if n == self.opti_game { "✓" } else { "" };
                    v.push(Item::new(Id::OptiPick(n), Kind::Button(mark.into()), g.name.clone()));
                }
            }
            Sub::Map => self.mapping(&mut v),
            Sub::Fan => {
                if let Some(c) = self.fan {
                    v.push(Item::new(Id::None, Kind::Curve(c.to_vec()), ""));
                    for (i, p) in c.into_iter().enumerate() {
                        let name = format!("A {} °C", (i + 1) * 10);
                        v.push(Item::new(Id::FanPoint(i), Kind::Slider { v: p, min: 20, max: 100, unit: "%" }, name));
                    }
                }
            }
            Sub::Short(s) => self.pick_kind(&mut v, s),
            Sub::PickPad(s) => {
                let b = s - keys::BACKS.start;
                let cur = self.back_action(b);
                for (n, (name, _)) in lights::REMAP.iter().enumerate().skip(1) {
                    v.push(Item::new(Id::PickBack(n), Kind::Button(if cur == Some(n) { "✓".into() } else { String::new() }), *name));
                }
            }
            Sub::PickKeys(s) => {
                let cur = keys::action(&self.settings, s);
                v.push(Item::header("Insieme a"));
                v.push(Item::new(Id::None, Kind::Grid(keys::MODS.iter().enumerate().map(|(n, m)| (Id::Mod(n), m.1, self.mods & m.0 != 0)).collect()), ""));
                for (title, list) in keys::KEYBOARD {
                    v.push(Item::header(title));
                    for row in list.chunks(4) {
                        v.push(Item::new(Id::None, Kind::Grid(row.iter().map(|k| (Id::PickKey(k.0), k.1, cur == keys::Action::Key(self.mods, k.0))).collect()), ""));
                    }
                }
            }
            Sub::PickFuncs(s) => {
                let cur = keys::action(&self.settings, s);
                for (n, a) in keys::ACTIONS.iter().enumerate().skip(1) {
                    v.push(Item::new(Id::PickShort(n), Kind::Button(if cur == a.0 { "✓".into() } else { String::new() }), a.1));
                }
            }
            Sub::None => match self.tab {
                0 => {
                    for (i, on) in self.quick() {
                        if on {
                            self.quick_item(QUICK[i].0, &mut v);
                        }
                    }
                }
                1 => self.performance(&mut v),
                3 => self.optiscaler(&mut v),
                4 => self.controller(&mut v),
                2 => {
                    self.quick_item("bri", &mut v);
                    self.quick_item("res", &mut v);
                    self.quick_item("hz", &mut v);
                    v.push(Item::new(Id::DisplaySettings, Kind::Button("›".into()), "Impostazioni schermo di Windows").icon(ic::SETTINGS));
                }
                _ => {
                    v.push(Item::header("Goshell"));
                    v.push(Item::new(Id::Autostart, Kind::Toggle(sys::autostart(&self.settings)), "Avvia con Windows").icon(ic::POWER));
                    v.push(Item::new(Id::Combo, Kind::Toggle(self.settings.flag("combo", true)), "Apri con Vista + Menu").desc("Legion L e R si regolano in Controller").icon(ic::GAMES));
                    v.push(Item::new(Id::Update, Kind::Button(format!("v{} ›", crate::update::CURRENT)), "Cerca aggiornamenti").icon(ic::SYNC));
                    v.push(Item::header("Aspetto"));
                    v.push(Item::new(Id::Background, Kind::Seg { options: crate::wallpaper::NAMES.to_vec(), sel: Some(crate::wallpaper::mode(&self.settings)) }, "Sfondo di menu e libreria").icon(ic::DESKTOP));
                    v.push(Item::new(Id::Wallpaper, Kind::Button("›".into()), "Immagine di sfondo").desc("Scegli un file jpg o png").icon(ic::EDIT));
                    v.push(Item::header("Libreria"));
                    v.push(Item::new(Id::Covers, Kind::Toggle(self.settings.flag("covers", true)), "Scarica le copertine").desc("Cerca i titoli mancanti sul negozio Steam").icon(ic::SYNC));
                    v.push(Item::header("Windows"));
                    v.push(Item::new(Id::GameBar, Kind::Toggle(sys::gamebar_disabled()), "Disattiva Game Bar").desc("Si perde anche la sua registrazione").icon(ic::CLOSE));
                    let form = match sys::device_form() {
                        Some(0x2E) => "Handheld (0x2E): rotazione disattivata".to_string(),
                        Some(f) => format!("0x{f:02X}"),
                        None => "Non impostato".to_string(),
                    };
                    v.push(Item::info("Tipo di dispositivo (DeviceForm)", form));
                    v.push(Item::new(Id::Diag, Kind::Button("›".into()), "Salva diagnostica").desc("goshell-diag.txt, accanto al programma").icon(ic::EDIT));
                    v.push(Item::new(Id::GyroTest, Kind::Button("›".into()), "Prova giroscopio dei pad").desc("20 secondi muovendoli: goshell-gyro.txt").icon(ic::GAMES));
                    v.push(Item::new(Id::Quit, Kind::Button(String::new()), "Esci da Goshell").icon(ic::POWER));
                }
            },
        }
        v
    }

    fn controller(&self, v: &mut Vec<Item>) {
        use crate::icons as ic;
        v.push(Item::header("Tasti"));
        v.push(Item::new(Id::Map, Kind::Button("›".into()), "Mappatura tasti").desc("Posteriori, Legion L/R, combo, tastiera").icon(ic::GAMES));
        let Some(l) = &self.lights else {
            v.push(Item::info("Controller non trovati", "Servono i controller Legion Go collegati"));
            // il giroscopio del tablet funziona anche senza
            v.push(Item::header("Giroscopio"));
            self.gyroscope(v, false);
            return;
        };
        v.push(Item::header("Giroscopio"));
        self.gyroscope(v, l.confirmed);
        v.push(Item::header("RGB"));
        self.lighting(v);
        v.push(Item::header("Vibrazione e touchpad"));
        v.push(Item::new(Id::Vibration, Kind::Seg { options: lights::VIBRATION.to_vec(), sel: self.controls.vibration }, "Vibrazione").icon(ic::GAMES));
        v.push(Item::new(Id::Touchpad, Kind::Toggle(self.controls.touchpad.unwrap_or(true)), "Touchpad").icon(ic::FULLSCREEN));
        if let Some(m) = self.controls.sleep.filter(|&m| m > 60) {
            v.push(Item::new(Id::SleepSet, Kind::Button(format!("{m} ›")), "Sospensione da inattivi").desc("Valore fuori scala: premi per metterla a 15 min").icon(ic::POWER));
        } else if let Some(m) = self.controls.sleep {
            v.push(Item::new(Id::PadSleep, Kind::Slider { v: m.clamp(1, 60), min: 1, max: 60, unit: " min" }, "Sospensione da inattivi").icon(ic::POWER));
        }
        v.push(Item::info(
            if l.confirmed { "Firmware 2025" } else { "Protocollo classico" },
            if l.confirmed { "Il controller conferma ogni comando" } else { "Il controller non conferma i comandi" },
        ));
    }

    fn gyroscope(&self, v: &mut Vec<Item>, supported: bool) {
        use crate::icons as ic;
        v.push(Item::new(Id::GyroSide, Kind::Seg { options: GYRO_SOURCES.to_vec(), sel: Some(self.gyro_side) }, "Sensore").icon(ic::GAMES));
        let tablet = self.gyro_side == TABLET;
        if !tablet && !supported {
            v.push(Item::info("Non disponibile", "Serve il firmware 2025 dei controller"));
            return;
        }
        if !tablet && self.gyro.is_none() {
            v.push(Item::info("Il giroscopio non risponde", "Controller acceso e in modalità Gamepad (non FPS)"));
            v.push(Item::new(Id::GyroRetry, Kind::Button("›".into()), "Riprova").icon(ic::SYNC));
            return;
        }
        let mode = self.gyro_mode();
        v.push(Item::new(Id::GyroOn, Kind::Toggle(mode.is_some()), "Giroscopio").icon(ic::POWER));
        let c = gyro::Config::load(&self.settings, self.gyro_side);
        let (hold, sensitivity, invert_x, invert_y) = match self.gyro {
            Some(g) if mode != Some(0) => (g.hold, g.sensitivity, g.invert_x, g.invert_y),
            _ => (c.hold, c.sensitivity, c.invert_x, c.invert_y),
        };
        // il tablet non ha levette: muove solo il mouse
        if !tablet {
            v.push(Item::new(Id::GyroTarget, Kind::Seg { options: GYRO_MODES.to_vec(), sel: mode }, "Muove").icon(ic::SYNC));
        }
        if mode.is_none() {
            return;
        }
        let holds = lights::GYRO_HOLD.iter().map(|h| h.0).collect();
        v.push(Item::new(Id::GyroHold, Kind::Seg { options: holds, sel: Some(hold) }, "Attivo tenendo premuto").icon(ic::GAMES));
        v.push(Item::new(Id::GyroSens, Kind::Slider { v: sensitivity, min: 1, max: 100, unit: "" }, "Sensibilità").icon(ic::SPEED));
        v.push(Item::new(Id::GyroInvertX, Kind::Toggle(invert_x), "Inverti orizzontale").icon(ic::SYNC));
        v.push(Item::new(Id::GyroInvertY, Kind::Toggle(invert_y), "Inverti verticale").icon(ic::SYNC));
        if tablet {
            v.push(Item::new(Id::GyroSwap, Kind::Toggle(c.swap), "Scambia gli assi").desc("Se inclinando a destra il puntatore va in su").icon(ic::SYNC));
        }
    }

    /// Indice in `GYRO_MODES` per il sensore scelto; `None` se è spento.
    /// Il mouse è di Goshell, le levette del firmware.
    fn gyro_mode(&self) -> Option<usize> {
        if gyro::Config::load(&self.settings, self.gyro_side).on {
            return Some(0);
        }
        if self.gyro_side == TABLET {
            return None;
        }
        self.gyro.and_then(|g| g.target.checked_sub(1)).filter(|&m| m > 0)
    }

    fn saved_gyro_mode(&self) -> usize {
        self.settings.get("gyro_mode").and_then(|v| v.parse().ok()).filter(|&m| m < 3).unwrap_or(0)
    }

    fn set_gyro_mode(&mut self, mode: Option<usize>) {
        let side = self.gyro_side;
        self.settings.set(gyro::PREFIX[side], (mode == Some(0)) as u8);
        if side == TABLET {
            return;
        }
        if let Some(m) = mode {
            self.settings.set("gyro_mode", m);
        }
        // uscita del firmware: solo per le levette
        let target = mode.filter(|&m| m > 0).map_or(0, |m| m + 1);
        if mode.is_some() {
            if let Some(l) = &self.lights {
                l.set_imu(side, true);
            }
        }
        self.set_gyro(|g| g.target = target, |l, side, g| l.set_gyro_target(side, g.target));
        self.read_gyro();
    }

    /// Vero se il sensore scelto è un mouse di Goshell: il valore va in goshell.ini.
    fn soft_value(&mut self, suffix: &str, value: impl ToString) -> bool {
        let soft = self.gyro_side == TABLET || self.gyro_mode() == Some(0);
        if soft {
            self.settings.set(&format!("{}{suffix}", gyro::PREFIX[self.gyro_side]), value);
        }
        soft
    }

    fn chord(&mut self, keys: &[VIRTUAL_KEY]) {
        self.effects.push(Effect::KeysAfterClose(keys.to_vec()));
    }

    fn read_gyro(&mut self) {
        let side = self.gyro_side;
        self.gyro = self.lights.as_ref().filter(|_| side != TABLET).and_then(|l| l.gyro(side));
    }

    /// Cambia un valore del giroscopio: si mostra solo se il controller lo accetta.
    fn set_gyro(&mut self, change: impl FnOnce(&mut lights::Gyro), send: impl FnOnce(&Lights, usize, &lights::Gyro) -> bool) {
        let Some(mut g) = self.gyro else { return };
        let old = g;
        change(&mut g);
        if g == old {
            return;
        }
        if self.lights.as_ref().is_some_and(|l| send(l, self.gyro_side, &g)) {
            self.gyro = Some(g);
        } else {
            self.say("Il controller non ha accettato il giroscopio");
        }
    }

    fn optiscaler(&self, v: &mut Vec<Item>) {
        use crate::icons as ic;
        v.push(Item::info("Non usarlo nei giochi online", "Aggiunge file al gioco: gli anti-cheat possono punirlo"));
        let Some(g) = self.opti_games.get(self.opti_game) else {
            v.push(Item::info("Nessun gioco trovato", "Apri una volta la libreria per cercarli"));
            return;
        };
        v.push(Item::new(Id::OptiGame, Kind::Button("›".into()), g.name.clone()).desc("Gioco: premi per cambiare").icon(ic::GAMES));
        match &self.opti_dir {
            Some(d) => v.push(Item::new(Id::OptiFolder, Kind::Button("›".into()), "Cartella del gioco").desc(tail(d)).icon(ic::EDIT)),
            None => v.push(Item::new(Id::OptiFolder, Kind::Button("›".into()), "Scegli l'eseguibile del gioco").desc("Non riesco a trovarlo da solo").icon(ic::EDIT)),
        }
        v.push(Item::header(match &self.opti_installed {
            Some(i) => format!("Installato: {}", i.version),
            None => "Non installato".into(),
        }));
        if self.opti_busy {
            v.push(Item::info("Attendi…", "Scarico e copio OptiScaler"));
            return;
        }
        v.push(Item::new(Id::OptiProxy, Kind::Seg { options: optiscaler::PROXIES.to_vec(), sel: Some(self.opti_proxy) }, "File proxy").icon(ic::SETTINGS));
        if self.opti_dir.is_none() {
            return;
        }
        let label = if self.opti_installed.is_some() { "Aggiorna all'ultima versione" } else { "Installa l'ultima versione" };
        v.push(Item::new(Id::OptiInstall, Kind::Button("›".into()), label).desc("Dalla pagina ufficiale su GitHub").icon(ic::SYNC));
        if self.opti_installed.is_some() {
            v.push(Item::new(Id::OptiRemove, Kind::Button(String::new()), "Rimuovi dal gioco").desc("Rimette i file di prima").icon(ic::CLOSE));
            v.push(Item::info("Regolazioni nel gioco", "Il menu di OptiScaler si apre col tasto Ins"));
        }
    }

    /// Elenco dei giochi (l'ultimo trovato dalla libreria), i più recenti per primi.
    fn load_opti(&mut self) {
        let data = Data::load();
        let mut games = library::data::load_cache();
        data.arrange(&mut games);
        games.retain(|g| !data.hidden.contains(&g.id));
        self.opti_games = games;
        let last = self.settings.get("opti").map(str::to_string);
        self.opti_game = self.opti_games.iter().position(|g| Some(&g.id) == last.as_ref()).unwrap_or(0);
        self.opti_state();
    }

    /// Cartella e stato del gioco scelto: si leggono dal disco solo quando cambiano.
    pub fn opti_state(&mut self) {
        let g = self.opti_games.get(self.opti_game);
        self.opti_installed = g.and_then(|g| optiscaler::installed(&g.id));
        self.opti_dir = g.and_then(optiscaler::game_dir);
        if let Some(i) = &self.opti_installed {
            self.opti_proxy = optiscaler::PROXIES.iter().position(|p| *p == i.proxy).unwrap_or(0);
        }
    }

    fn back_action(&self, b: usize) -> Option<usize> {
        self.settings.get(&format!("back{b}")).and_then(|v| v.parse().ok()).filter(|&n: &usize| n < lights::REMAP.len())
    }

    /// Cosa fa ora un tasto, a parole.
    fn assigned(&self, n: usize) -> String {
        let a = keys::action(&self.settings, n);
        if keys::BACKS.contains(&n) && a == keys::Action::None {
            return match self.back_action(n - keys::BACKS.start) {
                Some(0) | None => "Non assegnato".into(),
                Some(r) => format!("Controller: {}", lights::REMAP[r].0),
            };
        }
        keys::label(a)
    }

    fn map_row(&self, v: &mut Vec<Item>, n: usize) {
        v.push(Item::new(Id::Short(n), Kind::Button(format!("{} ›", self.assigned(n))), keys::SHORTCUTS[n].1));
    }

    fn mapping(&self, v: &mut Vec<Item>) {
        use crate::icons as ic;
        let pads = input::state();
        let pressed = pads.map_or(0, |p| p.buttons);
        v.push(Item::new(Id::MapPage, Kind::Seg { options: MAP_PAGES.to_vec(), sel: Some(self.map_page) }, "Cosa configurare").icon(ic::GAMES));
        match self.map_page {
            0 => {
                v.push(Item::new(Id::None, Kind::PadArt { back: true, pressed: 0 }, ""));
                v.push(Item::header("Controller sinistro"));
                keys::BACKS.take(2).for_each(|n| self.map_row(v, n));
                v.push(Item::header("Controller destro"));
                keys::BACKS.skip(2).for_each(|n| self.map_row(v, n));
                v.push(Item::new(Id::ResetBack, Kind::Button(String::new()), "Azzera i tasti posteriori").icon(ic::SYNC));
            }
            1 => {
                v.push(Item::new(Id::None, Kind::PadArt { back: false, pressed }, ""));
                let legion = self.settings.flag("legion", true);
                v.push(Item::new(Id::Legion, Kind::Toggle(legion), "Gestiti da Goshell").desc("Spegnilo se usi ancora Legion Space"));
                if legion {
                    (0..keys::COMBOS.start).for_each(|n| self.map_row(v, n));
                }
                v.push(Item::new(Id::FwSwap, Kind::Toggle(self.settings.flag("fwswap", false)), "Scambia Vista/Menu con Legion").desc("Scambio fatto dal firmware dei controller"));
            }
            2 => {
                v.push(Item::info("Tieni Legion L e premi un tasto", "A, B, X… da soli non si cambiano: servirebbe un driver"));
                if self.settings.flag("legion", true) {
                    keys::COMBOS.for_each(|n| self.map_row(v, n));
                } else {
                    v.push(Item::info("Combo spente", "Attiva \"Gestiti da Goshell\" nella pagina Legion"));
                }
            }
            _ => {
                v.push(Item::new(Id::None, Kind::PadArt { back: false, pressed }, ""));
                let names: Vec<&str> = input::NAMES.iter().filter(|n| pressed & n.0 != 0).map(|n| n.1).collect();
                v.push(Item::info("Tasto premuto", match pads {
                    None => "Nessun dato dai controller".into(),
                    Some(_) if names.is_empty() => "Premi un tasto: qui compare il suo nome".into(),
                    Some(_) => names.join(" + "),
                }));
            }
        }
    }

    fn pick_kind(&self, v: &mut Vec<Item>, s: usize) {
        use crate::icons as ic;
        v.push(Item::info("Ora fa", self.assigned(s)));
        v.push(Item::new(Id::PickShort(0), Kind::Button(String::new()), "Niente").icon(ic::CLOSE));
        v.push(Item::new(Id::PickKeys, Kind::Button("›".into()), "Un tasto della tastiera").desc("F1–F24, Ins, Home, lettere, con Ctrl, Alt…").icon(ic::KEYBOARD));
        v.push(Item::new(Id::PickFuncs, Kind::Button("›".into()), "Una funzione").desc("Menu, libreria, screenshot, Alt+Tab…").icon(ic::WINDOWS));
        if keys::BACKS.contains(&s) {
            v.push(Item::new(Id::PickPad, Kind::Button("›".into()), "Un tasto del controller").desc("Lo memorizza il controller stesso").icon(ic::GAMES));
        }
    }

    /// Salva l'azione di un tasto. Per i posteriori il controller non deve
    /// mandare anche il suo tasto.
    fn assign(&mut self, s: usize, a: keys::Action) {
        if keys::BACKS.contains(&s) {
            let b = s - keys::BACKS.start;
            if self.back_action(b).is_some_and(|r| r != 0) && self.remap(b, 0) {
                self.settings.remove(&format!("back{b}"));
            }
        }
        self.settings.set(keys::SHORTCUTS[s].0, keys::store(a));
        self.to_map();
    }

    fn lighting(&self, v: &mut Vec<Item>) {
        use crate::icons as ic;
        let c = self.light;
        v.push(Item::new(Id::LightOn, Kind::Toggle(c.on), "LED degli analogici").icon(ic::LIGHT));
        if !c.on {
            return;
        }
        v.push(Item::new(Id::LightFx, Kind::Seg { options: lights::EFFECTS.to_vec(), sel: Some(c.effect) }, "Effetto").icon(ic::SYNC));
        if c.effect == lights::CYCLE {
            v.push(Item::new(Id::LightMine, Kind::Mine { colors: &lights::PALETTE, mask: c.mine, cursor: self.mine_cursor }, "Colori da alternare").icon(ic::EDIT));
        }
        // Cromia e Arcobaleno scorrono i colori da soli
        if c.effect < 2 {
            v.push(Item::new(Id::LightAccent, Kind::Toggle(c.accent), "Segui il colore di Windows").icon(ic::DESKTOP));
            if c.accent {
                if !c.pulsing() {
                    v.push(Item::new(Id::LightVivid, Kind::Toggle(c.vivid), "Colori più netti").desc("L'accent a piena saturazione").icon(ic::SUN));
                }
                if c.effect == 0 {
                    v.push(Item::new(Id::LightPulse, Kind::Toggle(c.pulse), "Alterna accento e netto").desc("Sfuma di continuo fra le due gradazioni").icon(ic::SYNC));
                }
            } else {
                v.push(Item::new(Id::LightColor, Kind::Swatches { colors: &lights::PALETTE, sel: c.color }, "Colore").icon(ic::EDIT));
            }
        }
        v.push(Item::new(Id::LightBri, Kind::Slider { v: c.brightness, min: 0, max: 100, unit: "%" }, "Luminosità").icon(ic::SUN));
        if c.effect > 0 || c.pulsing() {
            v.push(Item::new(Id::LightSpeed, Kind::Slider { v: c.speed, min: 0, max: 100, unit: "%" }, "Velocità").icon(ic::SPEED));
        }
    }

    fn open_lights(&mut self) {
        // una risposta persa all'apertura non deve restare valida fino alla chiusura
        if self.lights.as_ref().is_some_and(|l| l.confirmed) {
            if self.gyro.is_none() {
                self.read_gyro();
            }
            return;
        }
        self.lights = Lights::open();
        // il protocollo classico non si legge: valgono le ultime scelte fatte qui
        self.controls = self.lights.as_ref().map(Lights::controls).unwrap_or_default();
        if self.lights.as_ref().is_some_and(|l| !l.confirmed) {
            self.controls.vibration = self.settings.get("vibration").and_then(|v| v.parse().ok()).filter(|&v| v < 4);
            self.controls.touchpad = self.settings.get("touchpad").map(|v| v == "1");
        }
        self.read_gyro();
        self.light = lights::Config::load(&self.settings);
        // finché non si tocca nulla, si mostra quello che c'è sul controller
        if !lights::Config::managed(&self.settings) {
            if let Some(c) = self.lights.as_ref().and_then(Lights::current) {
                self.light = c;
            }
        }
    }

    fn set_light(&mut self, f: impl FnOnce(&mut lights::Config)) {
        let old = self.light;
        f(&mut self.light);
        if self.light != old {
            self.light.save(&mut self.settings);
            self.effects.push(Effect::Lights);
        }
    }

    fn performance(&self, v: &mut Vec<Item>) {
        use crate::icons as ic;
        let admin = self.settings.flag("admin", false);
        let Some(l) = &self.lenovo else {
            self.quick_item("stats", v);
            if !lenovo::supported_model() {
                v.push(Item::info("TDP non disponibile", format!("Provato solo per il modello {}", lenovo::MODEL)));
            } else if sys::elevated() {
                v.push(Item::info("Interfaccia Lenovo non raggiungibile", "Salva la diagnostica dalla scheda Sistema"));
            } else {
                v.push(Item::new(Id::Admin, Kind::Toggle(false), "Controllo TDP").desc("Riavvia Goshell come amministratore").icon(ic::SPEED));
            }
            v.push(windows_mode());
            return;
        };
        let mut s = vec![(format!("{}%", self.cpu.percent), "CPU")];
        if let Some(t) = l.cpu_temp() {
            s.push((format!("{t} °C"), "Temp."));
        }
        if let Some(r) = l.fan_rpm() {
            s.push((r.to_string(), "Ventola rpm"));
        }
        v.push(Item::new(Id::None, Kind::Stats(s), ""));
        self.quick_item("mode", v);
        if l.mode() == Some(lenovo::CUSTOM) {
            for (i, (name, _)) in lenovo::LIMITS.iter().enumerate() {
                if let (Some(r), Some(cur)) = (l.ranges[i], l.limit(i)) {
                    v.push(Item::new(Id::Limit(i), Kind::Slider { v: cur, min: r.min, max: r.max, unit: " W" }, *name));
                }
            }
        }
        v.push(windows_mode());
        if let Some(on) = l.full_fan() {
            v.push(Item::new(Id::FullFan, Kind::Toggle(on), "Ventola al massimo").desc("Usa la modalità Personal.").icon(ic::SYNC));
        }
        if let Some(c) = self.fan {
            let sel = lenovo::PROFILES
                .iter()
                .position(|p| p.1 == c)
                .or_else(|| (self.settings.get("fan_mine").and_then(lenovo::parse_curve) == Some(c)).then_some(3));
            v.push(Item::header("Curva ventola"));
            v.push(Item::new(Id::FanProfile, Kind::Seg { options: lenovo::PROFILE_NAMES.to_vec(), sel }, "Profilo").icon(ic::SYNC));
            v.push(Item::new(Id::None, Kind::Curve(c.to_vec()), ""));
            v.push(Item::new(Id::FanEdit, Kind::Button("Modifica".into()), "Punti della curva").desc("Usa la modalità Personal.").icon(ic::SETTINGS));
        } else {
            v.push(Item::info("Curva ventola non leggibile", "Salva la diagnostica dalla scheda Sistema"));
        }
        if let Some(on) = l.charge_limit() {
            v.push(Item::new(Id::ChargeLimit, Kind::Toggle(on), "Ferma la ricarica all'80%").desc("Allunga la vita della batteria").icon(ic::POWER));
        }
        v.push(Item::new(Id::Admin, Kind::Toggle(admin), "Controllo TDP").desc("Permessi di amministratore").icon(ic::SPEED));
    }

    pub fn refresh(&mut self) {
        self.items = self.build();
        let count: usize = self.items.iter().map(|i| match &i.kind {
            Kind::Header | Kind::Info | Kind::Stats(_) | Kind::Curve(_) | Kind::Battery { .. } | Kind::PadArt { .. } => 0,
            Kind::Tiles(t) => t.len(),
            Kind::Grid(g) => g.len(),
            _ => 1,
        }).sum();
        self.focus = self.focus.min(count.saturating_sub(1));
        self.redraw();
    }

    fn focused(&self) -> Option<(usize, usize)> {
        self.layout.focus.get(self.focus).copied()
    }

    pub fn set_tab(&mut self, t: usize) {
        self.cancel_keep();
        self.tab = t % ui::TABS.len();
        self.sub = Sub::None;
        self.focus = 0;
        self.scroll = 0.0;
        if ui::TABS[self.tab].1 == "OptiScaler" {
            self.load_opti();
        }
        if ui::TABS[self.tab].1 == "Controller" {
            self.open_lights();
        }
        self.refresh();
    }

    fn set_sub(&mut self, s: Sub) {
        self.sub = s;
        self.focus = 0;
        self.scroll = 0.0;
        self.follow_focus = true;
    }

    pub fn cancel_keep(&mut self) {
        if let Sub::Keep { old, .. } = self.sub {
            sys::apply_mode(old.0, old.1, old.2, false);
            self.set_sub(Sub::None);
        }
    }

    fn pick_mode(&mut self, w: Option<(u32, u32)>, hz: Option<u32>) {
        let Some(m) = sys::current_mode() else { return };
        let old = (m.dmPelsWidth, m.dmPelsHeight, m.dmDisplayFrequency);
        let size = w.unwrap_or((old.0, old.1));
        let mut hz = hz.unwrap_or(old.2);
        // la frequenza attuale può non esistere alla nuova risoluzione
        let rates: Vec<u32> = sys::modes().iter().filter(|m| (m.dmPelsWidth, m.dmPelsHeight) == size).map(|m| m.dmDisplayFrequency).collect();
        if !rates.contains(&hz) {
            hz = rates.into_iter().max().unwrap_or(hz);
        }
        let new = (size.0, size.1, hz);
        if new == old {
            self.set_sub(Sub::None);
        } else if sys::apply_mode(new.0, new.1, new.2, false) {
            self.set_sub(Sub::Keep { old, new, until: Instant::now() + Duration::from_secs(15) });
        } else {
            self.say("Modalità non accettata dal driver");
        }
    }

    fn toggle_gamebar(&mut self) {
        let off = !sys::gamebar_disabled();
        for (n, (key, name)) in sys::GAMEBAR.iter().enumerate() {
            let backup = format!("gamebar{n}");
            if off {
                let old = sys::reg_dword(HKEY_CURRENT_USER, key, name).map_or("-".into(), |v| v.to_string());
                self.settings.set(&backup, old);
                sys::reg_set_dword(HKEY_CURRENT_USER, key, name, 0);
            } else {
                match self.settings.get(&backup).and_then(|v| v.parse::<u32>().ok()) {
                    Some(v) if v != 0 => {
                        sys::reg_set_dword(HKEY_CURRENT_USER, key, name, v);
                    }
                    _ => sys::reg_delete(HKEY_CURRENT_USER, key, name),
                }
            }
        }
        self.say("Game Bar: effetto dal prossimo accesso a Windows");
    }

    fn write_fan(&mut self, c: &[u32; 10]) -> bool {
        let ok = self.lenovo.as_ref().is_some_and(|l| l.set_fan_curve(c));
        if ok {
            self.fan = Some(*c);
        } else {
            self.say("Il firmware non ha accettato la curva");
        }
        ok
    }

    /// Curva in uso: si legge all'apertura, non a ogni aggiornamento del menu.
    pub fn read_fan(&mut self) {
        self.fan = self.lenovo.as_ref().and_then(|l| l.fan_table()).and_then(|t| t.0.try_into().ok());
    }

    fn set_slider(&mut self, id: Id, v: u32) {
        match id {
            Id::Limit(i) => {
                // si scrive solo se il valore cambia: il trascinamento genera molti eventi
                let ok = self.lenovo.as_ref().is_none_or(|l| l.limit(i) == Some(v) || l.set_limit(i, v));
                if !ok {
                    self.say("Il firmware non ha accettato il limite");
                }
            }
            Id::Brightness => sys::set_brightness(v),
            Id::FanPoint(i) => {
                let Some(cur) = self.fan else { return };
                let next = lenovo::shape(cur, i, v);
                if next != cur && self.write_fan(&next) {
                    self.settings.set("fan_mine", next.map(|p| p.to_string()).join(","));
                    self.settings.set("fan", "mine");
                }
            }
            Id::Volume => sys::set_volume(v),
            Id::LightBri => self.set_light(|c| c.brightness = v),
            Id::GyroSens => {
                if !self.soft_value("_sens", v.max(1)) {
                    self.set_gyro(|g| g.sensitivity = v.max(1), |l, side, g| l.set_gyro_sensitivity(side, g.sensitivity));
                }
            }
            Id::LightSpeed => self.set_light(|c| c.speed = v),
            Id::PadSleep => {
                if self.controls.sleep != Some(v) {
                    if self.lights.as_ref().is_some_and(|l| l.set_sleep(v)) {
                        self.controls.sleep = Some(v);
                    } else {
                        self.say("Il controller non ha accettato il tempo");
                    }
                }
            }
            _ => {}
        }
    }

    fn activate(&mut self, id: Id) {
        match id {
            Id::Mute => sys::set_muted(false, !sys::muted(false).unwrap_or(false)),
            Id::Mic => sys::set_muted(true, !sys::muted(true).unwrap_or(false)),
            Id::Res => self.set_sub(Sub::Res),
            Id::SizeOn(i) => self.toggle_size(i),
            Id::GyroRetry => {
                self.lights = None;
                self.open_lights();
            }
            Id::Hz => self.set_sub(Sub::Hz),
            Id::PickRes(w, h) => self.pick_mode(Some((w, h)), None),
            Id::PickHz(hz) => self.pick_mode(None, Some(hz)),
            Id::Keep => {
                if let Sub::Keep { new, .. } = self.sub {
                    sys::apply_mode(new.0, new.1, new.2, true);
                    self.set_sub(Sub::None);
                }
            }
            Id::Revert => self.cancel_keep(),
            Id::Keyboard => self.effects.push(Effect::KeysAfterClose(vec![VK_LWIN, VK_CONTROL, VIRTUAL_KEY(b'O' as u16)])),
            Id::Screenshot => self.effects.push(Effect::KeysAfterClose(vec![VK_LWIN, VK_SNAPSHOT])),
            Id::Desktop => self.effects.push(Effect::KeysAfterClose(vec![VK_LWIN, VIRTUAL_KEY(b'D' as u16)])),
            Id::Tasks => self.effects.push(Effect::KeysAfterClose(vec![VK_LWIN, VK_TAB])),
            Id::Clip => self.chord(&[VK_LWIN, VK_SHIFT, VIRTUAL_KEY(b'S' as u16)]),
            Id::Record => self.chord(&[VK_LWIN, VK_MENU, VIRTUAL_KEY(b'R' as u16)]),
            Id::Wifi => radio::toggle(radio::WIFI),
            Id::Bluetooth => radio::toggle(radio::BLUETOOTH),
            Id::RecordLast => self.chord(&[VK_LWIN, VK_MENU, VIRTUAL_KEY(b'G' as u16)]),
            Id::RecordShot => self.chord(&[VK_LWIN, VK_MENU, VK_SNAPSHOT]),
            Id::RecordFolder => {
                let home = std::env::var("USERPROFILE").unwrap_or_default();
                sys::open(&format!("{home}\\Videos\\Captures"));
                self.effects.push(Effect::Hide);
            }
            Id::Notifications => self.chord(&[VK_LWIN, VIRTUAL_KEY(b'N' as u16)]),
            Id::Project => self.chord(&[VK_LWIN, VIRTUAL_KEY(b'P' as u16)]),
            Id::CloseApp => self.chord(&[VK_MENU, VK_F4]),
            Id::WinSettings => {
                sys::open("ms-settings:");
                self.effects.push(Effect::Hide);
            }
            Id::Tile(n) => {
                let mut q = self.tiles();
                if let Some(e) = q.get_mut(n) {
                    e.1 = !e.1;
                }
                self.settings.set("tiles", joined(&q, &TILES));
            }
            Id::GyroMouse => {
                self.open_lights();
                let on = self.gyro_mode() != Some(0);
                self.set_gyro_mode(on.then_some(0));
                if self.gyro_mode() == Some(0) {
                    self.say(format!("Giroscopio {} sul mouse", GYRO_SOURCES[self.gyro_side].to_lowercase()));
                } else if !on {
                    self.say("Mouse da giroscopio spento");
                } else {
                    self.say("Il giroscopio non risponde");
                }
            }
            Id::GyroOn => {
                let mode = match self.gyro_mode() {
                    Some(_) => None,
                    None => Some(self.saved_gyro_mode()),
                };
                self.set_gyro_mode(mode);
            }
            Id::DisplaySettings => {
                sys::open("ms-settings:display");
                self.effects.push(Effect::Hide);
            }
            Id::Autostart => {
                let on = !sys::autostart(&self.settings);
                if !sys::set_autostart(&mut self.settings, on) {
                    self.say("Impossibile modificare l'avvio automatico");
                }
            }
            Id::Combo => {
                let v = !self.settings.flag("combo", true);
                self.settings.set("combo", v as u8);
            }
            Id::GameBar => self.toggle_gamebar(),
            Id::LightOn => self.set_light(|c| c.on = !c.on),
            Id::LightAccent => self.set_light(|c| c.accent = !c.accent),
            Id::Admin => self.toggle_admin(),
            Id::Touchpad => {
                let on = !self.controls.touchpad.unwrap_or(true);
                if self.lights.as_ref().is_some_and(|l| l.set_touchpad(on)) {
                    self.controls.touchpad = Some(on);
                    self.settings.set("touchpad", on as u8);
                } else {
                    self.say("Il controller non ha accettato il comando");
                }
            }
            Id::ChargeLimit => {
                if !self.lenovo.as_ref().is_some_and(|l| l.charge_limit().is_some_and(|on| l.set_charge_limit(!on))) {
                    self.say("Il firmware non ha accettato il limite di ricarica");
                }
            }
            Id::FullFan => {
                if !self.lenovo.as_ref().is_some_and(|l| l.full_fan().is_some_and(|on| l.set_full_fan(!on))) {
                    self.say("Il firmware non ha accettato la ventola");
                }
            }
            Id::FanEdit => self.set_sub(Sub::Fan),
            Id::Library => self.effects.push(Effect::Library),
            Id::Covers => {
                let v = !self.settings.flag("covers", true);
                self.settings.set("covers", v as u8);
            }
            Id::GyroTest => {
                self.say("Muovi i due controller senza fermarti per 20 secondi");
                std::thread::spawn(|| {
                    let text = lights::gyro_test();
                    if let Ok(e) = std::env::current_exe() {
                        let _ = std::fs::write(e.with_file_name("goshell-gyro.txt"), text);
                    }
                });
            }
            Id::Diag => {
                let ok = std::env::current_exe().is_ok_and(|e| std::fs::write(e.with_file_name("goshell-diag.txt"), lenovo::report() + &lights::report() + &gyro::report()).is_ok());
                self.say(if ok { "Salvata in goshell-diag.txt" } else { "Impossibile salvare la diagnostica" });
            }
            Id::Update => {
                self.say("Controllo in corso…");
                self.effects.push(Effect::CheckUpdate);
            }
            Id::Quit => self.effects.push(Effect::Quit),
            Id::Background => self.pick_segment(id, (crate::wallpaper::mode(&self.settings) + 1) % crate::wallpaper::NAMES.len()),
            Id::Wallpaper => self.effects.push(Effect::Wallpaper),
            Id::Quick(n) => {
                let mut q = self.quick();
                if let Some(e) = q.get_mut(n) {
                    e.1 = !e.1;
                }
                self.save_quick(&q);
            }
            Id::PowerMode | Id::LenovoMode | Id::Limit(_) | Id::FanProfile | Id::FanPoint(_) | Id::Brightness | Id::Volume | Id::ResQuick | Id::None => {}
            Id::LightFx | Id::LightColor | Id::LightBri | Id::LightSpeed | Id::Vibration | Id::PadSleep => {}
            Id::OptiGame => {
                self.set_sub(Sub::OptiGame);
                self.focus = self.opti_game;
            }
            Id::OptiPick(n) => {
                self.opti_game = n;
                if let Some(g) = self.opti_games.get(n) {
                    self.settings.set("opti", &g.id);
                }
                self.opti_proxy = 0;
                self.opti_state();
                self.set_sub(Sub::None);
            }
            Id::OptiFolder => {
                if let Some(g) = self.opti_games.get(self.opti_game) {
                    self.effects.push(Effect::OptiFolder(g.id.clone()));
                }
            }
            Id::OptiInstall => {
                if let (false, Some(g), Some(d)) = (self.opti_busy, self.opti_games.get(self.opti_game), &self.opti_dir) {
                    self.opti_busy = true;
                    self.effects.push(Effect::OptiInstall(g.id.clone(), d.clone(), optiscaler::PROXIES[self.opti_proxy]));
                }
            }
            Id::OptiRemove => {
                if let Some(g) = self.opti_games.get(self.opti_game) {
                    let message = match optiscaler::remove(&g.id) {
                        Ok(()) => "OptiScaler rimosso".to_string(),
                        Err(e) => format!("Non rimosso: {e}"),
                    };
                    self.opti_state();
                    self.say(message);
                }
            }
            Id::OptiProxy => {}
            Id::SleepSet => self.set_slider(Id::PadSleep, 15),
            Id::LightVivid => self.set_light(|c| c.vivid = !c.vivid),
            Id::GyroInvertX => {
                let v = !gyro::Config::load(&self.settings, self.gyro_side).invert_x;
                if !self.soft_value("_x", v as u8) {
                    self.set_gyro(|g| g.invert_x = !g.invert_x, |l, side, g| l.set_gyro_invert(side, g.invert_x, g.invert_y));
                }
            }
            Id::GyroInvertY => {
                let v = !gyro::Config::load(&self.settings, self.gyro_side).invert_y;
                if !self.soft_value("_y", v as u8) {
                    self.set_gyro(|g| g.invert_y = !g.invert_y, |l, side, g| l.set_gyro_invert(side, g.invert_x, g.invert_y));
                }
            }
            Id::GyroSwap => {
                let v = !gyro::Config::load(&self.settings, self.gyro_side).swap;
                self.settings.set("tablet_gyro_swap", v as u8);
            }
            Id::GyroSide => self.pick_segment(id, (self.gyro_side + 1) % GYRO_SOURCES.len()),
            Id::GyroTarget | Id::GyroHold | Id::GyroSens => {}
            Id::LightPulse => self.set_light(|c| c.pulse = !c.pulse),
            Id::LightMine => {
                let i = self.mine_cursor;
                self.pick_segment(Id::LightMine, i);
            }
            Id::Map => {
                self.map_at = (0, 0.0);
                self.set_sub(Sub::Map);
            }
            Id::MapPage => self.pick_segment(id, (self.map_page + 1) % MAP_PAGES.len()),
            Id::Short(n) => {
                self.map_at = (self.focus, self.scroll);
                self.set_sub(Sub::Short(n));
            }
            Id::PickPad => {
                if let Sub::Short(s) = self.sub {
                    self.set_sub(Sub::PickPad(s));
                }
            }
            Id::PickKeys => {
                if let Sub::Short(s) = self.sub {
                    self.mods = match keys::action(&self.settings, s) {
                        keys::Action::Key(m, _) => m,
                        _ => 0,
                    };
                    self.set_sub(Sub::PickKeys(s));
                }
            }
            Id::PickFuncs => {
                if let Sub::Short(s) = self.sub {
                    self.set_sub(Sub::PickFuncs(s));
                }
            }
            Id::Mod(n) => self.mods ^= keys::MODS[n].0,
            Id::PickKey(k) => {
                if let Sub::PickKeys(s) = self.sub {
                    self.assign(s, keys::Action::Key(self.mods, k));
                }
            }
            Id::PickShort(n) => {
                if let Sub::Short(s) | Sub::PickFuncs(s) = self.sub {
                    // "Niente" toglie anche l'eventuale tasto del controller
                    self.assign(s, keys::ACTIONS[n].0);
                }
            }
            Id::PickBack(n) => {
                if let Sub::PickPad(s) = self.sub {
                    let b = s - keys::BACKS.start;
                    if self.remap(b, n) {
                        self.settings.set(&format!("back{b}"), n);
                        self.settings.set(keys::SHORTCUTS[s].0, "none");
                        self.to_map();
                    }
                }
            }
            Id::ResetBack => {
                if (0..lights::BACK.len()).all(|b| self.remap(b, 0)) {
                    for (b, n) in keys::BACKS.enumerate() {
                        self.settings.remove(&format!("back{b}"));
                        self.settings.remove(keys::SHORTCUTS[n].0);
                    }
                    self.say("Tasti posteriori azzerati");
                }
            }
            Id::Legion => {
                let v = !self.settings.flag("legion", true);
                self.settings.set("legion", v as u8);
            }
            Id::FwSwap => {
                self.open_lights();
                let on = !self.settings.flag("fwswap", false);
                if self.lights.as_ref().is_some_and(|l| l.swap_legion(on)) {
                    self.settings.set("fwswap", on as u8);
                } else {
                    self.say("Il controller non ha accettato lo scambio");
                }
            }
        }
    }

    fn to_map(&mut self) {
        self.set_sub(Sub::Map);
        (self.focus, self.scroll) = self.map_at;
    }

    fn remap(&mut self, b: usize, n: usize) -> bool {
        self.open_lights();
        let ok = self.lights.as_ref().is_some_and(|l| l.remap(b, n));
        if !ok {
            self.say("Il controller non ha accettato la mappatura");
        }
        ok
    }

    /// Muove un cursore: il disegno cambia subito. Luminosità e volume si applicano
    /// mentre si muove; il resto (che interroga firmware e controller) quando ci si ferma.
    fn slide(&mut self, row: usize, value: u32) {
        let Some(item) = self.items.get_mut(row) else { return };
        let id = item.id;
        let Kind::Slider { v, .. } = &mut item.kind else { return };
        if *v == value {
            return;
        }
        *v = value;
        if matches!(id, Id::Brightness | Id::Volume) {
            self.set_slider(id, value);
        } else {
            self.pending = Some((id, value));
            self.effects.push(Effect::ApplySoon);
        }
        self.redraw();
    }

    /// Scrive il valore rimasto in sospeso e rilegge lo stato.
    pub fn flush(&mut self) {
        if let Some((id, v)) = self.pending.take() {
            self.set_slider(id, v);
            self.refresh();
        }
    }

    fn adjust(&mut self, dir: i32) {
        let Some((row, _)) = self.focused() else { return };
        let Some(item) = self.items.get(row) else { return };
        let id = item.id;
        match &item.kind {
            Kind::Slider { v, min, max, .. } => {
                let v = (*v as i32 + dir).clamp(*min as i32, *max as i32) as u32;
                self.slide(row, v);
            }
            Kind::Seg { options, sel } => {
                let n = options.len() as i32;
                let i = sel.map_or(0, |s| (s as i32 + dir).clamp(0, n - 1)) as usize;
                self.pick_segment(id, i);
            }
            Kind::Mine { colors, cursor, .. } => {
                self.mine_cursor = (*cursor as i32 + dir).clamp(0, colors.len() as i32 - 1) as usize;
            }
            Kind::Swatches { colors, sel } => {
                let i = (*sel as i32 + dir).clamp(0, colors.len() as i32 - 1) as usize;
                self.pick_segment(id, i);
            }
            _ => {
                if let Id::Tile(n) = id {
                    let mut q = self.tiles();
                    let to = n as i32 + dir;
                    if to >= 0 && (to as usize) < q.len() {
                        q.swap(n, to as usize);
                        self.settings.set("tiles", joined(&q, &TILES));
                        // prima ci sono le righe della Home
                        self.focus = QUICK.len() + to as usize;
                        self.follow_focus = true;
                    }
                }
                if let Id::Quick(n) = id {
                    let mut q = self.quick();
                    let to = n as i32 + dir;
                    if to >= 0 && (to as usize) < q.len() {
                        q.swap(n, to as usize);
                        self.save_quick(&q);
                        self.focus = to as usize;
                        self.follow_focus = true;
                    }
                }
            }
        }
    }

    fn pick_segment(&mut self, id: Id, i: usize) {
        match id {
            Id::LightFx => self.set_light(|c| c.effect = i),
            Id::ResQuick => {
                if let (Some(&n), Some(m)) = (self.shown_sizes().get(i), sys::current_mode()) {
                    let (w, h, ..) = SIZES[n];
                    // le misure si chiedono nell'orientamento attuale dello schermo
                    let size = if m.dmPelsHeight > m.dmPelsWidth { (h, w) } else { (w, h) };
                    self.pick_mode(Some(size), None);
                }
            }
            Id::LightColor => self.set_light(|c| c.color = i),
            Id::FanProfile => {
                let key = lenovo::PROFILES.get(i).map_or("mine", |p| p.0);
                // «Mia» senza punti salvati parte dalla curva in uso
                if key == "mine" && self.settings.get("fan_mine").and_then(lenovo::parse_curve).is_none() {
                    self.set_sub(Sub::Fan);
                } else if let Some(c) = lenovo::chosen_curve(key, self.settings.get("fan_mine")) {
                    if self.write_fan(&c) {
                        self.settings.set("fan", key);
                    }
                }
            }
            Id::OptiProxy => self.opti_proxy = i,
            Id::GyroSide => {
                self.gyro_side = i;
                self.settings.set("gyro_side", i);
                self.read_gyro();
            }
            Id::GyroTarget => self.set_gyro_mode(Some(i)),
            Id::GyroHold => {
                if !self.soft_value("_hold", i) {
                    self.set_gyro(|g| g.hold = i, |l, side, g| l.set_gyro_hold(side, g.hold));
                }
            }
            Id::MapPage => self.map_page = i,
            Id::Background => {
                self.settings.set("bg", i);
                if i == crate::wallpaper::IMAGE && crate::wallpaper::file().is_none() {
                    self.effects.push(Effect::Wallpaper);
                }
            }
            Id::LightMine => {
                self.mine_cursor = i;
                // almeno un colore resta sempre scelto
                self.set_light(|c| {
                    if c.mine ^ 1 << i != 0 {
                        c.mine ^= 1 << i;
                    }
                });
            }
            Id::Vibration => {
                if self.lights.as_ref().is_some_and(|l| l.set_vibration(i)) {
                    self.controls.vibration = Some(i);
                    self.settings.set("vibration", i);
                } else {
                    self.say("Il controller non ha accettato la vibrazione");
                }
            }
            Id::PowerMode if !sys::set_power_mode(i) => self.say("Windows non ha accettato la modalità"),
            Id::LenovoMode if !self.lenovo.as_ref().is_some_and(|l| l.set_mode(i)) => self.say("Il firmware non ha accettato la modalità"),
            _ => {}
        }
    }

    fn toggle_admin(&mut self) {
        if !self.settings.flag("admin", false) || !sys::elevated() {
            self.settings.set("admin", 1);
            self.effects.push(Effect::Elevate);
            return;
        }
        // si disattiva: l'avvio automatico torna alla chiave Run
        let auto = sys::autostart(&self.settings);
        self.settings.set("admin", 0);
        if auto && !sys::set_autostart(&mut self.settings, true) {
            self.say("Impossibile aggiornare l'avvio automatico");
        } else {
            self.say("Dal prossimo avvio senza amministratore");
        }
    }

    fn ok(&mut self) {
        let Some((row, k)) = self.focused() else { return };
        let Some(item) = self.items.get(row) else { return };
        match &item.kind {
            Kind::Tiles(t) => {
                if let Some(t) = t.get(k) {
                    self.activate(t.0);
                }
            }
            Kind::Grid(g) => {
                if let Some(c) = g.get(k) {
                    self.activate(c.0);
                }
            }
            Kind::Seg { options, sel } => {
                let (id, i) = (item.id, sel.map_or(0, |s| (s + 1) % options.len()));
                self.pick_segment(id, i);
            }
            Kind::Swatches { colors, sel } => {
                let (id, i) = (item.id, (sel + 1) % colors.len());
                self.pick_segment(id, i);
            }
            _ => self.activate(item.id),
        }
    }

    pub fn nav(&mut self, n: Nav) {
        if !matches!(n, Nav::Left | Nav::Right) {
            self.flush();
        }
        let count = self.layout.focus.len();
        match n {
            Nav::Up | Nav::Down => {
                // nelle griglie si salta di una riga, restando nella colonna
                if let Some((row, k)) = self.focused() {
                    if matches!(self.items.get(row), Some(Item { kind: Kind::Grid(_) | Kind::Tiles(_), .. })) {
                        let down = matches!(n, Nav::Down);
                        let next = if down {
                            self.layout.focus.iter().position(|&(r, _)| r > row)
                        } else {
                            self.layout.focus.iter().rposition(|&(r, _)| r < row)
                        };
                        if let Some(at) = next {
                            let target = self.layout.focus[at].0;
                            let cells: Vec<usize> = (0..count).filter(|&i| self.layout.focus[i].0 == target).collect();
                            self.focus = cells[k.min(cells.len() - 1)];
                            self.follow_focus = true;
                            self.refresh();
                            return;
                        }
                    }
                }
                if count > 0 {
                    let d = if matches!(n, Nav::Up) { count - 1 } else { 1 };
                    self.focus = (self.focus + d) % count;
                    self.follow_focus = true;
                }
            }
            Nav::Left | Nav::Right => {
                let d = if matches!(n, Nav::Left) { -1 } else { 1 };
                if matches!(self.focused().and_then(|(r, _)| self.items.get(r)), Some(Item { kind: Kind::Slider { .. }, .. })) {
                    self.adjust(d);
                    return;
                }
                // nella griglia sinistra/destra spostano il fuoco
                match self.focused().and_then(|(r, _)| self.items.get(r)) {
                    Some(Item { kind: Kind::Tiles(_) | Kind::Grid(_), .. }) => {
                        self.focus = (self.focus as i32 + d).clamp(0, count as i32 - 1) as usize;
                    }
                    _ => self.adjust(d),
                }
            }
            Nav::Ok => self.ok(),
            Nav::Back => match self.sub {
                Sub::None => self.effects.push(Effect::Hide),
                Sub::Keep { .. } => self.cancel_keep(),
                Sub::Short(_) => self.to_map(),
                Sub::PickPad(s) | Sub::PickKeys(s) | Sub::PickFuncs(s) => self.set_sub(Sub::Short(s)),
                _ => self.set_sub(Sub::None),
            },
            Nav::PrevTab => return self.set_tab(self.tab + ui::TABS.len() - 1),
            Nav::NextTab => return self.set_tab(self.tab + 1),
            Nav::Refresh | Nav::Options => {}
            Nav::Edit => {
                if self.tab == 0 {
                    let s = if self.sub == Sub::Customize { Sub::None } else { Sub::Customize };
                    self.cancel_keep();
                    self.set_sub(s);
                }
            }
        }
        self.refresh();
    }

    /// Tocco o clic. `frac` è la posizione sul cursore, se si tocca un cursore.
    pub fn press(&mut self, focus: usize, part: Part, frac: f32) {
        self.focus = focus;
        let Some((row, _)) = self.focused() else { return };
        let Some(item) = self.items.get(row) else { return };
        let id = item.id;
        match part {
            Part::Seg(i) => match id {
                // frecce delle righe riordinabili
                Id::Quick(_) | Id::Tile(_) => self.adjust(if i == 0 { -1 } else { 1 }),
                _ => self.pick_segment(id, i),
            },
            Part::Slider => {
                if let Kind::Slider { min, max, .. } = item.kind {
                    let raw = frac.clamp(0.0, 1.0) * (max - min) as f32;
                    self.slide(row, min + raw.round() as u32);
                }
                // niente rilettura completa: rallenterebbe il trascinamento
                return;
            }
            Part::Body => {
                if !matches!(item.kind, Kind::Slider { .. } | Kind::Seg { .. } | Kind::Swatches { .. } | Kind::Mine { .. }) {
                    self.ok();
                }
            }
        }
        self.refresh();
    }

    /// Ogni secondo mentre la tendina è aperta.
    pub fn tick(&mut self) {
        self.cpu.sample();
        if let Sub::Keep { until, .. } = self.sub {
            if Instant::now() >= until {
                self.cancel_keep();
                self.say("Impostazione precedente ripristinata");
            }
        }
        if self.message.as_ref().is_some_and(|m| Instant::now() >= m.1) {
            self.message = None;
        }
        if self.pending.is_none() {
            self.refresh();
        } else {
            self.redraw();
        }
    }
}
