//! La tendina laterale: finestra, velo, disegno e tocco.
use super::*;

// ---------- tendina ----------
/// Riquadro in pixel: tutta l'altezza, a filo del bordo destro.
pub(super) fn placement() -> (i32, i32, i32, i32) {
    unsafe {
        let front = GetForegroundWindow();
        let mon = MonitorFromWindow(front, MONITOR_DEFAULTTOPRIMARY);
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let k = dx as f32 / 96.0;
        let r = sys::monitor_rect(front);
        let w = ((WIDTH * k) as i32).min(r.right - r.left);
        (r.right - w, r.top, w, r.bottom - r.top)
    }
}

pub(super) fn show() {
    if let Some(h) = drawer_hwnd() {
        unsafe {
            let _ = SetForegroundWindow(h);
        }
        return;
    }
    let (x, y, width, height) = placement();
    unsafe {
        PREVIOUS.set(GetForegroundWindow());
        let instance = GetModuleHandleW(None).unwrap_or_default();
        // niente WS_EX_TOOLWINDOW: Windows non le considera "a schermo intero"
        let shade = show_shade();
        SHADE.set(shade);
        let Ok(hwnd) = CreateWindowExW(WS_EX_TOPMOST, w!("GoshellDrawer"), w!("Goshell"), WS_POPUP,
            x, y, width, height, shade, None, instance, None) else { return hide_shade() };
        let round = DWMWCP_DONOTROUND;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as *const c_void, 4);
        let light = sys::light_theme();
        let dark = BOOL(!light as i32);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as *const c_void, 4);
        let Ok(canvas) = draw::Canvas::new(hwnd) else {
            let _ = DestroyWindow(hwnd);
            hide_shade();
            return;
        };
        let theme = ui::Theme::new(light, sys::accent(light));
        DRAWER.with(|d| *d.borrow_mut() = Some(Drawer { hwnd, canvas, theme, wall: Default::default() }));
        with_app(|a| {
            a.open = true;
            a.message = None;
            a.cpu.sample();
            a.lenovo = lenovo::Lenovo::open();
            a.read_fan();
            radio::refresh();
            a.set_tab(0);
        });
        let _ = ShowWindow(hwnd, SW_SHOW);
        sys::claim_front(hwnd);
        // la barra a volte si rialza mentre la finestra compare: si ribadisce
        SetTimer(MAIN.get(), TIMER_FRONT, 300, None);
        SetTimer(MAIN.get(), TIMER_TICK, 1000, None);
        SetTimer(MAIN.get(), TIMER_PAD, 33, None);
        shelf::relayout(Some(hwnd));
        sync_taskbar();
    }
}

pub(super) fn hide() {
    let Some(d) = DRAWER.with(|d| d.try_borrow_mut().ok().and_then(|mut d| d.take())) else { return };
    with_app(|a| {
        a.flush();
        a.cancel_keep();
        a.open = false;
        a.items = vec![];
        a.lenovo = None;
        a.lights = None;
        a.layout = Default::default();
        a.effects.clear();
    });
    TOUCH.set(None);
    let hwnd = d.hwnd;
    drop(d);
    unsafe {
        // il fuoco torna al gioco solo se era ancora nostro
        if GetForegroundWindow() == hwnd {
            let _ = SetForegroundWindow(PREVIOUS.get());
        }
        sys::mark_fullscreen(hwnd, false);
        let _ = DestroyWindow(hwnd);
        hide_shade();
        SetTimer(MAIN.get(), TIMER_IDLE, IDLE_MS, None);
        let _ = KillTimer(MAIN.get(), TIMER_TICK);
        SetTimer(MAIN.get(), TIMER_PAD, if shelf::window().is_some() { 33 } else { 100 }, None);
        shelf::relayout(None);
        sync_taskbar();
    }
}

pub(super) fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    unsafe { BeginPaint(hwnd, &mut ps) };
    APP.with(|a| {
        DRAWER.with(|d| {
            let (Ok(mut a), Ok(mut d)) = (a.try_borrow_mut(), d.try_borrow_mut()) else { return };
            let (Some(app), Some(dr)) = (a.as_mut(), d.as_mut()) else { return };
            let size = unsafe { dr.canvas.rt.GetSize() };
            let time = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
            let clock = format!("{:02}:{:02}", time.wHour, time.wMinute);
            // due passate al massimo: la seconda se il fuoco era fuori vista
            for _ in 0..2 {
                let view = ui::View {
                    tab: app.tab,
                    title: app.title(),
                    clock: clock.clone(),
                    items: &app.items,
                    focus: app.focus,
                    scroll: app.scroll,
                    edit_button: app.tab == 0 && app.sub == app::Sub::None,
                    message: app.message.as_ref().map(|m| m.0.as_str()),
                    background: wallpaper::mode(&app.settings),
                };
                unsafe { dr.canvas.rt.BeginDraw() };
                app.layout = ui::paint(&mut dr.canvas, &dr.theme, &view, &mut dr.wall, size.width, size.height);
                unsafe {
                    let _ = dr.canvas.rt.EndDraw(None, None);
                }
                let mut scroll = app.scroll.min(app.layout.max_scroll);
                if std::mem::take(&mut app.follow_focus) {
                    let row = app.layout.hits.iter().find(|h| matches!(h.1, ui::Hit::Row { focus, .. } if focus == app.focus));
                    let bottom = size.height - 60.0;
                    match row {
                        _ if app.focus == 0 => scroll = 0.0,
                        Some((r, _)) if r.y <= 99.0 => scroll = (scroll - 80.0).max(0.0),
                        Some((r, _)) if r.y + r.h >= bottom - 1.0 => scroll = (scroll + 80.0).min(app.layout.max_scroll),
                        None => scroll = (app.layout.max_scroll * app.focus as f32 / app.layout.focus.len().max(1) as f32).round(),
                        _ => {}
                    }
                }
                if (scroll - app.scroll).abs() < 0.5 {
                    break;
                }
                app.scroll = scroll;
            }
        })
    });
    unsafe {
        let _ = EndPaint(hwnd, &ps);
    }
}

/// Coordinate del mouse in DIP.
pub(super) fn point(hwnd: HWND, lp: LPARAM) -> (f32, f32) {
    let k = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
    ((lp.0 & 0xffff) as i16 as f32 / k, ((lp.0 >> 16) & 0xffff) as i16 as f32 / k)
}

pub(super) fn press(hit: ui::Hit, x: f32, track: Option<(f32, f32)>) {
    with_app(|a| match hit {
        ui::Hit::Tab(t) => a.set_tab(t),
        ui::Hit::Edit => a.nav(Nav::Edit),
        ui::Hit::Row { focus, part } => {
            let frac = track.map_or(0.0, |(tx, tw)| (x - tx) / tw);
            a.press(focus, part, frac);
        }
    });
}

pub(super) fn track_of(focus: usize) -> Option<(f32, f32)> {
    APP.with(|a| a.try_borrow().ok()?.as_ref()?.layout.tracks.iter().find(|t| t.0 == focus).map(|t| (t.1.x, t.1.w)))
}

pub(super) fn by_finger(wp: WPARAM) -> bool {
    let mut kind = POINTER_INPUT_TYPE::default();
    unsafe { GetPointerType((wp.0 & 0xffff) as u32, &mut kind) }.is_ok() && (kind == PT_TOUCH || kind == PT_PEN)
}

pub(super) fn touch_down(x: f32, y: f32) {
    let (hit, scroll) = APP.with(|a| {
        let a = a.try_borrow().ok();
        let app = a.as_ref().and_then(|a| a.as_ref());
        let hit = app.and_then(|a| a.layout.hits.iter().rev().find(|h| h.0.has(x, y)).map(|h| h.1));
        (hit, app.map_or(0.0, |a| a.scroll))
    });
    TOUCH.set(Some(Touch { x, y, scroll, hit: hit.map(|h| (h, x, y)), dragging: false, sliding: false }));
}

/// Il primo movimento decide: in orizzontale su un cursore lo muove, in verticale scorre.
pub(super) fn touch_move(hwnd: HWND, x: f32, y: f32) {
    let Some(mut t) = TOUCH.get() else { return };
    let (dx, dy) = ((x - t.x).abs(), (y - t.y).abs());
    let slider = match t.hit {
        Some((h @ ui::Hit::Row { focus, part: ui::Part::Slider }, ..)) => Some((h, focus)),
        _ => None,
    };
    if !t.dragging && !t.sliding {
        if slider.is_some() && dx > 4.0 && dx >= dy {
            t.sliding = true;
        } else if dy > 10.0 || dx > 24.0 {
            t.dragging = true;
        }
        TOUCH.set(Some(t));
    }
    if t.sliding {
        if let Some((h, focus)) = slider {
            press(h, x, track_of(focus));
        }
    } else if t.dragging {
        with_app(|a| {
            a.scroll = (t.scroll + t.y - y).clamp(0.0, a.layout.max_scroll);
            a.redraw();
        });
    } else {
        return;
    }
    // si ridisegna subito, anche se altri movimenti sono già in coda
    unsafe {
        let _ = UpdateWindow(hwnd);
    }
}

pub(super) fn touch_up() {
    let Some(Touch { hit: Some((h, x, _)), dragging, sliding, .. }) = TOUCH.take() else { return };
    if let (ui::Hit::Row { focus, part: ui::Part::Slider }, false) = (h, dragging) {
        // un tocco senza trascinare porta il cursore in quel punto
        if !sliding {
            press(h, x, track_of(focus));
        }
        with_app(|a| a.flush());
    } else if !dragging {
        press(h, x, None);
    }
}

pub(super) unsafe extern "system" fn drawer_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => paint(hwnd),
        WM_ERASEBKGND => return LRESULT(1),
        WM_ACTIVATE if (wp.0 & 0xffff) as u32 == WA_INACTIVE => {
            // si chiude dopo, fuori dal cambio di attivazione
            let _ = PostMessageW(MAIN.get(), WM_FOCUSLOST, WPARAM(0), LPARAM(0));
        }
        WM_KEYDOWN => {
            let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
            let nav = match VIRTUAL_KEY(wp.0 as u16) {
                VK_UP => Some(Nav::Up),
                VK_DOWN => Some(Nav::Down),
                VK_LEFT => Some(Nav::Left),
                VK_RIGHT => Some(Nav::Right),
                VK_RETURN | VK_SPACE => Some(Nav::Ok),
                VK_ESCAPE | VK_BACK => Some(Nav::Back),
                VK_TAB => Some(if shift { Nav::PrevTab } else { Nav::NextTab }),
                VIRTUAL_KEY(0x51) => Some(Nav::PrevTab),
                VIRTUAL_KEY(0x45) => Some(Nav::NextTab),
                VIRTUAL_KEY(0x59) => Some(Nav::Edit),
                _ => None,
            };
            if let Some(n) = nav {
                with_app(|a| a.nav(n));
            }
        }
        WM_LBUTTONDOWN => {
            let (x, y) = point(hwnd, lp);
            SetCapture(hwnd);
            touch_down(x, y);
        }
        WM_MOUSEMOVE => {
            let (x, y) = point(hwnd, lp);
            touch_move(hwnd, x, y);
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            touch_up();
        }
        WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP if by_finger(wp) => {
            // qui le coordinate sono dello schermo
            let mut p = POINT { x: (lp.0 & 0xffff) as i16 as i32, y: ((lp.0 >> 16) & 0xffff) as i16 as i32 };
            let _ = ScreenToClient(hwnd, &mut p);
            let k = GetDpiForWindow(hwnd) as f32 / 96.0;
            let (x, y) = (p.x as f32 / k, p.y as f32 / k);
            match msg {
                WM_POINTERDOWN => touch_down(x, y),
                WM_POINTERUPDATE => touch_move(hwnd, x, y),
                _ => touch_up(),
            }
        }
        WM_POINTERCAPTURECHANGED => TOUCH.set(None),
        // niente attesa di «pressione prolungata» né gesti a scatto
        WM_TABLET_QUERYSYSTEMGESTURESTATUS => return LRESULT(0x0001_0019),
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xffff) as i16 as f32 / 120.0;
            with_app(|a| {
                a.scroll = (a.scroll - delta * 60.0).clamp(0.0, a.layout.max_scroll);
                a.redraw();
            });
        }
        WM_CLOSE => hide(),
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

/// Velo scuro dietro il menu: copre tutto lo schermo, così la barra di Windows
/// cede il posto, e un tocco fuori dal menu lo chiude.
pub(super) unsafe extern "system" fn shade_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONUP | WM_RBUTTONUP => hide(),
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

pub(super) fn show_shade() -> HWND {
    unsafe {
        let r = sys::monitor_rect(GetForegroundWindow());
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let shade = CreateWindowExW(WS_EX_TOPMOST | WS_EX_LAYERED, w!("GoshellShade"), w!("Goshell"), WS_POPUP,
            r.left, r.top, r.right - r.left, r.bottom - r.top, None, None, instance, None).unwrap_or_default();
        let _ = SetLayeredWindowAttributes(shade, COLORREF(0), 90, LWA_ALPHA);
        // con la libreria aperta lo schermo è già coperto: il velo la oscurerebbe
        if shelf::window().is_none() {
            let _ = ShowWindow(shade, SW_SHOWNOACTIVATE);
        }
        sys::mark_fullscreen(shade, true);
        shade
    }
}

pub(super) fn hide_shade() {
    let shade = SHADE.replace(HWND::default());
    if !shade.is_invalid() {
        sys::mark_fullscreen(shade, false);
        unsafe {
            let _ = DestroyWindow(shade);
        }
    }
}
