//! Pagina del giroscopio.
use super::*;

pub(super) const GYRO_MODES: [&str; 3] = ["Mouse", "Levetta S", "Levetta D"];

/// Ognuno dei tre giroscopi ha le sue impostazioni.
pub(super) const GYRO_SOURCES: [&str; 3] = ["Sinistro", "Destro", "Tablet"];

pub(super) const TABLET: usize = 2;

impl App {
    pub(super) fn gyroscope(&self, v: &mut Vec<Item>, supported: bool) {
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
        let c = gyro::load(&self.settings, self.gyro_side);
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
    pub(super) fn gyro_mode(&self) -> Option<usize> {
        if gyro::load(&self.settings, self.gyro_side).on {
            return Some(0);
        }
        if self.gyro_side == TABLET {
            return None;
        }
        self.gyro.and_then(|g| g.target.checked_sub(1)).filter(|&m| m > 0)
    }

    pub(super) fn saved_gyro_mode(&self) -> usize {
        self.settings.get("gyro_mode").and_then(|v| v.parse().ok()).filter(|&m| m < 3).unwrap_or(0)
    }

    pub(super) fn set_gyro_mode(&mut self, mode: Option<usize>) {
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

    /// Accende o spegne il mouse di un sensore, senza toccare gli altri.
    pub(super) fn toggle_gyro_mouse(&mut self, source: usize) {
        let on = !gyro::load(&self.settings, source).on;
        if source == TABLET {
            self.settings.set(gyro::PREFIX[source], on as u8);
            return;
        }
        // se faceva da levetta, il firmware va liberato: serve il controller
        self.open_lights();
        let shown = std::mem::replace(&mut self.gyro_side, source);
        self.read_gyro();
        self.set_gyro_mode(on.then_some(0));
        self.gyro_side = shown;
        self.read_gyro();
    }

    /// Vero se il sensore scelto è un mouse di Goshell: il valore va in goshell.ini.
    pub(super) fn soft_value(&mut self, suffix: &str, value: impl ToString) -> bool {
        let soft = self.gyro_side == TABLET || self.gyro_mode() == Some(0);
        if soft {
            self.settings.set(&format!("{}{suffix}", gyro::PREFIX[self.gyro_side]), value);
        }
        soft
    }

    pub(super) fn read_gyro(&mut self) {
        let side = self.gyro_side;
        self.gyro = self.lights.as_ref().filter(|_| side != TABLET).and_then(|l| l.gyro(side));
    }

    /// Cambia un valore del giroscopio: si mostra solo se il controller lo accetta.
    pub(super) fn set_gyro(&mut self, change: impl FnOnce(&mut lights::Gyro), send: impl FnOnce(&Lights, usize, &lights::Gyro) -> bool) {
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
}
