//! Prestazioni, ventola e modo video.
use super::*;

impl App {
    fn overlay_items(&self, v: &mut Vec<Item>) {
        use crate::icons as ic;
        let s = &self.settings;
        let on = s.flag("ov_on", false);
        let full = s.flag("ov_full", false);
        v.push(Item::header("Overlay prestazioni"));
        v.push(Item::new(Id::Overlay, Kind::Toggle(on), "Mostra overlay").desc("Anche con Ctrl + Alt + O").icon(ic::SPEED));
        if !on {
            return;
        }
        v.push(Item::new(Id::OvFull, Kind::Seg { options: vec!["Compatto", "Esteso"], sel: Some(full as usize) }, "Formato").icon(ic::FULLSCREEN));
        let (options, key) = if full { (vec!["A sinistra", "A destra"], "ov_right") } else { (vec!["In alto", "In basso"], "ov_bottom") };
        if !full {
            let style = s.get("ov_style").and_then(|v| v.parse().ok()).unwrap_or(0).min(overlay::STYLES.len() - 1);
            v.push(Item::new(Id::OvStyle, Kind::Seg { options: overlay::STYLES.to_vec(), sel: Some(style) }, "Stile").icon(ic::EDIT));
        }
        v.push(Item::new(Id::OvPos, Kind::Seg { options, sel: Some(s.flag(key, false) as usize) }, "Posizione").icon(ic::DESKTOP));
        let alpha = s.get("ov_alpha").and_then(|v| v.parse().ok()).unwrap_or(80).min(100);
        v.push(Item::new(Id::OvAlpha, Kind::Slider { v: alpha, min: 0, max: 100, unit: "%" }, "Sfondo"));
    }

    pub(super) fn performance(&self, v: &mut Vec<Item>) {
        use crate::icons as ic;
        let admin = self.settings.flag("admin", false);
        let Some(l) = &self.lenovo else {
            self.quick_item("stats", v);
            self.overlay_items(v);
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
        self.overlay_items(v);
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

    pub(super) fn write_fan(&mut self, c: &[u32; 10]) -> bool {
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

    pub(super) fn pick_mode(&mut self, w: Option<(u32, u32)>, hz: Option<u32>) {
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

    pub fn cancel_keep(&mut self) {
        if let Sub::Keep { old, .. } = self.sub {
            sys::apply_mode(old.0, old.1, old.2, false);
            self.set_sub(Sub::None);
        }
    }
}
