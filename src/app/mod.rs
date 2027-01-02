//! Stato dell'applicazione e risposta ai comandi. Niente chiamate che rientrino nella
//! wndproc: quelle passano da `Effect`, eseguiti dopo aver rilasciato lo stato.
mod home;
mod sensors;
mod controller;
mod mapping;
mod power;
mod system;
mod actions;
use home::*;
use sensors::*;
use mapping::*;
use crate::gyro;
use crate::input;
use crate::radio;
use crate::library::{self, data::Data, scan::Game};
use crate::optiscaler;
use crate::overlay;
use crate::record;
use crate::keys;
use crate::lenovo::{self, Lenovo};
use crate::lights::{self, Lights, Remap, Rgb};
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
    TouchKeyboard,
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
                    let only_g = self.settings.flag("tray_g", false) as usize;
                    v.push(Item::new(Id::TrayStyle, Kind::Seg { options: vec!["Marchio intero", "Solo G"], sel: Some(only_g) }, "Icona di notifica").icon(ic::GAMES));
                    let fixed = self.settings.get("tray_color").and_then(|c| c.parse::<usize>().ok());
                    v.push(Item::new(Id::TrayFollow, Kind::Toggle(fixed.is_none()), "Icona col colore del tema").desc("Quello dei LED, o l'accent di Windows").icon(ic::SYNC));
                    if let Some(sel) = fixed {
                        v.push(Item::new(Id::TrayColor, Kind::Swatches { colors: &crate::lights::PALETTE, sel }, "Colore dell'icona").icon(ic::EDIT));
                    }
                    v.push(Item::header("Libreria"));
                    v.push(Item::new(Id::Covers, Kind::Toggle(self.settings.flag("covers", true)), "Scarica le copertine").desc("Cerca i titoli mancanti sul negozio Steam").icon(ic::SYNC));
                    v.push(Item::header("Windows"));
                    v.push(Item::new(Id::GameBar, Kind::Toggle(sys::gamebar_disabled()), "Disattiva Game Bar").desc("La registrazione passa ad AMD").icon(ic::CLOSE));
                    v.push(Item::header("Registrazione"));
                    let sel = Some(record::amd(&self.settings) as usize);
                    v.push(Item::new(Id::RecSource, Kind::Seg { options: record::SOURCES.to_vec(), sel }, "Registra con").icon(ic::RECORD));
                    if sys::gamebar_disabled() {
                        v.push(Item::info("Game Bar disattivata", "Si registra con AMD Software"));
                    } else if record::amd(&self.settings) {
                        v.push(Item::info("Con AMD Software", "La replica istantanea va accesa nelle sue impostazioni"));
                    }
                    let form = match sys::device_form() {
                        Some(0x2E) => "Handheld (0x2E): rotazione disattivata".to_string(),
                        Some(f) => format!("0x{f:02X}"),
                        None => "Non impostato".to_string(),
                    };
                    v.push(Item::info("Tipo di dispositivo (DeviceForm)", form));
                    v.push(Item::new(Id::Diag, Kind::Button("›".into()), "Salva diagnostica").desc("goshell-diag.txt, accanto al programma").icon(ic::EDIT));
                    v.push(Item::new(Id::Quit, Kind::Button(String::new()), "Esci da Goshell").icon(ic::POWER));
                }
            },
        }
        v
    }

    fn chord(&mut self, keys: &[VIRTUAL_KEY]) {
        self.effects.push(Effect::KeysAfterClose(keys.to_vec()));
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
