//! La tastiera touch di Windows, quella con la disposizione «Gamepad»: non la
//! vecchia tastiera su schermo (`Win+Ctrl+O`), che il controller non lo capisce.
use crate::sys;
use std::cell::Cell;
use std::ffi::c_void;
use std::time::{Duration, Instant};
use windows::core::{Interface, IUnknown, GUID, HRESULT};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{FrameworkInputPane, IFrameworkInputPane};
use windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow;

const HOST: GUID = GUID::from_u128(0x4ce576fa_83dc_4f88_951c_9d0782b4e376);
const INVOCATION: GUID = GUID::from_u128(0x37c994e7_432b_4834_a2f7_dce1f13b834b);

fn com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

/// Vero mentre la tastiera touch occupa una parte dello schermo.
pub fn visible() -> bool {
    com();
    unsafe {
        CoCreateInstance::<_, IFrameworkInputPane>(&FrameworkInputPane, None, CLSCTX_INPROC_SERVER)
            .and_then(|p| p.Location())
            .is_ok_and(|r| r.bottom > r.top && r.right > r.left)
    }
}

/// Vero con la tastiera aperta e per un attimo dopo: il tasto che la chiude
/// non deve arrivare anche a quello che c'è sotto.
pub fn holds_the_pad() -> bool {
    thread_local!(static SEEN: Cell<Option<Instant>> = const { Cell::new(None) });
    if visible() {
        SEEN.with(|s| s.set(Some(Instant::now())));
    }
    SEEN.with(|s| s.get()).is_some_and(|t| t.elapsed() < Duration::from_millis(500))
}

/// `ITipInvocation::Toggle`, che non ha definizioni ufficiali: si chiama dalla tabella.
fn toggle() -> windows::core::Result<()> {
    unsafe {
        let host: IUnknown = CoCreateInstance(&HOST, None, CLSCTX_INPROC_HANDLER | CLSCTX_LOCAL_SERVER)?;
        let mut raw: *mut c_void = std::ptr::null_mut();
        host.query(&INVOCATION, &mut raw).ok()?;
        let tip = IUnknown::from_raw(raw);
        let table = *(tip.as_raw() as *const *const usize);
        let call: unsafe extern "system" fn(*mut c_void, HWND) -> HRESULT = std::mem::transmute(*table.add(3));
        call(tip.as_raw(), GetDesktopWindow()).ok()
    }
}

fn program() -> String {
    let base = std::env::var("CommonProgramW6432").unwrap_or_else(|_| r"C:\Program Files\Common Files".into());
    format!(r"{base}\microsoft shared\ink\TabTip.exe")
}

/// Apre la tastiera (se non c'è già), in secondo piano per non fermare l'interfaccia.
pub fn show() {
    std::thread::spawn(|| {
        com();
        // il tempo di ridare il primo piano a chi deve ricevere il testo
        std::thread::sleep(Duration::from_millis(250));
        if visible() || toggle().is_ok() {
            return;
        }
        // il servizio non è ancora partito: lo si avvia e si riprova
        if std::path::Path::new(&program()).is_file() {
            sys::open(&program());
        }
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(200));
            if visible() || toggle().is_ok() {
                return;
            }
        }
        // meglio la vecchia tastiera che nessuna
        sys::send_keys(&[VK_LWIN, VK_CONTROL, VIRTUAL_KEY(b'O' as u16)]);
    });
}

pub fn hide() {
    if visible() {
        let _ = toggle();
    }
}

/// Per la diagnostica.
pub fn report() -> String {
    com();
    let host = unsafe { CoCreateInstance::<_, IUnknown>(&HOST, None, CLSCTX_INPROC_HANDLER | CLSCTX_LOCAL_SERVER) };
    format!(
        "\n[Tastiera touch]\n{}: {}\nservizio: {}\nvisibile: {}\n",
        program(),
        if std::path::Path::new(&program()).is_file() { "presente" } else { "assente" },
        host.map_or_else(|e| e.to_string(), |_| "risponde".into()),
        visible()
    )
}
