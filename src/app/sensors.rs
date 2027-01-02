//! Pagina del giroscopio.
use super::*;
use crate::gyro::TABLET;

pub(super) const GYRO_MODES: [&str; 4] = ["Mouse", "Levetta S", "Levetta D", "Libero"];

/// Ognuno dei tre giroscopi ha le sue impostazioni.
pub(super) const GYRO_SOURCES: [&str; 3] = ["Sinistro", "Destro", "Tablet"];

impl App {
    pub(super) fn gyroscope(&self, v: &mut Vec<Item>, supported: bool) {
        use crate::icons as ic;
        let n = self.gyro_side;
        v.push(Item::new(Id::GyroSide, Kind::Seg { options: GYRO_SOURCES.to_vec(), sel: Some(n) }, "Sensore").icon(ic::GAMES));
        if n != TABLET && !supported {
            v.push(Item::info("Non disponibile", "Serve il firmware 2025 dei controller"));
            return;
        }
        v.push(Item::new(Id::GyroOn, Kind::Toggle(gyro::enabled(&self.settings, n)), "Giroscopio").icon(ic::POWER));
        // le regolazioni si vedono anche da spento: si preparano prima di accendere
        let options = if n == TABLET { vec![GYRO_MODES[0]] } else { GYRO_MODES.to_vec() };
        let out = gyro::output(&self.settings, n) as usize;
        v.push(Item::new(Id::GyroTarget, Kind::Seg { options, sel: Some(out) }, "Si comporta come").icon(ic::SYNC));
        if out == 3 {
            v.push(Item::info("Sensori accesi, senza mappatura", "Per i programmi che leggono i controller Legion"));
        }
        if n == TABLET {
            v.push(Item::info("Il tablet muove solo il mouse", "Come levetta servirebbe un controller virtuale"));
        }
        let c = gyro::load(&self.settings, n);
        let holds = lights::GYRO_HOLD.iter().map(|h| h.0).collect();
        v.push(Item::new(Id::GyroHold, Kind::Seg { options: holds, sel: Some(c.hold) }, "Attivo tenendo premuto").icon(ic::GAMES));
        v.push(Item::new(Id::GyroSens, Kind::Slider { v: c.sensitivity, min: 1, max: 100, unit: "" }, "Sensibilità").icon(ic::SPEED));
        v.push(Item::new(Id::GyroInvertX, Kind::Toggle(c.invert_x), "Inverti orizzontale").icon(ic::SYNC));
        v.push(Item::new(Id::GyroInvertY, Kind::Toggle(c.invert_y), "Inverti verticale").icon(ic::SYNC));
        if n == TABLET {
            v.push(Item::new(Id::GyroSwap, Kind::Toggle(c.swap), "Scambia gli assi").desc("Se inclinando a destra il puntatore va in su").icon(ic::SYNC));
        }
    }

    /// Salva una regolazione di un sensore e, se è un controller, la porta al firmware.
    pub(super) fn change_gyro(&mut self, source: usize, suffix: &str, value: impl ToString) {
        let key = format!("{}{suffix}", gyro::PREFIX[source]);
        self.settings.set(&key, value);
        // da spento o col mouse le regolazioni non passano dal firmware
        let stick = gyro::enabled(&self.settings, source) && gyro::output(&self.settings, source) != gyro::Output::Mouse;
        if source == TABLET || !(stick || suffix.is_empty() || suffix == "_out") {
            return;
        }
        self.open_lights();
        if !self.lights.as_ref().is_some_and(|c| gyro::send(c, &self.settings, source)) {
            self.say("Il controller non ha risposto: riprova");
        }
    }

    /// Accende o spegne un sensore col comportamento scelto, senza toccare gli altri.
    pub(super) fn toggle_gyro(&mut self, source: usize) {
        let on = !gyro::enabled(&self.settings, source);
        self.change_gyro(source, "", on as u8);
    }
}
