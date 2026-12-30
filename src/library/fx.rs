//! Gli effetti di GameShelf sopra la copertina scelta, ridisegnati con Direct2D.
//! Ogni fotogramma dipende solo dal tempo: nessuno stato e nessuna immagine da caricare.
use crate::draw::{Canvas, Color, Rect};

/// (nome salvato, come in GameShelf; nome mostrato)
pub const EFFECTS: [(&str, &str); 15] = [
    ("none", "Nessuno"), ("glow", "Bagliore"), ("shine", "Riflesso"), ("zoom", "Zoom lento"), ("breath", "Respiro"),
    ("fog", "Nebbia"), ("embers", "Brace"), ("flare", "Flare"), ("particles", "Particelle"), ("rain", "Pioggia"),
    ("lightning", "Fulmini"), ("wind", "Vento"), ("snow", "Neve"), ("cherry", "Ciliegio"), ("fireworks", "Fuochi d'artificio"),
];

pub const FIRE: [(&str, &str); 5] = [("fire", "Fuoco"), ("blue", "Blu"), ("ice", "Ghiaccio"), ("green", "Verde"), ("violet", "Viola")];
pub const SMOKE: [(&str, &str); 2] = [("soot", "Nero"), ("flame", "Come le fiamme")];

/// Scelte per singolo gioco, come `FxLevel`, `FxFlip` e `FxOpt` di GameShelf.
#[derive(Clone, PartialEq)]
pub struct Opt {
    /// Intensità in percentuale.
    pub level: u32,
    pub flip: bool,
    /// Voce di `FIRE` o un colore `#RRGGBB`.
    pub fire: String,
    /// Voce di `SMOKE` o un colore `#RRGGBB`.
    pub smoke: String,
}

impl Default for Opt {
    fn default() -> Self {
        Opt { level: 100, flip: false, fire: "fire".into(), smoke: "soot".into() }
    }
}

fn hex(s: &str) -> Option<(u8, u8, u8)> {
    let v = u32::from_str_radix(s.strip_prefix('#')?, 16).ok().filter(|_| s.len() == 7)?;
    Some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// Colore di base delle fiamme.
fn flame(name: &str) -> (u8, u8, u8) {
    hex(name).unwrap_or(match name {
        "blue" => (30, 95, 255),
        "ice" => (45, 200, 255),
        "green" => (50, 230, 70),
        "violet" => (135, 50, 255),
        _ => (255, 90, 12),
    })
}

/// Mescola con il bianco (k = 1 bianco).
fn light((r, g, b): (u8, u8, u8), k: f32) -> (u8, u8, u8) {
    let m = |c: u8| (c as f32 + (255.0 - c as f32) * k) as u8;
    (m(r), m(g), m(b))
}

fn dark((r, g, b): (u8, u8, u8), k: f32) -> (u8, u8, u8) {
    let m = |c: u8| (c as f32 * k) as u8;
    (m(r), m(g), m(b))
}

pub fn find(tag: &str) -> Option<usize> {
    EFFECTS.iter().position(|e| e.0 == tag)
}

/// Pseudo-casuale stabile fra 0 e 1: l'elemento `i` ha sempre gli stessi valori.
fn r(i: u32, salt: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B9) ^ salt.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    (x % 10_000) as f32 / 10_000.0
}

fn wave(t: f32, seconds: f32) -> f32 {
    0.5 - 0.5 * (t / seconds * std::f32::consts::TAU).cos()
}

fn a(alpha: f32, c: (u8, u8, u8)) -> Color {
    Color(c.0, c.1, c.2, (alpha.clamp(0.0, 1.0) * 255.0) as u8)
}

/// Ingrandimento della copertina (frazione), per gli effetti che la muovono.
pub fn zoom(kind: &str, t: f32) -> f32 {
    match kind {
        "zoom" => 0.10 * wave(t, 14.0),
        "breath" => 0.03 * wave(t, 4.0),
        "wind" => 0.05,
        _ => 0.0,
    }
}

/// Spostamento orizzontale della copertina (vento).
pub fn sway(kind: &str, t: f32, width: f32) -> f32 {
    if kind == "wind" {
        width * 0.014 * (2.0 * wave(t, 3.6) - 1.0)
    } else {
        0.0
    }
}

/// Disegna l'effetto dentro `q` (il ritaglio lo fa chi chiama).
pub fn paint(cv: &Canvas, kind: &str, q: Rect, t: f32, o: &Opt) {
    let level = o.level.clamp(20, 200) as f32 / 100.0;
    cv.gain(level.min(1.0));
    cv.mirrored(o.flip.then_some(q.x + q.w / 2.0));
    draw(cv, kind, q, t, level.max(1.0), o);
    cv.mirrored(None);
    cv.gain(1.0);
}

fn draw(cv: &Canvas, kind: &str, q: Rect, t: f32, more: f32, o: &Opt) {
    let (x, y, w, h) = (q.x, q.y, q.w, q.h);
    let m = w.min(h);
    // stessa densità di elementi nei tre formati
    let area = (w * h / 60_000.0).clamp(0.5, 2.5);
    let n = |base: f32| (base * area * more).round() as u32;
    let soft = |cx: f32, cy: f32, rx: f32, ry: f32, al: f32, c: (u8, u8, u8)| {
        cv.glow(cx, cy, rx.max(1.0), ry.max(1.0), al, &[(0.0, a(1.0, c)), (0.55, a(0.6, c)), (1.0, a(0.0, c))]);
    };
    match kind {
        "shine" => {
            // passa in 1,5 s, poi pausa
            let p = (t % 5.0) / 1.5;
            if p < 1.0 {
                let bw = w * 0.45;
                let cx = x - bw + p * (w + 2.0 * bw);
                // fascia inclinata che attraversa la copertina
                let white = (255, 255, 255);
                cv.ramp(Rect::new(cx - bw / 2.0, y - h * 0.3, bw, h * 1.6), 18.0, 0.34,
                    &[(0.0, a(0.0, white)), (0.5, a(1.0, white)), (1.0, a(0.0, white))]);
            }
        }
        "breath" => {
            let k = 0.25 + 0.75 * wave(t, 4.0);
            cv.glow(x + w / 2.0, y + h / 2.0, w * 0.75, h * 0.75, 0.6 * k,
                &[(0.0, a(0.0, (0, 0, 0))), (0.6, a(0.0, (0, 0, 0))), (1.0, a(1.0, (0, 0, 0)))]);
        }
        "fog" => {
            for i in 0..6 {
                let (bw, bh) = (w * (1.1 + 0.6 * r(i, 1)), h * (0.4 + 0.3 * r(i, 2)));
                let p = (t / (8.0 + 7.0 * r(i, 3)) + r(i, 4)) % 1.0;
                let p = if i % 3 != 0 { p } else { 1.0 - p };
                soft(x - bw / 2.0 + p * (w + bw), y + h * (-0.2 + r(i, 5)) + bh / 2.0, bw / 2.0, bh / 2.0, 0.24, (232, 238, 244));
            }
        }
        "rain" => {
            cv.fill(q, 10.0, a(0.18, (8, 16, 32)));
            for (layer, (count, len, thick, alpha, secs)) in [(44.0, 0.065, 0.9, 0.28, 0.87), (30.0, 0.115, 1.3, 0.45, 0.57), (14.0, 0.2, 1.9, 0.65, 0.41)].into_iter().enumerate() {
                for i in 0..n(count) {
                    let s = layer as u32 * 10 + 1;
                    let l = h * len * (0.8 + 0.4 * r(i, s));
                    let p = (t / (secs * (0.85 + 0.3 * r(i, s + 1))) + r(i, s + 2)) % 1.0;
                    let slope = 0.2 + 0.08 * r(i, s + 3);
                    let px = x - h * slope + r(i, s + 4) * (w + h * slope) + p * (h + 2.0 * l) * slope;
                    let py = y - l + p * (h + 2.0 * l);
                    cv.line(px, py, px + l * slope, py + l, a(alpha, (205, 222, 240)), thick);
                }
            }
            cv.ramp(Rect::new(x, y + h * 0.75, w, h * 0.25), -90.0, 0.27, &[(0.0, a(1.0, (190, 205, 225))), (1.0, a(0.0, (190, 205, 225)))]);
        }
        "wind" => {
            for i in 0..16 {
                let l = w * (0.25 + 0.35 * r(i, 1));
                let p = (t / (0.9 + r(i, 2)) + r(i, 3)) % 1.6;
                let px = x - l + p * (w + 2.0 * l);
                let py = y + h * r(i, 4) + p * 4.0;
                let al = 0.25 + 0.35 * r(i, 5);
                cv.line(px, py, px + l * 0.6, py, a(al * 0.4, (255, 255, 255)), 1.4);
                cv.line(px + l * 0.6, py, px + l, py, a(al, (255, 255, 255)), 1.8);
            }
        }
        "particles" => {
            for i in 0..n(36.0) {
                let p = (t / (5.0 + 6.0 * r(i, 1)) + r(i, 2)) % 1.0;
                let px = x + w * r(i, 3) + (t * (0.4 + r(i, 4)) + i as f32).sin() * 8.0;
                let py = y + h * (1.05 - p * 1.1);
                let size = 1.0 + 2.2 * r(i, 5);
                let al = (p * 6.0).min(1.0) * (1.0 - p) * 1.2;
                cv.disc(px, py, size * 2.4, a(al * 0.18, (255, 230, 170)));
                cv.disc(px, py, size, a(al, (255, 244, 214)));
            }
        }
        "snow" => {
            for i in 0..n(60.0) {
                let near = r(i, 1);
                let p = (t / (9.0 - 5.0 * near) + r(i, 2)) % 1.0;
                let px = x + w * r(i, 3) + (t * 0.8 + 6.0 * r(i, 4)).sin() * (4.0 + 8.0 * near);
                let py = y - 6.0 + p * (h + 12.0);
                cv.disc(px, py, 0.8 + 2.4 * near * near, a(0.45 + 0.5 * near, (255, 255, 255)));
            }
        }
        "cherry" => {
            for i in 0..n(22.0) {
                let p = (t / (6.0 + 5.0 * r(i, 1)) + r(i, 2)) % 1.0;
                let px = x + w * (r(i, 3) * 1.3 - 0.3) + p * w * 0.35 + (t * 1.3 + 6.0 * r(i, 4)).sin() * 10.0;
                let py = y - 8.0 + p * (h + 16.0);
                let size = 2.5 + 3.0 * r(i, 5);
                // il petalo ruota: cambia il suo verso mentre cade
                let ang = t * (1.0 + r(i, 6)) + 6.0 * r(i, 7);
                let (dx, dy) = (ang.cos() * size, ang.sin() * size * 0.6);
                cv.line(px - dx / 2.0, py - dy / 2.0, px + dx / 2.0, py + dy / 2.0, a(0.85, (255, 183, 205)), size * 0.75);
                cv.disc(px + dx / 2.0, py + dy / 2.0, size * 0.34, a(0.9, (255, 208, 224)));
            }
        }
        "lightning" => {
            cv.fill(q, 10.0, a(0.27, (6, 10, 28)));
            for (s, period) in [(1u32, 2.7f32), (2, 3.9), (3, 5.3), (4, 6.1)] {
                let shot = ((t + s as f32) / period) as u32;
                let p = (t + s as f32) % period;
                if p > 0.32 {
                    continue;
                }
                let al = if p < 0.08 || (0.14..0.2).contains(&p) { 1.0 } else { 0.35 };
                let seed = shot.wrapping_mul(7) + s;
                let mut px = x + w * (0.15 + 0.7 * r(seed, 1));
                let mut py = y;
                soft(px, y, w * 0.9, h * 0.55, 0.30 * al, (170, 190, 255));
                let end = h * (0.45 + 0.45 * r(seed, 2));
                for k in 0..9 {
                    let nx = px + (r(seed, 10 + k) - 0.5) * w * 0.16;
                    let ny = py + end / 9.0;
                    cv.line(px, py, nx, ny, a(al * 0.3, (150, 170, 255)), 6.0);
                    cv.line(px, py, nx, ny, a(al, (240, 244, 255)), 1.6);
                    (px, py) = (nx, ny);
                }
            }
        }
        "embers" => {
            let base = flame(&o.fire);
            let (deep, hot) = (dark(base, 0.55), light(base, 0.55));
            let smoke = match o.smoke.as_str() {
                "flame" => dark(base, 0.3),
                s => hex(s).unwrap_or((24, 12, 10)),
            };
            cv.ramp(q, -90.0, 1.0, &[(0.0, a(0.45, deep)), (0.45, a(0.22, dark(deep, 0.75))), (0.85, a(0.0, dark(deep, 0.4))), (1.0, a(0.0, dark(deep, 0.4)))]);
            // fumo scuro che sale
            for i in 0..n(7.0) {
                let p = (t / (3.5 + 3.0 * r(i, 1)) + r(i, 2)) % 1.0;
                let size = w * (0.15 + 0.2 * p);
                soft(x + w * (0.1 + 0.8 * r(i, 3)), y + h * (0.9 - 0.6 * p), size, size * 0.75, 0.38 * (p * 4.0).min(1.0) * (1.0 - p), smoke);
            }
            // lingue di fuoco: ellissi che guizzano sul fondo
            let fire = h * if w > h { 0.34 } else { 0.24 };
            for i in 0..11 {
                let flick = 0.65 + 0.35 * (t * (5.0 + 4.0 * r(i, 1)) + 6.0 * r(i, 2)).sin();
                let cx = x + w * (i as f32 + 0.5) / 11.0 + (t * 2.0 + i as f32).sin() * 4.0;
                soft(cx, y + h, w * 0.11, fire * flick * (0.7 + 0.6 * r(i, 3)), 0.6, base);
                soft(cx, y + h, w * 0.06, fire * flick * 0.55, 0.7, hot);
            }
            for i in 0..n(30.0) {
                let p = (t / (2.2 + 4.0 * r(i, 4)) + r(i, 5)) % 1.0;
                let px = x + w * r(i, 6) + (t * 1.5 + 6.0 * r(i, 7)).sin() * 10.0 * p;
                let py = y + h * (0.98 - p * (0.35 + 0.5 * r(i, 8)));
                let al = (p * 8.0).min(1.0) * (1.0 - p);
                cv.disc(px, py, 3.2, a(al * 0.3, base));
                cv.disc(px, py, 1.3, a(al, hot));
            }
        }
        "flare" => {
            let (sx, sy) = (x + w * 0.04, y + h * 0.03);
            cv.ramp(q, 45.0, 1.0, &[(0.0, a(0.2, (255, 196, 110))), (0.45, a(0.05, (255, 170, 80))), (1.0, a(0.0, (255, 150, 70)))]);
            let pulse = wave(t, 6.0);
            soft(sx, sy, m * (0.9 + 0.1 * pulse), m * (0.9 + 0.1 * pulse), 0.55 + 0.15 * pulse, (255, 214, 150));
            soft(sx, sy, m * 0.36, m * 0.36, 0.75, (255, 246, 224));
            let diag = (w * w + h * h).sqrt();
            for i in 0..7u32 {
                let ang = (8.0 + i as f32 * 13.0 + 5.0 * (t / (4.0 + r(i, 1) * 3.0) * 3.0).sin()).to_radians();
                let l = diag * (0.45 + 0.4 * r(i, 2));
                let al = 0.06 + 0.10 * wave(t + i as f32, 4.0 + r(i, 3) * 3.0);
                cv.line(sx, sy, sx + ang.cos() * l, sy + ang.sin() * l, a(al, (255, 232, 180)), m * 0.025);
            }
            for (i, (k, size, c)) in [(0.36, 0.14, (255, 150, 100)), (0.56, 0.22, (245, 215, 120)), (0.8, 0.1, (120, 225, 185)), (1.02, 0.28, (140, 150, 255))].into_iter().enumerate() {
                let drift = (t / (10.0 + i as f32 * 2.0) * std::f32::consts::TAU).sin() * m * 0.02;
                let (gx, gy, gr) = (sx + (w * 0.96) * k + drift, sy + (h * 0.97) * k - drift, m * size * 0.9);
                cv.glow(gx, gy, gr, gr, 1.0, &[(0.0, a(0.05, c)), (0.55, a(0.08, c)), (0.8, a(0.18, c)), (1.0, a(0.0, c))]);
            }
        }
        "fireworks" => {
            const COLORS: [(u8, u8, u8); 6] = [(255, 205, 90), (255, 70, 60), (90, 160, 255), (110, 255, 150), (190, 110, 255), (235, 240, 255)];
            cv.fill(q, 10.0, a(0.22, (4, 6, 18)));
            for s in 0..3u32 {
                let period = 3.4 + s as f32 * 0.35;
                let time = t + s as f32 * period / 3.0;
                let shot = (time / period) as u32 * 3 + s;
                let p = time % period;
                let (bx, by) = (x + w * (0.25 + 0.5 * r(shot, 1)), y + h * (0.18 + 0.28 * r(shot, 2)));
                let c = COLORS[(r(shot, 3) * 6.0) as usize % 6];
                if p < 0.9 {
                    // il razzo che sale
                    let k = p / 0.9;
                    let py = y + h - (y + h - by) * (1.0 - (1.0 - k) * (1.0 - k));
                    cv.line(bx, py + 10.0, bx, py, a(0.8, (255, 230, 180)), 1.5);
                    continue;
                }
                let age = (p - 0.9) / 1.9;
                if age > 1.0 {
                    continue;
                }
                let spread = m * 0.36 * (1.0 - (-4.0 * age).exp());
                let fall = m * 0.22 * age * age;
                if age < 0.12 {
                    soft(bx, by, m * 0.5, m * 0.5, 0.45, c);
                }
                for i in 0..46u32 {
                    let ang = r(shot * 64 + i, 4) * std::f32::consts::TAU;
                    let d = spread * (0.45 + 0.55 * r(shot * 64 + i, 5).sqrt());
                    let (px, py) = (bx + ang.cos() * d, by + ang.sin() * d + fall);
                    let al = (1.0 - age) * if age > 0.55 && r(i, (t * 12.0) as u32) < 0.4 { 0.2 } else { 1.0 };
                    cv.line(px - ang.cos() * 5.0 * (1.0 - age), py - ang.sin() * 5.0 * (1.0 - age), px, py, a(al, c), 1.6);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gameshelf_names_are_known() {
        for name in ["shine", "zoom", "breath", "fog", "embers", "flare", "particles", "rain", "lightning", "wind", "snow", "cherry", "fireworks", "none"] {
            assert!(find(name).is_some(), "{name}");
        }
        assert!((0..100).all(|i| (0.0..1.0).contains(&r(i, 3))));
    }
}
