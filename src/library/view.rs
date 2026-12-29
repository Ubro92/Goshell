//! La finestra della libreria. Stato, immagini e risorse grafiche esistono solo mentre è aperta.
use super::covers;
use super::data::{self, Data};
use super::scan::{self, Game};
use crate::app::Nav;
use crate::draw::{Align, Canvas, Rect};
use crate::{sys, ui};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::{w, Interface, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Arrivati dal lavoro in secondo piano.
pub const WM_GAMES: u32 = WM_APP + 10;
pub const WM_COVERS: u32 = WM_APP + 11;

const HIDDEN: &str = "hidden";
const TILE: f32 = 148.0;
const GAP: f32 = 16.0;
const TOP: f32 = 66.0;
const BOTTOM: f32 = 52.0;

static SCANNING: AtomicBool = AtomicBool::new(false);
static FETCHING: AtomicBool = AtomicBool::new(false);

struct Library {
    hwnd: HWND,
    canvas: Canvas,
    theme: ui::Theme,
    data: Data,
    shown: HashSet<String>,
    games: Vec<Game>,
    /// "all", uno store oppure "hidden".
    filter: String,
    focus: usize,
    scroll: f32,
    follow: bool,
    columns: usize,
    images: HashMap<String, Option<ID2D1Bitmap>>,
    tiles: Vec<(Rect, usize)>,
    chips: Vec<(Rect, String)>,
    max_scroll: f32,
    download: bool,
    previous: HWND,
}

thread_local! {
    static LIB: RefCell<Option<Library>> = const { RefCell::new(None) };
    /// (y iniziale, scorrimento iniziale, sta trascinando)
    static TOUCH: RefCell<Option<(f32, f32, bool)>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Library) -> R) -> Option<R> {
    LIB.with(|l| l.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn window() -> Option<HWND> {
    LIB.with(|l| l.try_borrow().ok()?.as_ref().map(|l| l.hwnd))
}

pub fn register() {
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: GetModuleHandleW(None).unwrap_or_default().into(),
            lpszClassName: w!("GoshellLibrary"),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&class);
    }
}

/// Tutto lo schermo; se la tendina è aperta, lo spazio alla sua sinistra.
fn placement(drawer: Option<HWND>) -> (i32, i32, i32, i32) {
    unsafe {
        let mon = MonitorFromWindow(drawer.unwrap_or_else(|| GetForegroundWindow()), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut info);
        let r = info.rcMonitor;
        let mut right = r.right;
        if let Some(d) = drawer {
            let mut dr = RECT::default();
            if GetWindowRect(d, &mut dr).is_ok() {
                right = dr.left - (r.right - dr.right);
            }
        }
        (r.left, r.top, right - r.left, r.bottom - r.top)
    }
}

/// Da chiamare quando la tendina si apre o si chiude.
pub fn relayout(drawer: Option<HWND>) {
    let Some(hwnd) = window() else { return };
    let (x, y, w, h) = placement(drawer);
    unsafe {
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
    }
    with(|l| {
        let _ = unsafe { l.canvas.rt.Resize(&D2D_SIZE_U { width: w as u32, height: h as u32 }) };
        l.follow = true;
    });
    redraw();
}

fn redraw() {
    if let Some(h) = window() {
        unsafe {
            let _ = InvalidateRect(h, None, false);
        }
    }
}

pub fn open(download: bool, drawer: Option<HWND>) {
    if let Some(h) = window() {
        unsafe {
            let _ = SetForegroundWindow(h);
        }
        return;
    }
    let (x, y, width, height) = placement(drawer);
    unsafe {
        let previous = GetForegroundWindow();
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let Ok(hwnd) = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, w!("GoshellLibrary"), w!("Libreria"), WS_POPUP,
            x, y, width, height, None, None, instance, None) else { return };
        let Ok(canvas) = Canvas::new(hwnd) else {
            let _ = DestroyWindow(hwnd);
            return;
        };
        let light = sys::light_theme();
        let data = Data::load();
        let mut games = data::load_cache();
        data.arrange(&mut games);
        let library = Library {
            hwnd, canvas, theme: ui::Theme::new(light, sys::accent(light)), data, shown: Data::shown(), games,
            filter: "all".into(), focus: 0, scroll: 0.0, follow: false, columns: 1, images: HashMap::new(),
            tiles: vec![], chips: vec![], max_scroll: 0.0, download, previous,
        };
        LIB.with(|l| *l.borrow_mut() = Some(library));
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
    refresh();
}

pub fn close(restore_focus: bool) {
    let Some(l) = LIB.with(|l| l.try_borrow_mut().ok().and_then(|mut l| l.take())) else { return };
    TOUCH.with(|t| t.replace(None));
    let (hwnd, previous) = (l.hwnd, l.previous);
    drop(l);
    unsafe {
        if restore_focus && GetForegroundWindow() == hwnd {
            let _ = SetForegroundWindow(previous);
        }
        let _ = DestroyWindow(hwnd);
    }
}

fn post(main: isize, msg: u32, value: isize) -> bool {
    unsafe { PostMessageW(HWND(main as *mut c_void), msg, WPARAM(0), LPARAM(value)).is_ok() }
}

/// Cerca i giochi in secondo piano.
fn refresh() {
    if SCANNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let main = crate::MAIN.get().0 as isize;
    std::thread::spawn(move || {
        let games = Box::into_raw(Box::new(scan::all()));
        if !post(main, WM_GAMES, games as isize) {
            drop(unsafe { Box::from_raw(games) });
        }
    });
}

pub fn games_found(value: isize) {
    let found = *unsafe { Box::from_raw(value as *mut Vec<Game>) };
    SCANNING.store(false, Ordering::SeqCst);
    data::save_cache(&found);
    with(|l| {
        l.games = found;
        l.data.arrange(&mut l.games);
        l.images.clear();
        fetch_covers(l);
    });
    redraw();
}

/// Scarica in secondo piano le copertine mancanti; un tentativo fallito si ripete dopo tre giorni.
fn fetch_covers(l: &Library) {
    if !l.download || FETCHING.load(Ordering::SeqCst) {
        return;
    }
    let missing: Vec<Game> = l.games.iter().filter(|g| covers::local(g, &l.data).is_none()).cloned().collect();
    if missing.is_empty() || FETCHING.swap(true, Ordering::SeqCst) {
        return;
    }
    let main = crate::MAIN.get().0 as isize;
    std::thread::spawn(move || {
        let dir = data::dir().join("covers");
        for g in missing {
            let miss = dir.join(covers::safe(&g.id) + ".miss");
            let recent = std::fs::metadata(&miss).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() < 3 * 86_400));
            if recent {
                continue;
            }
            if covers::fetch(&g) {
                post(main, WM_COVERS, 0);
            } else {
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::fs::write(miss, "");
            }
        }
        FETCHING.store(false, Ordering::SeqCst);
    });
}

pub fn covers_arrived() {
    with(|l| l.images.retain(|_, b| b.is_some()));
    redraw();
}

impl Library {
    fn visible(&self) -> Vec<usize> {
        (0..self.games.len())
            .filter(|&i| {
                let g = &self.games[i];
                let hidden = self.data.hidden.contains(&g.id);
                if self.filter == HIDDEN {
                    hidden
                } else {
                    !hidden && !self.data.off.contains(&g.source) && (self.filter == "all" || self.filter == g.source)
                }
            })
            .collect()
    }

    /// Voci della barra: solo gli store che hanno almeno un gioco.
    fn filters(&self) -> Vec<(String, &'static str)> {
        let mut out = vec![("all".to_string(), "Tutti")];
        for (id, name) in scan::SOURCES {
            if !self.data.off.contains(id) && self.games.iter().any(|g| g.source == id && !self.data.hidden.contains(&g.id)) {
                out.push((id.to_string(), name));
            }
        }
        if self.games.iter().any(|g| self.data.hidden.contains(&g.id)) {
            out.push((HIDDEN.to_string(), "Nascosti"));
        }
        out
    }

    fn set_filter(&mut self, f: String) {
        self.filter = f;
        self.focus = 0;
        self.scroll = 0.0;
    }

    fn step_filter(&mut self, d: i32) {
        let f = self.filters();
        let i = f.iter().position(|x| x.0 == self.filter).unwrap_or(0) as i32;
        self.set_filter(f[(i + d).rem_euclid(f.len() as i32) as usize].0.clone());
    }

    /// Nasconde il gioco scelto, o lo rimette in vista se si guarda "Nascosti".
    fn toggle_hidden(&mut self) {
        let Some(&i) = self.visible().get(self.focus) else { return };
        let id = self.games[i].id.clone();
        if self.data.hidden.remove(&id) {
            self.shown.insert(id);
        } else {
            self.shown.remove(&id);
            self.data.hidden.insert(id);
        }
        self.data.save(&self.shown);
        if self.visible().is_empty() {
            self.set_filter("all".into());
        }
        self.focus = self.focus.min(self.visible().len().saturating_sub(1));
    }
}

/// Avvia il gioco scelto e chiude.
fn launch(index: usize) {
    let game = with(|l| {
        let &i = l.visible().get(index)?;
        let g = l.games[i].clone();
        l.data.recent.insert(g.id.clone(), data::ticks());
        l.data.save(&l.shown);
        Some(g)
    })
    .flatten();
    let Some(game) = game else { return };
    close(false);
    crate::hide();
    start(&game);
}

/// `%VAR%` nei percorsi scritti a mano.
fn expand(s: &str) -> String {
    let mut out = String::new();
    let mut parts = s.trim().trim_matches('"').split('%');
    out += parts.next().unwrap_or("");
    let rest: Vec<&str> = parts.collect();
    let mut i = 0;
    while i < rest.len() {
        match std::env::var(rest[i]) {
            Ok(v) if i + 1 < rest.len() => {
                out += &v;
                out += rest[i + 1];
                i += 2;
            }
            _ => {
                out += "%";
                out += rest[i];
                i += 1;
            }
        }
    }
    out
}

fn start(g: &Game) {
    let exe = g.kind == "exe";
    let target = if exe { expand(&g.target) } else { g.target.clone() };
    let args = if exe { g.args.clone() } else { String::new() };
    let folder = if !exe {
        String::new()
    } else if Path::new(&expand(&g.work_dir)).is_dir() {
        expand(&g.work_dir)
    } else {
        Path::new(&target).parent().map(|p| p.display().to_string()).unwrap_or_default()
    };
    if !sys::elevated() {
        shell(&target, &args, &folder);
    } else if !exe {
        // da amministratore si passa da Explorer, così il gioco parte senza privilegi
        shell("explorer.exe", &format!("\"{target}\""), "");
    } else if let Some(link) = shortcut(&target, &args, &folder) {
        shell("explorer.exe", &format!("\"{link}\""), "");
    }
}

fn shell(file: &str, args: &str, folder: &str) {
    unsafe {
        ShellExecuteW(HWND::default(), w!("open"), &HSTRING::from(file), &HSTRING::from(args), &HSTRING::from(folder), SW_SHOWNORMAL);
    }
}

fn shortcut(target: &str, args: &str, folder: &str) -> Option<String> {
    let file = data::dir().join("launch.lnk").display().to_string();
    let _ = std::fs::create_dir_all(data::dir());
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.SetPath(&HSTRING::from(target)).ok()?;
        link.SetArguments(&HSTRING::from(args)).ok()?;
        link.SetWorkingDirectory(&HSTRING::from(folder)).ok()?;
        link.cast::<IPersistFile>().ok()?.Save(&HSTRING::from(file.as_str()), true).ok()?;
    }
    Some(file)
}

pub fn nav(n: Nav) {
    if matches!(n, Nav::Back) {
        return close(true);
    }
    if matches!(n, Nav::Ok) {
        let Some(f) = with(|l| l.focus) else { return };
        return launch(f);
    }
    with(|l| {
        let count = l.visible().len();
        let last = count.saturating_sub(1);
        match n {
            Nav::Left => l.focus = l.focus.saturating_sub(1),
            Nav::Right => l.focus = (l.focus + 1).min(last),
            Nav::Up if l.focus >= l.columns => l.focus -= l.columns,
            // dall'ultima riga incompleta si arriva comunque in fondo
            Nav::Down if l.focus / l.columns < last / l.columns => l.focus = (l.focus + l.columns).min(last),
            Nav::PrevTab => l.step_filter(-1),
            Nav::NextTab => l.step_filter(1),
            Nav::Edit => l.toggle_hidden(),
            _ => {}
        }
        l.follow = true;
    });
    if matches!(n, Nav::Refresh) {
        refresh();
    }
    redraw();
}

/// Titolo su al massimo tre righe, per le tessere senza copertina.
fn wrap(name: &str) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    for word in name.split_whitespace() {
        match lines.last_mut() {
            Some(l) if l.chars().count() + 1 + word.chars().count() <= 15 => {
                l.push(' ');
                l.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    lines.truncate(3);
    lines
}

/// Disegna; vero se restano copertine da leggere.
fn draw(l: &mut Library, width: f32, height: f32) -> bool {
    let list = l.visible();
    l.focus = l.focus.min(list.len().saturating_sub(1));
    let filters = l.filters();
    let margin = 28.0;
    let columns = (((width - 2.0 * margin + GAP) / (TILE + GAP)).floor() as usize).max(1);
    let tw = (width - 2.0 * margin - GAP * (columns - 1) as f32) / columns as f32;
    let th = tw * 1.5;
    l.columns = columns;
    let view = height - TOP - BOTTOM;
    let rows = list.len().div_ceil(columns);
    l.max_scroll = (rows as f32 * (th + GAP) + GAP - view).max(0.0);
    if std::mem::take(&mut l.follow) {
        let y = (l.focus / columns) as f32 * (th + GAP);
        l.scroll = l.scroll.clamp(y + th + 2.0 * GAP - view, y.max(y + th + 2.0 * GAP - view));
    }
    l.scroll = l.scroll.clamp(0.0, l.max_scroll);

    let cv = &mut l.canvas;
    let t = &l.theme;
    cv.fill(Rect::new(0.0, 0.0, width, height), 0.0, t.bg);

    // barra degli store, fra LB e RB
    l.chips.clear();
    let badge = |cv: &mut Canvas, x: f32, s: &str| {
        cv.stroke(Rect::new(x, 26.0, 26.0, 18.0), 4.0, t.stroke, 1.0);
        cv.text(s, Rect::new(x, 26.0, 26.0, 17.0), 10.0, true, Align::Center, t.mut_);
    };
    badge(cv, margin, "LB");
    let mut x = margin + 36.0;
    let room = width - x - margin - 36.0 - 70.0;
    let natural: Vec<f32> = filters.iter().map(|f| 30.0 + f.1.len() as f32 * 7.6).collect();
    let k = (room / (natural.iter().sum::<f32>() + 6.0 * natural.len() as f32)).min(1.0);
    for ((id, name), w) in filters.iter().zip(&natural) {
        let r = Rect::new(x, 18.0, w * k, 34.0);
        let on = *id == l.filter;
        cv.fill(r, 17.0, if on { t.ac } else { t.card });
        cv.text(name, r, 13.0, on, Align::Center, if on { t.on } else { t.tx });
        l.chips.push((r, id.clone()));
        x += r.w + 6.0;
    }
    badge(cv, x + 4.0, "RB");
    let time = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    cv.text(&format!("{:02}:{:02}", time.wHour, time.wMinute), Rect::new(width - margin - 80.0, 18.0, 80.0, 34.0), 19.0, true, Align::Right, t.tx);

    // griglia
    let body = Rect::new(0.0, TOP, width, view);
    cv.clip(body);
    l.tiles.clear();
    let mut more = false;
    let mut loads = 4;
    let mut on_screen = HashSet::new();
    for (n, &i) in list.iter().enumerate() {
        let g = &l.games[i];
        let x = margin + (n % columns) as f32 * (tw + GAP);
        let y = TOP + GAP + (n / columns) as f32 * (th + GAP) - l.scroll;
        if y + th < TOP || y > TOP + view {
            continue;
        }
        on_screen.insert(g.id.clone());
        let r = Rect::new(x, y, tw, th);
        if !l.images.contains_key(&g.id) {
            if loads > 0 {
                loads -= 1;
                let b = covers::local(g, &l.data).and_then(|p| cv.image(&p, tw, th));
                l.images.insert(g.id.clone(), b);
            } else {
                more = true;
            }
        }
        cv.fill(r, 10.0, t.card);
        match l.images.get(&g.id) {
            Some(Some(b)) => cv.picture(b, r, 10.0),
            Some(None) => {
                let lines = wrap(&g.name);
                let top = y + th / 2.0 - lines.len() as f32 * 11.0;
                for (k, line) in lines.iter().enumerate() {
                    cv.text(line, Rect::new(x + 6.0, top + k as f32 * 22.0, tw - 12.0, 22.0), 14.0, true, Align::Center, t.tx);
                }
                cv.text(scan::source_name(&g.source), Rect::new(x, y + th - 30.0, tw, 22.0), 11.0, false, Align::Center, t.mut_);
            }
            None => {}
        }
        if n == l.focus {
            cv.stroke(Rect::new(x - 4.0, y - 4.0, tw + 8.0, th + 8.0), 13.0, t.ac, 3.0);
        }
        l.tiles.push((r, n));
    }
    cv.unclip();
    // in memoria restano solo le copertine vicine a quelle in vista
    if l.images.len() > on_screen.len() + 3 * columns {
        l.images.retain(|id, _| on_screen.contains(id));
    }

    if list.is_empty() {
        let text = if SCANNING.load(Ordering::SeqCst) { "Cerco i giochi…" } else { "Nessun gioco trovato" };
        cv.text(text, body, 17.0, false, Align::Center, t.mut_);
    }

    let foot = height - BOTTOM;
    cv.fill(Rect::new(0.0, foot, width, 1.0), 0.0, t.line);
    if let Some(&i) = list.get(l.focus) {
        let g = &l.games[i];
        cv.text(&format!("{}  ·  {}", g.name, scan::source_name(&g.source)), Rect::new(margin, foot, width - 420.0, BOTTOM), 15.0, true, Align::Left, t.tx);
    }
    let hide = if l.filter == HIDDEN { "Mostra" } else { "Nascondi" };
    let mut x = width - margin - 340.0;
    for (key, label) in [("A", "Gioca"), ("Y", hide), ("X", "Aggiorna"), ("B", "Chiudi")] {
        cv.stroke(Rect::new(x, foot + 17.0, 19.0, 19.0), 9.5, t.stroke, 1.0);
        cv.text(key, Rect::new(x, foot + 17.0, 19.0, 18.0), 10.5, true, Align::Center, t.tx);
        cv.text(label, Rect::new(x + 24.0, foot, 70.0, BOTTOM), 12.5, false, Align::Left, t.mut_);
        x += 88.0;
    }
    more
}

fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    unsafe { BeginPaint(hwnd, &mut ps) };
    let more = with(|l| unsafe {
        let size = l.canvas.rt.GetSize();
        l.canvas.rt.BeginDraw();
        let more = draw(l, size.width, size.height);
        let _ = l.canvas.rt.EndDraw(None, None);
        more
    });
    unsafe {
        let _ = EndPaint(hwnd, &ps);
        // le copertine si leggono a piccoli gruppi, così i comandi restano pronti
        if more == Some(true) {
            let _ = InvalidateRect(hwnd, None, false);
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let point = || {
        let k = GetDpiForWindow(hwnd) as f32 / 96.0;
        ((lp.0 & 0xffff) as i16 as f32 / k, ((lp.0 >> 16) & 0xffff) as i16 as f32 / k)
    };
    match msg {
        WM_PAINT => paint(hwnd),
        WM_ERASEBKGND => return LRESULT(1),
        WM_ACTIVATE if (wp.0 & 0xffff) as u32 == WA_INACTIVE => {
            let _ = PostMessageW(crate::MAIN.get(), crate::WM_FOCUSLOST, WPARAM(0), LPARAM(0));
        }
        WM_KEYDOWN => {
            let n = match VIRTUAL_KEY(wp.0 as u16) {
                VK_UP => Some(Nav::Up),
                VK_DOWN => Some(Nav::Down),
                VK_LEFT => Some(Nav::Left),
                VK_RIGHT => Some(Nav::Right),
                VK_RETURN | VK_SPACE => Some(Nav::Ok),
                VK_ESCAPE | VK_BACK => Some(Nav::Back),
                VIRTUAL_KEY(0x51) => Some(Nav::PrevTab),
                VIRTUAL_KEY(0x45) => Some(Nav::NextTab),
                VIRTUAL_KEY(0x59) => Some(Nav::Edit),
                VK_F5 => Some(Nav::Refresh),
                _ => None,
            };
            if let Some(n) = n {
                nav(n);
            }
        }
        WM_LBUTTONDOWN => {
            let (_, y) = point();
            let scroll = with(|l| l.scroll).unwrap_or(0.0);
            SetCapture(hwnd);
            TOUCH.with(|t| t.replace(Some((y, scroll, false))));
        }
        WM_MOUSEMOVE => {
            let (_, y) = point();
            let drag = TOUCH.with(|t| {
                let mut t = t.borrow_mut();
                let t = t.as_mut()?;
                t.2 |= (y - t.0).abs() > 10.0;
                t.2.then_some(t.1 + t.0 - y)
            });
            if let Some(s) = drag {
                with(|l| l.scroll = s.clamp(0.0, l.max_scroll));
                redraw();
            }
        }
        WM_LBUTTONUP => {
            let t = TOUCH.with(|t| t.replace(None));
            let _ = ReleaseCapture();
            if let Some((_, _, false)) = t {
                let (x, y) = point();
                let chip = with(|l| l.chips.iter().find(|c| c.0.has(x, y)).map(|c| c.1.clone())).flatten();
                if let Some(c) = chip {
                    with(|l| l.set_filter(c));
                    redraw();
                } else if y >= TOP {
                    if let Some(n) = with(|l| l.tiles.iter().find(|c| c.0.has(x, y)).map(|c| c.1)).flatten() {
                        launch(n);
                    }
                }
            }
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xffff) as i16 as f32 / 120.0;
            with(|l| l.scroll = (l.scroll - delta * 90.0).clamp(0.0, l.max_scroll));
            redraw();
        }
        WM_CLOSE => close(true),
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_helpers() {
        std::env::set_var("GOSHELL_T", r"C:\X");
        assert_eq!(expand("\"%GOSHELL_T%\\a.exe\""), r"C:\X\a.exe");
        assert_eq!(expand("100% puro"), "100% puro");
        assert_eq!(wrap("The Legend of Zelda Tears of the Kingdom").len(), 3);
    }
}
