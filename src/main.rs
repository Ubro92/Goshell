//! Goshell: menu laterale leggero per handheld Windows.
#![windows_subsystem = "windows"]

mod app;
mod draw;
mod hid;
mod icons;
mod input;
mod keys;
mod lenovo;
mod library;
mod lights;
mod optiscaler;
mod pad;
mod role;
mod settings;
mod gyro;
mod radio;
mod svg;
mod sys;
mod task;
mod ui;
mod update;
mod wallpaper;
mod wmi;

use app::{App, Effect, Nav};
use library::view as shelf;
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
    if shelf::modal() {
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
    if shelf::modal() {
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

static CHECKING: AtomicBool = AtomicBool::new(false);

fn check_update() {
    if CHECKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let main = MAIN.get().0 as isize;
    std::thread::spawn(move || {
        let result = Box::into_raw(Box::new(update::run()));
        unsafe {
            if PostMessageW(HWND(main as *mut c_void), WM_UPDATE, WPARAM(0), LPARAM(result as isize)).is_err() {
                drop(Box::from_raw(result));
            }
        }
    });
}

fn update_result(o: update::Outcome) {
    use update::Outcome::*;
    // dopo un'installazione non si controlla di nuovo: si sta per riavviare
    if !matches!(o, Installed(_)) {
        CHECKING.store(false, Ordering::SeqCst);
    }
    let text = match o {
        UpToDate => format!("Sei già alla versione più recente (v{})", update::CURRENT),
        NoRelease => "Nessuna versione pubblicata sul repo".into(),
        Failed(e) => format!("Aggiornamento non riuscito: {e}"),
        Installed(tag) => return restart(&tag),
    };
    let code = if text.starts_with("Sei già") { 0 } else if text.starts_with("Nessuna") { 1 } else { 2 };
    if !role::post(role::ui(), role::WM_UPDSTATUS, code) {
        balloon(&text);
    }
}

fn restart(tag: &str) {
    let open = role::ui().is_some();
    // l'interfaccia in corso è della versione vecchia
    role::post(role::ui(), role::WM_UI_CMD, role::EXIT);
    unsafe {
        // il nuovo processo deve poter prendere il posto di questo
        let _ = CloseHandle(MUTEX.replace(HANDLE::default()));
    }
    // dopo la rinomina si riusa il nome originale
    let child = std::env::current_exe().ok().map(|p| p.with_extension("exe")).and_then(|p| {
        std::process::Command::new(p).arg("--updated").arg(if open { "--show" } else { "--hidden" }).spawn().ok()
    });
    match child {
        Some(c) => {
            unsafe {
                let _ = AllowSetForegroundWindow(c.id());
            }
            run(Effect::Quit);
        }
        None => balloon(&format!("Aggiornato a {tag}: riavvia Goshell")),
    }
}

/// Parametri che permettono alla nuova istanza di aspettare l'uscita di questa.
const HANDOVER: &str = "--updated";

fn acquire_mutex() -> bool {
    unsafe {
        let Ok(m) = CreateMutexW(None, true, w!("Local\\Goshell")) else { return false };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(m);
            return false;
        }
        MUTEX.set(m);
        true
    }
}

/// Avvia una copia elevata di questo programma (compare la richiesta di Windows).
fn run_as_admin(args: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    unsafe {
        let r = ShellExecuteW(HWND::default(), w!("runas"), &HSTRING::from(exe.as_os_str()), &HSTRING::from(args), PCWSTR::null(), SW_SHOWNORMAL);
        r.0 as usize > 32
    }
}

fn elevate() {
    role::post(role::ui(), role::WM_UI_CMD, role::EXIT);
    unsafe {
        let _ = CloseHandle(MUTEX.replace(HANDLE::default()));
    }
    if run_as_admin(&format!("{HANDOVER} --show")) {
        run(Effect::Quit);
    } else {
        acquire_mutex();
        with_app(|a| a.settings.set("admin", 0));
        balloon("Permesso negato: TDP non attivato");
    }
}

// ---------- icona nell'area di notifica ----------
fn make_icon() -> HICON {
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

fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1, ..Default::default() }
}
fn copy_to(dst: &mut [u16], s: &str) {
    let n = dst.len() - 1;
    for (d, c) in dst.iter_mut().zip(s.encode_utf16().take(n).chain(std::iter::once(0))) {
        *d = c;
    }
}
fn add_tray(hwnd: HWND) {
    let mut d = tray_data(hwnd);
    d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    d.uCallbackMessage = WM_TRAY;
    d.hIcon = make_icon();
    copy_to(&mut d.szTip, "Goshell");
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &d);
    }
}
fn balloon(text: &str) {
    let mut d = tray_data(MAIN.get());
    d.uFlags = NIF_INFO;
    copy_to(&mut d.szInfoTitle, "Goshell");
    copy_to(&mut d.szInfo, text);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
    }
}
fn tray_menu(hwnd: HWND) {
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

/// Dopo un riavvio il firmware può tornare alla sua curva: si riscrive quella scelta,
/// solo se la modalità è già Personal. (non si cambia profilo di nascosto).
fn apply_fan() {
    with_app(|a| {
        let profile = a.settings.get("fan").unwrap_or("");
        let Some(curve) = lenovo::chosen_curve(profile, a.settings.get("fan_mine")) else { return };
        if let Some(l) = lenovo::Lenovo::open() {
            if l.mode() == Some(lenovo::CUSTOM) && l.full_fan() != Some(true) {
                l.set_fan_curve(&curve);
            }
        }
    });
}

/// Riapplica le luci scelte in Goshell; non tocca nulla se non sono mai state impostate.
fn apply_lights() {
    let mut ok = true;
    let mut config = None;
    with_app(|a| {
        if !lights::Config::managed(&a.settings) {
            return;
        }
        let c = lights::Config::load(&a.settings);
        config = Some(c);
        // a tendina chiusa il dispositivo si apre solo per il tempo necessario
        let temporary = if a.lights.is_none() { lights::Lights::open() } else { None };
        if let Some(l) = a.lights.as_ref().or(temporary.as_ref()) {
            ok = l.apply(&c);
        }
    });
    animate(config.filter(lights::Config::animated));
    if !ok && drawer_hwnd().is_some() {
        with_app(|a| a.say("Il controller non ha accettato le luci"));
    }
}

/// Avvia, aggiorna o ferma l'effetto "I miei".
fn animate(config: Option<lights::Config>) {
    let running = ANIM.with(|x| {
        let mut x = x.borrow_mut();
        let Some(config) = config else {
            *x = None;
            return false;
        };
        match x.as_mut() {
            Some(a) => a.config = config,
            None => *x = lights::Lights::open().map(|lights| Anim { lights, config, start: Instant::now() }),
        }
        x.is_some()
    });
    unsafe {
        if running {
            SetTimer(MAIN.get(), TIMER_ANIM, 100, None);
        } else {
            let _ = KillTimer(MAIN.get(), TIMER_ANIM);
        }
    }
}

fn animation_frame() {
    let ok = ANIM.with(|x| {
        x.borrow().as_ref().is_none_or(|a| a.lights.frame(&a.config, a.config.cycle(a.start.elapsed().as_secs_f32())))
    });
    // controller scollegato o sospeso: si riapre fra qualche secondo
    if !ok {
        animate(None);
        unsafe {
            SetTimer(MAIN.get(), TIMER_LIGHTS, 3000, None);
        }
    }
}

// ---------- tasti dei controller ----------
/// Evita che HID e XInput, leggendo la stessa pressione, la contino due volte.
fn toggle_drawer() {
    if TOGGLED.get().is_some_and(|t| t.elapsed() < Duration::from_millis(450)) {
        return;
    }
    TOGGLED.set(Some(Instant::now()));
    ui_command(role::TOGGLE_MENU);
}

fn shortcut(a: keys::Action) {
    use keys::Action as K;
    let chord: &[VIRTUAL_KEY] = match a {
        K::None => return,
        K::Menu => return toggle_drawer(),
        K::Library => return ui_command(role::TOGGLE_LIBRARY),
        K::Thermal => return next_thermal_mode(),
        K::Press(m, k) => return sys::key(m, k, true),
        K::Release(m, k) => return sys::key(m, k, false),
        K::Key(m, k) => {
            sys::key(m, k, true);
            // tenuto un attimo: i giochi leggono la tastiera a fotogrammi
            std::thread::sleep(Duration::from_millis(40));
            return sys::key(m, k, false);
        }
        K::Keyboard => &[VK_LWIN, VK_CONTROL, VIRTUAL_KEY(b'O' as u16)],
        K::Screenshot => &[VK_LWIN, VK_SNAPSHOT],
        K::Capture => &[VK_LWIN, VK_SHIFT, VIRTUAL_KEY(b'S' as u16)],
        K::Tasks => &[VK_CONTROL, VK_SHIFT, VK_ESCAPE],
        K::AltTab => &[VK_MENU, VK_TAB],
        K::Desktop => &[VK_LWIN, VIRTUAL_KEY(b'D' as u16)],
    };
    run(Effect::KeysAfterClose(chord.to_vec()));
}

fn next_thermal_mode() {
    let Some(l) = lenovo::Lenovo::open() else {
        balloon("Per cambiare modalità termica serve il Controllo TDP attivo");
        return;
    };
    let next = l.mode().map_or(0, |m| (m + 1) % lenovo::MODES.len());
    if l.set_mode(next) {
        balloon(&format!("Modalità termica: {}", lenovo::MODES[next].0));
    }
}

fn pad_keys(old: u32, new: u32) {
    let (mut legion, mut combo) = (true, true);
    let mut actions = vec![];
    with_app(|a| {
        legion = a.settings.flag("legion", true);
        combo = a.settings.flag("combo", true);
        actions = LEGION.with(|k| k.borrow_mut().update(&a.settings, old, new, legion, combo, Instant::now()));
        // la prova dei tasti si aggiorna mentre si preme
        if a.open && matches!(a.sub, app::Sub::Map) {
            a.refresh();
        }
    });
    // nell'interfaccia i tasti servono solo alla prova: le azioni le fa il residente
    if role::is_ui() {
        return;
    }
    for a in actions {
        shortcut(a);
    }
}

// ---------- tendina ----------
/// Riquadro in pixel: tutta l'altezza, a filo del bordo destro.
fn placement() -> (i32, i32, i32, i32) {
    unsafe {
        let mon = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut info);
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let k = dx as f32 / 96.0;
        let r = info.rcMonitor;
        let w = ((WIDTH * k) as i32).min(r.right - r.left);
        (r.right - w, r.top, w, r.bottom - r.top)
    }
}

fn show() {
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

fn hide() {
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

fn paint(hwnd: HWND) {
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
fn point(hwnd: HWND, lp: LPARAM) -> (f32, f32) {
    let k = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
    ((lp.0 & 0xffff) as i16 as f32 / k, ((lp.0 >> 16) & 0xffff) as i16 as f32 / k)
}

fn press(hit: ui::Hit, x: f32, track: Option<(f32, f32)>) {
    with_app(|a| match hit {
        ui::Hit::Tab(t) => a.set_tab(t),
        ui::Hit::Edit => a.nav(Nav::Edit),
        ui::Hit::Row { focus, part } => {
            let frac = track.map_or(0.0, |(tx, tw)| (x - tx) / tw);
            a.press(focus, part, frac);
        }
    });
}

fn track_of(focus: usize) -> Option<(f32, f32)> {
    APP.with(|a| a.try_borrow().ok()?.as_ref()?.layout.tracks.iter().find(|t| t.0 == focus).map(|t| (t.1.x, t.1.w)))
}

fn by_finger(wp: WPARAM) -> bool {
    let mut kind = POINTER_INPUT_TYPE::default();
    unsafe { GetPointerType((wp.0 & 0xffff) as u32, &mut kind) }.is_ok() && (kind == PT_TOUCH || kind == PT_PEN)
}

fn touch_down(x: f32, y: f32) {
    let (hit, scroll) = APP.with(|a| {
        let a = a.try_borrow().ok();
        let app = a.as_ref().and_then(|a| a.as_ref());
        let hit = app.and_then(|a| a.layout.hits.iter().rev().find(|h| h.0.has(x, y)).map(|h| h.1));
        (hit, app.map_or(0.0, |a| a.scroll))
    });
    TOUCH.set(Some(Touch { x, y, scroll, hit: hit.map(|h| (h, x, y)), dragging: false, sliding: false }));
}

/// Il primo movimento decide: in orizzontale su un cursore lo muove, in verticale scorre.
fn touch_move(hwnd: HWND, x: f32, y: f32) {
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

fn touch_up() {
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

unsafe extern "system" fn drawer_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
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
                for n in ev.nav {
                    let front = GetForegroundWindow();
                    if shelf::window() == Some(front) {
                        shelf::nav(n);
                    } else if drawer_hwnd().is_some() {
                        with_app(|a| a.nav(n));
                    }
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
        WM_HOTKEY => ui_command(role::TOGGLE_MENU),
        WM_SHOWDRAWER => ui_command(role::SHOW_MENU),
        role::WM_UI_CMD => ui_execute(wp.0),
        role::WM_RELOAD => with_app(|a| {
            a.settings.reload();
            if !role::is_ui() {
                gyro::configure(&a.settings);
            }
        }),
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
                let c = lights::Config::load(&a.settings);
                lights::Config::managed(&a.settings) && c.on && c.accent
            })));
            if follows == Some(true) && !role::is_ui() {
                SetTimer(hwnd, TIMER_LIGHTS, 1000, None);
            }
        }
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
                let _ = std::fs::write(e.with_file_name("goshell-diag.txt"), lenovo::report() + &lights::report() + &gyro::report());
            }
            return;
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
        with_app(|a| gyro::configure(&a.settings));
        let _ = RegisterHotKey(main, 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, b'G' as u32);
        let _ = RegisterHotKey(main, 2, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, b'L' as u32);
        SetTimer(main, TIMER_PAD, 100, None);
        SetTimer(main, TIMER_LIGHTS, 3000, None);
        input::start(main, WM_PADKEYS);
        // avvio manuale: si apre subito; dall'avvio automatico resta nascosto
        if has("--library") {
            ui_command(role::TOGGLE_LIBRARY);
        } else if !has("--hidden") {
            ui_command(role::SHOW_MENU);
        }
        message_loop();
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
        input::start(main, WM_PADKEYS);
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

/// Velo scuro dietro il menu: copre tutto lo schermo, così la barra di Windows
/// cede il posto, e un tocco fuori dal menu lo chiude.
unsafe extern "system" fn shade_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONUP | WM_RBUTTONUP => hide(),
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

fn show_shade() -> HWND {
    unsafe {
        let mon = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut info);
        let r = info.rcMonitor;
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

fn hide_shade() {
    let shade = SHADE.replace(HWND::default());
    if !shade.is_invalid() {
        sys::mark_fullscreen(shade, false);
        unsafe {
            let _ = DestroyWindow(shade);
        }
    }
}
