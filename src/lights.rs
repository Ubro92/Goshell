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

pub const EFFECTS: [&str; 5] = ["Fisso", "Respiro", "Cromia", "Arcobaleno", "I miei"];
/// Effetto animato da Goshell: scorre i colori scelti dall'utente.
pub const CYCLE: usize = 4;
/// Tasti posteriori rimappabili: (nome, controller, codice). M1 non è supportato dal comando.
pub const BACK: [(&str, u8, u8); 5] = [("Y1", 3, 0x1c), ("Y2", 3, 0x1d), ("Y3", 4, 0x1e), ("M2", 4, 0x21), ("M3", 4, 0x22)];
/// Azioni che il controller sa assegnare a un tasto posteriore.
pub const REMAP: [(&str, u8); 25] = [
    ("Nessuna", 0x00), ("A", 0x12), ("B", 0x13), ("X", 0x14), ("Y", 0x15), ("LB", 0x16), ("LT", 0x17), ("RB", 0x18), ("RT", 0x19),
    ("Vista", 0x23), ("Menu", 0x24), ("Clic L3", 0x03), ("Clic R3", 0x08), ("Croce su", 0x0d), ("Croce giù", 0x0e),
    ("Croce sinistra", 0x0f), ("Croce destra", 0x10), ("Levetta S su", 0x04), ("Levetta S giù", 0x05), ("Levetta S sinistra", 0x06),
    ("Levetta S destra", 0x07), ("Levetta D su", 0x09), ("Levetta D giù", 0x0a), ("Levetta D sinistra", 0x0b), ("Levetta D destra", 0x0c),
];
pub const VIBRATION: [&str; 4] = ["Spenta", "Bassa", "Media", "Alta"];
// giroscopio: comandi di lettura e scrittura e le loro voci
const GET_GYRO: u8 = 0x0D;
const SET_GYRO: u8 = 0x0E;
const GYRO_OUTPUT: u8 = 0x02;
const GYRO_MAP: u8 = 0x03;
const GYRO_MOUSE_MAP: u8 = 0x04;
const GYRO_TRIGGER: u8 = 0x05;
/// Quando il giroscopio agisce: (nome, codice del tasto; 0 = sempre).
pub const GYRO_HOLD: [(&str, u8); 5] = [("Sempre", 0x00), ("LT", 0x17), ("RT", 0x19), ("LB", 0x16), ("RB", 0x18)];

/// Stato del giroscopio di un controller, letto dal firmware.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Gyro {
    /// 0 spento, 1 mouse, 2 levetta sinistra, 3 levetta destra: l'ordine di
    /// `SetGyroStatus` nella libreria di Legion Space (il firmware vuole +1).
    pub target: usize,
    pub sensitivity: u32,
    pub invert_x: bool,
    pub invert_y: bool,
    /// Indice in `GYRO_HOLD`.
    pub hold: usize,
}

/// I 12 byte della mappa come li manda Legion Space: i campi a zero restano com'erano.
fn gyro_map(sensitivity: u32, invert: Option<(bool, bool)>) -> [u8; 12] {
    let mut m = [0, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0, 0, 0xff];
    let s = sensitivity.min(100) as u8;
    (m[3], m[4]) = (s, s);
    if let Some((x, y)) = invert {
        (m[9], m[10]) = (x as u8 + 1, y as u8 + 1);
    }
    m
}

/// Mappa del mouse: [asse X, asse Y, sensibilità X, sensibilità Y, verso X, verso Y].
fn gyro_mouse_map(sensitivity: u32, invert: Option<(bool, bool)>) -> [u8; 6] {
    let s = sensitivity.min(100) as u8;
    let (x, y) = invert.map_or((0, 0), |(x, y)| (x as u8 + 1, y as u8 + 1));
    [0, 0, s, s, x, y]
}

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
    /// Vero se l'utente ha già impostato le luci da Goshell.
    pub fn managed(s: &Settings) -> bool {
        s.get("light").is_some()
    }
    pub fn load(s: &Settings) -> Config {
        s.get("light").and_then(Config::parse).unwrap_or_default()
    }
    fn parse(t: &str) -> Option<Config> {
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
    fn text(&self) -> String {
        format!("{},{},{},{},{},{},{},{},{}", self.on as u8, self.effect, self.accent as u8, self.color, self.brightness, self.speed, self.vivid as u8, self.mine, self.pulse as u8)
    }
    pub fn save(&self, s: &mut Settings) {
        s.set("light", self.text());
    }
    pub fn rgb(&self) -> (u8, u8, u8) {
        if !self.accent {
            PALETTE[self.color]
        } else if self.vivid {
            vivid(sys::accent_base())
        } else {
            sys::accent_base()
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
            let base = sys::accent_base();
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

    /// Un fotogramma di "I miei": si cambia solo il colore, senza attendere risposta.
    pub fn frame(&self, c: &Config, (r, g, b): (u8, u8, u8)) -> bool {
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

    /// `side`: 0 sinistro, 1 destro. Vale solo col protocollo nuovo.
    pub fn gyro(&self, side: usize) -> Option<Gyro> {
        if !self.confirmed {
            return None;
        }
        let get = |sub: u8| request_to(&self.dev, SIDES[side], GET_GYRO, sub, &[]);
        let target = *get(GYRO_OUTPUT)?.first()?;
        if !(1..=4).contains(&target) {
            return None;
        }
        // il mouse ha una mappa sua: [.., sensibilità, .., verso X, verso Y]
        let mouse = target == 2;
        let map = get(if mouse { GYRO_MOUSE_MAP } else { GYRO_MAP }).unwrap_or_default();
        let (sens, x, y) = if mouse { (2, 4, 5) } else { (3, 9, 10) };
        let at = |i: usize| map.get(i).copied().unwrap_or(0);
        // [numero di tasti + 1, codice]
        let trigger = get(GYRO_TRIGGER).unwrap_or_default();
        let code = if trigger.first() == Some(&2) { trigger.get(1).copied().unwrap_or(0) } else { 0 };
        Some(Gyro {
            target: target as usize - 1,
            sensitivity: Some(at(sens) as u32).filter(|s| (1..=100).contains(s)).unwrap_or(50),
            invert_x: at(x) == 2,
            invert_y: at(y) == 2,
            hold: GYRO_HOLD.iter().position(|h| h.1 == code).unwrap_or(0),
        })
    }

    fn gyro_set(&self, side: usize, sub: u8, data: &[u8]) -> bool {
        self.confirmed && request_to(&self.dev, SIDES[side], SET_GYRO, sub, data).is_some_and(|d| d.first() == Some(&0))
    }

    /// Sensori di movimento accesi (`GetGyroEnable` di Legion Space).
    pub fn imu(&self, side: usize) -> Option<bool> {
        if !self.confirmed {
            return None;
        }
        match request_to(&self.dev, SIDES[side], 0x03, 0x05, &[])?.first()? {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        }
    }
    pub fn set_imu(&self, side: usize, on: bool) -> bool {
        self.confirmed && request_to(&self.dev, SIDES[side], 0x04, 0x05, &[if on { 1 } else { 2 }]).is_some()
    }

    pub fn set_gyro_target(&self, side: usize, target: usize) -> bool {
        self.gyro_set(side, GYRO_OUTPUT, &[target.min(3) as u8 + 1])
    }

    pub fn set_gyro_hold(&self, side: usize, hold: usize) -> bool {
        match GYRO_HOLD[hold.min(GYRO_HOLD.len() - 1)].1 {
            0 => self.gyro_set(side, GYRO_TRIGGER, &[1]),
            code => self.gyro_set(side, GYRO_TRIGGER, &[2, code]),
        }
    }

    /// `mouse`: il controller usa una mappa diversa per mouse e levette.
    pub fn set_gyro_sensitivity(&self, side: usize, v: u32, mouse: bool) -> bool {
        if mouse {
            self.gyro_set(side, GYRO_MOUSE_MAP, &gyro_mouse_map(v.max(1), None))
        } else {
            self.gyro_set(side, GYRO_MAP, &gyro_map(v.max(1), None))
        }
    }

    pub fn set_gyro_invert(&self, side: usize, x: bool, y: bool, mouse: bool) -> bool {
        if mouse {
            self.gyro_set(side, GYRO_MOUSE_MAP, &gyro_mouse_map(0, Some((x, y))))
        } else {
            self.gyro_set(side, GYRO_MAP, &gyro_map(0, Some((x, y))))
        }
    }

    /// Assegna un'azione a un tasto posteriore (indici di `BACK` e `REMAP`).
    pub fn remap(&self, button: usize, action: usize) -> bool {
        let (_, side, code) = BACK[button];
        self.dev.write(&[0x05, 0x07, 0x6c, 0x02, side, code, REMAP[action].1, 0x01], 0xCD)
    }

    /// Il firmware scambia Vista/Menu con Legion L/R (come `controller_legion_swap` di hhd).
    pub fn swap_legion(&self, on: bool) -> bool {
        self.dev.write(&[0x05, 0x06, 0x69, 0x04, 0x01, if on { 0x02 } else { 0x01 }, 0x01], 0xCD)
    }

    /// Falso se un comando non è partito o il controller lo ha rifiutato.
    pub fn apply(&self, c: &Config) -> bool {
        // "I miei" parte come colore fisso, poi i fotogrammi lo cambiano
        let c = if c.effect == CYCLE { &Config { effect: 0, ..*c } } else { c };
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
            for (side, name) in ["sinistro", "destro"].iter().enumerate() {
                let get = |sub: u8| if l.confirmed { request_to(&l.dev, SIDES[side], GET_GYRO, sub, &[]) } else { None };
                let short = |r: Option<Vec<u8>>| r.map(|r| r.into_iter().take(14).collect::<Vec<u8>>());
                s += &format!(
                    "Giroscopio {name}: acceso {:?}, uscita {:?}, mappa mouse {:?}, mappa levetta {:?}, tasto {:?}\r\n",
                    l.imu(side),
                    short(get(GYRO_OUTPUT)),
                    short(get(GYRO_MOUSE_MAP)),
                    short(get(GYRO_MAP)),
                    short(get(GYRO_TRIGGER)),
                );
            }
        }
    }
    // un rapporto di ingresso per collezione, per controllare tasti e cariche
    for i in list.iter().filter(|i| i.usage_page == USAGE_PAGE && i.input_len >= 24) {
        if let Some(r) = Dev::open(i).and_then(|d| d.read(300)) {
            let hex: Vec<String> = r.iter().take(64).map(|b| format!("{b:02X}")).collect();
            s += &format!("Ingresso {:04X}: {}\r\n", i.pid, hex.join(" "));
        }
    }
    s
}

/// Legge i rapporti di ingresso per `secs`: quanti, quali byte dal 14 in poi
/// cambiano, di quanto si sposta il puntatore.
fn sample(dev: &Dev, secs: u64) -> String {
    let cursor = || {
        let mut p = windows::Win32::Foundation::POINT::default();
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p);
        }
        (p.x, p.y)
    };
    let (mut n, mut first, mut last): (u32, Option<Vec<u8>>, Vec<u8>) = (0, None, vec![]);
    let mut changed = [false; 64];
    let (mut at, mut path) = (cursor(), 0);
    dev.flush();
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        let Some(r) = dev.read(100) else { continue };
        if r.len() < 3 || r[2] != 0x74 {
            continue;
        }
        n += 1;
        let base = first.get_or_insert_with(|| r.clone());
        for i in 14..r.len().min(64) {
            changed[i] |= r[i] != base[i];
        }
        last = r;
        let now = cursor();
        path += (now.0 - at.0).abs() + (now.1 - at.1).abs();
        at = now;
    }
    let which: Vec<String> = (14..64).filter(|&i| changed[i]).map(|i| i.to_string()).collect();
    let hex: Vec<String> = last.iter().take(64).map(|b| format!("{b:02X}")).collect();
    format!("  rapporti {n}, puntatore {path} px\r\n  byte che cambiano: {}\r\n  ultimo: {}\r\n", which.join(" "), hex.join(" "))
}

/// Prova sul campo di quale sequenza accende i sensori dei controller.
/// Va mossi entrambi i controller per tutta la durata; poi rimette com'era.
pub fn gyro_test() -> String {
    let mut s = format!("Goshell {} - prova giroscopio\r\n", env!("CARGO_PKG_VERSION"));
    let Some(l) = Lights::open() else { return s + "controller non trovati\r\n" };
    if !l.confirmed {
        return s + "il controller non risponde al protocollo nuovo\r\n";
    }
    for (side, name) in ["sinistro", "destro"].iter().enumerate() {
        let id = SIDES[side];
        let ask = |command: u8, sub: u8, data: &[u8]| request_to(&l.dev, id, command, sub, data).map(|r| r.into_iter().take(4).collect::<Vec<u8>>());
        let classic = |sub: u8, value: u8| l.dev.write(&[0x05, 0x06, 0x6a, sub, id, value, 0x01], 0xCD);
        let imu = l.imu(side);
        let output = ask(GET_GYRO, GYRO_OUTPUT, &[]).and_then(|r| r.first().copied());
        s += &format!("\r\n== {name} ==\r\nprima: sensori {:?}, al PC {:?}, uscita {output:?}\r\n", ask(0x03, 0x05, &[]), ask(0x03, 0x03, &[]));
        s += "A) com'è\r\n";
        s += &sample(&l.dev, 2);
        let replies = (ask(0x04, 0x05, &[1]), ask(0x04, 0x03, &[1]), ask(SET_GYRO, GYRO_OUTPUT, &[2]));
        s += &format!("B) comandi Legion Space, uscita mouse: risposte {replies:?}, sensori {:?}\r\n", ask(0x03, 0x05, &[]));
        s += &sample(&l.dev, 4);
        let sent = (classic(0x02, 0x01), classic(0x07, 0x02));
        s += &format!("C) in più i comandi classici: inviati {sent:?}, sensori {:?}\r\n", ask(0x03, 0x05, &[]));
        s += &sample(&l.dev, 4);
        classic(0x07, 0x01);
        if let Some(o) = output {
            ask(SET_GYRO, GYRO_OUTPUT, &[o]);
        }
        if imu == Some(false) {
            l.set_imu(side, false);
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gyro_map_leaves_other_fields_unchanged() {
        assert_eq!(gyro_map(40, None), [0, 0, 0, 40, 40, 255, 255, 255, 255, 0, 0, 255]);
        assert_eq!(gyro_map(0, Some((true, false))), [0, 0, 0, 0, 0, 255, 255, 255, 255, 2, 1, 255]);
    }

    #[test]
    fn gyro_mouse_map_leaves_other_fields_unchanged() {
        assert_eq!(gyro_mouse_map(40, None), [0, 0, 40, 40, 0, 0]);
        assert_eq!(gyro_mouse_map(0, Some((true, false))), [0, 0, 0, 0, 2, 1]);
    }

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

    #[test]
    fn enumeration_does_not_crash_without_controllers() {
        let _ = report();
    }
}
