//! Ascolto dei controller Legion: un thread legge i rapporti, tiene l'ultimo stato
//! e avvisa la finestra quando cambiano i tasti.
use legion_controller::{hid, input::parse};
pub use legion_controller::input::*;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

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
            .filter(|i| i.usage_page == legion_controller::USAGE_PAGE && (0x6182..=0x61EE).contains(&i.pid) && i.input_len >= 24)
            .filter_map(hid::Dev::open)
            .collect();
        // la collezione giusta è quella che manda rapporti 0x74
        let found = devices.into_iter().find(|d| (0..20).any(|_| d.read(100).and_then(|r| parse(&r)).is_some()));
        if let Some(d) = found {
            let mut silent = 0;
            let mut pads = legion_gyro::Pads::default();
            while silent < 5 {
                // il giroscopio vuole ogni rapporto; altrimenti basta l'ultimo
                let fast = legion_gyro::pads_active();
                if !fast {
                    d.flush();
                }
                match d.read(1000) {
                    Some(r) => {
                        silent = 0;
                        if let Some(report) = parse(&r) {
                            TRIGGERS.store(r[22] as u32 | (r[23] as u32) << 8, Ordering::Relaxed);
                            pads.feed(&r, crate::gyro::held);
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
