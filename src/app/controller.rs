//! Pagina dei controller e luci.
use super::*;

impl App {
    pub(super) fn controller(&self, v: &mut Vec<Item>) {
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

    pub(super) fn lighting(&self, v: &mut Vec<Item>) {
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

    /// Dopo un distacco il collegamento aperto non vale più.
    pub(crate) fn controllers_back(&mut self) {
        if self.lights.take().is_some() {
            self.open_lights();
        }
    }

    pub(super) fn open_lights(&mut self) {
        // una risposta persa all'apertura non deve restare valida fino alla chiusura
        if self.lights.as_ref().is_some_and(|l| l.confirmed) {
            return;
        }
        self.lights = Lights::open();
        // il protocollo classico non si legge: valgono le ultime scelte fatte qui
        self.controls = self.lights.as_ref().map(Lights::controls).unwrap_or_default();
        if self.lights.as_ref().is_some_and(|l| !l.confirmed) {
            self.controls.vibration = self.settings.get("vibration").and_then(|v| v.parse().ok()).filter(|&v| v < 4);
            self.controls.touchpad = self.settings.get("touchpad").map(|v| v == "1");
        }
        self.light = lights::load(&self.settings);
        // finché non si tocca nulla, si mostra quello che c'è sul controller
        if !lights::managed(&self.settings) {
            if let Some(c) = self.lights.as_ref().and_then(Lights::current) {
                self.light = c;
            }
        }
    }

    pub(super) fn set_light(&mut self, f: impl FnOnce(&mut lights::Config)) {
        let old = self.light;
        f(&mut self.light);
        if self.light != old {
            lights::save(&self.light, &mut self.settings);
            self.effects.push(Effect::Lights);
        }
    }
}
