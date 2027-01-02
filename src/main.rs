//! Goshell: menu laterale leggero per handheld Windows.
#![windows_subsystem = "windows"]

mod drawer;
mod tray;
mod tray_art;
mod background;
mod lifecycle;
use drawer::*;
use tray::*;
use background::*;
use lifecycle::*;
mod app;
mod draw;
mod icons;
mod input;
mod keys;
mod lenovo;
mod library;
mod lights;
mod optiscaler;
mod overlay;
mod record;
mod pad;
mod role;
mod settings;
mod gyro;
mod keyboard;
mod radio;
mod svg;
mod sys;
mod task;
mod ui;
mod update;
mod wallpaper;

use app::{App, Effect, Nav};
use library::view as shelf;
use lights::Rgb;
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Input::Pointer::GetPointerType;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, OpenProcess, WaitForSingleObject, INFINITE, PROCESS_SYNCHRONIZE};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;
const WM_UPDATE: u32 = WM_APP + 2;
const WM_SHOWDRAWER: u32 = WM_APP + 3;
const WM_FOCUSLOST: u32 = WM_APP + 4;
const WM_PADKEYS: u32 = WM_APP + 5;
const WM_OPTI: u32 = WM_APP + 6;
/// I controller sono tornati dopo essere spariti.
const WM_PADBACK: u32 = WM_APP + 7;
const TIMER_BACK: usize = 10;
const TIMER_ANIM: usize = 5;
const TIMER_IDLE: usize = 7;
/// Chiusa da tanto, l'interfaccia esce e libera la memoria.
const IDLE_MS: u32 = 20_000;
pub(crate) const TIMER_FRONT: usize = 6;
const TIMER_PAD: usize = 1;
const TIMER_TICK: usize = 2;
const TIMER_KEYS: usize = 3;
const TIMER_LIGHTS: usize = 4;
const TIMER_APPLY: usize = 8;
/// Dopo l'avvio: l'eventuale overlay della volta precedente ha avuto il tempo di chiudersi.
const TIMER_OVERLAY: usize = 9;
const WM_TABLET_QUERYSYSTEMGESTURESTATUS: u32 = 0x02CC;
const WIDTH: f32 = 460.0;

/// Stato della finestra aperta (tutto liberato alla chiusura).
struct Drawer {
    hwnd: HWND,
    canvas: draw::Canvas,
    theme: ui::Theme,
    wall: wallpaper::Cache,
}

#[derive(Default, Clone, Copy)]
struct Touch {
    x: f32,
    y: f32,
    scroll: f32,
    hit: Option<(ui::Hit, f32, f32)>,
    dragging: bool,
    sliding: bool,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static DRAWER: RefCell<Option<Drawer>> = const { RefCell::new(None) };
    static PAD: RefCell<pad::Pad> = RefCell::new(Default::default());
    static TOUCH: Cell<Option<Touch>> = const { Cell::new(None) };
    static LEGION: RefCell<keys::Keys> = RefCell::new(Default::default());
    static TOGGLED: Cell<Option<Instant>> = const { Cell::new(None) };
    /// L'interfaccia avviata da questo processo (residente).
    static CHILD: RefCell<Option<(std::process::Child, Instant)>> = const { RefCell::new(None) };
    static SHADE: Cell<HWND> = Cell::new(HWND::default());
    static ANIM: RefCell<Option<Anim>> = const { RefCell::new(None) };
    static KEYS: RefCell<Vec<VIRTUAL_KEY>> = const { RefCell::new(Vec::new()) };
    static MAIN: Cell<HWND> = Cell::new(HWND::default());
    static PREVIOUS: Cell<HWND> = Cell::new(HWND::default());
    static MUTEX: Cell<HANDLE> = Cell::new(HANDLE::default());
}

/// Effetto "I miei" in corso.
struct Anim {
    lights: lights::Lights,
    config: lights::Config,
    start: Instant,
}

/// Modifica lo stato, poi esegue gli effetti richiesti.
fn with_app(f: impl FnOnce(&mut App)) {
    let effects = APP.with(|a| {
        let mut a = a.try_borrow_mut().ok()?;
        let app = a.as_mut()?;
        f(app);
        Some(std::mem::take(&mut app.effects))
    });
    for e in effects.into_iter().flatten() {
        run(e);
    }
}

fn drawer_hwnd() -> Option<HWND> {
    DRAWER.with(|d| d.try_borrow().ok().and_then(|d| d.as_ref().map(|d| d.hwnd)))
}

/// Ribadisce che menu e libreria stanno davanti alla barra di Windows.
/// Barra di Windows nascosta solo mentre c'è il menu o la libreria.
fn sync_taskbar() {
    if role::is_ui() {
        sys::taskbar(drawer_hwnd().is_some() || shelf::window().is_some());
    }
}

fn keep_front() {
    if shelf::modal() || keyboard::visible() {
        return;
    }
    sync_taskbar();
    let ours: Vec<HWND> = [drawer_hwnd(), shelf::window()].into_iter().flatten().collect();
    for &h in &ours {
        sys::raise(h);
    }
    // il primo piano è di qualcun altro (spesso la barra stessa): si riprende
    if let Some(&h) = ours.last() {
        if !ours.contains(&unsafe { GetForegroundWindow() }) {
            sys::claim_front(h);
        }
    }
}

/// Residente: passa il comando all'interfaccia, avviandola se non c'è.
fn ui_command(cmd: usize) {
    if role::post(role::ui(), role::WM_UI_CMD, cmd) {
        if let Some(h) = role::ui() {
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(h, Some(&mut pid));
                let _ = AllowSetForegroundWindow(pid);
            }
        }
        return;
    }
    let what = match cmd {
        role::TOGGLE_MENU | role::SHOW_MENU => "menu",
        role::TOGGLE_LIBRARY => "library",
        _ => return,
    };
    CHILD.with(|c| {
        let mut c = c.borrow_mut();
        // appena avviata e senza finestra: non se ne apre una seconda
        if c.as_mut().is_some_and(|(p, t)| t.elapsed() < Duration::from_secs(4) && matches!(p.try_wait(), Ok(None))) {
            return;
        }
        let child = std::env::current_exe().and_then(|e| std::process::Command::new(e).arg("--ui").arg(what).spawn());
        match child {
            Ok(p) => {
                unsafe {
                    let _ = AllowSetForegroundWindow(p.id());
                }
                watch_ui(p.id());
                *c = Some((p, Instant::now()));
            }
            Err(_) => balloon("Impossibile aprire l'interfaccia"),
        }
    });
}

/// Residente: se l'interfaccia termina in qualunque modo, la barra torna.
fn watch_ui(pid: u32) {
    let Ok(h) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else { return };
    let h = h.0 as isize;
    std::thread::spawn(move || unsafe {
        let h = HANDLE(h as *mut c_void);
        WaitForSingleObject(h, INFINITE);
        let _ = CloseHandle(h);
        sys::taskbar(false);
    });
}

/// Interfaccia: esegue il comando ricevuto.
fn ui_execute(cmd: usize) {
    match cmd {
        role::TOGGLE_MENU => {
            if drawer_hwnd().is_some() {
                hide()
            } else {
                show()
            }
        }
        role::TOGGLE_LIBRARY => {
            if shelf::window().is_some() {
                shelf::close(true)
            } else {
                open_library()
            }
        }
        role::SHOW_MENU => show(),
        role::HIDE => {
            hide();
            shelf::close(true);
        }
        _ => {
            with_app(|a| a.cancel_keep());
            hide();
            shelf::close(false);
            unsafe { PostQuitMessage(0) };
        }
    }
}

/// Interfaccia: a finestre chiuse e senza lavori in corso, dopo un po' si esce.
fn idle_check() {
    if drawer_hwnd().is_some() || shelf::window().is_some() {
        return;
    }
    let busy = APP.with(|a| a.try_borrow().map_or(true, |a| a.as_ref().is_some_and(|a| a.opti_busy)));
    if !busy && !shelf::working() {
        unsafe { PostQuitMessage(0) };
    }
}

fn run(e: Effect) {
    match e {
        Effect::ApplySoon => unsafe {
            SetTimer(MAIN.get(), TIMER_APPLY, 140, None);
        },
        Effect::Hide => hide(),
        Effect::Redraw => {
            if let Some(h) = drawer_hwnd() {
                unsafe {
                    let _ = InvalidateRect(h, None, false);
                }
            }
        }
        Effect::TouchKeyboard => {
            if role::is_ui() {
                hide();
            } else {
                role::post(role::ui(), role::WM_UI_CMD, role::HIDE);
            }
            keyboard::show();
        }
        Effect::KeysAfterClose(k) => {
            if role::is_ui() {
                hide();
            } else {
                role::post(role::ui(), role::WM_UI_CMD, role::HIDE);
            }
            KEYS.with(|x| *x.borrow_mut() = k);
            unsafe {
                SetTimer(MAIN.get(), TIMER_KEYS, 250, None);
            }
        }
        Effect::CheckUpdate => role::tell_resident(role::WM_CHECK),
        Effect::Library => open_library(),
        Effect::OptiInstall(id, dir, proxy) => {
            let main = MAIN.get().0 as isize;
            std::thread::spawn(move || {
                let result = Box::into_raw(Box::new(optiscaler::install(&id, &dir, proxy)));
                unsafe {
                    if PostMessageW(HWND(main as *mut c_void), WM_OPTI, WPARAM(0), LPARAM(result as isize)).is_err() {
                        drop(Box::from_raw(result));
                    }
                }
            });
        }
        Effect::OptiFolder(id) => choose_game_folder(&id),
        Effect::Wallpaper => choose_wallpaper(),
        Effect::Elevate => {
            hide();
            role::tell_resident(role::WM_ELEVATE);
        }
        // il file è già salvato: applica il residente, che cura anche le animazioni
        Effect::Lights => unsafe {
            SetTimer(MAIN.get(), TIMER_LIGHTS, 150, None);
        },
        Effect::Quit => {
            if role::is_ui() {
                role::tell_resident(role::WM_QUITALL);
            } else {
                role::post(role::ui(), role::WM_UI_CMD, role::EXIT);
                unsafe {
                    let _ = DestroyWindow(MAIN.get());
                }
            }
        }
    }
}

pub(crate) fn library_closed() {
    sync_taskbar();
    unsafe {
        if drawer_hwnd().is_some() {
            let _ = ShowWindow(SHADE.get(), SW_SHOWNOACTIVATE);
        }
        SetTimer(MAIN.get(), TIMER_IDLE, IDLE_MS, None);
    }
}

fn open_library() {
    let download = APP.with(|a| a.try_borrow().ok().and_then(|a| a.as_ref().map(|a| a.settings.flag("covers", true))).unwrap_or(true));
    unsafe {
        let _ = ShowWindow(SHADE.get(), SW_HIDE);
    }
    shelf::open(download, drawer_hwnd());
    sync_taskbar();
}

fn choose_game_folder(id: &str) {
    let Some(owner) = drawer_hwnd() else { return };
    let Some(file) = shelf::pick_file(owner, "Eseguibile del gioco|*.exe") else { return };
    let result = std::path::Path::new(&file).parent().map(|d| optiscaler::choose_dir(id, d));
    with_app(|a| {
        if let Some(Err(e)) = &result {
            a.say(e.clone());
        }
        a.opti_state();
        a.refresh();
    });
}

fn choose_wallpaper() {
    let Some(owner) = drawer_hwnd() else { return };
    let Some(file) = shelf::pick_file(owner, "Immagini|*.jpg;*.jpeg;*.png") else { return };
    let ok = wallpaper::choose(&file);
    DRAWER.with(|d| {
        if let Some(d) = d.borrow_mut().as_mut() {
            d.wall.clear();
        }
    });
    with_app(|a| {
        if ok {
            a.settings.set("bg", wallpaper::IMAGE);
        } else {
            a.say("Immagine non copiata");
        }
        a.refresh();
    });
    shelf::wallpaper_changed();
}

fn opti_result(r: Result<String, String>) {
    let text = match r {
        Ok(v) => format!("OptiScaler {v} installato: vale dal prossimo avvio"),
        Err(e) => format!("OptiScaler non installato: {e}"),
    };
    with_app(|a| a.opti_busy = false);
    if drawer_hwnd().is_none() {
        show();
        with_app(|a| a.say(text));
    } else {
        with_app(|a| {
            a.opti_state();
            a.say(text);
            a.refresh();
        });
    }
}

/// Libreria e tendina restano aperte finché il fuoco è su una delle due.
fn focus_lost() {
    // una finestra di scelta file aperta dalla libreria non la deve chiudere
    if shelf::modal() || keyboard::visible() {
        return;
    }
    let front = unsafe { GetForegroundWindow() };
    if Some(front) == drawer_hwnd() || Some(front) == shelf::window() {
        return;
    }
    // durante la conferma del modo video non si chiude
    let keep = APP.with(|a| a.try_borrow().map_or(true, |a| a.as_ref().is_some_and(|a| matches!(a.sub, app::Sub::Keep { .. }))));
    if !keep {
        hide();
        shelf::close(false);
    }
}

unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    static TASKBAR: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    let taskbar = *TASKBAR.get_or_init(|| RegisterWindowMessageW(w!("TaskbarCreated")));
    match msg {
        WM_TIMER => match wp.0 {
            TIMER_PAD => {
                let drawer = drawer_hwnd();
                let library = shelf::window();
                let open = drawer.is_some() || library.is_some();
                let combo_on = APP.with(|a| a.try_borrow().ok().and_then(|a| a.as_ref().map(|a| a.settings.flag("combo", true))).unwrap_or(true));
                // chiusa e senza combinazione: nessuna lettura dei controller
                let ui = role::is_ui();
                if !open && (ui || !combo_on) {
                    return LRESULT(0);
                }
                let ev = PAD.with(|p| p.borrow_mut().poll(open));
                if ev.combo && combo_on && !ui {
                    toggle_drawer();
                }
                // con la tastiera aperta il controller scrive, non naviga
                if open && keyboard::holds_the_pad() {
                    return LRESULT(0);
                }
                for n in ev.nav {
                    let front = GetForegroundWindow();
                    if shelf::window() == Some(front) {
                        shelf::nav(n);
                    } else if drawer_hwnd().is_some() {
                        with_app(|a| a.nav(n));
                    }
                }
            }
            TIMER_BACK => {
                let _ = KillTimer(hwnd, TIMER_BACK);
                with_app(|a| a.controllers_back());
                // luci e levette del giroscopio le rimette il residente
                if !role::is_ui() {
                    apply_lights();
                    with_app(|a| gyro::restore(&a.settings));
                }
            }
            TIMER_TICK => {
                sync_taskbar();
                with_app(|a| a.tick())
            }
            TIMER_ANIM => animation_frame(),
            TIMER_IDLE => idle_check(),
            TIMER_FRONT => {
                let _ = KillTimer(hwnd, TIMER_FRONT);
                keep_front();
            }
            TIMER_LIGHTS => {
                let _ = KillTimer(hwnd, TIMER_LIGHTS);
                if role::is_ui() {
                    role::tell_resident(role::WM_LIGHTS);
                } else {
                    apply_lights();
                }
            }
            TIMER_OVERLAY => {
                let _ = KillTimer(hwnd, TIMER_OVERLAY);
                sync_overlay();
            }
            TIMER_APPLY => {
                let _ = KillTimer(hwnd, TIMER_APPLY);
                with_app(|a| a.flush());
            }
            TIMER_KEYS => {
                let _ = KillTimer(hwnd, TIMER_KEYS);
                sys::send_keys(&KEYS.with(|k| std::mem::take(&mut *k.borrow_mut())));
            }
            _ => {}
        },
        WM_HOTKEY if wp.0 == 2 => ui_command(role::TOGGLE_LIBRARY),
        WM_HOTKEY if wp.0 == 3 => {
            with_app(|a| {
                a.settings.reload();
                let on = !a.settings.flag("ov_on", false);
                a.settings.set("ov_on", on as u8);
            });
            sync_overlay();
        }
        WM_HOTKEY => ui_command(role::TOGGLE_MENU),
        WM_SHOWDRAWER => ui_command(role::SHOW_MENU),
        role::WM_UI_CMD => ui_execute(wp.0),
        role::WM_RELOAD => {
            with_app(|a| {
            a.settings.reload();
            if !role::is_ui() {
                gyro::apply(&a.settings);
            }
        });
            if !role::is_ui() {
                refresh_tray();
                sync_overlay();
            }
        }
        role::WM_LIGHTS => {
            with_app(|a| a.settings.reload());
            SetTimer(hwnd, TIMER_LIGHTS, 20, None);
        }
        role::WM_CHECK => check_update(),
        role::WM_ELEVATE => {
            with_app(|a| a.settings.reload());
            elevate();
        }
        role::WM_QUITALL => run(Effect::Quit),
        role::WM_UPDSTATUS => {
            let text = match wp.0 {
                0 => format!("Sei già alla versione più recente (v{})", update::CURRENT),
                1 => "Nessuna versione pubblicata sul repo".into(),
                _ => "Aggiornamento non riuscito".into(),
            };
            with_app(|a| a.say(text));
        }
        WM_OPTI => opti_result(*Box::from_raw(lp.0 as *mut Result<String, String>)),
        WM_PADKEYS => pad_keys(lp.0 as u32, wp.0 as u32),
        // appena riaccesi non rispondono subito
        WM_PADBACK => {
            SetTimer(hwnd, TIMER_BACK, 2000, None);
        }
        WM_FOCUSLOST => focus_lost(),
        shelf::WM_GAMES => shelf::games_found(lp.0),
        shelf::WM_COVERS => shelf::covers_arrived(),
        shelf::WM_ONLINE => shelf::online_found(lp.0),
        WM_TRAY => match lp.0 as u32 {
            WM_LBUTTONUP => ui_command(role::SHOW_MENU),
            WM_RBUTTONUP => tray_menu(hwnd),
            _ => {}
        },
        WM_UPDATE => update_result(*Box::from_raw(lp.0 as *mut update::Outcome)),
        // colore di Windows cambiato, oppure ripresa dalla sospensione
        WM_DWMCOLORIZATIONCOLORCHANGED => {
            let follows = APP.with(|a| a.try_borrow().ok().and_then(|a| a.as_ref().map(|a| {
                let c = lights::load(&a.settings);
                lights::managed(&a.settings) && c.on && c.accent
            })));
            if follows == Some(true) && !role::is_ui() {
                SetTimer(hwnd, TIMER_LIGHTS, 1000, None);
            }
            if !role::is_ui() {
                refresh_tray();
            }
        }
        // barra chiara o scura
        WM_SETTINGCHANGE if !role::is_ui() => refresh_tray(),
        WM_POWERBROADCAST if wp.0 == PBT_APMRESUMEAUTOMATIC as usize && !role::is_ui() => {
            SetTimer(hwnd, TIMER_LIGHTS, 3000, None);
        }
        WM_DISPLAYCHANGE => {
            if let Some(h) = drawer_hwnd() {
                let (x, y, w, height) = placement();
                let _ = SetWindowPos(h, HWND_TOPMOST, x, y, w, height, SWP_NOACTIVATE);
                DRAWER.with(|d| {
                    if let Some(d) = d.borrow().as_ref() {
                        let size = windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U { width: w as u32, height: height as u32 };
                        let _ = d.canvas.rt.Resize(&size);
                    }
                });
                let _ = InvalidateRect(h, None, false);
            }
        }
        WM_ENDSESSION if wp.0 != 0 => with_app(|a| a.cancel_keep()),
        WM_DESTROY => {
            if !role::is_ui() {
                overlay::close();
            }
            let _ = Shell_NotifyIconW(NIM_DELETE, &tray_data(hwnd));
            PostQuitMessage(0);
        }
        m if m == taskbar => add_tray(hwnd),
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x == a);
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        sys::taskbar(false);
        previous(info);
    }));
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if has("--diag") {
            if let Ok(e) = std::env::current_exe() {
                let _ = std::fs::write(e.with_file_name("goshell-diag.txt"), lenovo::diagnostics() + &lights::report() + &gyro::report() + &record::report() + &keyboard::report() + &overlay::report() + &input::report());
            }
            return;
        }
        if has("--overlay") {
            return overlay::run();
        }
        if let Some(i) = args.iter().position(|a| a == "--ui") {
            return run_ui(args.get(i + 1).map_or("menu", String::as_str));
        }
        // una sola istanza; dopo un aggiornamento si attende che la vecchia esca
        let mut first = false;
        for _ in 0..if has(HANDOVER) { 30 } else { 1 } {
            if acquire_mutex() {
                first = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        if !first {
            if let Ok(h) = FindWindowW(w!("GoshellMain"), PCWSTR::null()) {
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                let _ = AllowSetForegroundWindow(pid);
                let _ = PostMessageW(h, WM_SHOWDRAWER, WPARAM(0), LPARAM(0));
            }
            return;
        }
        let mut settings = settings::Settings::load();
        // con il controllo TDP attivo si riparte da amministratore; se negato, si continua senza
        if settings.flag("admin", false) && !sys::elevated() && !has(HANDOVER) {
            let _ = CloseHandle(MUTEX.replace(HANDLE::default()));
            if run_as_admin(if has("--hidden") { "--updated --hidden" } else { "--updated --show" }) {
                return;
            }
            acquire_mutex();
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        update::cleanup();
        // se l'interfaccia era stata chiusa a forza, la barra torna qui
        sys::taskbar(false);
        sys::refresh_autostart(&mut settings);

        let instance = GetModuleHandleW(None).unwrap_or_default();
        register_class(w!("GoshellMain"), main_proc);
        APP.with(|a| *a.borrow_mut() = Some(App::new(settings)));
        let Ok(main) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("GoshellMain"), w!("Goshell"), WS_POPUP, 0, 0, 0, 0, None, None, instance, None) else { return };
        MAIN.set(main);
        // da amministratore, Windows scarterebbe i messaggi di processi normali
        for m in [WM_TRAY, WM_SHOWDRAWER, role::WM_RELOAD, RegisterWindowMessageW(w!("TaskbarCreated"))] {
            let _ = ChangeWindowMessageFilterEx(main, m, MSGFLT_ALLOW, None);
        }
        add_tray(main);
        apply_fan();
        with_app(|a| gyro::restore(&a.settings));
        let _ = RegisterHotKey(main, 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, b'G' as u32);
        let _ = RegisterHotKey(main, 2, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, b'L' as u32);
        let _ = RegisterHotKey(main, 3, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, b'O' as u32);
        SetTimer(main, TIMER_PAD, 100, None);
        SetTimer(main, TIMER_LIGHTS, 3000, None);
        SetTimer(main, TIMER_OVERLAY, 1500, None);
        input::start(main, WM_PADKEYS, WM_PADBACK);
        // avvio manuale: si apre subito; dall'avvio automatico resta nascosto
        if has("--library") {
            ui_command(role::TOGGLE_LIBRARY);
        } else if !has("--hidden") {
            ui_command(role::SHOW_MENU);
        }
        message_loop();
    }
}

/// Residente: accende o spegne il processo dell'overlay.
fn sync_overlay() {
    let on = APP.with(|a| a.try_borrow().ok().and_then(|a| a.as_ref().map(|a| a.settings.flag("ov_on", false))));
    if let Some(on) = on {
        overlay::sync(on);
    }
}

fn register_class(name: PCWSTR, proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT) {
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: GetModuleHandleW(None).unwrap_or_default().into(),
            lpszClassName: name,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            ..Default::default()
        };
        RegisterClassW(&class);
    }
}

fn message_loop() {
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Il processo dell'interfaccia: vive finché c'è qualcosa da mostrare.
fn run_ui(what: &str) {
    unsafe {
        role::set_ui();
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        register_class(w!("GoshellUI"), main_proc);
        register_class(w!("GoshellDrawer"), drawer_proc);
        register_class(w!("GoshellShade"), shade_proc);
        shelf::register();
        APP.with(|a| *a.borrow_mut() = Some(App::new(settings::Settings::load())));
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let Ok(main) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("GoshellUI"), w!("Goshell"), WS_POPUP, 0, 0, 0, 0, None, None, instance, None) else { return };
        MAIN.set(main);
        for m in [role::WM_UI_CMD, role::WM_UPDSTATUS] {
            let _ = ChangeWindowMessageFilterEx(main, m, MSGFLT_ALLOW, None);
        }
        SetTimer(main, TIMER_PAD, 100, None);
        SetTimer(main, TIMER_IDLE, IDLE_MS, None);
        input::start(main, WM_PADKEYS, WM_PADBACK);
        if what == "library" {
            open_library();
        } else {
            show();
        }
        message_loop();
        with_app(|a| a.cancel_keep());
        sys::taskbar(false);
    }
}

