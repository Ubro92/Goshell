//! La tendina: quali righe mostra ogni scheda, come si disegnano, dove si tocca.
use crate::draw::{Align, Canvas, Color, Rect};
use crate::icons as ic;

pub type Icon = &'static [&'static str];

#[derive(Clone, Copy, PartialEq)]
pub enum Id {
    None,
    PowerMode,
    Brightness,
    Volume,
    Mute,
    Mic,
    Res,
    Hz,
    Keyboard,
    Screenshot,
    Desktop,
    Tasks,
    Autostart,
    GameBar,
    Combo,
    Update,
    DisplaySettings,
    Quit,
    PickRes(u32, u32),
    PickHz(u32),
    Keep,
    Revert,
    LenovoMode,
    Limit(usize),
    Admin,
    Diag,
    Quick(usize),
    LightOn,
    LightFx,
    LightAccent,
    LightColor,
    LightBri,
    LightSpeed,
    Vibration,
    Touchpad,
    PadSleep,
    ChargeLimit,
    FullFan,
    FanProfile,
    FanEdit,
    FanPoint(usize),
    Library,
    Covers,
    LightVivid,
    LightPulse,
    GyroSide,
    GyroTarget,
    GyroHold,
    GyroSens,
    GyroInvertX,
    GyroInvertY,
    GyroSwap,
    ResQuick,
    SizeOn(usize),
    SleepSet,
    LightMine,
    Map,
    PickBack(usize),
    ResetBack,
    FwSwap,
    Legion,
    Short(usize),
    PickShort(usize),
    MapPage,
    PickPad,
    PickKeys,
    PickFuncs,
    /// Modificatore (indice in `keys::MODS`).
    Mod(usize),
    /// Tasto della tastiera (codice virtuale).
    PickKey(u16),
    OptiGame,
    OptiPick(usize),
    OptiProxy,
    OptiInstall,
    OptiRemove,
    OptiFolder,
    Background,
    Wallpaper,
    Clip,
    Record,
    Notifications,
    Project,
    WinSettings,
    CloseApp,
    GyroQuick(usize),
    Wifi,
    Bluetooth,
    RecordLast,
    RecordShot,
    RecordFolder,
    GyroOn,
    /// Riga della personalizzazione dei tasti rapidi.
    Tile(usize),
    Overlay,
    OvFull,
    OvStyle,
    OvPos,
    OvAlpha,
    RecSource,
    TrayStyle,
    TrayFollow,
    TrayColor,
}

pub enum Kind {
    Header,
    Toggle(bool),
    /// Interruttore con due frecce per spostare la riga.
    Order(bool),
    /// Fino a quattro caselle affiancate, per scegliere un tasto.
    Grid(Vec<(Id, &'static str, bool)>),
    Slider { v: u32, min: u32, max: u32, unit: &'static str },
    Seg { options: Vec<&'static str>, sel: Option<usize> },
    /// Riga premibile con un valore a destra.
    Button(String),
    Info,
    Stats(Vec<(String, &'static str)>),
    /// Grafico della curva della ventola: percentuali a 10, 20 ... 100 °C.
    Curve(Vec<u32>),
    /// (azione, icona, nome, acceso).
    Tiles(Vec<(Id, Icon, &'static str, bool)>),
    Battery { console: Option<(u32, bool)>, left: Option<u8>, right: Option<u8> },
    /// Disegno della Legion Go (fronte o retro); i tasti premuti si accendono.
    PadArt { back: bool, pressed: u32 },
    /// Scelta di più colori: `mask` i presi, `cursor` quello puntato dai tasti.
    Mine { colors: &'static [(u8, u8, u8)], mask: u32, cursor: usize },
    Swatches { colors: &'static [(u8, u8, u8)], sel: usize },
}

pub struct Item {
    pub id: Id,
    pub kind: Kind,
    pub label: String,
    pub desc: String,
    pub icon: Option<Icon>,
}

impl Item {
    pub fn new(id: Id, kind: Kind, label: impl Into<String>) -> Self {
        Item { id, kind, label: label.into(), desc: String::new(), icon: None }
    }
    pub fn header(label: impl Into<String>) -> Self {
        Self::new(Id::None, Kind::Header, label)
    }
    pub fn info(label: impl Into<String>, desc: impl Into<String>) -> Self {
        Self::new(Id::None, Kind::Info, label).desc(desc)
    }
    pub fn icon(mut self, i: Icon) -> Self {
        self.icon = Some(i);
        self
    }
    pub fn desc(mut self, d: impl Into<String>) -> Self {
        self.desc = d.into();
        self
    }
    fn height(&self) -> f32 {
        match self.kind {
            Kind::Header => 32.0,
            Kind::Slider { .. } | Kind::Seg { .. } | Kind::Swatches { .. } | Kind::Mine { .. } => 76.0,
            Kind::PadArt { .. } => 214.0,
            Kind::Stats(_) => 58.0,
            Kind::Curve(_) => 132.0,
            Kind::Tiles(_) => 68.0,
            Kind::Grid(_) => 40.0,
            Kind::Battery { .. } => 138.0,
            _ if !self.desc.is_empty() => 56.0,
            _ => 48.0,
        }
    }
    fn focusable(&self) -> usize {
        match &self.kind {
            Kind::Header | Kind::Info | Kind::Stats(_) | Kind::Curve(_) | Kind::Battery { .. } | Kind::PadArt { .. } => 0,
            Kind::Tiles(t) => t.len(),
            Kind::Grid(g) => g.len(),
            _ => 1,
        }
    }
}

/// Cosa c'è sotto il dito.
#[derive(Clone, Copy, PartialEq)]
pub enum Hit {
    Tab(usize),
    Row { focus: usize, part: Part },
    Edit,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Part {
    Body,
    Seg(usize),
    Slider,
}

#[derive(Default)]
pub struct Layout {
    pub hits: Vec<(Rect, Hit)>,
    /// focus -> (indice riga, indice nella griglia)
    pub focus: Vec<(usize, usize)>,
    pub tracks: Vec<(usize, Rect)>,
    pub max_scroll: f32,
}

pub const TABS: [(Icon, &str); 6] =
    [(ic::HOME, "Home"), (ic::SPEED, "Prestazioni"), (ic::DESKTOP, "Schermo"), (ic::SPARKLE, "OptiScaler"), (ic::GAMES, "Controller"), (ic::SETTINGS, "Sistema")];

pub struct Theme {
    pub bg: Color,
    pub card: Color,
    pub line: Color,
    pub ctl: Color,
    pub tx: Color,
    pub mut_: Color,
    pub stroke: Color,
    pub ac: Color,
    pub on: Color,
}
impl Theme {
    pub fn new(light: bool, (r, g, b): (u8, u8, u8)) -> Self {
        let ac = Color::rgb(r, g, b);
        let lum = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;
        let on = if lum > 140.0 { Color::rgb(0, 24, 40) } else { Color::rgb(255, 255, 255) };
        let c = Color::rgb;
        if light {
            Theme { bg: c(243, 243, 243), card: c(251, 251, 251), line: c(229, 229, 229), ctl: c(234, 234, 234), tx: c(26, 26, 26), mut_: c(96, 96, 96), stroke: c(134, 134, 134), ac, on }
        } else {
            Theme { bg: c(32, 32, 32), card: c(43, 43, 43), line: c(27, 27, 27), ctl: c(56, 56, 56), tx: c(255, 255, 255), mut_: c(170, 170, 170), stroke: c(154, 154, 154), ac, on }
        }
    }
}

pub struct View<'a> {
    pub tab: usize,
    pub title: &'a str,
    pub clock: String,
    pub items: &'a [Item],
    pub focus: usize,
    pub scroll: f32,
    pub edit_button: bool,
    pub message: Option<&'a str>,
    pub background: usize,
}

const M: f32 = 14.0;

pub fn paint(cv: &mut Canvas, t: &Theme, v: &View, wall: &mut crate::wallpaper::Cache, width: f32, height: f32) -> Layout {
    let mut out = Layout::default();
    crate::wallpaper::paint(cv, t, v.background, wall, width, height);

    // schede, fra LB e RB
    let badge = |cv: &mut Canvas, x: f32, s: &str| {
        cv.stroke(Rect::new(x, 20.0, 24.0, 17.0), 4.0, t.stroke, 1.0);
        cv.text(s, Rect::new(x, 20.0, 24.0, 16.0), 10.0, true, Align::Center, t.mut_);
    };
    badge(cv, 10.0, "LB");
    badge(cv, width - 34.0, "RB");
    let tw = (width - 84.0) / TABS.len() as f32;
    for (i, (icon, _)) in TABS.iter().enumerate() {
        let r = Rect::new(42.0 + i as f32 * tw, 8.0, tw, 42.0);
        if i == v.tab {
            cv.fill(r, 6.0, t.card);
            cv.fill(Rect::new(r.x + tw * 0.3, r.y + 39.0, tw * 0.4, 3.0), 1.5, t.ac);
        }
        cv.icon(icon, r.x + tw / 2.0 - 10.0, r.y + 11.0, 20.0, if i == v.tab { t.tx } else { t.mut_ });
        out.hits.push((r, Hit::Tab(i)));
    }
    cv.fill(Rect::new(0.0, 50.0, width, 1.0), 0.0, t.line);

    cv.text(v.title, Rect::new(M + 2.0, 58.0, width - 140.0, 34.0), 20.0, true, Align::Left, t.tx);
    cv.text(&v.clock, Rect::new(width - 130.0, 58.0, 130.0 - M - 2.0, 34.0), 19.0, true, Align::Right, t.tx);

    let footer = if v.edit_button || v.message.is_some() { 52.0 } else { 8.0 };
    let body = Rect::new(0.0, 98.0, width, height - 98.0 - footer);
    cv.clip(body);
    let mut y = body.y - v.scroll;
    let (x, w) = (M, width - 2.0 * M);
    let mut focus = 0usize;
    for (index, it) in v.items.iter().enumerate() {
        let h = it.height();
        let r = Rect::new(x, y, w, h);
        let visible = y + h > body.y && y < body.y + body.h;
        let first = focus;
        for k in 0..it.focusable() {
            out.focus.push((index, k));
            focus += 1;
        }
        let focused = it.focusable() > 0 && v.focus >= first && v.focus < focus;
        let hit = |out: &mut Layout, r: Rect, f: usize, part: Part| {
            // solo la porzione dentro l'area visibile è toccabile
            let top = r.y.max(body.y);
            let bottom = (r.y + r.h).min(body.y + body.h);
            if bottom > top {
                out.hits.push((Rect::new(r.x, top, r.w, bottom - top), Hit::Row { focus: f, part }));
            }
        };
        y += h + 4.0;
        if let Kind::Slider { .. } = it.kind {
            out.tracks.push((first, Rect::new(r.x + 14.0, r.y + 42.0, r.w - 28.0, 24.0)));
        }
        if !visible {
            continue;
        }
        match &it.kind {
            Kind::Header => cv.text(&it.label, Rect::new(x + 2.0, r.y + 8.0, w, 22.0), 13.0, true, Align::Left, t.tx),
            Kind::Curve(c) => {
                cv.fill(r, 6.0, t.card);
                let area = Rect::new(x + 34.0, r.y + 10.0, w - 46.0, h - 32.0);
                for pct in [0u32, 50, 100] {
                    let gy = area.y + area.h * (1.0 - pct as f32 / 100.0);
                    cv.line(area.x, gy, area.x + area.w, gy, t.stroke, 1.0);
                    cv.text(&format!("{pct}%"), Rect::new(x + 2.0, gy - 8.0, 30.0, 16.0), 10.0, false, Align::Right, t.mut_);
                }
                let point = |i: usize, v: u32| (area.x + area.w * i as f32 / 9.0, area.y + area.h * (1.0 - v.min(100) as f32 / 100.0));
                for (i, pair) in c.windows(2).enumerate() {
                    let ((x0, y0), (x1, y1)) = (point(i, pair[0]), point(i + 1, pair[1]));
                    cv.line(x0, y0, x1, y1, t.ac, 2.0);
                }
                for (i, &v) in c.iter().enumerate() {
                    let (px, py) = point(i, v);
                    cv.fill(Rect::new(px - 3.0, py - 3.0, 6.0, 6.0), 3.0, t.ac);
                }
                for (i, deg) in [(0, "10°"), (4, "50°"), (9, "100°")] {
                    let (px, _) = point(i, 0);
                    cv.text(deg, Rect::new(px - 18.0, area.y + area.h + 4.0, 36.0, 16.0), 10.0, false, Align::Center, t.mut_);
                }
            }
            Kind::Stats(s) => {
                let cw = (w - 4.0 * (s.len() as f32 - 1.0)) / s.len() as f32;
                for (i, (value, name)) in s.iter().enumerate() {
                    let c = Rect::new(x + i as f32 * (cw + 4.0), r.y, cw, h);
                    cv.fill(c, 6.0, t.card);
                    cv.text(value, Rect::new(c.x, c.y + 6.0, cw, 28.0), 18.0, true, Align::Center, t.tx);
                    cv.text(name, Rect::new(c.x, c.y + 32.0, cw, 18.0), 11.5, false, Align::Center, t.mut_);
                }
            }
            Kind::Tiles(tiles) => {
                let cw = (w - 18.0) / 4.0;
                let mut col = 0;
                for (i, (id, icon, name, on)) in tiles.iter().enumerate() {
                    if let Id::GyroQuick(n) = *id {
                        let d = Rect::new(x + col as f32 * (cw + 6.0), r.y, 2.0 * cw + 6.0, h);
                        // sensori: 0 sinistro, 1 destro, gyro::TABLET in mezzo
                        if n == 0 {
                            cv.fill(d, 6.0, t.card);
                            let lit = [0, 1, 2].map(|z| tiles.get(i + z).is_some_and(|t| t.3));
                            // zona scelta: 0 sinistra, 1 tablet, 2 destra
                            let focus = (0..3).find(|z| v.focus == first + i + z).map(|z| [0, 2, 1][z]);
                            gyro_art(cv, t, d, lit, focus, name);
                        }
                        // zone del disegno largo 212: sinistro, tablet, destro
                        let (from, width) = [(0.0, 68.0), (68.0, 76.0), (144.0, 68.0)][[0, 2, 1][n.min(2)]];
                        let c = Rect::new(d.x + from * d.w / 212.0, d.y, width * d.w / 212.0, h);
                        hit(&mut out, c, first + i, Part::Body);
                        if n == 1 {
                            col += 2;
                        }
                        continue;
                    }
                    let c = Rect::new(x + col as f32 * (cw + 6.0), r.y, cw, h);
                    col += 1;
                    let ink = if *on { t.on } else { t.tx };
                    cv.fill(c, 6.0, if *on { t.ac } else { t.card });
                    cv.icon(icon, c.x + cw / 2.0 - 10.0, c.y + 13.0, 20.0, ink);
                    cv.text(name, Rect::new(c.x, c.y + 40.0, cw, 20.0), 12.0, false, Align::Center, ink);
                    if v.focus == first + i {
                        cv.stroke(c, 6.0, t.tx, 2.0);
                    }
                    hit(&mut out, c, first + i, Part::Body);
                }
            }
            Kind::Grid(cells) => {
                let cw = (w - 18.0) / 4.0;
                for (i, (_, name, on)) in cells.iter().enumerate() {
                    let c = Rect::new(x + i as f32 * (cw + 6.0), r.y, cw, h);
                    cv.fill(c, 6.0, if *on { t.ac } else { t.card });
                    cv.text(name, c, 13.0, *on, Align::Center, if *on { t.on } else { t.tx });
                    if v.focus == first + i {
                        cv.stroke(c, 6.0, t.tx, 2.0);
                    }
                    hit(&mut out, c, first + i, Part::Body);
                }
            }
            Kind::Battery { console: b, left, right } => {
                cv.fill(r, 6.0, t.card);
                console(cv, t, r, *b, *left, *right);
            }
            Kind::PadArt { back, pressed } => {
                cv.fill(r, 6.0, t.card);
                pad_art(cv, t, r, *back, *pressed);
            }
            Kind::Info => {
                cv.fill(r, 6.0, t.card);
                cv.text(&it.label, Rect::new(x + 12.0, r.y + 7.0, w - 24.0, 22.0), 14.0, false, Align::Left, t.tx);
                cv.text(&it.desc, Rect::new(x + 12.0, r.y + 29.0, w - 24.0, 20.0), 12.0, false, Align::Left, t.mut_);
            }
            _ => {
                cv.fill(r, 6.0, t.card);
                let tall = matches!(it.kind, Kind::Slider { .. } | Kind::Seg { .. } | Kind::Swatches { .. } | Kind::Mine { .. });
                let line = if tall { Rect::new(x, r.y + 4.0, w, 36.0) } else { r };
                let mut tx = x + 12.0;
                if let Some(i) = it.icon {
                    cv.icon(i, tx, line.y + line.h / 2.0 - 10.0, 20.0, t.tx);
                    tx += 32.0;
                }
                let lw = x + w - 90.0 - tx;
                if it.desc.is_empty() {
                    cv.text(&it.label, Rect::new(tx, line.y, lw, line.h), 14.0, false, Align::Left, t.tx);
                } else {
                    cv.text(&it.label, Rect::new(tx, r.y + 7.0, lw, 22.0), 14.0, false, Align::Left, t.tx);
                    cv.text(&it.desc, Rect::new(tx, r.y + 29.0, lw + 30.0, 20.0), 12.0, false, Align::Left, t.mut_);
                }
                hit(&mut out, r, first, Part::Body);
                let right = Rect::new(x + w - 150.0, line.y, 138.0, line.h);
                match &it.kind {
                    Kind::Toggle(on) | Kind::Order(on) => {
                        if matches!(it.kind, Kind::Order(_)) {
                            for (i, arrow) in ["↑", "↓"].iter().enumerate() {
                                let c = Rect::new(x + w - 140.0 + i as f32 * 40.0, r.y + 6.0, 36.0, r.h - 12.0);
                                cv.fill(c, 6.0, t.ctl);
                                cv.text(arrow, c, 11.0, false, Align::Center, t.tx);
                                hit(&mut out, c, first, Part::Seg(i));
                            }
                        }
                        let s = Rect::new(x + w - 52.0, r.y + r.h / 2.0 - 10.0, 40.0, 20.0);
                        if *on {
                            cv.fill(s, 10.0, t.ac);
                            cv.fill(Rect::new(s.x + 24.0, s.y + 4.0, 12.0, 12.0), 6.0, t.on);
                        } else {
                            cv.stroke(s, 10.0, t.stroke, 1.0);
                            cv.fill(Rect::new(s.x + 4.0, s.y + 4.0, 12.0, 12.0), 6.0, t.stroke);
                        }
                    }
                    Kind::Button(value) => cv.text(value, right, 13.0, false, Align::Right, t.mut_),
                    Kind::Slider { v: val, min, max, unit, .. } => {
                        cv.text(&format!("{val}{unit}"), right, 13.0, false, Align::Right, t.ac);
                        let tr = Rect::new(x + 14.0, r.y + 52.0, w - 28.0, 4.0);
                        let kx = tr.x + tr.w * (val.saturating_sub(*min)) as f32 / (max - min).max(1) as f32;
                        cv.fill(tr, 2.0, t.stroke);
                        cv.fill(Rect::new(tr.x, tr.y, kx - tr.x, 4.0), 2.0, t.ac);
                        cv.fill(Rect::new(kx - 10.0, tr.y - 8.0, 20.0, 20.0), 10.0, t.ctl);
                        cv.fill(Rect::new(kx - 6.0, tr.y - 4.0, 12.0, 12.0), 6.0, t.ac);
                        hit(&mut out, Rect::new(x, r.y + 38.0, w, 36.0), first, Part::Slider);
                    }
                    Kind::Seg { options, sel } => {
                        let bar = Rect::new(x + 10.0, r.y + 40.0, w - 20.0, 28.0);
                        cv.fill(bar, 6.0, t.ctl);
                        let ow = (bar.w - 6.0) / options.len() as f32;
                        for (i, o) in options.iter().enumerate() {
                            let c = Rect::new(bar.x + 3.0 + i as f32 * ow, bar.y + 3.0, ow, 22.0);
                            let on = *sel == Some(i);
                            if on {
                                cv.fill(c, 4.0, t.ac);
                            }
                            cv.text(o, c, 12.5, on, Align::Center, if on { t.on } else { t.tx });
                            hit(&mut out, c, first, Part::Seg(i));
                        }
                    }
                    Kind::Swatches { colors, sel } => {
                        let ow = (w - 20.0) / colors.len() as f32;
                        for (i, &(r_, g_, b_)) in colors.iter().enumerate() {
                            let c = Rect::new(x + 10.0 + i as f32 * ow, r.y + 40.0, ow, 28.0);
                            let dot = Rect::new(c.x + ow / 2.0 - 11.0, c.y + 3.0, 22.0, 22.0);
                            cv.fill(dot, 11.0, Color::rgb(r_, g_, b_));
                            cv.stroke(dot, 11.0, t.stroke, 1.0);
                            if *sel == i {
                                cv.stroke(Rect::new(dot.x - 3.0, dot.y - 3.0, 28.0, 28.0), 14.0, t.tx, 2.0);
                            }
                            hit(&mut out, c, first, Part::Seg(i));
                        }
                    }
                    Kind::Mine { colors, mask, cursor } => {
                        let ow = (w - 20.0) / colors.len() as f32;
                        for (i, &(r_, g_, b_)) in colors.iter().enumerate() {
                            let c = Rect::new(x + 10.0 + i as f32 * ow, r.y + 40.0, ow, 28.0);
                            let (mx, my) = (c.x + ow / 2.0, c.y + 14.0);
                            if mask & 1 << i != 0 {
                                cv.disc(mx, my, 12.0, Color::rgb(r_, g_, b_));
                                cv.ring(mx, my, 15.0, t.tx, 2.0);
                            } else {
                                cv.disc(mx, my, 7.0, Color::rgb(r_, g_, b_));
                            }
                            if focused && *cursor == i {
                                cv.fill(Rect::new(mx - 6.0, c.y + 31.0, 12.0, 3.0), 1.5, t.ac);
                            }
                            hit(&mut out, c, first, Part::Seg(i));
                        }
                    }
                    _ => {}
                }
            }
        }
        if focused && !matches!(it.kind, Kind::Tiles(_) | Kind::Grid(_)) {
            cv.stroke(r, 6.0, t.tx, 2.0);
        }
    }
    cv.unclip();
    out.max_scroll = (y + v.scroll - body.y - body.h).max(0.0);

    if let Some(m) = v.message {
        let r = Rect::new(M, height - 46.0, width - 2.0 * M, 36.0);
        cv.fill(r, 6.0, t.ctl);
        cv.text(m, r, 12.5, false, Align::Center, t.tx);
    } else if v.edit_button {
        let r = Rect::new(M, height - 46.0, width - 2.0 * M, 36.0);
        cv.fill(r, 6.0, t.card);
        cv.icon(ic::EDIT, r.x + 12.0, r.y + 9.0, 18.0, t.tx);
        cv.text("Personalizza Home", Rect::new(r.x + 40.0, r.y, r.w - 80.0, r.h), 13.0, false, Align::Left, t.tx);
        cv.text("Y", Rect::new(r.x + r.w - 34.0, r.y, 22.0, r.h), 12.0, true, Align::Center, t.mut_);
        out.hits.push((r, Hit::Edit));
    }
    out
}

// Tracciati ripresi dal banco prova (vista 170x92, controller staccati).
const L_PAD: &str = "M22.5 .8C13 1 6 1.8 3.2 3.4C1.2 4.8 .8 7 .8 10V54C.8 58 2.5 60.5 6 62L22.5 68Z";
const R_PAD: &str = "M135 .8C145 1 151.5 1.8 154.5 3.6C156.6 5 157.2 7.5 157.2 10.5V53C157.2 57.5 155.5 60.5 151.5 62.5L135 68Z";
const DPAD: &str = "M13 23.5h3v3h3v3h-3v3h-3v-3h-3v-3h3z";

/// Legion Go di fronte con i controller staccati e le tre cariche sotto.
fn console(cv: &mut Canvas, t: &Theme, r: Rect, battery: Option<(u32, bool)>, left: Option<u8>, right: Option<u8>) {
    const K: f32 = 1.35;
    // vista del banco: viewBox -6 0 170 92
    let (ox, oy) = (r.x + (r.w - 170.0 * K) / 2.0 + 6.0 * K, r.y + 8.0);
    let q = |x: f32, y: f32, w: f32, h: f32| Rect::new(ox + x * K, oy + y * K, w * K, h * K);
    let line = Color(t.tx.0, t.tx.1, t.tx.2, 150);
    let ink = Color(t.tx.0, t.tx.1, t.tx.2, 120);
    let (lx, rx) = (ox - 5.0 * K, ox + 5.0 * K);
    cv.path(L_PAD, lx, oy, K, line, Some(1.4));
    cv.path(R_PAD, rx, oy, K, line, Some(1.4));
    cv.stroke(q(24.0, 0.8, 109.5, 67.2), 2.0, line, 1.4);
    cv.fill(q(28.0, 4.0, 101.5, 60.0), 4.0, Color(0, 0, 0, 60));
    // sinistro: levetta, tastino, croce, due tasti
    cv.ring(lx + 8.5 * K, oy + 15.0 * K, 4.5 * K, line, 1.4);
    cv.path("M15.5 5.5l3.5 3.5", lx, oy, K, ink, Some(2.4));
    cv.path(DPAD, lx, oy, K, ink, None);
    for y in [43.0, 50.0] {
        cv.fill(q(6.5, y, 6.0, 2.4), 1.2 * K, ink);
    }
    // destro: tastino, ABXY, levetta, touchpad
    cv.path("M138.5 8.5l3.5-3.5", rx, oy, K, ink, Some(2.4));
    for (x, y) in [(148.5, 11.0), (144.5, 15.0), (152.5, 15.0), (148.5, 19.0)] {
        cv.disc(rx + x * K, oy + y * K, 1.6 * K, ink);
    }
    cv.ring(rx + 142.0 * K, oy + 29.0 * K, 4.5 * K, line, 1.4);
    cv.stroke(Rect::new(rx + 137.0 * K, oy + 38.5 * K, 15.5 * K, 14.0 * K), 1.5, line, 1.4);
    let pct = |v: Option<u8>| v.map_or("—".into(), |v| format!("{v}%"));
    let mid = match battery {
        Some((p, true)) => format!("{p}% ⚡"),
        Some((p, false)) => format!("{p}%"),
        None => "—".into(),
    };
    for (x, text) in [(6.0, pct(left)), (78.7, mid), (152.0, pct(right))] {
        cv.text(&text, Rect::new(ox + x * K - 35.0, oy + 75.0 * K, 70.0, 18.0), 13.0, true, Align::Center, t.tx);
    }
}

// Tasto del giroscopio: stessi controller di `console`, vista 212x68.
const TILE_DPAD: &str = "M13 27h3.6v3.6h3.6v3.8h-3.6v3.6h-3.6v-3.6h-3.6v-3.8h3.6z";

/// Legion Go divisa in tre: il sensore acceso è pieno, gli altri a contorno.
fn gyro_art(cv: &mut Canvas, t: &Theme, r: Rect, on: [bool; 3], focus: Option<usize>, label: &str) {
    let u = r.w / 212.0;
    let k = 0.59 * u;
    let oy = r.y + 8.0 * u;
    let q = |x: f32, y: f32, w: f32, h: f32| Rect::new(r.x + x * u, oy + (y - 8.0) * u, w * u, h * u);
    let off = Color(t.tx.0, t.tx.1, t.tx.2, 120);
    let ink = |lit: bool| if lit { t.on } else { off };
    for (path, ox, lit) in [(L_PAD, 49.5, on[0]), (R_PAD, 69.5, on[2])] {
        let x = r.x + ox * u;
        let picked = focus == Some(if path == L_PAD { 0 } else { 2 });
        // scelta col controller: un alone che segue la sagoma
        if picked {
            cv.path(path, x, oy, k, Color(t.tx.0, t.tx.1, t.tx.2, 60), Some(7.0));
        }
        cv.path(path, x, oy, k, if lit { t.ac } else { off }, if lit { None } else { Some(1.4) });
        if picked {
            cv.path(path, x, oy, k, t.tx, Some(1.8));
        }
        let at = |px: f32, py: f32| (x + px * k, oy + py * k);
        let d = ink(lit);
        if path == L_PAD {
            let (sx, sy) = at(9.0, 15.0);
            cv.ring(sx, sy, 4.5 * k, d, 1.4);
            cv.path(TILE_DPAD, x, oy, k, d, None);
            let (bx, by) = at(14.0, 49.0);
            cv.disc(bx, by, 2.4 * k, d);
        } else {
            for (px, py) in [(146.0, 10.0), (141.0, 15.0), (151.0, 15.0), (146.0, 20.0)] {
                let (dx, dy) = at(px, py);
                cv.disc(dx, dy, 2.4 * k, d);
            }
            let (sx, sy) = at(143.0, 33.0);
            cv.ring(sx, sy, 4.5 * k, d, 1.4);
            let (px, py) = at(138.0, 44.0);
            cv.stroke(Rect::new(px, py, 14.0 * k, 13.0 * k), 1.5, d, 1.2);
        }
    }
    let body = q(72.0, 8.0, 68.0, 40.0);
    if focus == Some(1) {
        cv.stroke(body, 3.0, Color(t.tx.0, t.tx.1, t.tx.2, 60), 7.0);
    }
    if on[1] {
        cv.fill(body, 3.0, t.ac);
    } else {
        cv.stroke(body, 3.0, off, 1.4);
    }
    if focus == Some(1) {
        cv.stroke(body, 3.0, t.tx, 1.8);
    }
    cv.stroke(q(76.0, 12.0, 60.0, 32.0), 1.5, ink(on[1]), 1.0);
    let name = focus.map_or(label.to_string(), |z| format!("{label} · {}", ["sinistro", "tablet", "destro"][z]));
    cv.text(&name, Rect::new(r.x, r.y + r.h - 19.0, r.w, 17.0), 12.0, false, Align::Center, t.tx);
}

const FRONT_L: &str = "M104 3L46 15Q10 24 7 62V262Q10 292 34 302L104 328Z";
const FRONT_R: &str = "M616 3L674 15Q710 24 713 62V262Q710 292 686 302L616 328Z";
const CROSS: &str = "M50 122h20v18h18v20h-18v18h-20v-18h-18v-20h18z";

/// Fronte o retro in grande, con i nomi dei tasti (vista del banco: -30 -14 780 350).
fn pad_art(cv: &mut Canvas, t: &Theme, r: Rect, back: bool, pressed: u32) {
    use crate::input as i;
    let k = (r.w - 16.0) / 780.0;
    let (ox, oy) = (r.x + 8.0 + 30.0 * k, r.y + 8.0 + 14.0 * k);
    let line = t.stroke;
    cv.path(FRONT_L, ox, oy, k, line, Some(1.2));
    cv.path(FRONT_R, ox, oy, k, line, Some(1.2));
    cv.stroke(Rect::new(ox + 110.0 * k, oy + 3.0 * k, 500.0 * k, 326.0 * k), 4.0, line, 1.2);
    let pill = |cv: &mut Canvas, x: f32, y: f32, w: f32, s: &str, hi: bool| {
        let c = Rect::new(ox + x * k - w / 2.0, oy + y * k - 8.0, w, 16.0);
        cv.fill(c, 4.0, if hi { t.ac } else { t.ctl });
        cv.text(s, c, 9.5, true, Align::Center, if hi { t.on } else { t.tx });
    };
    let on = |bit: u32| pressed & bit != 0;
    if back {
        for (x, y, w, s) in [(58.0, 32.0, 30.0, "RT"), (662.0, 32.0, 30.0, "LT"), (44.0, 135.0, 24.0, "M3"), (92.0, 135.0, 24.0, "Y3"), (636.0, 120.0, 26.0, "Y1"), (636.0, 172.0, 26.0, "Y2"), (0.0, 196.0, 24.0, "M1"), (0.0, 232.0, 24.0, "M2")] {
            pill(cv, x, y, w, s, false);
        }
        cv.text("retro", Rect::new(r.x, r.y + r.h / 2.0 - 10.0, r.w, 20.0), 11.0, false, Align::Center, t.mut_);
    } else {
        cv.stroke(Rect::new(ox + 132.0 * k, oy + 24.0 * k, 456.0 * k, 284.0 * k), 3.0, line, 0.8);
        pill(cv, 34.0, 0.0, 26.0, "LB", on(i::LB));
        pill(cv, 686.0, 0.0, 26.0, "RB", on(i::RB));
        pill(cv, 68.0, 36.0, 52.0, "Legion L", on(i::LEGION_L));
        pill(cv, 652.0, 36.0, 52.0, "Legion R", on(i::LEGION_R));
        cv.ring(ox + 50.0 * k, oy + 88.0 * k, 22.0 * k, line, 1.4);
        cv.path(CROSS, ox, oy, k, t.ctl, None);
        pill(cv, 60.0, 214.0, 40.0, "Menu", on(i::MENU));
        pill(cv, 60.0, 252.0, 40.0, "Vista", on(i::VIEW));
        for (x, y, s, bit) in [(668.0, 66.0, "Y", i::Y), (646.0, 90.0, "X", i::X), (690.0, 90.0, "B", i::B), (668.0, 114.0, "A", i::A)] {
            let (cx, cy) = (ox + x * k, oy + y * k);
            cv.disc(cx, cy, 6.5, if on(bit) { t.ac } else { t.ctl });
            cv.text(s, Rect::new(cx - 7.0, cy - 7.0, 14.0, 14.0), 9.0, true, Align::Center, if on(bit) { t.on } else { t.tx });
        }
        cv.ring(ox + 644.0 * k, oy + 164.0 * k, 22.0 * k, line, 1.4);
        cv.stroke(Rect::new(ox + 628.0 * k, oy + 200.0 * k, 66.0 * k, 62.0 * k), 2.0, line, 1.2);
    }
}
