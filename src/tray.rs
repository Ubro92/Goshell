//! Icona nell'area di notifica, avvisi e menu.
use super::*;

// ---------- icona nell'area di notifica ----------
pub(super) fn make_icon() -> HICON {
    const S: i32 = 32;
    let (r, g, b) = sys::accent(false);
    let mut color = vec![0u8; (S * S * 4) as usize];
    for y in 0..S {
        for x in 0..S {
            let (dx, dy) = (x as f32 - 15.5, y as f32 - 15.5);
            let d = (dx * dx + dy * dy).sqrt();
            // una "G": anello aperto a destra in alto, con la barretta centrale
            let ring = (8.0..=14.0).contains(&d) && !(dx > 0.0 && dy < 0.0 && dy > -8.0);
            let bar = dx >= 0.0 && dx <= 13.0 && (0.0..=5.0).contains(&dy);
            if ring || bar {
                let i = ((y * S + x) * 4) as usize;
                color[i..i + 4].copy_from_slice(&[b, g, r, 255]);
            }
        }
    }
    let mask = vec![0u8; (S * S / 8) as usize];
    unsafe { CreateIcon(HINSTANCE::default(), S, S, 1, 32, mask.as_ptr(), color.as_ptr()).unwrap_or_default() }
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
    d.hIcon = make_icon();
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
