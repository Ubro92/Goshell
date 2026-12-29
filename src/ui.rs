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
    Library,
    Covers,
}

pub enum Kind {
    Header,
    Toggle(bool),
    Slider { v: u32, min: u32, max: u32, step: u32, unit: &'static str },
    Seg { options: Vec<&'static str>, sel: Option<usize> },
    /// Riga premibile con un valore a destra.
    Button(String),
    Info,
    Stats(Vec<(String, &'static str)>),
    Tiles(Vec<(Id, Icon, &'static str)>),
    Battery(Option<(u32, bool)>),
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
            Kind::Slider { .. } | Kind::Seg { .. } | Kind::Swatches { .. } => 76.0,
            Kind::Stats(_) => 58.0,
            Kind::Tiles(_) => 68.0,
            Kind::Battery(_) => 118.0,
            _ if !self.desc.is_empty() => 56.0,
            _ => 48.0,
        }
    }
    fn focusable(&self) -> usize {
        match &self.kind {
            Kind::Header | Kind::Info | Kind::Stats(_) | Kind::Battery(_) => 0,
            Kind::Tiles(t) => t.len(),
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

pub const TABS: [(Icon, &str); 5] =
    [(ic::HOME, "Rapide"), (ic::SPEED, "Prestazioni"), (ic::DESKTOP, "Schermo"), (ic::GAMES, "Controller"), (ic::SETTINGS, "Sistema")];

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
}

const M: f32 = 14.0;

pub fn paint(cv: &mut Canvas, t: &Theme, v: &View, width: f32, height: f32) -> Layout {
    let mut out = Layout::default();
    cv.fill(Rect::new(0.0, 0.0, width, height), 0.0, t.bg);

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
                let cw = (w - 6.0 * (tiles.len() as f32 - 1.0)) / tiles.len() as f32;
                for (i, (_, icon, name)) in tiles.iter().enumerate() {
                    let c = Rect::new(x + i as f32 * (cw + 6.0), r.y, cw, h);
                    cv.fill(c, 6.0, t.card);
                    cv.icon(icon, c.x + cw / 2.0 - 10.0, c.y + 13.0, 20.0, t.tx);
                    cv.text(name, Rect::new(c.x, c.y + 40.0, cw, 20.0), 12.0, false, Align::Center, t.tx);
                    if v.focus == first + i {
                        cv.stroke(c, 6.0, t.tx, 2.0);
                    }
                    hit(&mut out, c, first + i, Part::Body);
                }
            }
            Kind::Battery(b) => {
                cv.fill(r, 6.0, t.card);
                console(cv, t, r, *b);
            }
            Kind::Info => {
                cv.fill(r, 6.0, t.card);
                cv.text(&it.label, Rect::new(x + 12.0, r.y + 7.0, w - 24.0, 22.0), 14.0, false, Align::Left, t.tx);
                cv.text(&it.desc, Rect::new(x + 12.0, r.y + 29.0, w - 24.0, 20.0), 12.0, false, Align::Left, t.mut_);
            }
            _ => {
                cv.fill(r, 6.0, t.card);
                let tall = matches!(it.kind, Kind::Slider { .. } | Kind::Seg { .. } | Kind::Swatches { .. });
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
                    Kind::Toggle(on) => {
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
                    _ => {}
                }
            }
        }
        if focused && !matches!(it.kind, Kind::Tiles(_)) {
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
        cv.text("Personalizza Rapide", Rect::new(r.x + 40.0, r.y, r.w - 80.0, r.h), 13.0, false, Align::Left, t.tx);
        cv.text("Y", Rect::new(r.x + r.w - 34.0, r.y, 22.0, r.h), 12.0, true, Align::Center, t.mut_);
        out.hits.push((r, Hit::Edit));
    }
    out
}

/// Legion Go vista di fronte, controller staccati. Le cariche dei controller
/// richiedono il protocollo HID, non ancora implementato.
fn console(cv: &mut Canvas, t: &Theme, r: Rect, battery: Option<(u32, bool)>) {
    let cx = r.x + r.w / 2.0;
    let y = r.y + 10.0;
    let body = Rect::new(cx - 55.0, y, 110.0, 68.0);
    cv.stroke(body, 3.0, t.mut_, 1.3);
    cv.fill(Rect::new(body.x + 5.0, body.y + 5.0, 100.0, 58.0), 3.0, t.ctl);
    let left = Rect::new(body.x - 32.0, y, 24.0, 68.0);
    let right = Rect::new(body.x + body.w + 8.0, y, 24.0, 68.0);
    for side in [left, right] {
        cv.stroke(side, 10.0, t.mut_, 1.3);
    }
    let dot = |cv: &mut Canvas, x: f32, y: f32, d: f32| cv.fill(Rect::new(x - d / 2.0, y - d / 2.0, d, d), d / 2.0, t.mut_);
    // sinistro: levetta, croce, tastini
    cv.stroke(Rect::new(left.x + 7.0, y + 9.0, 10.0, 10.0), 5.0, t.mut_, 1.3);
    cv.fill(Rect::new(left.x + 10.5, y + 27.0, 3.0, 11.0), 0.5, t.mut_);
    cv.fill(Rect::new(left.x + 6.5, y + 31.0, 11.0, 3.0), 0.5, t.mut_);
    cv.fill(Rect::new(left.x + 9.0, y + 47.0, 6.0, 2.4), 1.2, t.mut_);
    cv.fill(Rect::new(left.x + 9.0, y + 54.0, 6.0, 2.4), 1.2, t.mut_);
    // destro: ABXY, levetta, touchpad
    let (ax, ay) = (right.x + 12.0, y + 15.0);
    for (dx, dy) in [(0.0, -5.0), (0.0, 5.0), (-5.0, 0.0), (5.0, 0.0)] {
        dot(cv, ax + dx, ay + dy, 3.6);
    }
    cv.stroke(Rect::new(right.x + 6.0, y + 26.0, 10.0, 10.0), 5.0, t.mut_, 1.3);
    cv.stroke(Rect::new(right.x + 5.0, y + 42.0, 14.0, 14.0), 2.0, t.mut_, 1.3);
    let text = match battery {
        Some((p, true)) => format!("{p}% · in carica"),
        Some((p, false)) => format!("{p}%"),
        None => "Batteria non rilevata".into(),
    };
    cv.text(&text, Rect::new(r.x, y + 76.0, r.w, 24.0), 12.5, true, Align::Center, t.tx);
}
