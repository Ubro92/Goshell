//! Cosa fanno i tasti letti dai controller: Legion L/R, combo con Legion L, Vista + Menu.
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

/// (chiave, nome, tasto da premere con Legion L, azione predefinita)
pub const SHORTCUTS: [(&str, &str, u32, Action); 8] = [
    ("keyL", "Legion L", i::LEGION_L, Action::Library),
    ("keyR", "Legion R", i::LEGION_R, Action::Menu),
    ("comboY", "Legion L + Y", i::Y, Action::Thermal),
    ("comboX", "Legion L + X", i::X, Action::Capture),
    ("comboB", "Legion L + B", i::B, Action::Keyboard),
    ("comboA", "Legion L + A", i::A, Action::Tasks),
    ("comboLB", "Legion L + LB", i::LB, Action::AltTab),
    ("comboRB", "Legion L + RB", i::RB, Action::Desktop),
];

pub fn action(s: &Settings, n: usize) -> Action {
    let (key, _, _, default) = SHORTCUTS[n];
    s.get(key).and_then(|v| ACTIONS.iter().find(|a| a.2 == v)).map_or(default, |a| a.0)
}

pub fn label(a: Action) -> &'static str {
    ACTIONS.iter().find(|x| x.0 == a).map_or("", |x| x.1)
}

#[derive(Default)]
pub struct Keys {
    /// Momento della pressione di Legion L / R, finché può ancora valere come tocco.
    down: [Option<Instant>; 2],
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
            for (n, shortcut) in SHORTCUTS.iter().enumerate().skip(2) {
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
    }
}
