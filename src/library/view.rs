//! La finestra della libreria. Stato, immagini e risorse grafiche esistono solo mentre è aperta.
use super::covers;
use super::data::{self, Data};
use super::fx;
use super::gif::Gif;
use super::sgdb;
use super::panel::{self, Act, Panel};
use super::scan::{self, Game};
use crate::app::Nav;
use crate::draw::{Align, Canvas, Color, Rect};
use crate::{sys, ui};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use windows::core::{w, Interface, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use crate::keyboard;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Arrivati dal lavoro in secondo piano.
pub const WM_GAMES: u32 = WM_APP + 10;
pub const WM_COVERS: u32 = WM_APP + 11;
/// Risposta di SteamGridDB.
pub const WM_ONLINE: u32 = WM_APP + 12;

const HIDDEN: &str = "hidden";
const FAVORITES: &str = "fav";
const CATEGORY: &str = "cat:";
const GAP: f32 = 16.0;
const TOP: f32 = 66.0;
const BOTTOM: f32 = 52.0;

static SCANNING: AtomicBool = AtomicBool::new(false);
static FETCHING: AtomicBool = AtomicBool::new(false);
static MODAL: AtomicBool = AtomicBool::new(false);
const TIMER_FX: usize = 1;

pub fn modal() -> bool {
    MODAL.load(Ordering::SeqCst)
}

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
    panel: Option<Panel>,
    /// Righe del pannello aperto, per il tocco.
    rows: Vec<(Rect, usize)>,
    /// Pulsanti in basso, per il tocco.
    hints: Vec<(Rect, Nav)>,
    start: Instant,
    wall: crate::wallpaper::Cache,
    /// Dove si trova la copertina animata (in DIP): a ogni passo si ridisegna solo quella.
    animated: Option<Rect>,
    /// GIF della copertina scelta (chiave: id e file).
    gif: Option<(String, Option<Gif>)>,
    /// Copertine trovate online per il gioco del pannello, e quella mostrata.
    online: Vec<sgdb::Choice>,
    online_at: usize,
    online_note: String,
    /// Anteprima già letta (file e immagine): il pannello si ridisegna anche durante le animazioni.
    preview: Option<(std::path::PathBuf, ID2D1Bitmap)>,
}

thread_local! {
    static LIB: RefCell<Option<Library>> = const { RefCell::new(None) };
    /// (y iniziale, scorrimento iniziale, sta trascinando)
    static TOUCH: RefCell<Option<(f32, f32, bool)>> = const { RefCell::new(None) };
    static PRESSED: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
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
        let r = sys::monitor_rect(drawer.unwrap_or_else(|| GetForegroundWindow()));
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

/// La tastiera si apre entrando in un campo di testo e si chiude uscendone.
fn follow_typing(typing: bool) {
    thread_local!(static TYPING: Cell<bool> = const { Cell::new(false) });
    if TYPING.with(|t| t.replace(typing)) != typing {
        if typing {
            keyboard::show();
        } else {
            keyboard::hide();
        }
    }
}

fn redraw() {
    if let Some(typing) = with(|l| l.panel.as_ref().is_some_and(|p| matches!(p.page, panel::Page::Text(_)))) {
        follow_typing(typing);
    }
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
        let Ok(hwnd) = CreateWindowExW(WS_EX_TOPMOST, w!("GoshellLibrary"), w!("Libreria"), WS_POPUP,
            x, y, width, height, None, None, instance, None) else { return };
        let Ok(canvas) = Canvas::retained(hwnd) else {
            let _ = DestroyWindow(hwnd);
            return;
        };
        let light = sys::light_theme();
        let mut data = Data::load();
        data.look.background = crate::wallpaper::mode(&crate::settings::Settings::load());
        let mut games = data::load_cache();
        data.arrange(&mut games);
        let library = Library {
            hwnd, canvas, theme: ui::Theme::new(light, sys::accent(light)), data, shown: Data::shown(), games,
            filter: "all".into(), focus: 0, scroll: 0.0, follow: false, columns: 1, images: HashMap::new(),
            tiles: vec![], chips: vec![], max_scroll: 0.0, download, previous, panel: None, rows: vec![], hints: vec![], start: Instant::now(), wall: Default::default(), animated: None,
            gif: None, online: vec![], online_at: 0, online_note: String::new(), preview: None,
        };
        LIB.with(|l| *l.borrow_mut() = Some(library));
        // ~30 fotogrammi al secondo, e solo se c'è qualcosa da animare
        SetTimer(hwnd, TIMER_FX, 33, None);
        let _ = ShowWindow(hwnd, SW_SHOW);
        sys::claim_front(hwnd);
        SetTimer(crate::MAIN.get(), crate::TIMER_FRONT, 300, None);
    }
    refresh();
}

pub fn close(restore_focus: bool) {
    let Some(l) = LIB.with(|l| l.try_borrow_mut().ok().and_then(|mut l| l.take())) else { return };
    TOUCH.with(|t| t.replace(None));
    follow_typing(false);
    let (hwnd, previous) = (l.hwnd, l.previous);
    drop(l);
    unsafe {
        if restore_focus && GetForegroundWindow() == hwnd {
            let _ = SetForegroundWindow(previous);
        }
        sys::mark_fullscreen(hwnd, false);
        let _ = DestroyWindow(hwnd);
    }
    crate::library_closed();
}

/// Vero se ci sono ricerche o scaricamenti in corso.
pub fn working() -> bool {
    SCANNING.load(Ordering::SeqCst) || FETCHING.load(Ordering::SeqCst)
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
    let wide = l.data.look.shape == data::WIDE;
    let missing: Vec<Game> = l.games.iter().filter(|g| covers::local(g, &l.data, wide).is_none()).cloned().collect();
    if missing.is_empty() || FETCHING.swap(true, Ordering::SeqCst) {
        return;
    }
    let main = crate::MAIN.get().0 as isize;
    std::thread::spawn(move || {
        let dir = data::dir().join("covers");
        for g in missing {
            let miss = dir.join(covers::safe(&g.id) + if wide { ".wide-miss" } else { ".miss" });
            let recent = std::fs::metadata(&miss).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() < 3 * 86_400));
            if recent {
                continue;
            }
            if covers::fetch(&g, wide) {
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
                } else if hidden || self.data.off.contains(&g.source) {
                    false
                } else if self.filter == FAVORITES {
                    self.data.favorites.contains(&g.id)
                } else if let Some(cat) = self.filter.strip_prefix(CATEGORY) {
                    self.data.cats.iter().any(|c| c.0 == cat && c.1.contains(&g.id))
                } else {
                    self.filter == "all" || self.filter == g.source
                }
            })
            .collect()
    }

    /// Voci della barra: solo gli store che hanno almeno un gioco.
    fn filters(&self) -> Vec<(String, String)> {
        let mut out = vec![("all".to_string(), "Tutti".to_string())];
        if !self.data.favorites.is_empty() {
            out.push((FAVORITES.to_string(), "Preferiti".to_string()));
        }
        for (name, games) in &self.data.cats {
            if !games.is_empty() {
                out.push((format!("{CATEGORY}{name}"), name.clone()));
            }
        }
        for (id, name) in scan::SOURCES {
            if !self.data.off.contains(id) && self.games.iter().any(|g| g.source == id && !self.data.hidden.contains(&g.id)) {
                out.push((id.to_string(), name.to_string()));
            }
        }
        if self.games.iter().any(|g| self.data.hidden.contains(&g.id)) {
            out.push((HIDDEN.to_string(), "Nascosti".to_string()));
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

    fn selected(&self) -> Option<usize> {
        self.visible().get(self.focus).copied()
    }

    fn save(&mut self) {
        self.data.save(&self.shown);
    }

    /// Dopo una modifica: riordina e tiene il fuoco sullo stesso gioco.
    fn changed(&mut self, id: &str) {
        self.save();
        self.data.arrange(&mut self.games);
        if self.visible().is_empty() {
            self.set_filter("all".into());
        }
        let list = self.visible();
        match list.iter().position(|&i| self.games[i].id == id) {
            Some(n) => self.focus = n,
            None => self.focus = self.focus.min(list.len().saturating_sub(1)),
        }
        self.follow = true;
    }
}

/// Un passo dell'animazione: invalida solo la copertina scelta.
fn tick(hwnd: HWND) {
    let Some(Some(r)) = with(|l| l.animated) else { return };
    let k = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
    let area = RECT {
        left: ((r.x - 2.0) * k).floor() as i32,
        top: ((r.y - 2.0) * k).floor() as i32,
        right: ((r.x + r.w + 2.0) * k).ceil() as i32,
        bottom: ((r.y + r.h + 2.0) * k).ceil() as i32,
    };
    unsafe {
        let _ = InvalidateRect(hwnd, Some(&area), false);
    }
}

/// Finestra di Windows per scegliere un file.
pub fn pick_file(owner: HWND, filter: &str) -> Option<String> {
    let filter: Vec<u16> = filter.encode_utf16().chain([0, 0]).collect();
    let filter: Vec<u16> = filter.into_iter().map(|c| if c == b'|' as u16 { 0 } else { c }).collect();
    let mut buf = [0u16; 1024];
    let mut o = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        ..Default::default()
    };
    MODAL.store(true, Ordering::SeqCst);
    let ok = unsafe { GetOpenFileNameW(&mut o) }.as_bool();
    MODAL.store(false, Ordering::SeqCst);
    unsafe {
        let _ = SetForegroundWindow(owner);
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(0);
    (ok && end > 0).then(|| String::from_utf16_lossy(&buf[..end]))
}

/// Copia l'immagine scelta fra le copertine di Goshell.
fn set_cover(id: &str, file: Option<&str>) -> bool {
    let dir = data::dir().join("covers");
    let name = covers::safe(id);
    // il formato orizzontale ha copertine sue
    let wide = with(|l| l.data.look.shape == data::WIDE).unwrap_or(false);
    let kind = if wide { "wide" } else { "custom" };
    for e in [format!("{kind}.png"), format!("{kind}.jpg")] {
        let _ = std::fs::remove_file(dir.join(format!("{name}.{e}")));
    }
    let Some(file) = file else { return true };
    let e = if file.to_lowercase().ends_with(".png") { format!("{kind}.png") } else { format!("{kind}.jpg") };
    let _ = std::fs::create_dir_all(&dir);
    std::fs::copy(file, dir.join(format!("{name}.{e}"))).is_ok()
}

/// L'immagine di sfondo è stata cambiata dal menu.
pub fn wallpaper_changed() {
    with(|l| {
        l.wall.clear();
        l.data.look.background = crate::wallpaper::IMAGE;
    });
    redraw();
}

fn pick_wallpaper() {
    let Some(file) = window().and_then(|w| pick_file(w, "Immagini|*.jpg;*.jpeg;*.png")) else { return };
    if crate::wallpaper::choose(&file) {
        with(|l| {
            l.wall.clear();
            l.data.look.background = crate::wallpaper::IMAGE;
            save_background(l);
        });
    }
}

fn save_background(l: &Library) {
    crate::settings::Settings::load().set("bg", l.data.look.background);
}

fn add_game() {
    let Some(path) = window().and_then(|w| pick_file(w, "Programmi e collegamenti|*.exe;*.lnk;*.bat;*.url")) else { return };
    with(|l| {
        let name = Path::new(&path).file_stem().map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned());
        let id = format!("manual:{:x}", data::ticks());
        let work_dir = Path::new(&path).parent().map(|p| p.display().to_string()).unwrap_or_default();
        let game = Game { id: id.clone(), name, source: "manual".into(), kind: "exe".into(), target: path.clone(), work_dir, ..Default::default() };
        l.data.own_manual.push(game.clone());
        l.data.manual.push(game);
        l.set_filter("all".into());
        l.changed(&id);
    });
}

/// Esegue la voce scelta nel pannello.
fn act(a: Act) {
    let Some(id) = with(|l| l.panel.as_ref().map(|p| p.game.clone())).flatten() else { return };
    match a {
        Act::Close => {
            with(|l| l.panel = None);
        }
        Act::Play => {
            let n = with(|l| {
                l.panel = None;
                l.focus
            });
            if let Some(n) = n {
                return launch(n);
            }
        }
        Act::Cover => {
            if let Some(file) = window().and_then(|w| pick_file(w, "Immagini|*.jpg;*.jpeg;*.png")) {
                let ok = set_cover(&id, Some(&file));
                with(|l| {
                    l.images.clear();
                    if ok {
                        l.panel = None;
                    }
                });
            }
        }
        Act::CoverReset => {
            set_cover(&id, None);
            with(|l| {
                l.images.clear();
                l.panel = None;
                fetch_covers(l);
            });
        }
        Act::Wallpaper => pick_wallpaper(),
        Act::Gif => {
            let has = with(|l| l.data.gif(&id, l.data.look.shape).is_some()).unwrap_or(false);
            let file = if has { None } else { window().and_then(|w| pick_file(w, "GIF animate|*.gif")) };
            if has || file.is_some() {
                with(|l| {
                    l.data.gifs.insert(id.clone(), file.unwrap_or_default());
                    l.gif = None;
                    l.save();
                });
            }
        }
        Act::Online => search_online(&id),
        Act::OnlineUse => use_online(&id),
        Act::EditFile => {
            if let Some(file) = window().and_then(|w| pick_file(w, "Programmi e collegamenti|*.exe;*.lnk;*.bat;*.url")) {
                with(|l| edit_game(l, &id, |g| {
                    g.work_dir = Path::new(&file).parent().map(|p| p.display().to_string()).unwrap_or_default();
                    g.target = file;
                    g.kind = "exe".into();
                }));
            }
        }
        Act::Backup => {
            with(|l| l.panel = None);
            backup();
        }
        Act::Restore => {
            with(|l| l.panel = None);
            restore();
        }
        Act::Add => {
            with(|l| l.panel = None);
            add_game();
        }
        Act::Refresh => {
            with(|l| l.panel = None);
            refresh();
        }
        Act::Keyboard => keyboard::show(),
        other => {
            with(|l| apply(l, other, &id));
        }
    }
    redraw();
}

/// Voci del pannello che cambiano solo i dati.
fn apply(l: &mut Library, a: Act, id: &str) {
    let name = l.games.iter().find(|g| g.id == id).map(|g| g.name.clone()).unwrap_or_default();
    match a {
        Act::Favorite => {
            if !l.data.favorites.remove(id) {
                l.data.favorites.insert(id.into());
            }
            l.changed(id);
        }
        Act::Hide => {
            if l.data.hidden.remove(id) {
                l.shown.insert(id.into());
            } else {
                l.shown.remove(id);
                l.data.hidden.insert(id.into());
            }
            l.panel = None;
            l.changed(id);
        }
        Act::Remove => {
            l.data.removed.insert(id.into());
            l.data.own_manual.retain(|g| g.id != id);
            l.data.manual.retain(|g| g.id != id);
            l.games.retain(|g| g.id != id);
            l.panel = None;
            l.changed(id);
        }
        Act::Rename => l.panel = Some(Panel::text(id, panel::Purpose::Rename, &name)),
        Act::Categories => l.panel = Some(Panel::new(panel::Page::Categories, id)),
        Act::Category(i) => {
            if let Some(c) = l.data.cats.get_mut(i) {
                if !c.1.remove(id) {
                    c.1.insert(id.into());
                }
            }
            l.changed(id);
        }
        Act::NewCategory => l.panel = Some(Panel::text(id, panel::Purpose::Category, "")),
        Act::DeleteCategories => {
            l.data.cats.retain(|c| !c.1.is_empty());
            l.changed(id);
        }
        Act::Confirm => {
            let Some(p) = l.panel.take() else { return };
            let text = p.buffer.trim().to_string();
            match p.page {
                panel::Page::Text(panel::Purpose::Rename) if !text.is_empty() => {
                    l.data.own_titles.insert(id.into(), text.clone());
                    l.data.titles.insert(id.into(), text.clone());
                    l.changed(id);
                }
                panel::Page::Text(panel::Purpose::Category) => {
                    if !text.is_empty() {
                        match l.data.cats.iter().position(|c| c.0 == text) {
                            Some(i) => {
                                l.data.cats[i].1.insert(id.into());
                            }
                            None => l.data.cats.push((text, [id.to_string()].into())),
                        }
                        l.changed(id);
                    }
                    l.panel = Some(Panel::new(panel::Page::Categories, id));
                }
                panel::Page::Text(panel::Purpose::Target) if !text.is_empty() => {
                    edit_game(l, id, |g| {
                        g.kind = if text.contains("://") { "uri".into() } else { "exe".into() };
                        g.target = text;
                    });
                }
                panel::Page::Text(panel::Purpose::Args) => edit_game(l, id, |g| g.args = text),
                panel::Page::Text(panel::Purpose::Url) if text.contains(':') => {
                    let new = format!("manual:{:x}", data::ticks());
                    let name = text.split("://").last().unwrap_or(&text).trim_end_matches('/').to_string();
                    let game = Game { id: new.clone(), name, source: "manual".into(), kind: "uri".into(), target: text, ..Default::default() };
                    l.data.own_manual.push(game.clone());
                    l.data.manual.push(game.clone());
                    l.games.push(game);
                    l.set_filter("all".into());
                    l.changed(&new);
                }
                panel::Page::Text(panel::Purpose::Key) if !text.is_empty() => {
                    crate::settings::Settings::load().set("sgdb", text);
                }
                _ => {}
            }
        }
        Act::Sort => {
            l.data.alpha = !l.data.alpha;
            l.changed(id);
        }
        Act::Size | Act::Shape | Act::Effect | Act::Background | Act::Titles | Act::Badge => change_look(l, a, 1),
        Act::GameEffect => {
            panel::cycle_game(&mut l.data, id, 1);
            l.save();
        }
        Act::Sources => l.panel = Some(Panel::new(panel::Page::Sources, id)),
        Act::Level | Act::Flip | Act::Fire | Act::Smoke => {
            panel::cycle_opt(&mut l.data, id, a, 1);
            l.save();
        }
        Act::Edit => l.panel = Some(Panel::new(panel::Page::Edit, id)),
        Act::EditTarget | Act::EditArgs => {
            let g = l.games.iter().find(|g| g.id == id);
            let (purpose, now) = if a == Act::EditTarget {
                (panel::Purpose::Target, g.map(|g| g.target.clone()))
            } else {
                (panel::Purpose::Args, g.map(|g| g.args.clone()))
            };
            l.panel = Some(Panel::text(id, purpose, &now.unwrap_or_default()));
        }
        Act::AddUrl => l.panel = Some(Panel::text(id, panel::Purpose::Url, "")),
        Act::Key => l.panel = Some(Panel::text(id, panel::Purpose::Key, "")),
        Act::Source(i) => {
            if let Some((source, _)) = scan::SOURCES.get(i) {
                if !l.data.off.remove(*source) {
                    l.data.off.insert(source.to_string());
                }
                // il filtro scelto potrebbe non esistere più
                l.filter = "all".into();
                l.changed(id);
            }
        }
        _ => {}
    }
}

fn change_look(l: &mut Library, a: Act, step: i32) {
    panel::cycle(&mut l.data.look, a, step);
    save_background(l);
    // cambiando effetto o scritte le copertine in memoria restano buone
    if matches!(a, Act::Size | Act::Shape) {
        l.images.clear();
        l.follow = true;
        fetch_covers(l);
    }
    l.save();
}

/// Salva le modifiche a un gioco aggiunto a mano.
fn edit_game(l: &mut Library, id: &str, change: impl FnOnce(&mut Game)) {
    let Some(g) = l.games.iter_mut().find(|g| g.id == id) else { return };
    change(g);
    let g = g.clone();
    for list in [&mut l.data.own_manual, &mut l.data.manual] {
        list.retain(|x| x.id != g.id);
        list.push(g.clone());
    }
    l.panel = Some(Panel::new(panel::Page::Edit, id));
    l.save();
}

/// La chiave scritta qui, altrimenti quella di GameShelf.
fn sgdb_key(l: &Library) -> String {
    let own = crate::settings::Settings::load().get("sgdb").map(str::to_string);
    own.unwrap_or_else(|| l.data.gameshelf_key.clone())
}

type Found = (String, Result<Vec<sgdb::Choice>, String>);

fn search_online(id: &str) {
    let job = with(|l| {
        let key = sgdb_key(l);
        if key.is_empty() {
            l.panel = Some(Panel::text(id, panel::Purpose::Key, ""));
            return None;
        }
        let g = l.games.iter().find(|g| g.id == id)?.clone();
        l.panel = Some(Panel::new(panel::Page::Online, id));
        l.online.clear();
        l.online_at = 0;
        l.online_note = "Cerco…".into();
        Some((key, g, l.data.look.shape))
    })
    .flatten();
    let Some((key, g, shape)) = job else { return };
    let main = crate::MAIN.get().0 as isize;
    std::thread::spawn(move || {
        let found: *mut Found = Box::into_raw(Box::new((g.id.clone(), sgdb::search(&key, &g, shape))));
        if !post(main, WM_ONLINE, found as isize) {
            drop(unsafe { Box::from_raw(found) });
        }
    });
}

pub fn online_found(value: isize) {
    let (id, result) = *unsafe { Box::from_raw(value as *mut Found) };
    with(|l| {
        if !l.panel.as_ref().is_some_and(|p| p.page == panel::Page::Online && p.game == id) {
            return;
        }
        match result {
            Ok(list) => {
                l.online_note = if list.is_empty() { "Nessuna copertina trovata".into() } else { String::new() };
                l.online = list;
                preview(l);
            }
            Err(e) => l.online_note = e,
        }
    });
    redraw();
}

fn preview_file(url: &str) -> std::path::PathBuf {
    let name: String = url.rsplit('/').next().unwrap_or("").chars().filter(char::is_ascii_alphanumeric).collect();
    data::dir().join("previews").join(name + ".img")
}

/// Scarica in secondo piano l'anteprima mostrata, se manca.
fn preview(l: &Library) {
    let Some((_, thumb)) = l.online.get(l.online_at).cloned() else { return };
    let file = preview_file(&thumb);
    if file.is_file() {
        return;
    }
    let main = crate::MAIN.get().0 as isize;
    std::thread::spawn(move || {
        if let Ok((200, body)) = crate::update::get_max(&thumb, 8 << 20) {
            let _ = std::fs::create_dir_all(data::dir().join("previews"));
            if std::fs::write(file, body).is_ok() {
                post(main, WM_COVERS, 0);
            }
        }
    });
}

/// Scarica la copertina scelta e la mette al posto di quella attuale.
fn use_online(id: &str) {
    let Some(Some(url)) = with(|l| l.online.get(l.online_at).map(|c| c.0.clone())) else { return };
    with(|l| l.online_note = "Scarico…".into());
    let done = crate::update::get_max(&url, 20 << 20).ok().filter(|r| r.0 == 200).is_some_and(|(_, body)| {
        let file = data::dir().join("covers").join(if url.ends_with(".png") { "online.png" } else { "online.jpg" });
        let _ = std::fs::create_dir_all(data::dir().join("covers"));
        let ok = std::fs::write(&file, body).is_ok() && set_cover(id, file.to_str());
        let _ = std::fs::remove_file(file);
        ok
    });
    let _ = std::fs::remove_dir_all(data::dir().join("previews"));
    with(|l| {
        if done {
            l.images.clear();
            l.panel = None;
        } else {
            l.online_note = "Scaricamento non riuscito".into();
        }
    });
}

/// Finestra di Windows per scegliere dove salvare.
fn save_file(owner: HWND, name: &str) -> Option<String> {
    let filter: Vec<u16> = "Backup Goshell\0*.json\0\0".encode_utf16().collect();
    let mut buf = [0u16; 1024];
    for (i, c) in name.encode_utf16().enumerate() {
        buf[i] = c;
    }
    let mut o = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrDefExt: w!("json"),
        Flags: OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR | OFN_EXPLORER,
        ..Default::default()
    };
    MODAL.store(true, Ordering::SeqCst);
    let ok = unsafe { GetSaveFileNameW(&mut o) }.as_bool();
    MODAL.store(false, Ordering::SeqCst);
    let end = buf.iter().position(|&c| c == 0).unwrap_or(0);
    (ok && end > 0).then(|| String::from_utf16_lossy(&buf[..end]))
}

/// Cartella delle copertine che accompagna un backup.
fn backup_covers(file: &Path) -> std::path::PathBuf {
    let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    file.with_file_name(stem + "_copertine")
}

/// Copia le copertine scelte a mano (non quelle scaricate, che tornano da sole).
fn copy_covers(from: &Path, to: &Path) {
    let _ = std::fs::create_dir_all(to);
    for e in std::fs::read_dir(from).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if [".custom.png", ".custom.jpg", ".wide.png", ".wide.jpg"].iter().any(|s| name.ends_with(s)) {
            let _ = std::fs::copy(e.path(), to.join(name));
        }
    }
}

fn backup() {
    with(|l| l.save());
    let Some(file) = window().and_then(|w| save_file(w, "goshell-backup.json")) else { return };
    if std::fs::copy(data::dir().join("user.json"), &file).is_ok() {
        copy_covers(&data::dir().join("covers"), &backup_covers(Path::new(&file)));
    }
}

fn restore() {
    let Some(file) = window().and_then(|w| pick_file(w, "Backup Goshell|*.json")) else { return };
    // solo un file che somiglia a un backup
    if !scan::json(Path::new(&file)).is_some_and(|v| v["look"].is_object()) {
        return;
    }
    if std::fs::copy(&file, data::dir().join("user.json")).is_err() {
        return;
    }
    copy_covers(&backup_covers(Path::new(&file)), &data::dir().join("covers"));
    with(|l| {
        let background = l.data.look.background;
        l.data = Data::load();
        l.data.look.background = background;
        l.shown = Data::shown();
        l.games = data::load_cache();
        l.data.arrange(&mut l.games);
        l.images.clear();
        l.set_filter("all".into());
    });
}

/// Testo copiato negli appunti.
fn clipboard(owner: HWND) -> Option<String> {
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    unsafe {
        OpenClipboard(owner).ok()?;
        let text = GetClipboardData(13 /* CF_UNICODETEXT */).ok().and_then(|h| {
            let h = HGLOBAL(h.0);
            let p = GlobalLock(h) as *const u16;
            if p.is_null() {
                return None;
            }
            let all = std::slice::from_raw_parts(p, GlobalSize(h) / 2);
            let text = String::from_utf16_lossy(&all[..all.iter().position(|&c| c == 0).unwrap_or(all.len())]);
            let _ = GlobalUnlock(h);
            Some(text)
        });
        let _ = CloseClipboard();
        text
    }
}

/// Righe del pannello aperto.
fn rows(l: &Library) -> Vec<panel::Row> {
    let Some(p) = &l.panel else { return vec![] };
    let game = l.games.iter().find(|g| g.id == p.game);
    panel::rows(p, &l.data, game)
}

/// Comandi mentre è aperto un pannello.
fn panel_nav(n: Nav) {
    let action = with(|l| {
        let list = rows(l);
        let count = list.len().max(1);
        let look_key = |a: Act| matches!(a, Act::Size | Act::Shape | Act::Effect | Act::Background | Act::Badge);
        let p = l.panel.as_mut()?;
        match n {
            Nav::Up => p.focus = (p.focus + count - 1) % count,
            Nav::Down => p.focus = (p.focus + 1) % count,
            Nav::Left | Nav::Right => {
                let a = list.get(p.focus)?.2;
                let step = if matches!(n, Nav::Left) { -1 } else { 1 };
                if look_key(a) {
                    change_look(l, a, step);
                } else if matches!(a, Act::Level | Act::Flip | Act::Fire | Act::Smoke) {
                    let id = p.game.clone();
                    panel::cycle_opt(&mut l.data, &id, a, step);
                    l.save();
                } else if p.page == panel::Page::Online && !l.online.is_empty() {
                    l.online_at = (l.online_at as i32 + step).rem_euclid(l.online.len() as i32) as usize;
                    preview(l);
                } else if a == Act::GameEffect {
                    let id = p.game.clone();
                    panel::cycle_game(&mut l.data, &id, step);
                    l.save();
                }
            }
            Nav::Ok => return list.get(p.focus).map(|r| r.2),
            Nav::Back | Nav::Edit | Nav::Options => {
                l.panel = match p.page {
                    panel::Page::Categories | panel::Page::Text(panel::Purpose::Rename) => Some(Panel::new(panel::Page::Game, &p.game)),
                    panel::Page::Text(panel::Purpose::Category) => Some(Panel::new(panel::Page::Categories, &p.game)),
                    panel::Page::Sources => Some(Panel::new(panel::Page::Options, &p.game)),
                    panel::Page::Edit | panel::Page::Online => Some(Panel::new(panel::Page::Game, &p.game)),
                    panel::Page::Text(panel::Purpose::Target | panel::Purpose::Args) => Some(Panel::new(panel::Page::Edit, &p.game)),
                    _ => None,
                };
            }
            _ => {}
        }
        None
    })
    .flatten();
    match action {
        Some(a) => act(a),
        None => redraw(),
    }
}

/// Apre il menu del gioco selezionato, o le opzioni.
fn open_panel(page: panel::Page) {
    with(|l| {
        let id = l.selected().map(|i| l.games[i].id.clone());
        match (page, id) {
            (panel::Page::Options, id) => l.panel = Some(Panel::new(page, &id.unwrap_or_default())),
            (_, Some(id)) => l.panel = Some(Panel::new(page, &id)),
            _ => {}
        }
    });
    redraw();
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
    if with(|l| l.panel.is_some()).unwrap_or(false) {
        return panel_nav(n);
    }
    if matches!(n, Nav::Edit) {
        return open_panel(panel::Page::Game);
    }
    if matches!(n, Nav::Options) {
        return open_panel(panel::Page::Options);
    }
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
    let look = l.data.look;
    let wide = look.shape == data::WIDE;
    let base = data::SIZES[look.size].1 * if wide { 1.6 } else { 1.0 };
    let columns = (((width - 2.0 * margin + GAP) / (base + GAP)).floor() as usize).max(1);
    let tw = (width - 2.0 * margin - GAP * (columns - 1) as f32) / columns as f32;
    let th = tw * data::SHAPES[look.shape].1;
    // con i titoli ogni riga è un po' più alta
    let row = th + GAP + if look.titles { 20.0 } else { 0.0 };
    l.columns = columns;
    let view = height - TOP - BOTTOM;
    let rows = list.len().div_ceil(columns);
    l.max_scroll = (rows as f32 * row + GAP - view).max(0.0);
    if std::mem::take(&mut l.follow) {
        let y = (l.focus / columns) as f32 * row;
        let low = y + row + GAP - view;
        l.scroll = l.scroll.clamp(low, y.max(low));
    }
    l.scroll = l.scroll.clamp(0.0, l.max_scroll);

    let cv = &mut l.canvas;
    let t = &l.theme;
    crate::wallpaper::paint(cv, t, look.background, &mut l.wall, width, height);

    // barra degli store, fra LB e RB
    l.chips.clear();
    let badge = |cv: &mut Canvas, x: f32, s: &str| {
        cv.stroke(Rect::new(x, 26.0, 26.0, 18.0), 4.0, t.stroke, 1.0);
        cv.text(s, Rect::new(x, 26.0, 26.0, 17.0), 10.0, true, Align::Center, t.mut_);
    };
    badge(cv, margin, "LB");
    let mut x = margin + 36.0;
    let room = width - x - margin - 36.0 - 70.0;
    let natural: Vec<f32> = filters.iter().map(|f| 30.0 + f.1.chars().count() as f32 * 7.6).collect();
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
    let time = l.start.elapsed().as_secs_f32();
    l.animated = None;
    for (n, &i) in list.iter().enumerate() {
        let g = &l.games[i];
        let x = margin + (n % columns) as f32 * (tw + GAP);
        let y = TOP + GAP + (n / columns) as f32 * row - l.scroll;
        if y + row < TOP || y > TOP + view {
            continue;
        }
        on_screen.insert(g.id.clone());
        let r = Rect::new(x, y, tw, th);
        let selected = n == l.focus;
        // mentre si sceglie dal menu l'anteprima è subito sulla copertina
        let kind = if selected { fx::EFFECTS[l.data.effects.get(&g.id).copied().unwrap_or(look.effect)].0 } else { "none" };
        if !l.images.contains_key(&g.id) {
            if loads > 0 {
                loads -= 1;
                let b = covers::local(g, &l.data, wide).and_then(|p| cv.image(&p, tw, th));
                l.images.insert(g.id.clone(), b);
            } else {
                more = true;
            }
        }
        if selected && kind == "glow" {
            for k in 1..=4 {
                let d = 3.0 + 3.0 * k as f32;
                let glow = Color(t.ac.0, t.ac.1, t.ac.2, 110 - 24 * k as u8);
                cv.stroke(Rect::new(r.x - d, r.y - d, r.w + 2.0 * d, r.h + 2.0 * d), 10.0 + d, glow, 3.0);
            }
        }
        let gif_path = if selected { l.data.gif(&g.id, look.shape).map(|p| (format!("{}|{p}", g.id), p.to_string())) } else { None };
        if let Some((key, path)) = &gif_path {
            if l.gif.as_ref().is_none_or(|x| &x.0 != key) {
                l.gif = Some((key.clone(), Gif::open(Path::new(path))));
            }
        } else if selected {
            l.gif = None;
        }
        let moving = gif_path.is_some() && l.gif.as_ref().is_some_and(|x| x.1.is_some());
        if selected && (moving || !matches!(kind, "none" | "glow")) {
            l.animated = Some(Rect::new(r.x - 6.0, r.y - 6.0, r.w + 12.0, r.h + 12.0));
        }
        // sotto l'effetto la base va ridipinta ogni volta
        cv.fill(r, 10.0, t.card);
        match l.images.get(&g.id) {
            Some(Some(b)) => cv.picture_moved(b, r, 10.0, fx::zoom(kind, time), fx::sway(kind, time, tw)),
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
        if moving && selected {
            if let Some((_, Some(a))) = l.gif.as_mut() {
                a.advance(time);
                cv.frame(&a.pixels, a.w, a.h, r, 10.0);
            }
        }
        if l.animated.is_some() && selected {
            cv.clip(r);
            fx::paint(cv, kind, r, time, &l.data.opts.get(&g.id).cloned().unwrap_or_default());
            cv.unclip();
        }
        if look.badge > 0 {
            let name = scan::source_name(&g.source);
            let bw = 14.0 + name.chars().count() as f32 * 6.4;
            // 1 e 2 in alto, 3 e 4 in basso; pari a destra
            let bx = if look.badge % 2 == 0 { r.x + r.w - bw - 6.0 } else { r.x + 6.0 };
            let by = if look.badge <= 2 { r.y + 6.0 } else { r.y + r.h - 24.0 };
            // nello stesso angolo della stella, si sposta più sotto
            let by = if look.badge == 1 && l.data.favorites.contains(&g.id) { by + 22.0 } else { by };
            cv.fill(Rect::new(bx, by, bw, 18.0), 9.0, Color(0, 0, 0, 175));
            cv.text(name, Rect::new(bx, by, bw, 17.0), 10.5, true, Align::Center, Color::rgb(255, 255, 255));
        }
        if l.data.favorites.contains(&g.id) {
            cv.disc(r.x + 14.0, r.y + 14.0, 9.0, Color(0, 0, 0, 170));
            cv.text("★", Rect::new(r.x + 4.0, r.y + 4.0, 20.0, 19.0), 12.0, true, Align::Center, Color::rgb(255, 205, 40));
        }
        if look.titles {
            cv.text(&g.name, Rect::new(x, y + th + 6.0, tw, 18.0), 12.0, selected, Align::Center, if selected { t.tx } else { t.mut_ });
        }
        if selected {
            cv.stroke(Rect::new(r.x - 4.0, r.y - 4.0, r.w + 8.0, r.h + 8.0), 13.0, t.ac, 3.0);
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
    l.hints.clear();
    let mut x = width - margin - 370.0;
    for (key, label, n) in [("A", "Gioca", Nav::Ok), ("Y", "Gioco", Nav::Edit), ("≡", "Opzioni", Nav::Options), ("B", "Chiudi", Nav::Back)] {
        cv.stroke(Rect::new(x, foot + 17.0, 19.0, 19.0), 9.5, t.stroke, 1.0);
        cv.text(key, Rect::new(x, foot + 17.0, 19.0, 18.0), 10.5, true, Align::Center, t.tx);
        cv.text(label, Rect::new(x + 24.0, foot, 70.0, BOTTOM), 12.5, false, Align::Left, t.mut_);
        l.hints.push((Rect::new(x - 4.0, foot, 92.0, BOTTOM), n));
        x += 96.0;
    }
    draw_panel(l, width, height);
    more
}

fn draw_panel(l: &mut Library, width: f32, height: f32) {
    l.rows.clear();
    let list = rows(l);
    let Some(p) = &l.panel else { return };
    let title = match p.page {
        panel::Page::Options => "Opzioni libreria".to_string(),
        panel::Page::Categories => "Categorie".to_string(),
        panel::Page::Sources => "Sorgenti".to_string(),
        panel::Page::Text(panel::Purpose::Rename) => "Rinomina".to_string(),
        panel::Page::Text(panel::Purpose::Category) => "Nuova categoria".to_string(),
        panel::Page::Edit => "Avvio del gioco".to_string(),
        panel::Page::Online => match l.online.len() {
            0 => "SteamGridDB".to_string(),
            n => format!("‹  {} di {n}  ›", l.online_at + 1),
        },
        panel::Page::Text(panel::Purpose::Target) => "Programma o indirizzo".to_string(),
        panel::Page::Text(panel::Purpose::Args) => "Argomenti".to_string(),
        panel::Page::Text(panel::Purpose::Url) => "Indirizzo del gioco".to_string(),
        panel::Page::Text(panel::Purpose::Key) => "Chiave SteamGridDB (Ctrl+V incolla)".to_string(),
        panel::Page::Game => l.games.iter().find(|g| g.id == p.game).map(|g| g.name.clone()).unwrap_or_default(),
    };
    let text = matches!(p.page, panel::Page::Text(_));
    let cv = &mut l.canvas;
    let t = &l.theme;
    cv.fill(Rect::new(0.0, 0.0, width, height), 0.0, Color(0, 0, 0, 110));
    let row = 42.0;
    let w = 420.0f32.min(width - 24.0);
    let online = p.page == panel::Page::Online;
    let head = if text { 108.0 } else if online { 56.0 + (height * 0.55).min(380.0) } else { 56.0 };
    let visible = (((height - head - 40.0) / row) as usize).clamp(1, list.len().max(1));
    let h = head + visible as f32 * row + 12.0;
    // sul lato opposto alla copertina scelta, così l'effetto si vede mentre lo si sceglie
    let on_left = l.tiles.iter().any(|tile| tile.1 == l.focus && tile.0.x + tile.0.w / 2.0 < width / 2.0);
    let x = if p.page == panel::Page::Game || p.page == panel::Page::Options {
        if on_left { width - w - 20.0 } else { 20.0 }
    } else {
        (width - w) / 2.0
    };
    // scrivendo sta in alto: sotto c'è la tastiera
    let y = if text { 24.0f32.min((height - h) / 2.0) } else { (height - h) / 2.0 };
    cv.fill(Rect::new(x, y, w, h), 12.0, t.bg);
    cv.stroke(Rect::new(x, y, w, h), 12.0, t.stroke, 1.0);
    cv.text(&title, Rect::new(x + 20.0, y + 12.0, w - 40.0, 32.0), 18.0, true, Align::Left, t.tx);
    if text {
        let field = Rect::new(x + 16.0, y + 54.0, w - 32.0, 42.0);
        cv.fill(field, 6.0, t.ctl);
        cv.fill(Rect::new(field.x, field.y + 40.0, field.w, 2.0), 0.0, t.ac);
        let n = p.buffer.chars().count();
        let tail: String = p.buffer.chars().skip(n.saturating_sub(40)).collect();
        cv.text(&format!("{tail}|"), Rect::new(field.x + 12.0, field.y, field.w - 24.0, field.h), 15.0, false, Align::Left, t.tx);
    }
    if online {
        let area = Rect::new(x + 16.0, y + 50.0, w - 32.0, head - 60.0);
        let ratio = data::SHAPES[l.data.look.shape].1;
        let pw = area.w.min(area.h / ratio);
        let pic = Rect::new(area.x + (area.w - pw) / 2.0, area.y + (area.h - pw * ratio) / 2.0, pw, pw * ratio);
        let file = l.online.get(l.online_at).map(|c| preview_file(&c.1)).filter(|f| f.is_file());
        if let Some(f) = &file {
            if l.preview.as_ref().is_none_or(|p| &p.0 != f) {
                l.preview = cv.image(f, pic.w, pic.h).map(|b| (f.clone(), b));
            }
        }
        match l.preview.as_ref().filter(|p| Some(&p.0) == file.as_ref()) {
            Some((_, b)) => cv.picture(b, pic, 8.0),
            None => {
                let note = if l.online_note.is_empty() { "Carico l'anteprima…" } else { &l.online_note };
                cv.text(note, area, 14.0, false, Align::Center, t.mut_);
            }
        }
    }
    // se le voci non ci stanno, l'elenco segue il fuoco
    let first = (p.focus + 1).saturating_sub(visible);
    for (i, (label, value, _)) in list.iter().enumerate().skip(first).take(visible) {
        let r = Rect::new(x + 10.0, y + head + (i - first) as f32 * row, w - 20.0, row - 4.0);
        let on = i == p.focus;
        cv.fill(r, 6.0, if on { t.ac } else { t.card });
        let color = if on { t.on } else { t.tx };
        cv.text(label, Rect::new(r.x + 14.0, r.y, r.w - 140.0, r.h), 14.0, on, Align::Left, color);
        cv.text(value, Rect::new(r.x + r.w - 150.0, r.y, 136.0, r.h), 13.0, false, Align::Right, if on { t.on } else { t.mut_ });
        l.rows.push((r, i));
    }
}

fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    unsafe { BeginPaint(hwnd, &mut ps) };
    let dirty = ps.rcPaint;
    let k = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
    let more = with(|l| unsafe {
        let size = l.canvas.rt.GetSize();
        l.canvas.rt.BeginDraw();
        let area = Rect::new(dirty.left as f32 / k, dirty.top as f32 / k, (dirty.right - dirty.left) as f32 / k, (dirty.bottom - dirty.top) as f32 / k);
        l.canvas.clip(area);
        let more = draw(l, size.width, size.height);
        l.canvas.unclip();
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
        WM_TIMER => tick(hwnd),
        WM_CHAR => {
            let typed = with(|l| {
                let p = l.panel.as_mut()?;
                if !matches!(p.page, panel::Page::Text(_)) {
                    return None;
                }
                match char::from_u32(wp.0 as u32) {
                    Some('\u{8}') => {
                        p.buffer.pop();
                    }
                    Some('\u{16}') => {
                        let text = clipboard(hwnd).unwrap_or_default();
                        p.buffer.extend(text.trim().chars().filter(|c| !c.is_control()).take(400));
                    }
                    Some(c) if !c.is_control() && p.buffer.chars().count() < 400 => p.buffer.push(c),
                    _ => {}
                }
                Some(())
            })
            .flatten();
            if typed.is_some() {
                redraw();
            }
        }
        WM_KEYDOWN => {
            if with(|l| l.panel.as_ref().is_some_and(|p| matches!(p.page, panel::Page::Text(_)))).unwrap_or(false) {
                match VIRTUAL_KEY(wp.0 as u16) {
                    VK_RETURN => act(Act::Confirm),
                    VK_ESCAPE => panel_nav(Nav::Back),
                    VK_UP => panel_nav(Nav::Up),
                    VK_DOWN => panel_nav(Nav::Down),
                    _ => {}
                }
                return LRESULT(0);
            }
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
                VIRTUAL_KEY(0x4F) => Some(Nav::Options),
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
            PRESSED.with(|p| p.set(Some(Instant::now())));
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
                let long = PRESSED.with(|p| p.take()).is_some_and(|t| t.elapsed().as_millis() > 500);
                if with(|l| l.panel.is_some()).unwrap_or(false) {
                    let a = with(|l| {
                        let i = l.rows.iter().find(|r| r.0.has(x, y)).map(|r| r.1);
                        match i {
                            Some(i) => {
                                if let Some(p) = l.panel.as_mut() {
                                    p.focus = i;
                                }
                                rows(l).get(i).map(|r| r.2)
                            }
                            // un tocco fuori dalle voci chiude, ma non mentre si scrive
                            None => (!l.panel.as_ref().is_some_and(|p| matches!(p.page, panel::Page::Text(_)))).then_some(Act::Close),
                        }
                    })
                    .flatten();
                    if let Some(a) = a {
                        act(a);
                    }
                    return LRESULT(0);
                }
                if let Some(n) = with(|l| l.hints.iter().find(|h| h.0.has(x, y)).map(|h| h.1)).flatten() {
                    nav(n);
                    return LRESULT(0);
                }
                let chip = with(|l| l.chips.iter().find(|c| c.0.has(x, y)).map(|c| c.1.clone())).flatten();
                if let Some(c) = chip {
                    with(|l| l.set_filter(c));
                    redraw();
                } else if y >= TOP {
                    if let Some(n) = with(|l| l.tiles.iter().find(|c| c.0.has(x, y)).map(|c| c.1)).flatten() {
                        // tenendo premuto si apre il menu del gioco
                        if long {
                            with(|l| l.focus = n);
                            open_panel(panel::Page::Game);
                        } else {
                            launch(n);
                        }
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
