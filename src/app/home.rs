//! Home: voci, tasti rapidi, risoluzioni e loro ordine.
use super::*;

pub(super) const QUICK: [(&str, &str, bool); 11] = [
    ("lib", "Libreria giochi", true),
    ("stats", "Valori in tempo reale", true),
    ("keys", "Tasti rapidi", true),
    ("gyros", "Mouse dai giroscopi", true),
    ("rec", "Registrazione", true),
    ("mode", "Modalità energetica", true),
    ("bri", "Luminosità", true),
    ("vol", "Volume", true),
    ("res", "Risoluzione", false),
    ("hz", "Frequenza", false),
    ("batt", "Disegno e batteria", true),
];

/// Tasti rapidi della Home: (chiave, nome, presente all'inizio).
pub(super) const TILES: [(&str, &str, bool); 13] = [
    ("mute", "Muto", true),
    ("mic", "Microfono", true),
    ("wifi", "Wi-Fi", true),
    ("bt", "Bluetooth", true),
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
pub(super) fn ordered(saved: &str, list: &[(&str, &str, bool)]) -> Vec<(usize, bool)> {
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

pub(super) fn joined(q: &[(usize, bool)], list: &[(&str, &str, bool)]) -> String {
    q.iter().map(|&(i, on)| format!("{}:{}", list[i].0, on as u8)).collect::<Vec<_>>().join(",")
}

/// Risoluzioni proposte come tasti: (larghezza, altezza, etichetta, scelta all'inizio).
pub(super) const SIZES: [(u32, u32, &str, bool); 7] = [
    (2560, 1600, "2560×1600", true),
    (2240, 1400, "2240×1400", false),
    (1920, 1200, "1920×1200", true),
    (1680, 1050, "1680×1050", false),
    (1600, 1000, "1600×1000", true),
    (1440, 900, "1440×900", false),
    (1280, 800, "1280×800", true),
];

/// Oltre, le etichette non ci stanno.
pub(super) const MAX_SIZES: usize = 4;

/// Scelte salvate come "2560x1600,1280x800"; senza nulla, quelle iniziali.
pub(super) fn chosen_sizes(saved: Option<&str>) -> Vec<usize> {
    let key = |i: usize| format!("{}x{}", SIZES[i].0, SIZES[i].1);
    match saved {
        Some(s) => (0..SIZES.len()).filter(|&i| s.split(',').any(|p| p == key(i))).take(MAX_SIZES).collect(),
        None => (0..SIZES.len()).filter(|&i| SIZES[i].3).collect(),
    }
}

/// Vero se lo schermo offre la misura, comunque sia orientato.
pub(super) fn offered(modes: &[(u32, u32)], w: u32, h: u32) -> bool {
    modes.iter().any(|&(a, b)| (a.max(b), a.min(b)) == (w, h))
}

pub(super) fn screen_sizes() -> Vec<(u32, u32)> {
    sys::modes().iter().map(|m| (m.dmPelsWidth, m.dmPelsHeight)).collect()
}

impl App {
    /// Ordine e visibilità delle voci della Home.
    pub(super) fn quick(&self) -> Vec<(usize, bool)> {
        let saved = self.settings.get("quick").unwrap_or("");
        let mut out = ordered(saved, &QUICK);
        // chi ha un ordine salvato senza la libreria la ritrova in cima
        if !saved.is_empty() && !saved.split(',').any(|p| p.starts_with("lib:")) {
            out.retain(|o| o.0 != 0);
            out.insert(0, (0, true));
        }
        // le voci arrivate dopo compaiono sotto i tasti rapidi e non in fondo
        for new in ["rec", "gyros"] {
            if !saved.is_empty() && !saved.split(',').any(|p| p.split(':').next() == Some(new)) {
                let item = QUICK.iter().position(|q| q.0 == new).unwrap_or(0);
                out.retain(|o| o.0 != item);
                let at = out.iter().position(|o| QUICK[o.0].0 == "keys").map_or(out.len(), |p| p + 1);
                out.insert(at, (item, true));
            }
        }
        out
    }

    pub(super) fn save_quick(&mut self, q: &[(usize, bool)]) {
        self.settings.set("quick", joined(q, &QUICK));
    }

    pub(super) fn tiles(&self) -> Vec<(usize, bool)> {
        ordered(self.settings.get("tiles").unwrap_or(""), &TILES)
    }

    pub(super) fn tile(&self, key: &str) -> Option<(Id, ui::Icon, &'static str, bool)> {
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

    pub(super) fn shown_sizes(&self) -> Vec<usize> {
        let modes = screen_sizes();
        chosen_sizes(self.settings.get("res_list")).into_iter().filter(|&i| offered(&modes, SIZES[i].0, SIZES[i].1)).collect()
    }

    pub(super) fn toggle_size(&mut self, i: usize) {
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

    pub(super) fn quick_item(&self, key: &str, out: &mut Vec<Item>) {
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
            "gyros" => {
                // uno per sensore: si possono accendere da soli, in coppia o tutti
                let tiles = ["Mouse SX", "Mouse DX", "Mouse tablet"]
                    .into_iter()
                    .enumerate()
                    .map(|(n, name)| (Id::GyroQuick(n), ic::CURSOR, name, gyro::load(&self.settings, n).on))
                    .collect();
                out.push(Item::new(Id::None, Kind::Tiles(tiles), ""));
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
}
