//! Piccolo lettore dei tracciati SVG ("d") usati dalle icone.
use windows::core::Result;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;

struct Lexer<'a> {
    s: &'a [u8],
    i: usize,
}
impl Lexer<'_> {
    fn skip(&mut self) {
        while self.i < self.s.len() && (self.s[self.i] == b' ' || self.s[self.i] == b',') {
            self.i += 1;
        }
    }
    fn command(&mut self) -> Option<u8> {
        self.skip();
        let c = *self.s.get(self.i)?;
        c.is_ascii_alphabetic().then(|| {
            self.i += 1;
            c
        })
    }
    fn number(&mut self) -> f32 {
        self.skip();
        let start = self.i;
        let mut dot = false;
        while let Some(&c) = self.s.get(self.i) {
            let sign = (c == b'-' || c == b'+') && (self.i == start || self.s[self.i - 1] == b'e');
            if c.is_ascii_digit() || sign || c == b'e' {
                self.i += 1;
            } else if c == b'.' && !dot {
                dot = true;
                self.i += 1;
            } else {
                break;
            }
        }
        std::str::from_utf8(&self.s[start..self.i]).ok().and_then(|t| t.parse().ok()).unwrap_or(0.0)
    }
    /// I flag degli archi possono essere scritti senza separatori.
    fn flag(&mut self) -> bool {
        self.skip();
        let v = self.s.get(self.i) == Some(&b'1');
        self.i += 1;
        v
    }
}

fn p(x: f32, y: f32) -> D2D_POINT_2F {
    D2D_POINT_2F { x, y }
}

/// Arco SVG -> curve di Bezier (formule della specifica SVG, appendice B.2.4).
fn arc(a: D2D_POINT_2F, b: D2D_POINT_2F, mut rx: f32, mut ry: f32, rot: f32, large: bool, sweep: bool) -> Vec<D2D1_BEZIER_SEGMENT> {
    if rx == 0.0 || ry == 0.0 || (a.x == b.x && a.y == b.y) {
        return vec![D2D1_BEZIER_SEGMENT { point1: a, point2: b, point3: b }];
    }
    let (s, c) = rot.sin_cos();
    let (hx, hy) = ((a.x - b.x) / 2.0, (a.y - b.y) / 2.0);
    let (x1, y1) = (c * hx + s * hy, -s * hx + c * hy);
    let k = (x1 / rx).powi(2) + (y1 / ry).powi(2);
    if k > 1.0 {
        rx *= k.sqrt();
        ry *= k.sqrt();
    }
    let num = (rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1).max(0.0);
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let f = if large == sweep { -1.0 } else { 1.0 } * (num / den).sqrt();
    let (cx1, cy1) = (f * rx * y1 / ry, -f * ry * x1 / rx);
    let cx = c * cx1 - s * cy1 + (a.x + b.x) / 2.0;
    let cy = s * cx1 + c * cy1 + (a.y + b.y) / 2.0;
    let angle = |x: f32, y: f32| y.atan2(x);
    let start = angle((x1 - cx1) / rx, (y1 - cy1) / ry);
    let mut delta = angle((-x1 - cx1) / rx, (-y1 - cy1) / ry) - start;
    let tau = std::f32::consts::TAU;
    if sweep && delta < 0.0 {
        delta += tau;
    } else if !sweep && delta > 0.0 {
        delta -= tau;
    }
    let n = (delta.abs() / (tau / 4.0)).ceil().max(1.0) as usize;
    let step = delta / n as f32;
    let h = 4.0 / 3.0 * (step / 4.0).tan();
    let at = |ux: f32, uy: f32| p(cx + c * rx * ux - s * ry * uy, cy + s * rx * ux + c * ry * uy);
    (0..n)
        .map(|i| {
            let (s1, c1) = (start + step * i as f32).sin_cos();
            let (s2, c2) = (start + step * (i + 1) as f32).sin_cos();
            D2D1_BEZIER_SEGMENT { point1: at(c1 - h * s1, s1 + h * c1), point2: at(c2 + h * s2, s2 - h * c2), point3: at(c2, s2) }
        })
        .collect()
}

pub fn geometry(factory: &ID2D1Factory, d: &str) -> Result<ID2D1PathGeometry> {
    let geo = unsafe { factory.CreatePathGeometry()? };
    let sink = unsafe { geo.Open()? };
    unsafe { sink.SetFillMode(D2D1_FILL_MODE_WINDING) };
    let mut l = Lexer { s: d.as_bytes(), i: 0 };
    let (mut x, mut y, mut sx, mut sy) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let (mut cx, mut cy) = (0.0f32, 0.0f32); // ultimo punto di controllo (per S)
    let mut open = false;
    let mut cmd = 0u8;
    loop {
        l.skip();
        if l.i >= l.s.len() {
            break;
        }
        if let Some(c) = l.command() {
            cmd = c;
        } else if cmd == b'M' {
            cmd = b'L';
        } else if cmd == b'm' {
            cmd = b'l';
        }
        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
        let upper = cmd.to_ascii_uppercase();
        if upper == b'Z' {
            if open {
                unsafe { sink.EndFigure(D2D1_FIGURE_END_CLOSED) };
                open = false;
            }
            x = sx;
            y = sy;
            cx = x;
            cy = y;
            continue;
        }
        if upper == b'M' {
            if open {
                unsafe { sink.EndFigure(D2D1_FIGURE_END_OPEN) };
                open = false;
            }
            x = ox + l.number();
            y = oy + l.number();
            (sx, sy, cx, cy) = (x, y, x, y);
            continue;
        }
        if !open {
            unsafe { sink.BeginFigure(p(x, y), D2D1_FIGURE_BEGIN_FILLED) };
            open = true;
        }
        match upper {
            b'L' | b'H' | b'V' => {
                if upper == b'L' {
                    x = ox + l.number();
                    y = oy + l.number();
                } else if upper == b'H' {
                    x = ox + l.number();
                } else {
                    y = oy + l.number();
                }
                unsafe { sink.AddLine(p(x, y)) };
                (cx, cy) = (x, y);
            }
            b'C' | b'S' => {
                let (x1, y1) = if upper == b'C' { (ox + l.number(), oy + l.number()) } else { (2.0 * x - cx, 2.0 * y - cy) };
                let (x2, y2) = (ox + l.number(), oy + l.number());
                let (x3, y3) = (ox + l.number(), oy + l.number());
                unsafe { sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: p(x1, y1), point2: p(x2, y2), point3: p(x3, y3) }) };
                (cx, cy, x, y) = (x2, y2, x3, y3);
            }
            b'A' => {
                let (rx, ry, rot) = (l.number(), l.number(), l.number());
                let (large, sweep) = (l.flag(), l.flag());
                let from = p(x, y);
                x = ox + l.number();
                y = oy + l.number();
                for seg in arc(from, p(x, y), rx.abs(), ry.abs(), rot.to_radians(), large, sweep) {
                    unsafe { sink.AddBezier(&seg) };
                }
                (cx, cy) = (x, y);
            }
            b'Q' => {
                let (qx, qy) = (ox + l.number(), oy + l.number());
                let (x3, y3) = (ox + l.number(), oy + l.number());
                // curva quadratica espressa come cubica
                let k = 2.0 / 3.0;
                let seg = D2D1_BEZIER_SEGMENT { point1: p(x + k * (qx - x), y + k * (qy - y)), point2: p(x3 + k * (qx - x3), y3 + k * (qy - y3)), point3: p(x3, y3) };
                unsafe { sink.AddBezier(&seg) };
                (cx, cy, x, y) = (x3, y3, x3, y3);
            }
            _ => break,
        }
    }
    unsafe {
        if open {
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        sink.Close()?;
    }
    Ok(geo)
}
