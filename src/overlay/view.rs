//! Disegno dell'overlay: una riga alta quanto la banda nera di un gioco 16:9,
//! in tre stili, oppure una colonna con i dettagli. Unità del banco prova
//! (600 in altezza). Quello che il sistema non dà non si mostra.
use crate::draw::{Align, Canvas, Color, Rect};
use crate::settings::Settings;
use legion_adlx::Reading;
use legion_fps::Stats;
use legion_overlay::Sample;
use std::collections::VecDeque;
use std::ops::Deref;
use windows::Win32::Graphics::Direct2D::ID2D1RenderTarget;

pub const STYLES: [&str; 3] = ["Barra", "Isole", "Strumenti"];
const LINE: f32 = 30.0;
const COLUMN: f32 = 244.0;
const HISTORY: usize = 60;

const FPS: Color = Color::rgb(255, 255, 255);
const CPU: Color = Color::rgb(96, 205, 255);
const GPU: Color = Color::rgb(199, 155, 255);
const RAM: Color = Color::rgb(255, 196, 107);
const FAN: Color = Color::rgb(142, 224, 122);
const BAT: Color = Color::rgb(255, 138, 138);
const VALUE: Color = Color::rgb(255, 255, 255);
const UNIT: Color = Color::rgb(174, 185, 196);

#[derive(Default, Clone, Copy)]
pub struct Config {
    pub style: usize,
    pub full: bool,
    pub bottom: bool,
    pub right: bool,
    /// Opacità dello sfondo, 0..100.
    pub alpha: u32,
}

impl Config {
    pub fn load(s: &Settings) -> Config {
        let n = |k: &str| s.get(k).and_then(|v| v.parse::<u32>().ok());
        Config {
            style: n("ov_style").map_or(0, |v| (v as usize).min(STYLES.len() - 1)),
            full: s.flag("ov_full", false),
            bottom: s.flag("ov_bottom", false),
            right: s.flag("ov_right", false),
            alpha: n("ov_alpha").map_or(80, |v| v.min(100)),
        }
    }

    /// (x, y, larghezza, altezza) in punti dello schermo `sw`x`sh`.
    pub fn bounds(&self, sw: i32, sh: i32, scale: f32) -> (i32, i32, i32, i32) {
        if self.full {
            let w = ((COLUMN * scale).round() as i32).min(sw);
            (if self.right { sw - w } else { 0 }, 0, w, sh)
        } else {
            let h = (LINE * scale).round() as i32;
            (0, if self.bottom { sh - h } else { 0 }, sw, h)
        }
    }
}

#[derive(Default)]
pub struct Data {
    pub sample: Sample,
    /// FPS del programma in primo piano.
    pub frames: Option<Stats>,
    pub gpu_reading: Reading,
    pub temp: Option<u32>,
    pub fan: Option<u32>,
    pub tdp: Option<u32>,
    /// Indice in `legion_power::MODES`.
    pub mode: Option<usize>,
    pub clock: String,
    cpu: VecDeque<f32>,
    gpu: VecDeque<f32>,
}

impl Data {
    pub fn push(&mut self, sample: Sample) {
        for (list, v) in [(&mut self.cpu, sample.cpu), (&mut self.gpu, sample.gpu)] {
            if let Some(v) = v {
                list.push_back(v);
                if list.len() > HISTORY {
                    list.pop_front();
                }
            }
        }
        self.sample = sample;
    }

    fn gpu_watts(&self) -> Option<f32> {
        self.gpu_reading.power.or(self.gpu_reading.board_power)
    }

    fn power(&self) -> Option<&'static str> {
        legion_power::MODES.get(self.mode?).map(|m| m.0)
    }
}

fn decimal(v: f32) -> String {
    format!("{v:.1}").replace('.', ",")
}

fn duration(minutes: u32) -> String {
    format!("{}:{:02}", minutes / 60, minutes % 60)
}

// ---------- riga compatta ----------

enum Piece {
    Label(&'static str),
    /// (valore, unità)
    Value(String, &'static str),
    /// Un trattino per ogni thread.
    Threads,
    /// Andamento nel tempo: vero per la GPU.
    Trend(bool),
    /// Tempi degli ultimi fotogrammi.
    FrameTimes,
}

struct Group {
    color: Color,
    pieces: Vec<Piece>,
}

fn groups(cfg: &Config, d: &Data) -> Vec<Group> {
    use Piece::*;
    let graphs = cfg.style == 2;
    let s = &d.sample;
    let mut out = vec![];
    let mut add = |color, pieces: Vec<Piece>| {
        // la sola etichetta non dice nulla
        if pieces.iter().any(|p| matches!(p, Value(..))) {
            out.push(Group { color, pieces });
        }
    };

    if let Some(f) = &d.frames {
        let mut p = vec![Label("FPS"), Value(format!("{:.0}", f.generated.map_or(f.fps, |g| g.real)), "")];
        if graphs {
            p.push(FrameTimes);
        }
        if let Some(g) = f.generated {
            p.push(Value(format!("{:.0}", g.shown), "FG"));
        }
        p.push(Value(decimal(f.frame_ms), "ms"));
        p.push(Value(format!("{:.0}", f.low1), "1%"));
        add(FPS, p);
    }

    let mut p = vec![Label("CPU")];
    if graphs && !s.threads.is_empty() {
        p.push(Threads);
    }
    p.extend(s.cpu.map(|v| Value(format!("{v:.0}"), "%")));
    p.extend(d.temp.map(|v| Value(v.to_string(), "°")));
    p.extend(s.ghz.map(|v| Value(decimal(v), "GHz")));
    add(CPU, p);

    let mut p = vec![Label("GPU")];
    if graphs {
        p.push(Trend(true));
    }
    let g = &d.gpu_reading;
    p.extend(s.gpu.map(|v| Value(format!("{v:.0}"), "%")));
    p.extend(g.temperature.map(|v| Value(format!("{v:.0}"), "°")));
    p.extend(g.clock.map(|v| Value(v.to_string(), "MHz")));
    p.extend(d.gpu_watts().map(|v| Value(format!("{v:.0}"), "W")));
    p.extend(s.vram.map(|v| Value(decimal(v), "GB video")));
    add(GPU, p);

    let mut p = vec![Label("RAM")];
    p.extend(s.ram.map(|(used, total)| Value(format!("{}/{total:.0}", decimal(used)), "GB")));
    add(RAM, p);

    let mut p = vec![Label("TDP")];
    match (d.tdp, d.power()) {
        (Some(w), _) => p.push(Value(w.to_string(), "W")),
        (None, Some(m)) => p.push(Value(m.into(), "")),
        _ => {}
    }
    p.extend(d.fan.map(|v| Value(v.to_string(), "rpm")));
    add(FAN, p);

    if let Some(b) = &s.battery {
        let mut p = vec![Label(if b.plugged { "CARICA" } else { "BAT" }), Value(b.percent.to_string(), "%")];
        p.extend(b.watts.map(|w| Value(decimal(w.abs()), "W")));
        p.extend(b.minutes.map(|m| Value(duration(m), "h")));
        add(BAT, p);
    }

    add(UNIT, vec![Value(d.clock.clone(), "")]);
    out
}

/// Misure della riga: si riducono finché tutto ci sta.
#[derive(Clone, Copy)]
struct Sizes {
    value: f32,
    unit: f32,
    gap: f32,
    pad: f32,
}

impl Sizes {
    fn shrunk(k: f32) -> Sizes {
        Sizes { value: 14.0 * k, unit: 10.0 * k, gap: 5.0 * k, pad: 8.0 * k }
    }
}

fn width<T: Deref<Target = ID2D1RenderTarget>>(c: &mut Canvas<T>, d: &Data, p: &Piece, z: Sizes) -> f32 {
    match p {
        Piece::Label(t) => c.measure(t, z.unit + 1.0, true),
        Piece::Value(v, u) => c.measure(v, z.value, true) + if u.is_empty() { 0.0 } else { 1.0 + c.measure(u, z.unit, false) },
        Piece::Threads => d.sample.threads.len() as f32 * 3.0,
        Piece::Trend(_) => 30.0,
        Piece::FrameTimes => 40.0,
    }
}

fn trend<T: Deref<Target = ID2D1RenderTarget>>(c: &Canvas<T>, list: &VecDeque<f32>, r: Rect, color: Color) {
    let step = r.w / (HISTORY - 1) as f32;
    // l'ultimo valore sta al bordo destro
    let start = r.x + r.w - step * list.len().saturating_sub(1) as f32;
    let y = |v: f32| r.y + r.h - v.clamp(0.0, 100.0) / 100.0 * r.h;
    for (i, (a, b)) in list.iter().zip(list.iter().skip(1)).enumerate() {
        let x = start + step * i as f32;
        c.line(x, y(*a), x + step, y(*b), color, 1.2);
    }
}

fn line<T: Deref<Target = ID2D1RenderTarget>>(c: &mut Canvas<T>, cfg: &Config, d: &Data, w: f32) {
    let back = |base: (u8, u8, u8)| Color(base.0, base.1, base.2, (cfg.alpha * 255 / 100) as u8);
    let groups = groups(cfg, d);
    let mut z = Sizes::shrunk(1.0);
    let mut widths: Vec<f32>;
    let mut scale = 1.0;
    loop {
        widths = groups
            .iter()
            .map(|g| g.pieces.iter().map(|p| width(c, d, p, z)).sum::<f32>() + z.gap * g.pieces.len().saturating_sub(1) as f32 + 2.0 * z.pad)
            .collect();
        if widths.iter().sum::<f32>() + 4.0 * groups.len() as f32 <= w || scale < 0.75 {
            break;
        }
        scale -= 0.05;
        z = Sizes::shrunk(scale);
    }
    if cfg.style != 1 {
        c.fill(Rect::new(0.0, 0.0, w, LINE), 0.0, back((9, 11, 15)));
    }
    let space = ((w - widths.iter().sum::<f32>()) / (groups.len() + 1) as f32).max(0.0);
    let mut x = space;
    for (i, (g, gw)) in groups.iter().zip(&widths).enumerate() {
        let cell = Rect::new(x, 3.0, *gw, LINE - 6.0);
        match cfg.style {
            0 if i > 0 => c.line(x - space / 2.0, 7.0, x - space / 2.0, LINE - 7.0, Color(255, 255, 255, 43), 1.0),
            1 => c.fill(cell, cell.h / 2.0, back((22, 27, 35))),
            2 => {
                c.fill(cell, 5.0, Color(255, 255, 255, 13));
                c.fill(Rect::new(x + 2.0, cell.y + cell.h - 2.0, gw - 4.0, 2.0), 1.0, g.color);
            }
            _ => {}
        }
        let mut px = x + z.pad;
        for p in &g.pieces {
            let pw = width(c, d, p, z);
            match p {
                Piece::Label(t) => c.text(t, Rect::new(px, 0.0, pw + 2.0, LINE), z.unit + 1.0, true, Align::Left, g.color),
                Piece::Value(v, u) => {
                    let vw = c.measure(v, z.value, true);
                    c.text(v, Rect::new(px, 0.0, vw + 2.0, LINE), z.value, true, Align::Left, VALUE);
                    c.text(u, Rect::new(px + vw + 1.0, 1.0, pw - vw + 2.0, LINE), z.unit, false, Align::Left, UNIT);
                }
                Piece::Threads => {
                    for (n, t) in d.sample.threads.iter().enumerate() {
                        let h = (t / 100.0 * 18.0).max(2.0);
                        c.fill(Rect::new(px + n as f32 * 3.0, 24.0 - h, 2.0, h), 0.0, g.color);
                    }
                }
                Piece::FrameTimes => frame_times(c, d, Rect::new(px, 7.0, pw, 16.0), g.color),
                Piece::Trend(gpu) => trend(c, if *gpu { &d.gpu } else { &d.cpu }, Rect::new(px, 7.0, pw, 16.0), g.color),
            }
            px += pw + z.gap;
        }
        x += gw + space;
    }
}

/// Un fotogramma per punto: piatto è fluido. La scala parte da 33 ms (30 FPS).
fn frame_times<T: Deref<Target = ID2D1RenderTarget>>(c: &Canvas<T>, d: &Data, r: Rect, color: Color) {
    let Some(times) = d.frames.as_ref().map(|f| &f.times).filter(|t| t.len() > 1) else { return };
    let top = times.iter().fold(33.4f32, |a, &b| a.max(b)).min(100.0);
    let step = r.w / (times.len() - 1) as f32;
    let y = |v: f32| r.y + r.h - v.min(top) / top * r.h;
    for (i, w) in times.windows(2).enumerate() {
        let x = r.x + step * i as f32;
        c.line(x, y(w[0]), x + step, y(w[1]), color, 1.0);
    }
}

// ---------- colonna estesa ----------

/// Scrittura dall'alto in basso.
struct Column<'a, T: Deref<Target = ID2D1RenderTarget>> {
    c: &'a mut Canvas<T>,
    y: f32,
}

const LEFT: f32 = 10.0;
const INNER: f32 = COLUMN - 2.0 * LEFT;

impl<T: Deref<Target = ID2D1RenderTarget>> Column<'_, T> {
    fn title(&mut self, name: &str, right: &str, color: Color) {
        // le quattro sezioni si dividono l'altezza
        self.y += if self.y > 0.0 { 10.0 } else { 4.0 };
        let r = Rect::new(LEFT, self.y, INNER, 15.0);
        self.c.text(name, r, 11.0, true, Align::Left, color);
        self.c.text(right, r, 11.0, true, Align::Right, color);
        self.y += 16.0;
        self.c.line(LEFT, self.y, LEFT + INNER, self.y, color, 1.0);
        self.y += 2.0;
    }

    fn cell(&mut self, x: f32, w: f32, name: &str, value: &str) {
        let r = Rect::new(x, self.y, w, 15.0);
        self.c.text(name, r, 12.0, false, Align::Left, UNIT);
        self.c.text(value, r, 12.0, true, Align::Right, VALUE);
    }

    /// Voci "nome — valore" a due per riga; da sola, una voce occupa la riga.
    fn pairs(&mut self, items: &[(&str, Option<String>)]) {
        let items: Vec<(&str, &str)> = items.iter().filter_map(|(n, v)| Some((*n, v.as_deref()?))).collect();
        let half = (INNER - 14.0) / 2.0;
        for row in items.chunks(2) {
            for (i, (name, value)) in row.iter().enumerate() {
                self.cell(LEFT + i as f32 * (half + 14.0), if row.len() == 1 { INNER } else { half }, name, value);
            }
            self.y += 15.0;
        }
    }

    fn trend(&mut self, list: &VecDeque<f32>, color: Color) {
        let r = Rect::new(LEFT, self.y + 3.0, INNER, 36.0);
        self.c.fill(r, 3.0, Color(255, 255, 255, 13));
        trend(self.c, list, r, color);
        self.y += 42.0;
    }

    fn threads(&mut self, threads: &[f32]) {
        let rows = threads.len().div_ceil(2);
        let half = (INNER - 14.0) / 2.0;
        for (i, t) in threads.iter().enumerate() {
            let x = LEFT + (i / rows) as f32 * (half + 14.0);
            let y = self.y + (i % rows) as f32 * 14.0;
            self.c.text(&format!("T{}", i + 1), Rect::new(x, y, 20.0, 14.0), 10.0, false, Align::Left, UNIT);
            let bar = Rect::new(x + 22.0, y + 5.0, half - 52.0, 5.0);
            self.c.fill(bar, 2.0, Color(255, 255, 255, 34));
            self.c.fill(Rect::new(bar.x, bar.y, bar.w * t / 100.0, bar.h), 2.0, CPU);
            self.c.text(&format!("{t:.0}%"), Rect::new(x + half - 28.0, y, 28.0, 14.0), 10.0, true, Align::Right, VALUE);
        }
        self.y += rows as f32 * 14.0;
    }
}

fn column<T: Deref<Target = ID2D1RenderTarget>>(c: &mut Canvas<T>, cfg: &Config, d: &Data, h: f32) {
    let s = &d.sample;
    c.fill(Rect::new(0.0, 0.0, COLUMN, h), 0.0, Color(9, 11, 15, (cfg.alpha * 255 / 100) as u8));
    let mut col = Column { c, y: 0.0 };
    let percent = |v: Option<f32>| v.map_or(String::new(), |v| format!("{v:.0}%"));

    let number = |v: f32| format!("{v:.0}");
    let f = d.frames.as_ref();
    col.title("FPS", &f.map_or("—".into(), |f| number(f.fps)), FPS);
    if let Some(f) = f {
        if let Some(g) = f.generated {
            let name = if g.driver { "Con AFMF" } else { "Con FG" };
            col.pairs(&[(name, Some(number(g.shown))), ("Reali", Some(number(g.real)))]);
        }
        col.pairs(&[("Media", Some(number(f.average))), ("Massimo", Some(number(f.max)))]);
        col.pairs(&[("1% low", Some(number(f.low1))), ("0,1% low", Some(number(f.low01)))]);
        col.pairs(&[("Fotogramma", Some(format!("{} ms", decimal(f.frame_ms))))]);
        let r = Rect::new(LEFT, col.y + 3.0, INNER, 30.0);
        col.c.fill(r, 3.0, Color(255, 255, 255, 13));
        frame_times(col.c, d, r, FPS);
        col.y += 35.0;
    }

    col.title("CPU", &percent(s.cpu), CPU);
    col.pairs(&[("Temp.", d.temp.map(|t| format!("{t} °C"))), ("Freq.", s.ghz.map(|v| format!("{} GHz", decimal(v))))]);
    col.trend(&d.cpu, CPU);
    col.threads(&s.threads);

    col.title("GPU", &percent(s.gpu), GPU);
    col.trend(&d.gpu, GPU);
    let g = &d.gpu_reading;
    let degrees = |v: Option<f32>| v.map(|v| format!("{v:.0} °C"));
    let mhz = |v: Option<u32>| v.map(|v| format!("{v} MHz"));
    col.pairs(&[("Temp.", degrees(g.temperature)), ("Punto caldo", degrees(g.hotspot))]);
    col.pairs(&[("GPU", mhz(g.clock)), ("Mem.", mhz(g.memory_clock))]);
    col.pairs(&[("Potenza", d.gpu_watts().map(|v| format!("{} W", decimal(v)))), ("Tens.", g.voltage.map(|v| format!("{v} mV")))]);
    col.pairs(&[("Memoria video", s.vram.map(|v| format!("{} GB", decimal(v))))]);

    col.title("MEMORIA", "", RAM);
    col.pairs(&[("RAM", s.ram.map(|(u, t)| format!("{} / {} GB", decimal(u), decimal(t))))]);
    col.pairs(&[("File di paging", s.paging.map(|v| format!("{v:.0}%")))]);

    let b = s.battery.as_ref();
    col.title("ENERGIA", &b.map_or(String::new(), |b| format!("{}%", b.percent)), BAT);
    col.pairs(&[("TDP", d.tdp.map(|w| format!("{w} W"))), ("Ventola", d.fan.map(|v| format!("{v} rpm")))]);
    let flow = if b.is_some_and(|b| b.watts.is_some_and(|w| w < 0.0)) { "Ricarica" } else { "Consumo" };
    col.pairs(&[
        (flow, b.and_then(|b| b.watts).map(|w| format!("{} W", decimal(w.abs())))),
        ("Resta", b.and_then(|b| b.minutes).map(|m| format!("{} h", duration(m)))),
    ]);
    col.pairs(&[("Modalità", d.power().map(Into::into))]);
    col.pairs(&[("Ora", Some(d.clock.clone()))]);
}

pub fn draw<T: Deref<Target = ID2D1RenderTarget>>(c: &mut Canvas<T>, cfg: &Config, d: &Data, w: f32, h: f32) {
    if cfg.full {
        column(c, cfg, d, h);
    } else {
        line(c, cfg, d, w);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_is_as_tall_as_the_black_bar_and_the_column_sits_on_a_side() {
        let mut c = Config::default();
        assert_eq!(c.bounds(2560, 1600, 1600.0 / 600.0), (0, 0, 2560, 80));
        c.bottom = true;
        assert_eq!(c.bounds(1280, 800, 800.0 / 600.0), (0, 760, 1280, 40));
        c.full = true;
        c.right = true;
        assert_eq!(c.bounds(2560, 1600, 1600.0 / 600.0), (1909, 0, 651, 1600));
    }

    #[test]
    fn groups_without_values_are_not_shown() {
        let mut d = Data { clock: "21:34".into(), ..Default::default() };
        d.push(Sample { cpu: Some(40.0), ..Default::default() });
        assert_eq!(groups(&Config::default(), &d).len(), 2);
        d.mode = Some(1);
        assert_eq!(groups(&Config::default(), &d).len(), 3);
    }
}
