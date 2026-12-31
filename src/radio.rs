//! Wi-Fi e Bluetooth tramite `Windows.Devices.Radios`. Le chiamate possono durare
//! qualche centinaio di millisecondi: stanno in un thread a parte.
use std::sync::atomic::{AtomicU8, Ordering};
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

pub const WIFI: usize = 0;
pub const BLUETOOTH: usize = 1;
/// 0 sconosciuto o assente, 1 spento, 2 acceso.
static STATE: [AtomicU8; 2] = [AtomicU8::new(0), AtomicU8::new(0)];

/// `None` finché non è stato letto, o se la radio non c'è.
pub fn state(kind: usize) -> Option<bool> {
    match STATE[kind].load(Ordering::Relaxed) {
        0 => None,
        v => Some(v == 2),
    }
}

fn kind_of(i: usize) -> RadioKind {
    if i == WIFI { RadioKind::WiFi } else { RadioKind::Bluetooth }
}

fn radios(kind: usize) -> windows::core::Result<Vec<Radio>> {
    let mut out = vec![];
    for r in Radio::GetRadiosAsync()?.get()? {
        if r.Kind()? == kind_of(kind) {
            out.push(r);
        }
    }
    Ok(out)
}

fn read() {
    for k in [WIFI, BLUETOOTH] {
        let v = radios(k).ok().and_then(|r| r.first().and_then(|r| r.State().ok()));
        STATE[k].store(v.map_or(0, |s| if s == RadioState::On { 2 } else { 1 }), Ordering::Relaxed);
    }
}

fn background(job: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        job();
    });
}

pub fn refresh() {
    background(read);
}

/// Accende o spegne; se Windows non lo permette apre la pagina delle impostazioni.
pub fn toggle(kind: usize) {
    let Some(on) = state(kind) else { return };
    // il tasto cambia subito; la lettura successiva conferma
    STATE[kind].store(if on { 1 } else { 2 }, Ordering::Relaxed);
    background(move || {
        let set = || -> windows::core::Result<bool> {
            if Radio::RequestAccessAsync()?.get()? != RadioAccessStatus::Allowed {
                return Ok(false);
            }
            let mut ok = false;
            for r in radios(kind)? {
                ok |= r.SetStateAsync(if on { RadioState::Off } else { RadioState::On })?.get()? == RadioAccessStatus::Allowed;
            }
            Ok(ok)
        };
        if !set().unwrap_or(false) {
            crate::sys::open(if kind == WIFI { "ms-settings:network-wifi" } else { "ms-settings:bluetooth" });
        }
        read();
    });
}
