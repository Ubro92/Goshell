//! Pagina della mappatura dei tasti.
use super::*;

pub(super) const MAP_PAGES: [&str; 4] = ["Dietro", "Legion", "Combo", "Prova"];

impl App {
    pub(super) fn back_action(&self, b: usize) -> Option<usize> {
        self.settings.get(&format!("back{b}")).and_then(|v| v.parse().ok()).filter(|&n: &usize| n < lights::REMAP.len())
    }

    /// Cosa fa ora un tasto, a parole.
    pub(super) fn assigned(&self, n: usize) -> String {
        let a = keys::action(&self.settings, n);
        if keys::BACKS.contains(&n) && a == keys::Action::None {
            return match self.back_action(n - keys::BACKS.start) {
                Some(0) | None => "Non assegnato".into(),
                Some(r) => format!("Controller: {}", lights::REMAP[r].0),
            };
        }
        keys::label(a)
    }

    pub(super) fn map_row(&self, v: &mut Vec<Item>, n: usize) {
        v.push(Item::new(Id::Short(n), Kind::Button(format!("{} ›", self.assigned(n))), keys::SHORTCUTS[n].1));
    }

    pub(super) fn mapping(&self, v: &mut Vec<Item>) {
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

    pub(super) fn pick_kind(&self, v: &mut Vec<Item>, s: usize) {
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
    pub(super) fn assign(&mut self, s: usize, a: keys::Action) {
        if keys::BACKS.contains(&s) {
            let b = s - keys::BACKS.start;
            if self.back_action(b).is_some_and(|r| r != 0) && self.remap(b, 0) {
                self.settings.remove(&format!("back{b}"));
            }
        }
        self.settings.set(keys::SHORTCUTS[s].0, keys::store(a));
        self.to_map();
    }

    pub(super) fn to_map(&mut self) {
        self.set_sub(Sub::Map);
        (self.focus, self.scroll) = self.map_at;
    }

    pub(super) fn remap(&mut self, b: usize, n: usize) -> bool {
        self.open_lights();
        let ok = self.lights.as_ref().is_some_and(|l| l.remap(b, n));
        if !ok {
            self.say("Il controller non ha accettato la mappatura");
        }
        ok
    }
}
