//! LED dei controller. Due protocolli sulla stessa collezione HID (usage page 0xFFA0):
//! - nuovo, con risposta: driver Linux `hid-lenovo-go` (firmware 2025, PID 61Ex);
//! - classico, senza risposta: Handheld Daemon e LegionGoRemapper.
//! Si prova il nuovo con una sola lettura; se il controller non risponde si usa il classico.
use crate::hid::{self, Dev, Info};
use crate::settings::Settings;
use crate::sys;
use std::time::{Duration, Instant};

const USAGE_PAGE: u16 = 0xFFA0;
const PIDS: std::ops::RangeInclusive<u16> = 0x6182..=0x6185;
const NEW_PIDS: std::ops::RangeInclusive<u16> = 0x61EB..=0x61EE;

// protocollo nuovo: [05, 00, comando, indice, dispositivo, dati...]
const GET_FEATURE: u8 = 0x03;
const SET_FEATURE: u8 = 0x04;
const GET_RGB: u8 = 0x0F;
const SET_RGB: u8 = 0x10;
const FEATURE_LIGHT: u8 = 0x08;
const FEATURE_TOUCHPAD: u8 = 0x07;
const FEATURE_SLEEP: u8 = 0x09;
const GET_MOTOR: u8 = 0x05;
const SET_MOTOR: u8 = 0x06;
const MOTOR_INTENSITY: u8 = 0x02;
/// Destinatari: 0 = gamepad nel suo insieme, 3 = controller sinistro, 4 = destro.
const ALL: u8 = 0;
const SIDES: [u8; 2] = [3, 4];
const MODE_SEL: u8 = 0x02;
const PROFILE_SEL: u8 = 0x03;
const MODE_CUSTOM: u8 = 2;
/// Profilo usato da Goshell (1–3); il suo blocco dati ha indice `profilo + 3`.
const PROFILE: u8 = 3;

pub const EFFECTS: [&str; 4] = ["Fisso", "Respiro", "Cromia", "Arcobaleno"];
pub const VIBRATION: [&str; 4] = ["Spenta", "Bassa", "Media", "Alta"];
pub const PALETTE: [(u8, u8, u8); 8] =
    [(255, 0, 0), (255, 90, 0), (255, 200, 0), (0, 255, 40), (0, 220, 255), (0, 60, 255), (160, 0, 255), (255, 255, 255)];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Config {
    pub on: bool,
    /// Indice in `EFFECTS`.
    pub effect: usize,
    pub accent: bool,
    pub color: usize,
    pub brightness: u32,
    pub speed: u32,
}

impl Default for Config {
    fn default() -> Self {
        Config { on: true, effect: 0, accent: true, color: 5, brightness: 60, speed: 50 }
    }
}

impl Config {
    /// Vero se l'utente ha già impostato le luci da Goshell.
    pub fn managed(s: &Settings) -> bool {
        s.get("light").is_some()
    }
    pub fn load(s: &Settings) -> Config {
        s.get("light").and_then(Config::parse).unwrap_or_default()
    }
    fn parse(t: &str) -> Option<Config> {
        let v: Vec<u32> = t.split(',').map(|p| p.parse().ok()).collect::<Option<_>>()?;
        let [on, effect, accent, color, brightness, speed] = v[..] else { return None };
        Some(Config {
            on: on != 0,
            effect: (effect as usize).min(EFFECTS.len() - 1),
            accent: accent != 0,
            color: (color as usize).min(PALETTE.len() - 1),
            brightness: brightness.min(100),
            speed: speed.min(100),
        })
    }
    fn text(&self) -> String {
        format!("{},{},{},{},{},{}", self.on as u8, self.effect, self.accent as u8, self.color, self.brightness, self.speed)
    }
    pub fn save(&self, s: &mut Settings) {
        s.set("light", self.text());
    }
    pub fn rgb(&self) -> (u8, u8, u8) {
        if self.accent {
            sys::accent_base()
        } else {
            PALETTE[self.color]
        }
    }
}

/// Impostazioni dei controller; `None` = il controller non permette di saperlo.
#[derive(Default, Clone, Copy, Debug)]
pub struct Controls {
    /// Indice in `VIBRATION`.
    pub vibration: Option<usize>,
    pub touchpad: Option<bool>,
    pub sleep: Option<u32>,
}

pub struct Lights {
    dev: Dev,
    /// Il controller ha risposto al protocollo nuovo: i comandi vengono confermati.
    pub confirmed: bool,
}

fn candidates() -> Vec<Info> {
    hid::list()
        .into_iter()
        .filter(|i| (PIDS.contains(&i.pid) || NEW_PIDS.contains(&i.pid)) && i.usage_page == USAGE_PAGE && i.output_len as usize >= 16)
        .collect()
}

/// Invia un comando del protocollo nuovo e restituisce i dati della risposta.
fn request(dev: &Dev, command: u8, index: u8, data: &[u8]) -> Option<Vec<u8>> {
    request_to(dev, ALL, command, index, data)
}

fn request_to(dev: &Dev, target: u8, command: u8, index: u8, data: &[u8]) -> Option<Vec<u8>> {
    let mut packet = vec![0x05, 0x00, command, index, target];
    packet.extend_from_slice(data);
    packet.resize(hid::REPORT, 0);
    dev.flush();
    if !dev.write(&packet, 0) {
        return None;
    }
    let end = Instant::now() + Duration::from_millis(120);
    loop {
        let left = end.checked_duration_since(Instant::now())?.as_millis() as u32;
        let r = dev.read(left.max(1))?;
        if r.len() > 5 && r[0] == 0x04 && r[1] == 0x00 && r[2] == command && r[3] == index && r[4] == target {
            return Some(r[5..].to_vec());
        }
    }
}

impl Lights {
    pub fn open() -> Option<Lights> {
        let list = candidates();
        for i in list.iter().filter(|i| NEW_PIDS.contains(&i.pid)) {
            let Some(dev) = Dev::open(i) else { continue };
            if request(&dev, GET_RGB, MODE_SEL, &[]).is_some() {
                return Some(Lights { dev, confirmed: true });
            }
        }
        list.iter().find_map(|i| Dev::open(i).map(|dev| Lights { dev, confirmed: false }))
    }

    /// Stato letto dal controller (solo protocollo nuovo).
    pub fn current(&self) -> Option<Config> {
        if !self.confirmed {
            return None;
        }
        let mut c = Config { accent: false, ..Default::default() };
        c.on = request(&self.dev, GET_FEATURE, FEATURE_LIGHT, &[])?[0] != 2;
        let profile = request(&self.dev, GET_RGB, PROFILE_SEL, &[])?[0].clamp(1, 3);
        let p = request(&self.dev, GET_RGB, profile + 3, &[])?;
        if p.len() < 6 {
            return None;
        }
        c.effect = (p[0] as usize).min(EFFECTS.len() - 1);
        c.color = nearest((p[1], p[2], p[3]));
        c.brightness = (p[4] as u32).min(100);
        c.speed = 100 - (p[5] as u32).min(100);
        Some(c)
    }

    /// Vibrazione, touchpad e sospensione. Il protocollo classico non permette di leggerli.
    pub fn controls(&self) -> Controls {
        if !self.confirmed {
            return Controls::default();
        }
        let first = |r: Option<Vec<u8>>| r.and_then(|d| d.first().copied());
        Controls {
            // 1 = spenta ... 4 = alta
            vibration: first(request(&self.dev, GET_MOTOR, MOTOR_INTENSITY, &[])).filter(|v| (1..=4).contains(v)).map(|v| v as usize - 1),
            touchpad: first(request(&self.dev, GET_FEATURE, FEATURE_TOUCHPAD, &[])).filter(|v| (1..=2).contains(v)).map(|v| v == 1),
            sleep: first(request_to(&self.dev, SIDES[0], GET_FEATURE, FEATURE_SLEEP, &[])).map(u32::from),
        }
    }

    pub fn set_vibration(&self, level: usize) -> bool {
        let level = level.min(3) as u8;
        if self.confirmed {
            request(&self.dev, SET_MOTOR, MOTOR_INTENSITY, &[level + 1]).is_some_and(|d| d[0] == 0)
        } else {
            SIDES.iter().all(|&s| self.dev.write(&[0x05, 0x06, 0x67, 0x02, s, level, 0x01], 0xCD))
        }
    }

    pub fn set_touchpad(&self, on: bool) -> bool {
        if self.confirmed {
            request(&self.dev, SET_FEATURE, FEATURE_TOUCHPAD, &[if on { 1 } else { 2 }]).is_some_and(|d| d[0] == 0)
        } else {
            self.dev.write(&[0x05, 0x06, 0x6B, 0x02, 0x04, on as u8, 0x01], 0xCD)
        }
    }

    /// Minuti di inattività prima della sospensione dei due controller (solo protocollo nuovo).
    pub fn set_sleep(&self, minutes: u32) -> bool {
        let m = minutes.clamp(1, 255) as u8;
        self.confirmed && SIDES.iter().all(|&s| request_to(&self.dev, s, SET_FEATURE, FEATURE_SLEEP, &[m]).is_some_and(|d| d[0] == 0))
    }

    /// Falso se un comando non è partito o il controller lo ha rifiutato.
    pub fn apply(&self, c: &Config) -> bool {
        let (r, g, b) = c.rgb();
        if self.confirmed {
            let ok = |command, index, data: &[u8]| request(&self.dev, command, index, data).is_some_and(|d| d[0] == 0);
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

/// Sezione della diagnostica: collezioni HID Lenovo ed esito della prova (sola lettura).
pub fn report() -> String {
    let mut s = String::from("\r\n== HID Lenovo ==\r\n");
    let list = hid::list();
    if list.is_empty() {
        s += "nessun dispositivo\r\n";
    }
    for i in &list {
        s += &format!("PID {:04X}  usage {:04X}:{:04X}  in {}  out {}\r\n", i.pid, i.usage_page, i.usage, i.input_len, i.output_len);
    }
    match Lights::open() {
        None => s += "Luci: nessuna collezione utilizzabile\r\n",
        Some(l) => {
            s += &format!("Luci: protocollo {}\r\n", if l.confirmed { "nuovo (con risposta)" } else { "classico (senza risposta)" });
            if let Some(c) = l.current() {
                s += &format!("Stato letto: {c:?}\r\n");
            }
            s += &format!("{:?}\r\n", l.controls());
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trip_and_clamp() {
        let c = Config { on: false, effect: 2, accent: false, color: 7, brightness: 35, speed: 90 };
        assert_eq!(Config::parse(&c.text()), Some(c));
        assert_eq!(Config::parse("1,9,1,99,500,500").map(|c| (c.effect, c.color, c.brightness, c.speed)), Some((3, 7, 100, 100)));
        assert_eq!(Config::parse("1,0"), None);
    }

    #[test]
    fn classic_packets_match_reference() {
        let c = Config { on: true, effect: 0, accent: false, color: 0, brightness: 100, speed: 100 };
        let p = classic(&c, (255, 0, 0));
        assert_eq!(p.len(), 6);
        assert_eq!(p[0], [0x05, 0x0C, 0x72, 0x01, 0x03, 1, 255, 0, 0, 63, 0, 3, 1]);
        assert_eq!(p[5], [0x05, 0x06, 0x70, 0x02, 0x04, 1, 1]);
    }

    #[test]
    fn enumeration_does_not_crash_without_controllers() {
        let _ = report();
    }
}
