//! LED RGB degli analogici della Legion Go: stato, colori, effetti e animazioni.
use legion_controller::{hid, Controller, ALL};
use windows::core::w;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_ANY};

const GET_FEATURE: u8 = 0x03;
const SET_FEATURE: u8 = 0x04;
const GET_RGB: u8 = 0x0F;
const SET_RGB: u8 = 0x10;
const FEATURE_LIGHT: u8 = 0x08;
const MODE_SEL: u8 = 0x02;
const PROFILE_SEL: u8 = 0x03;
const MODE_CUSTOM: u8 = 2;
/// Profilo usato (1–3); il suo blocco dati ha indice `profilo + 3`.
const PROFILE: u8 = 3;

pub const EFFECTS: [&str; 5] = ["Fisso", "Respiro", "Cromia", "Arcobaleno", "I miei"];
/// Effetto animato da Goshell: scorre i colori scelti dall'utente.
pub const CYCLE: usize = 4;
pub const PALETTE: [(u8, u8, u8); 10] =
    [(255, 0, 0), (255, 90, 0), (255, 200, 0), (0, 255, 40), (0, 220, 255), (0, 60, 255), (160, 0, 255), (255, 255, 255), (255, 0, 120), (120, 255, 0)];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Config {
    pub on: bool,
    /// Indice in `EFFECTS`.
    pub effect: usize,
    pub accent: bool,
    pub color: usize,
    pub brightness: u32,
    pub speed: u32,
    /// Accent portato a piena saturazione, per evitare le tonalità pastello.
    pub vivid: bool,
    /// Colori dell'effetto "I miei": un bit per voce di `PALETTE`.
    pub mine: u32,
    /// Oscilla fra l'accento di Windows e la sua versione netta.
    pub pulse: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config { on: true, effect: 0, accent: true, color: 5, brightness: 60, speed: 50, vivid: true, mine: 0b100100001, pulse: false }
    }
}

impl Config {
    /// Dalla forma testuale di `text`.
    pub fn parse(t: &str) -> Option<Config> {
        let v: Vec<u32> = t.split(',').map(|p| p.parse().ok()).collect::<Option<_>>()?;
        let [on, effect, accent, color, brightness, speed] = *v.get(..6)? else { return None };
        let d = Config::default();
        Some(Config {
            vivid: v.get(6).map_or(d.vivid, |&x| x != 0),
            mine: v.get(7).copied().unwrap_or(d.mine),
            pulse: v.get(8).is_some_and(|&x| x != 0),
            on: on != 0,
            effect: (effect as usize).min(EFFECTS.len() - 1),
            accent: accent != 0,
            color: (color as usize).min(PALETTE.len() - 1),
            brightness: brightness.min(100),
            speed: speed.min(100),
        })
    }
    pub fn text(&self) -> String {
        format!("{},{},{},{},{},{},{},{},{}", self.on as u8, self.effect, self.accent as u8, self.color, self.brightness, self.speed, self.vivid as u8, self.mine, self.pulse as u8)
    }
    pub fn rgb(&self) -> (u8, u8, u8) {
        if !self.accent {
            PALETTE[self.color]
        } else if self.vivid {
            vivid(windows_accent())
        } else {
            windows_accent()
        }
    }

    pub fn animated(&self) -> bool {
        self.on && (self.effect == CYCLE || self.pulsing())
    }

    pub fn pulsing(&self) -> bool {
        self.pulse && self.accent && self.effect == 0
    }

    /// Colore di "I miei" dopo `t` secondi: sfuma da un colore scelto al successivo.
    pub fn cycle(&self, t: f32) -> (u8, u8, u8) {
        if self.pulsing() {
            let base = windows_accent();
            let crisp = vivid(base);
            let step = 8.0 - 7.4 * self.speed as f32 / 100.0;
            // andata e ritorno morbidi, senza scatti agli estremi
            let k = 0.5 - 0.5 * (t / step * std::f32::consts::PI).cos();
            let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * k).round() as u8;
            return (mix(base.0, crisp.0), mix(base.1, crisp.1), mix(base.2, crisp.2));
        }
        let list: Vec<(u8, u8, u8)> = (0..PALETTE.len()).filter(|i| self.mine & 1 << i != 0).map(|i| PALETTE[i]).collect();
        match list.len() {
            0 => self.rgb(),
            n => {
                // da 8 s (lento) a 0,6 s (veloce) per passaggio
                let step = 8.0 - 7.4 * self.speed as f32 / 100.0;
                let pos = (t / step).rem_euclid(n as f32);
                let (i, k) = (pos as usize % n, pos.fract());
                let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * k).round() as u8;
                let (a, b) = (list[i], list[(i + 1) % n]);
                (mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
            }
        }
    }
}

/// Stessa tinta, saturazione e luminosità al massimo. I grigi restano bianchi.
pub fn vivid((r, g, b): (u8, u8, u8)) -> (u8, u8, u8) {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    if max - min < 8 {
        return (255, 255, 255);
    }
    let f = |v: u8| ((v - min) as u32 * 255 / (max - min) as u32) as u8;
    (f(r), f(g), f(b))
}

/// Il colore principale scelto in Windows, senza le varianti chiara o scura.
pub fn windows_accent() -> (u8, u8, u8) {
    let mut p = [0u8; 64];
    let mut len = p.len() as u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent"), w!("AccentPalette"),
            RRF_RT_ANY, None, Some(p.as_mut_ptr().cast()), Some(&mut len))
    };
    if r.is_ok() && len >= 15 { (p[12], p[13], p[14]) } else { (0, 120, 212) }
}

/// Le luci di un controller aperto.
pub trait Rgb {
    /// Stato letto dal controller (solo protocollo nuovo).
    fn current(&self) -> Option<Config>;
    /// Un fotogramma di "I miei": si cambia solo il colore, senza attendere risposta.
    fn frame(&self, c: &Config, rgb: (u8, u8, u8)) -> bool;
    /// Falso se un comando non è partito o il controller lo ha rifiutato.
    fn apply(&self, c: &Config) -> bool;
}

impl Rgb for Controller {
    /// Stato letto dal controller (solo protocollo nuovo).
    fn current(&self) -> Option<Config> {
        if !self.confirmed {
            return None;
        }
        let mut c = Config { accent: false, ..Default::default() };
        c.on = self.request(GET_FEATURE, FEATURE_LIGHT, &[])?[0] != 2;
        let profile = self.request(GET_RGB, PROFILE_SEL, &[])?[0].clamp(1, 3);
        let p = self.request(GET_RGB, profile + 3, &[])?;
        if p.len() < 6 {
            return None;
        }
        c.effect = (p[0] as usize).min(EFFECTS.len() - 1);
        c.color = nearest((p[1], p[2], p[3]));
        c.brightness = (p[4] as u32).min(100);
        c.speed = 100 - (p[5] as u32).min(100);
        Some(c)
    }

    /// Un fotogramma di "I miei": si cambia solo il colore, senza attendere risposta.
    fn frame(&self, c: &Config, (r, g, b): (u8, u8, u8)) -> bool {
        if self.confirmed {
            let send = |index: u8, data: &[u8]| {
                let mut p = vec![0x05, 0x00, SET_RGB, index, ALL];
                p.extend_from_slice(data);
                p.resize(hid::REPORT, 0);
                self.dev.write(&p, 0)
            };
            self.dev.flush();
            send(PROFILE + 3, &[0, r, g, b, c.brightness as u8, 0]) && send(PROFILE_SEL, &[PROFILE])
        } else {
            let fixed = Config { effect: 0, ..*c };
            classic(&fixed, (r, g, b)).iter().all(|p| self.dev.write(p, 0xCD))
        }
    }

    /// Falso se un comando non è partito o il controller lo ha rifiutato.
    fn apply(&self, c: &Config) -> bool {
        // "I miei" parte come colore fisso, poi i fotogrammi lo cambiano
        let c = if c.effect == CYCLE { &Config { effect: 0, ..*c } } else { c };
        let (r, g, b) = c.rgb();
        if self.confirmed {
            let ok = |command, index, data: &[u8]| self.request(command, index, data).is_some_and(|d| d[0] == 0);
            if !c.on {
                return ok(SET_FEATURE, FEATURE_LIGHT, &[2]);
            }
            let block = [c.effect as u8, r, g, b, c.brightness as u8, (100 - c.speed) as u8];
            ok(SET_FEATURE, FEATURE_LIGHT, &[1])
                && ok(SET_RGB, PROFILE + 3, &block)
                && ok(SET_RGB, PROFILE_SEL, &[PROFILE])
                && ok(SET_RGB, MODE_SEL, &[MODE_CUSTOM])
        } else {
            classic(c, (r, g, b)).iter().all(|p| self.dev.write(p, 0xCD))
        }
    }
}

/// Rapporti del protocollo classico per i due controller (0x03 sinistro, 0x04 destro).
fn classic(c: &Config, (r, g, b): (u8, u8, u8)) -> Vec<Vec<u8>> {
    let mut out = vec![];
    for side in [0x03u8, 0x04] {
        if c.on {
            let bright = (c.brightness * 63 / 100) as u8;
            let period = ((100 - c.speed) * 63 / 100) as u8;
            out.push(vec![0x05, 0x0C, 0x72, 0x01, side, c.effect as u8 + 1, r, g, b, bright, period, PROFILE, 0x01]);
            out.push(vec![0x05, 0x06, 0x73, 0x02, side, PROFILE, 0x01]);
        }
        out.push(vec![0x05, 0x06, 0x70, 0x02, side, c.on as u8, 0x01]);
    }
    out
}

fn nearest((r, g, b): (u8, u8, u8)) -> usize {
    let d = |p: &(u8, u8, u8)| {
        let q = |a: u8, b: u8| (a as i32 - b as i32).pow(2);
        q(p.0, r) + q(p.1, g) + q(p.2, b)
    };
    (0..PALETTE.len()).min_by_key(|&i| d(&PALETTE[i])).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trip_and_clamp() {
        let c = Config { on: false, effect: 2, accent: false, color: 7, brightness: 35, speed: 90, vivid: false, mine: 5, pulse: true };
        assert_eq!(Config::parse(&c.text()), Some(c));
        assert_eq!(Config::parse("1,9,1,99,500,500").map(|c| (c.effect, c.color, c.brightness, c.speed)), Some((4, 9, 100, 100)));
        assert_eq!(vivid((96, 165, 250)).2, 255);
        assert_eq!(vivid((96, 165, 250)).0, 0);
        assert_eq!(Config::parse("1,0"), None);
    }

    #[test]
    fn classic_packets_match_reference() {
        let c = Config { on: true, effect: 0, accent: false, color: 0, brightness: 100, speed: 100, ..Default::default() };
        let p = classic(&c, (255, 0, 0));
        assert_eq!(p.len(), 6);
        assert_eq!(p[0], [0x05, 0x0C, 0x72, 0x01, 0x03, 1, 255, 0, 0, 63, 0, 3, 1]);
        assert_eq!(p[5], [0x05, 0x06, 0x70, 0x02, 0x04, 1, 1]);
    }
}
