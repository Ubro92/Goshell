//! Rapporti di ingresso dei controller Legion (collezione HID del produttore):
//! tasti Legion L/R, tasti posteriori e cariche dei due controller.
//! Disposizione dei byte da Handheld Daemon (`legion_go/tablet/const.py`), che usa
//! la stessa per i firmware vecchio (6182) e 2025 (61EB).
use crate::hid;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const LEGION_L: u32 = 1 << 0;
pub const LEGION_R: u32 = 1 << 1;
pub const VIEW: u32 = 1 << 2;
pub const MENU: u32 = 1 << 3;
pub const A: u32 = 1 << 4;
pub const B: u32 = 1 << 5;
pub const X: u32 = 1 << 6;
pub const Y: u32 = 1 << 7;
pub const LB: u32 = 1 << 8;
pub const RB: u32 = 1 << 9;
/// Tasti posteriori: cinque bit, nell'ordine in cui compaiono nel rapporto.
pub const BACK1: u32 = 1 << 10;

pub const NAMES: [(u32, &str); 15] = [
    (LEGION_L, "Legion L"), (LEGION_R, "Legion R"), (VIEW, "Vista"), (MENU, "Menu"),
    (A, "A"), (B, "B"), (X, "X"), (Y, "Y"), (LB, "LB"), (RB, "RB"),
    (BACK1, "Y1"), (BACK1 << 1, "Y2"), (BACK1 << 2, "Y3"), (BACK1 << 3, "M2"), (BACK1 << 4, "M3"),
];

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Report {
    pub buttons: u32,
    pub left: Option<u8>,
    pub right: Option<u8>,
}

/// `None` se non è un rapporto di ingresso dei controller.
pub fn parse(r: &[u8]) -> Option<Report> {
    if r.len() < 24 || r[2] != 0x74 {
        return None;
    }
    const MAP: [(usize, u8, u32); 15] = [
        (18, 0x80, LEGION_L), (18, 0x40, LEGION_R), (20, 0x02, VIEW), (20, 0x01, MENU),
        (19, 0x80, A), (19, 0x40, B), (19, 0x20, X), (19, 0x10, Y), (19, 0x08, LB), (19, 0x02, RB),
        (20, 0x80, BACK1), (20, 0x40, BACK1 << 1), (20, 0x20, BACK1 << 2), (20, 0x04, BACK1 << 3), (20, 0x08, BACK1 << 4),
    ];
    let buttons = MAP.iter().filter(|m| r[m.0] & m.1 != 0).fold(0, |a, m| a | m.2);
    let charge = |v: u8| (1..=100).contains(&v).then_some(v);
    Some(Report { buttons, left: charge(r[5]), right: charge(r[7]) })
}

static BUTTONS: AtomicU32 = AtomicU32::new(0);
static CHARGE: AtomicU32 = AtomicU32::new(0);
static SEEN: AtomicBool = AtomicBool::new(false);
static TRIGGERS: AtomicU32 = AtomicU32::new(0);

/// (LT, RT), da 0 a 255.
pub fn triggers() -> (u8, u8) {
    let t = TRIGGERS.load(Ordering::Relaxed);
    ((t >> 8) as u8, t as u8)
}

/// Ultimo stato letto; `None` finché non è arrivato nessun rapporto.
pub fn state() -> Option<Report> {
    if !SEEN.load(Ordering::Relaxed) {
        return None;
    }
    let c = CHARGE.load(Ordering::Relaxed);
    let get = |v: u32| (v != 0).then_some(v as u8);
    Some(Report { buttons: BUTTONS.load(Ordering::Relaxed), left: get(c & 0xff), right: get(c >> 8) })
}

fn publish(r: Report, main: isize, message: u32) {
    SEEN.store(true, Ordering::Relaxed);
    CHARGE.store(r.left.unwrap_or(0) as u32 | (r.right.unwrap_or(0) as u32) << 8, Ordering::Relaxed);
    let old = BUTTONS.swap(r.buttons, Ordering::Relaxed);
    if old != r.buttons {
        unsafe {
            let _ = PostMessageW(HWND(main as *mut _), message, WPARAM(r.buttons as usize), LPARAM(old as isize));
        }
    }
}

/// Thread in ascolto: legge un rapporto ogni ~15 ms, il resto del tempo dorme.
/// A ogni cambio dei tasti invia `message` (wparam = tasti, lparam = precedenti).
pub fn start(main: HWND, message: u32) {
    let main = main.0 as isize;
    let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || loop {
        let devices: Vec<hid::Dev> = hid::list()
            .iter()
            .filter(|i| i.usage_page == 0xFFA0 && (0x6182..=0x61EE).contains(&i.pid) && i.input_len >= 24)
            .filter_map(hid::Dev::open)
            .collect();
        // la collezione giusta è quella che manda rapporti 0x74
        let found = devices.into_iter().find(|d| (0..20).any(|_| d.read(100).and_then(|r| parse(&r)).is_some()));
        if let Some(d) = found {
            let mut silent = 0;
            let mut pads = crate::gyro::Pads::default();
            while silent < 5 {
                // il giroscopio vuole ogni rapporto; altrimenti basta l'ultimo
                let fast = crate::gyro::pads_active();
                if !fast {
                    d.flush();
                }
                match d.read(1000) {
                    Some(r) => {
                        silent = 0;
                        if let Some(report) = parse(&r) {
                            TRIGGERS.store(r[22] as u32 | (r[23] as u32) << 8, Ordering::Relaxed);
                            pads.feed(&r);
                            publish(report, main, message);
                        }
                    }
                    None => silent += 1,
                }
                if !fast {
                    std::thread::sleep(Duration::from_millis(15));
                }
            }
            TRIGGERS.store(0, Ordering::Relaxed);
            // controller sparito: si rilasciano i tasti rimasti premuti
            publish(Report::default(), main, message);
            SEEN.store(false, Ordering::Relaxed);
        }
        std::thread::sleep(Duration::from_secs(5));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_buttons_and_charge() {
        let mut r = [0u8; 64];
        r[2] = 0x74;
        r[5] = 80;
        r[7] = 255;
        r[18] = 0x80;
        r[20] = 0x80 | 0x02;
        assert_eq!(parse(&r), Some(Report { buttons: LEGION_L | VIEW | BACK1, left: Some(80), right: None }));
        r[2] = 0x0f;
        assert_eq!(parse(&r), None);
    }
}
