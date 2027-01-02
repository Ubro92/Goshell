//! Ascolto dei controller Legion: un thread legge i rapporti, tiene l'ultimo stato
//! e avvisa la finestra quando cambiano i tasti.
use legion_controller::{hid, input::parse};
pub use legion_controller::input::*;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};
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

/// Senza rapporti validi per tanto così i controller si cercano da capo.
const LOST: Duration = Duration::from_secs(3);

/// Le collezioni da cui possono arrivare i rapporti.
fn candidates() -> impl Iterator<Item = hid::Info> {
    hid::list()
        .into_iter()
        .filter(|i| i.usage_page == legion_controller::USAGE_PAGE && (0x6182..=0x61EE).contains(&i.pid) && i.input_len >= 24)
}

/// Legge; un errore immediato (dispositivo sparito) non deve far girare a vuoto.
fn next(d: &hid::Dev, ms: u32) -> Option<Vec<u8>> {
    let start = Instant::now();
    let r = d.read(ms);
    if r.is_none() && start.elapsed() < Duration::from_millis(20) {
        std::thread::sleep(Duration::from_millis(100));
    }
    r
}

/// Thread in ascolto: legge un rapporto ogni ~15 ms, il resto del tempo dorme.
/// A ogni cambio dei tasti invia `message` (wparam = tasti, lparam = precedenti);
/// quando i controller tornano dopo essere spariti invia `back`.
pub fn start(main: HWND, message: u32, back: u32) {
    let main = main.0 as isize;
    let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || {
        let mut lost = false;
        loop {
            let devices: Vec<hid::Dev> = candidates().filter_map(|i| hid::Dev::open(&i)).collect();
            // la collezione giusta è quella che manda rapporti 0x74
            let found = devices.into_iter().find(|d| (0..20).any(|_| next(d, 100).and_then(|r| parse(&r)).is_some()));
            let Some(d) = found else {
                lost = true;
                std::thread::sleep(Duration::from_secs(2));
                continue;
            };
            if std::mem::take(&mut lost) {
                unsafe {
                    let _ = PostMessageW(HWND(main as *mut _), back, WPARAM(0), LPARAM(0));
                }
            }
            let mut pads = legion_gyro::Pads::default();
            // conta l'ultimo rapporto riconosciuto: dopo un distacco il canale
            // può restare aperto e mandare solo altro
            let mut last = Instant::now();
            while last.elapsed() < LOST {
                // il giroscopio vuole ogni rapporto; altrimenti basta l'ultimo
                let fast = legion_gyro::pads_active();
                if !fast {
                    d.flush();
                }
                // si scorrono i rapporti di altro tipo fino a quello dei tasti
                let found = (0..8).find_map(|_| next(&d, 1000).and_then(|r| parse(&r).map(|p| (p, r))));
                if let Some((report, r)) = found {
                    last = Instant::now();
                    TRIGGERS.store(r[22] as u32 | (r[23] as u32) << 8, Ordering::Relaxed);
                    pads.feed(&r, crate::gyro::held);
                    publish(report, main, message);
                }
                if !fast {
                    std::thread::sleep(Duration::from_millis(15));
                }
            }
            lost = true;
            TRIGGERS.store(0, Ordering::Relaxed);
            // controller spariti: si rilasciano i tasti rimasti premuti
            publish(Report::default(), main, message);
            SEEN.store(false, Ordering::Relaxed);
        }
    });
}

/// Per la diagnostica: che cosa manda ogni collezione in mezzo secondo.
pub fn report() -> String {
    let mut s = String::from("\r\n== Rapporti dei controller ==\r\n");
    for i in candidates() {
        let Some(d) = hid::Dev::open(&i) else {
            s += &format!("PID {:04X} usage {:04X}: non si apre\r\n", i.pid, i.usage);
            continue;
        };
        // (primo byte, terzo byte, quanti)
        let mut kinds: Vec<(u8, u8, u32)> = vec![];
        let end = Instant::now() + Duration::from_millis(500);
        while Instant::now() < end {
            let Some(r) = next(&d, 100).filter(|r| r.len() > 2) else { continue };
            match kinds.iter_mut().find(|k| (k.0, k.1) == (r[0], r[2])) {
                Some(k) => k.2 += 1,
                None => kinds.push((r[0], r[2], 1)),
            }
        }
        let list: Vec<String> = kinds.iter().map(|k| format!("{:02X}/{:02X} x{}", k.0, k.1, k.2)).collect();
        s += &format!("PID {:04X} usage {:04X} in {}: {}\r\n", i.pid, i.usage, i.input_len, if list.is_empty() { "niente".into() } else { list.join(", ") });
    }
    s
}
