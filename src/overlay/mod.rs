//! Overlay delle prestazioni: un processo a parte (`--overlay`), che esiste solo
//! mentre è acceso. Una finestra trasparente, sempre in primo piano, che lascia
//! passare tocco e mouse. Le misure stanno in `legion-overlay`, il disegno in `view`.
mod view;

pub use view::STYLES;
use view::{Config, Data};

use crate::draw::Canvas;
use crate::lenovo::{self, Lenovo};
use crate::settings::Settings;
use std::cell::RefCell;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::ID2D1DCRenderTarget;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("GoshellOverlay");

// ---------- lato residente ----------

thread_local! {
    static CHILD: RefCell<Option<(std::process::Child, Instant)>> = const { RefCell::new(None) };
}

fn window() -> Option<HWND> {
    unsafe { FindWindowW(CLASS, PCWSTR::null()).ok() }
}

/// Avvia o chiude il processo secondo l'impostazione.
pub fn sync(on: bool) {
    if !on {
        close();
    } else if window().is_none() {
        CHILD.with(|c| {
            let mut c = c.borrow_mut();
            // appena avviato e ancora senza finestra: non se ne apre un secondo
            if c.as_mut().is_some_and(|(p, t)| t.elapsed() < Duration::from_secs(3) && matches!(p.try_wait(), Ok(None))) {
                return;
            }
            let child = std::env::current_exe().and_then(|e| std::process::Command::new(e).arg("--overlay").spawn());
            *c = child.ok().map(|p| (p, Instant::now()));
        });
    }
}

pub fn close() {
    CHILD.with(|c| c.borrow_mut().take());
    if let Some(h) = window() {
        unsafe {
            let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

/// Per la diagnostica: le misure come le legge l'overlay.
pub fn report() -> String {
    let mut sampler = legion_overlay::Sampler::default();
    sampler.sample();
    let session = legion_fps::Session::start("GoshellFPSDiag");
    std::thread::sleep(Duration::from_secs(2));
    let fps = match &session {
        Ok(s) => {
            let _ = s.stats();
            std::thread::sleep(Duration::from_millis(200));
            format!("sessione aperta, {} eventi Present in 2 s, generati (AFMF, FSR, XeSS) {:?}", s.seen(), s.made())
        }
        Err(e) => format!("sessione rifiutata, errore {e}"),
    };
    let gpu = legion_adlx::Gpu::open().map(|g| g.read());
    let last = log_file().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    format!("\n[Overlay]\n{:#?}\nFPS: {fps}\n{last}ADLX: {gpu:?}\n", sampler.sample())
}

/// Quello che l'overlay ha visto mentre era acceso: con il menu aperto il gioco
/// può non generare più fotogrammi, e la diagnostica da sola non basta.
fn log_file() -> Option<std::path::PathBuf> {
    std::env::current_exe().ok().map(|e| e.with_file_name("goshell-fps.txt"))
}

fn save_log(o: &Overlay) {
    let (Some(f), Some(path)) = (&o.frames, log_file()) else { return };
    let text = format!("Ultimo overlay: {} eventi Present, generati (AFMF, FSR, XeSS) {:?}\n", f.seen(), f.made());
    let _ = std::fs::write(path, text);
}

/// Il processo che disegna in primo piano; `None` se è una finestra di Goshell.
fn front() -> Option<u32> {
    unsafe {
        let mut window = GetForegroundWindow();
        let mut name = [0u16; 64];
        let n = GetClassNameW(window, &mut name).max(0) as usize;
        let class = String::from_utf16_lossy(&name[..n]);
        if class.starts_with("Goshell") {
            return None;
        }
        // le app dello Store stanno dentro una finestra di un altro processo
        if class == "ApplicationFrameWindow" {
            if let Ok(inner) = FindWindowExW(window, None, w!("Windows.UI.Core.CoreWindow"), PCWSTR::null()) {
                window = inner;
            }
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(window, Some(&mut pid));
        (pid != 0).then_some(pid)
    }
}

// ---------- il processo dell'overlay ----------

struct Overlay {
    settings: Settings,
    sampler: legion_overlay::Sampler,
    lenovo: Option<Lenovo>,
    frames: Option<legion_fps::Session>,
    gpu: Option<legion_adlx::Gpu>,
    data: Data,
    ticks: u32,
    /// (bersaglio, scala con cui è stato creato)
    canvas: Option<(Canvas<ID2D1DCRenderTarget>, f32)>,
}

thread_local! {
    static STATE: RefCell<Option<Overlay>> = const { RefCell::new(None) };
}

impl Overlay {
    fn read(&mut self) {
        self.data.push(self.sampler.sample());
        if let Some(f) = &self.frames {
            if let Some(pid) = front() {
                f.watch(pid);
            }
            self.data.frames = f.stats();
        }
        self.data.gpu_reading = self.gpu.as_ref().and_then(|g| g.read()).unwrap_or_default();
        // il firmware si interroga meno spesso
        if self.ticks % 2 == 0 {
            if let Some(l) = &self.lenovo {
                self.data.temp = l.cpu_temp();
                self.data.fan = l.fan_rpm();
                self.data.mode = l.mode();
                // fuori da «Personal.» il limite scritto non è quello in uso
                self.data.tdp = if self.data.mode == Some(lenovo::CUSTOM) { l.limit(0) } else { None };
            }
        }
        self.ticks = self.ticks.wrapping_add(1);
        self.data.clock = crate::sys::clock();
    }

    fn render(&mut self, hwnd: HWND) {
        let cfg = Config::load(&self.settings);
        let screen = crate::sys::monitor_rect(hwnd);
        let (sw, sh) = (screen.right - screen.left, screen.bottom - screen.top);
        if sw <= 0 || sh <= 0 {
            return;
        }
        // le coordinate sono quelle del banco prova: 600 unità in altezza
        let scale = sh as f32 / 600.0;
        if self.canvas.as_ref().is_none_or(|c| c.1 != scale) {
            self.canvas = Canvas::offscreen(96.0 * scale).ok().map(|c| (c, scale));
        }
        let Some((canvas, _)) = &mut self.canvas else { return };
        let (x, y, w, h) = cfg.bounds(sw, sh, scale);
        let pos = POINT { x: screen.left + x, y: screen.top + y };
        unsafe { present(hwnd, canvas, pos, SIZE { cx: w, cy: h }, |c| view::draw(c, &cfg, &self.data, w as f32 / scale, h as f32 / scale)) };
    }
}

/// Disegna in memoria e passa l'immagine, con la sua trasparenza, alla finestra.
unsafe fn present(hwnd: HWND, canvas: &mut Canvas<ID2D1DCRenderTarget>, pos: POINT, size: SIZE, paint: impl FnOnce(&mut Canvas<ID2D1DCRenderTarget>)) {
    let screen = GetDC(None);
    let dc = CreateCompatibleDC(screen);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size.cx,
            biHeight: -size.cy,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    if let Ok(bitmap) = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, None, 0) {
        let old = SelectObject(dc, bitmap);
        let area = RECT { left: 0, top: 0, right: size.cx, bottom: size.cy };
        if canvas.rt.BindDC(dc, &area).is_ok() {
            canvas.rt.BeginDraw();
            canvas.rt.Clear(None);
            paint(canvas);
            if canvas.rt.EndDraw(None, None).is_ok() {
                let from = POINT::default();
                let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
                let _ = UpdateLayeredWindow(hwnd, screen, Some(&pos), Some(&size), dc, Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA);
            }
        }
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap);
    }
    let _ = DeleteDC(dc);
    ReleaseDC(None, screen);
}

/// Sopra il gioco e la barra, ma sotto menu e libreria quando sono aperti.
fn raise(hwnd: HWND) {
    let place = |after: HWND| unsafe {
        let _ = SetWindowPos(hwnd, after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    };
    let mut open = false;
    for class in [w!("GoshellLibrary"), w!("GoshellDrawer")] {
        if let Ok(menu) = unsafe { FindWindowW(class, PCWSTR::null()) } {
            if unsafe { IsWindowVisible(menu) }.as_bool() {
                // l'overlay acceso dopo il menu gli starebbe davanti
                place(menu);
                open = true;
            }
        }
    }
    if !open {
        place(HWND_TOPMOST);
    }
}

fn tick(hwnd: HWND) {
    let on = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let Some(o) = s.as_mut() else { return false };
        o.settings.reload();
        // senza il residente non c'è più chi lo chiuderebbe
        if !o.settings.flag("ov_on", false) || crate::role::resident().is_none() {
            return false;
        }
        o.read();
        o.render(hwnd);
        true
    });
    if on {
        raise(hwnd);
    } else {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => tick(hwnd),
        WM_DESTROY => {
            // la sessione di Windows sopravvive al processo: va chiusa
            if let Some(o) = STATE.with(|s| s.borrow_mut().take()) {
                save_log(&o);
            }
            PostQuitMessage(0)
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

pub fn run() {
    if window().is_some() {
        return;
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: CLASS, ..Default::default() };
        RegisterClassW(&class);
        let style = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let Ok(hwnd) = CreateWindowExW(style, CLASS, w!("Overlay Goshell"), WS_POPUP, 0, 0, 0, 0, None, None, instance, None) else { return };
        STATE.with(|s| {
            *s.borrow_mut() = Some(Overlay {
                settings: Settings::load(),
                sampler: Default::default(),
                lenovo: Lenovo::open(),
                frames: legion_fps::Session::start("GoshellFPS").ok(),
                gpu: legion_adlx::Gpu::open(),
                data: Data::default(),
                ticks: 0,
                canvas: None,
            })
        });
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(hwnd, 1, 1000, None);
        tick(hwnd);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }
    }
}
