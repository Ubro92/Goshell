//! Canale dei comandi dei controller Legion Go (collezione HID del produttore) e
//! impostazioni che non riguardano luci, giroscopio o tasti: vibrazione, touchpad, sospensione.
//!
//! Due protocolli sulla stessa collezione:
//! - nuovo, con risposta: driver Linux `hid-lenovo-go` (firmware 2025, PID 61Ex);
//! - classico, senza risposta: Handheld Daemon e LegionGoRemapper.
//! Si prova il nuovo con una sola lettura; se il controller non risponde si usa il classico.
pub mod hid;
pub mod input;

use hid::{Dev, Info};
use std::time::{Duration, Instant};

pub const USAGE_PAGE: u16 = 0xFFA0;
pub const PIDS: std::ops::RangeInclusive<u16> = 0x6182..=0x6185;
pub const NEW_PIDS: std::ops::RangeInclusive<u16> = 0x61EB..=0x61EE;

// protocollo nuovo: [05, 00, comando, indice, dispositivo, dati...]
const GET_FEATURE: u8 = 0x03;
const SET_FEATURE: u8 = 0x04;
const FEATURE_TOUCHPAD: u8 = 0x07;
const FEATURE_SLEEP: u8 = 0x09;
const GET_MOTOR: u8 = 0x05;
const SET_MOTOR: u8 = 0x06;
const MOTOR_INTENSITY: u8 = 0x02;
/// Destinatari: 0 = gamepad nel suo insieme, 3 = controller sinistro, 4 = destro.
pub const ALL: u8 = 0;
pub const SIDES: [u8; 2] = [3, 4];

pub const VIBRATION: [&str; 4] = ["Spenta", "Bassa", "Media", "Alta"];
/// Impostazioni dei controller; `None` = il controller non permette di saperlo.
#[derive(Default, Clone, Copy, Debug)]
pub struct Controls {
    /// Indice in `VIBRATION`.
    pub vibration: Option<usize>,
    pub touchpad: Option<bool>,
    pub sleep: Option<u32>,
}

pub struct Controller {
    pub dev: Dev,
    /// Il controller ha risposto al protocollo nuovo: i comandi vengono confermati.
    pub confirmed: bool,
}

fn candidates() -> Vec<Info> {
    hid::list()
        .into_iter()
        .filter(|i| (PIDS.contains(&i.pid) || NEW_PIDS.contains(&i.pid)) && i.usage_page == USAGE_PAGE && i.output_len as usize >= 16)
        .collect()
}

impl Controller {
    pub fn open() -> Option<Controller> {
        let list = candidates();
        for i in list.iter().filter(|i| NEW_PIDS.contains(&i.pid)) {
            let Some(dev) = Dev::open(i) else { continue };
            let c = Controller { dev, confirmed: true };
            // lettura innocua (modo delle luci): basta a sapere se risponde
            if c.request(0x0F, 0x02, &[]).is_some() {
                return Some(c);
            }
        }
        list.iter().find_map(|i| Dev::open(i).map(|dev| Controller { dev, confirmed: false }))
    }

    /// Comando del protocollo nuovo rivolto al gamepad nel suo insieme.
    pub fn request(&self, command: u8, index: u8, data: &[u8]) -> Option<Vec<u8>> {
        self.request_to(ALL, command, index, data)
    }

    /// Con i pad che inviano il movimento le risposte arrivano in mezzo a oltre cento
    /// pacchetti al secondo e a volte si perdono: si riprova.
    pub fn request_to(&self, target: u8, command: u8, index: u8, data: &[u8]) -> Option<Vec<u8>> {
        let mut packet = vec![0x05, 0x00, command, index, target];
        packet.extend_from_slice(data);
        packet.resize(hid::REPORT, 0);
        (0..3).find_map(|_| {
            self.dev.flush();
            if !self.dev.write(&packet, 0) {
                return None;
            }
            let end = Instant::now() + Duration::from_millis(150);
            loop {
                let left = end.checked_duration_since(Instant::now())?.as_millis() as u32;
                let r = self.dev.read(left.max(1))?;
                if r.len() > 5 && r[0] == 0x04 && r[1] == 0x00 && r[2] == command && r[3] == index && r[4] == target {
                    return Some(r[5..].to_vec());
                }
            }
        })
    }

    /// Vibrazione, touchpad e sospensione. Il protocollo classico non permette di leggerli.
    pub fn controls(&self) -> Controls {
        if !self.confirmed {
            return Controls::default();
        }
        let first = |r: Option<Vec<u8>>| r.and_then(|d| d.first().copied());
        Controls {
            // 1 = spenta ... 4 = alta
            vibration: first(self.request(GET_MOTOR, MOTOR_INTENSITY, &[])).filter(|v| (1..=4).contains(v)).map(|v| v as usize - 1),
            touchpad: first(self.request(GET_FEATURE, FEATURE_TOUCHPAD, &[])).filter(|v| (1..=2).contains(v)).map(|v| v == 1),
            sleep: first(self.request_to(SIDES[0], GET_FEATURE, FEATURE_SLEEP, &[])).map(u32::from),
        }
    }

    pub fn set_vibration(&self, level: usize) -> bool {
        let level = level.min(3) as u8;
        if self.confirmed {
            self.request(SET_MOTOR, MOTOR_INTENSITY, &[level + 1]).is_some_and(|d| d[0] == 0)
        } else {
            SIDES.iter().all(|&s| self.dev.write(&[0x05, 0x06, 0x67, 0x02, s, level, 0x01], 0xCD))
        }
    }

    pub fn set_touchpad(&self, on: bool) -> bool {
        if self.confirmed {
            self.request(SET_FEATURE, FEATURE_TOUCHPAD, &[if on { 1 } else { 2 }]).is_some_and(|d| d[0] == 0)
        } else {
            self.dev.write(&[0x05, 0x06, 0x6B, 0x02, 0x04, on as u8, 0x01], 0xCD)
        }
    }

    /// Minuti di inattività prima della sospensione dei due controller (solo protocollo nuovo).
    pub fn set_sleep(&self, minutes: u32) -> bool {
        let m = minutes.clamp(1, 255) as u8;
        self.confirmed && SIDES.iter().all(|&s| self.request_to(s, SET_FEATURE, FEATURE_SLEEP, &[m]).is_some_and(|d| d[0] == 0))
    }
}
