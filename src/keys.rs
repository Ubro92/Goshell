//! Cosa fanno i tasti letti dai controller: Legion L/R, combo con Legion L,
//! tasti posteriori e Vista + Menu.
use crate::input as i;
use crate::settings::Settings;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    None,
    Menu,
    Library,
    Keyboard,
    Screenshot,
    Capture,
    Tasks,
    AltTab,
    Desktop,
    Thermal,
    /// Un tasto della tastiera, con i modificatori di `MODS`: premuto e rilasciato.
    Key(u8, u16),
    /// Come `Key`, per i tasti posteriori: segue il dito.
    Press(u8, u16),
    Release(u8, u16),
}

/// Modificatori: (bit, nome, codice virtuale).
pub const MODS: [(u8, &str, u16); 4] = [(1, "Ctrl", 0x11), (2, "Maiusc", 0x10), (4, "Alt", 0x12), (8, "Win", 0x5B)];

/// Tasti della tastiera assegnabili, a gruppi: (titolo, [(codice virtuale, nome)]).
pub const KEYBOARD: [(&str, &[(u16, &str)]); 6] = [
    ("Scrittura", &[(0x1B, "Esc"), (0x09, "Tab"), (0x0D, "Invio"), (0x20, "Spazio"), (0x08, "Indietro"), (0x2D, "Ins"), (0x2E, "Canc"), (0x14, "Bloc M")]),
    ("Navigazione", &[(0x24, "Home"), (0x23, "Fine"), (0x21, "Pag su"), (0x22, "Pag giù"), (0x25, "←"), (0x26, "↑"), (0x28, "↓"), (0x27, "→")]),
    ("Tasti funzione", &[
        (0x70, "F1"), (0x71, "F2"), (0x72, "F3"), (0x73, "F4"), (0x74, "F5"), (0x75, "F6"), (0x76, "F7"), (0x77, "F8"),
        (0x78, "F9"), (0x79, "F10"), (0x7A, "F11"), (0x7B, "F12"), (0x7C, "F13"), (0x7D, "F14"), (0x7E, "F15"), (0x7F, "F16"),
        (0x80, "F17"), (0x81, "F18"), (0x82, "F19"), (0x83, "F20"), (0x84, "F21"), (0x85, "F22"), (0x86, "F23"), (0x87, "F24"),
    ]),
    ("Lettere", &[
        (65, "A"), (66, "B"), (67, "C"), (68, "D"), (69, "E"), (70, "F"), (71, "G"), (72, "H"), (73, "I"), (74, "J"), (75, "K"), (76, "L"), (77, "M"),
        (78, "N"), (79, "O"), (80, "P"), (81, "Q"), (82, "R"), (83, "S"), (84, "T"), (85, "U"), (86, "V"), (87, "W"), (88, "X"), (89, "Y"), (90, "Z"),
    ]),
    ("Numeri e segni", &[(49, "1"), (50, "2"), (51, "3"), (52, "4"), (53, "5"), (54, "6"), (55, "7"), (56, "8"), (57, "9"), (48, "0"), (0xBC, ","), (0xBE, "."), (0xBD, "-"), (0xBB, "+")]),
    ("Sistema e multimedia", &[
        (0x11, "Ctrl"), (0x10, "Maiusc"), (0x12, "Alt"), (0x5B, "Win"), (0x2C, "Stamp"), (0x13, "Pausa"),
        (0xB3, "Play"), (0xB0, "Succ."), (0xB1, "Prec."), (0xAF, "Vol +"), (0xAE, "Vol −"), (0xAD, "Muto"),
    ]),
];

pub fn key_name(mods: u8, vk: u16) -> String {
    let mut parts: Vec<&str> = MODS.iter().filter(|m| mods & m.0 != 0).map(|m| m.1).collect();
    parts.push(KEYBOARD.iter().flat_map(|g| g.1.iter()).find(|k| k.0 == vk).map_or("?", |k| k.1));
    parts.join(" + ")
}

pub const ACTIONS: [(Action, &str, &str); 10] = [
    (Action::None, "Nessuna", "none"),
    (Action::Menu, "Apri menu", "menu"),
    (Action::Library, "Apri libreria", "library"),
    (Action::Keyboard, "Tastiera virtuale", "keyboard"),
    (Action::Screenshot, "Screenshot", "shot"),
    (Action::Capture, "Cattura di Windows", "capture"),
    (Action::Tasks, "Gestione attività", "tasks"),
    (Action::AltTab, "Alt + Tab", "alttab"),
    (Action::Desktop, "Mostra desktop", "desktop"),
    (Action::Thermal, "Modalità termica", "thermal"),
];

/// (chiave, nome, tasto, azione predefinita). Prima Legion L/R, poi le combo
/// con Legion L, infine i tasti posteriori.
pub const SHORTCUTS: [(&str, &str, u32, Action); 15] = [
    ("keyL", "Legion L", i::LEGION_L, Action::Library),
    ("keyR", "Legion R", i::LEGION_R, Action::Menu),
    ("comboY", "Legion L + Y", i::Y, Action::Thermal),
    ("comboX", "Legion L + X", i::X, Action::Capture),
    ("comboB", "Legion L + B", i::B, Action::Keyboard),
    ("comboA", "Legion L + A", i::A, Action::Tasks),
    ("comboLB", "Legion L + LB", i::LB, Action::AltTab),
    ("comboRB", "Legion L + RB", i::RB, Action::Desktop),
    ("comboView", "Legion L + Vista", i::VIEW, Action::None),
    ("comboMenu", "Legion L + Menu", i::MENU, Action::None),
    ("soft0", "Y1", i::BACK1, Action::None),
    ("soft1", "Y2", i::BACK1 << 1, Action::None),
    ("soft2", "Y3", i::BACK1 << 2, Action::None),
    ("soft3", "M2", i::BACK1 << 3, Action::None),
    ("soft4", "M3", i::BACK1 << 4, Action::None),
];
pub const COMBOS: std::ops::Range<usize> = 2..10;
pub const BACKS: std::ops::Range<usize> = 10..15;

pub fn action(s: &Settings, n: usize) -> Action {
    let (key, _, _, default) = SHORTCUTS[n];
    s.get(key).and_then(parse).unwrap_or(default)
}

fn parse(v: &str) -> Option<Action> {
    if let Some(k) = v.strip_prefix("key:") {
        let (mods, vk) = k.split_once(':')?;
        return Some(Action::Key(mods.parse().ok()?, vk.parse().ok()?));
    }
    ACTIONS.iter().find(|a| a.2 == v).map(|a| a.0)
}

/// Il testo da salvare per un'azione.
pub fn store(a: Action) -> String {
    match a {
        Action::Key(m, k) => format!("key:{m}:{k}"),
        a => ACTIONS.iter().find(|x| x.0 == a).map_or("none", |x| x.2).into(),
    }
}

pub fn label(a: Action) -> String {
    match a {
        Action::Key(m, k) => key_name(m, k),
        a => ACTIONS.iter().find(|x| x.0 == a).map_or("", |x| x.1).into(),
    }
}

#[derive(Default)]
pub struct Keys {
    /// Momento della pressione di Legion L / R, finché può ancora valere come tocco.
    down: [Option<Instant>; 2],
    /// Tasti della tastiera tenuti giù dai posteriori, da rilasciare.
    held: [Option<(u8, u16)>; 5],
}

/// Tenuto più a lungo, Legion L/R serve al controller (spegnimento): non si fa nulla.
const TAP: Duration = Duration::from_millis(1200);

impl Keys {
    /// Azioni richieste dal passaggio dei tasti da `old` a `new`.
    /// `legion` = tasti Legion attivi, `combo` = Vista + Menu attivo.
    pub fn update(&mut self, s: &Settings, old: u32, new: u32, legion: bool, combo: bool, now: Instant) -> Vec<Action> {
        let mut out = vec![];
        let pressed = new & !old;
        let both = i::VIEW | i::MENU;
        if combo && new & both == both && old & both != both {
            out.push(Action::Menu);
        }
        for (slot, n) in BACKS.enumerate() {
            let bit = SHORTCUTS[n].2;
            if pressed & bit != 0 {
                match action(s, n) {
                    Action::Key(m, k) => {
                        self.held[slot] = Some((m, k));
                        out.push(Action::Press(m, k));
                    }
                    a => out.push(a),
                }
            }
            if old & bit != 0 && new & bit == 0 {
                if let Some((m, k)) = self.held[slot].take() {
                    out.push(Action::Release(m, k));
                }
            }
        }
        if !legion {
            self.down = [None; 2];
            return out;
        }
        for (n, key) in [i::LEGION_L, i::LEGION_R].into_iter().enumerate() {
            if pressed & key != 0 {
                self.down[n] = Some(now);
            }
            if old & key != 0 && new & key == 0 {
                if self.down[n].take().is_some_and(|t| now.duration_since(t) < TAP) {
                    out.push(action(s, n));
                }
            }
        }
        if new & i::LEGION_L != 0 {
            for n in COMBOS {
                let shortcut = &SHORTCUTS[n];
                if pressed & shortcut.2 != 0 {
                    // usato in combo: al rilascio non vale come tocco
                    self.down[0] = None;
                    out.push(action(s, n));
                }
            }
        }
        out.retain(|&a| a != Action::None);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tap_combo_and_view_menu() {
        let s = Settings::empty();
        let mut k = Keys::default();
        let t = Instant::now();
        assert!(k.update(&s, 0, i::LEGION_R, true, true, t).is_empty());
        assert_eq!(k.update(&s, i::LEGION_R, 0, true, true, t), [Action::Menu]);
        k.update(&s, 0, i::LEGION_L, true, true, t);
        assert_eq!(k.update(&s, i::LEGION_L, i::LEGION_L | i::B, true, true, t), [Action::Keyboard]);
        assert!(k.update(&s, i::LEGION_L | i::B, 0, true, true, t).is_empty());
        k.update(&s, 0, i::LEGION_L, true, true, t);
        assert!(k.update(&s, i::LEGION_L, 0, true, true, t + Duration::from_secs(2)).is_empty());
        assert_eq!(k.update(&s, i::VIEW, i::VIEW | i::MENU, false, true, t), [Action::Menu]);
        assert_eq!(parse(&store(Action::Key(5, 0x2D))), Some(Action::Key(5, 0x2D)));
        assert_eq!(key_name(5, 0x2D), "Ctrl + Alt + Ins");
    }
}
