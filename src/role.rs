//! Goshell gira in due processi. Quello residente (icona, tasti, luci) non carica
//! mai la grafica; l'interfaccia è un secondo processo che esce quando non serve,
//! così Direct2D e i driver che si porta dietro non restano in memoria.
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_APP};

/// Residente -> interfaccia.
pub const WM_UI_CMD: u32 = WM_APP + 20;
/// Interfaccia -> residente.
pub const WM_RELOAD: u32 = WM_APP + 21;
pub const WM_LIGHTS: u32 = WM_APP + 22;
pub const WM_CHECK: u32 = WM_APP + 23;
pub const WM_ELEVATE: u32 = WM_APP + 24;
pub const WM_QUITALL: u32 = WM_APP + 25;
/// Residente -> interfaccia: esito di un aggiornamento non installato.
pub const WM_UPDSTATUS: u32 = WM_APP + 26;

/// Comandi di `WM_UI_CMD`.
pub const TOGGLE_MENU: usize = 0;
pub const TOGGLE_LIBRARY: usize = 1;
pub const SHOW_MENU: usize = 2;
pub const HIDE: usize = 3;
pub const EXIT: usize = 4;

static UI: AtomicBool = AtomicBool::new(false);

pub fn set_ui() {
    UI.store(true, Ordering::Relaxed);
}
pub fn is_ui() -> bool {
    UI.load(Ordering::Relaxed)
}

pub fn resident() -> Option<HWND> {
    unsafe { FindWindowW(w!("GoshellMain"), PCWSTR::null()).ok() }
}
pub fn ui() -> Option<HWND> {
    unsafe { FindWindowW(w!("GoshellUI"), PCWSTR::null()).ok() }
}

pub fn post(target: Option<HWND>, message: u32, w: usize) -> bool {
    target.is_some_and(|h| unsafe { PostMessageW(h, message, WPARAM(w), LPARAM(0)).is_ok() })
}

/// Dall'interfaccia verso il residente.
pub fn tell_resident(message: u32) {
    if is_ui() {
        post(resident(), message, 0);
    }
}
