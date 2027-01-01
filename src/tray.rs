//! Icona nell'area di notifica, avvisi e menu.
use super::*;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;

// ---------- icona nell'area di notifica ----------
/// Aspetto dell'icona: (misura, colore, sola G, barra chiara).
type Look = (usize, (u8, u8, u8), bool, bool);

thread_local! {
    static SHOWN: Cell<Option<(Look, HICON)>> = const { Cell::new(None) };
}

fn look(settings: &settings::Settings) -> Look {
    let light = sys::reg_dword(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "SystemUsesLightTheme") == Some(1);
    let size = tray_art::size(unsafe { GetSystemMetrics(SM_CXSMICON) });
    (size, lights::tray_color(settings), settings.flag("tray_g", false), light)
}

fn make_icon((size, color, only_g, light): Look) -> HICON {
    let pixels = tray_art::draw(size, color, only_g, light);
    let mask = vec![0u8; size.div_ceil(16) * 2 * size];
    let s = size as i32;
    unsafe { CreateIcon(HINSTANCE::default(), s, s, 1, 32, mask.as_ptr(), pixels.as_ptr()).unwrap_or_default() }
}

/// Icona per le impostazioni attuali; `None` se è già quella mostrata.
fn new_icon() -> Option<HICON> {
    let now = APP.with(|a| a.try_borrow().ok().and_then(|a| a.as_ref().map(|a| look(&a.settings))))?;
    let old = SHOWN.get();
    if old.is_some_and(|(l, _)| l == now) {
        return None;
    }
    let icon = make_icon(now);
    SHOWN.set(Some((now, icon)));
    if let Some((_, h)) = old {
        unsafe {
            let _ = DestroyIcon(h);
        }
    }
    Some(icon)
}

/// Residente: ridisegna l'icona solo se qualcosa è cambiato.
pub(super) fn refresh_tray() {
    let Some(icon) = new_icon() else { return };
    let mut d = tray_data(MAIN.get());
    d.uFlags = NIF_ICON;
    d.hIcon = icon;
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
    }
}

pub(super) fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1, ..Default::default() }
}

pub(super) fn copy_to(dst: &mut [u16], s: &str) {
    let n = dst.len() - 1;
    for (d, c) in dst.iter_mut().zip(s.encode_utf16().take(n).chain(std::iter::once(0))) {
        *d = c;
    }
}

pub(super) fn add_tray(hwnd: HWND) {
    let mut d = tray_data(hwnd);
    d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    d.uCallbackMessage = WM_TRAY;
    // dopo un riavvio di Esplora risorse serve di nuovo, anche se invariata
    d.hIcon = new_icon().or_else(|| SHOWN.get().map(|s| s.1)).unwrap_or_default();
    copy_to(&mut d.szTip, "Goshell");
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &d);
    }
}

pub(super) fn balloon(text: &str) {
    let mut d = tray_data(MAIN.get());
    d.uFlags = NIF_INFO;
    copy_to(&mut d.szInfoTitle, "Goshell");
    copy_to(&mut d.szInfo, text);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
    }
}

pub(super) fn tray_menu(hwnd: HWND) {
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let auto = APP.with(|a| a.try_borrow().ok().and_then(|a| a.as_ref().map(|a| sys::autostart(&a.settings))));
        let auto = if auto == Some(true) { MF_CHECKED } else { MF_UNCHECKED };
        let _ = AppendMenuW(m, MF_STRING, 1, w!("Apri"));
        let _ = AppendMenuW(m, MF_STRING, 5, w!("Libreria giochi"));
        let _ = AppendMenuW(m, MF_STRING | auto, 2, w!("Avvia con Windows"));
        let _ = AppendMenuW(m, MF_STRING, 3, w!("Cerca aggiornamenti"));
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(m, MF_STRING, 4, w!("Esci"));
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, 0, hwnd, None);
        let _ = DestroyMenu(m);
        match cmd.0 {
            1 => ui_command(role::SHOW_MENU),
            5 => ui_command(role::TOGGLE_LIBRARY),
            2 => {
                with_app(|a| {
                    a.settings.reload();
                    let on = !sys::autostart(&a.settings);
                    sys::set_autostart(&mut a.settings, on);
                });
            }
            3 => check_update(),
            4 => run(Effect::Quit),
            _ => {}
        }
    }
}
