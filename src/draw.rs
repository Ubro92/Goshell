//! Disegno con Direct2D/DirectWrite. Le risorse esistono solo mentre la tendina è aperta.
use std::collections::HashMap;
use windows::core::{w, HSTRING};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{BOOL, HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

#[derive(Clone, Copy)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Rect { x, y, w, h }
    }
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.x + self.w, bottom: self.y + self.h }
    }
}

#[derive(Clone, Copy)]
pub struct Color(pub u8, pub u8, pub u8, pub u8);
impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Color(r, g, b, 255)
    }
    fn f(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F { r: self.0 as f32 / 255.0, g: self.1 as f32 / 255.0, b: self.2 as f32 / 255.0, a: self.3 as f32 / 255.0 }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Il bersaglio è di norma una finestra; per le finestre trasparenti è fuori schermo.
pub struct Canvas<T = ID2D1HwndRenderTarget> {
    factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    pub rt: T,
    brush: ID2D1SolidColorBrush,
    family: HSTRING,
    formats: HashMap<(u32, bool, Align), IDWriteTextFormat>,
    icons: HashMap<usize, Vec<ID2D1PathGeometry>>,
    gradients: std::cell::RefCell<HashMap<Gradient, ID2D1Bitmap>>,
    /// Attenuazione dei colori (intensità di un effetto) e specchiatura in corso.
    gain: std::cell::Cell<f32>,
    mirror: std::cell::Cell<Option<f32>>,
}

/// (tonda o dritta, colori)
type Gradient = (bool, Vec<(u32, [u8; 4])>);

/// Il colore della sfumatura in `t`, in BGRA premoltiplicato.
fn premultiplied(stops: &[(f32, Color)], t: f32) -> [u8; 4] {
    let next = stops.iter().position(|s| s.0 >= t).unwrap_or(stops.len() - 1);
    let (a, b) = (stops[next.saturating_sub(1)], stops[next]);
    let k = if b.0 > a.0 { ((t - a.0) / (b.0 - a.0)).clamp(0.0, 1.0) } else { 0.0 };
    let mix = |x: u8, y: u8| x as f32 + (y as f32 - x as f32) * k;
    let alpha = mix(a.1 .3, b.1 .3);
    let p = |x: u8, y: u8| (mix(x, y) * alpha / 255.0).round() as u8;
    [p(a.1 .2, b.1 .2), p(a.1 .1, b.1 .1), p(a.1 .0, b.1 .0), alpha.round() as u8]
}

fn family(dwrite: &IDWriteFactory) -> HSTRING {
    let names = ["Segoe UI Variable Text", "Segoe UI", "Tahoma", "Arial"];
    unsafe {
        let mut fonts = None;
        if dwrite.GetSystemFontCollection(&mut fonts, false).is_ok() {
            if let Some(f) = fonts {
                for n in names {
                    let (mut i, mut found) = (0u32, BOOL(0));
                    if f.FindFamilyName(&HSTRING::from(n), &mut i, &mut found).is_ok() && found.as_bool() {
                        return n.into();
                    }
                }
            }
        }
    }
    names[1].into()
}

impl Canvas {
    pub fn new(hwnd: HWND) -> windows::core::Result<Self> {
        Self::with_present(hwnd, D2D1_PRESENT_OPTIONS_NONE)
    }

    /// Conserva il disegno precedente: si può ridisegnare solo una parte della finestra.
    pub fn retained(hwnd: HWND) -> windows::core::Result<Self> {
        Self::with_present(hwnd, D2D1_PRESENT_OPTIONS_RETAIN_CONTENTS)
    }

    fn with_present(hwnd: HWND, present: D2D1_PRESENT_OPTIONS) -> windows::core::Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut r = RECT::default();
            GetClientRect(hwnd, &mut r)?;
            let dpi = GetDpiForWindow(hwnd) as f32;
            // Resa software: niente driver 3D caricato nel processo, meno memoria.
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                dpiX: dpi,
                dpiY: dpi,
                ..Default::default()
            };
            let hprops = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U { width: r.right as u32, height: r.bottom as u32 },
                presentOptions: present,
            };
            let rt = factory.CreateHwndRenderTarget(&props, &hprops)?;
            let brush = rt.CreateSolidColorBrush(&Color::rgb(0, 0, 0).f(), None)?;
            let family = family(&dwrite);
            Ok(Canvas { factory, dwrite, rt, brush, family, formats: HashMap::new(), icons: HashMap::new(), gradients: Default::default(), gain: 1.0.into(), mirror: None.into() })
        }
    }

}

impl Canvas<ID2D1DCRenderTarget> {
    /// Bersaglio in memoria con trasparenza; `dpi` fissa la scala delle coordinate.
    pub fn offscreen(dpi: f32) -> windows::core::Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: dpi,
                dpiY: dpi,
                ..Default::default()
            };
            let rt = factory.CreateDCRenderTarget(&props)?;
            // su fondo trasparente il ClearType lascia aloni colorati
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = rt.CreateSolidColorBrush(&Color::rgb(0, 0, 0).f(), None)?;
            let family = family(&dwrite);
            Ok(Canvas { factory, dwrite, rt, brush, family, formats: HashMap::new(), icons: HashMap::new(), gradients: Default::default(), gain: 1.0.into(), mirror: None.into() })
        }
    }
}

impl<T: std::ops::Deref<Target = ID2D1RenderTarget>> Canvas<T> {
    /// Larghezza di una riga di testo.
    pub fn measure(&mut self, s: &str, size: f32, bold: bool) -> f32 {
        let Some(format) = self.format(size, bold, Align::Left).cloned() else { return 0.0 };
        let text: Vec<u16> = s.encode_utf16().collect();
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe {
            let Ok(layout) = self.dwrite.CreateTextLayout(&text, &format, 4000.0, 100.0) else { return 0.0 };
            let _ = layout.GetMetrics(&mut m);
        }
        m.widthIncludingTrailingWhitespace
    }

    fn set(&self, c: Color) -> &ID2D1SolidColorBrush {
        let mut f = c.f();
        f.a *= self.gain.get();
        unsafe { self.brush.SetColor(&f) };
        &self.brush
    }

    /// Colori attenuati fino alla prossima chiamata (1 = pieni).
    pub fn gain(&self, g: f32) {
        self.gain.set(g.clamp(0.0, 1.0));
    }

    fn base(&self) -> Matrix3x2 {
        match self.mirror.get() {
            Some(cx) => Matrix3x2 { M11: -1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 2.0 * cx, M32: 0.0 },
            None => Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 },
        }
    }

    /// Specchia quello che segue attorno alla verticale `cx` (None = dritto).
    pub fn mirrored(&self, cx: Option<f32>) {
        self.mirror.set(cx);
        unsafe { self.rt.SetTransform(&self.base()) };
    }

    pub fn fill(&self, r: Rect, radius: f32, c: Color) {
        let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
        unsafe { self.rt.FillRoundedRectangle(&rr, self.set(c)) };
    }
    pub fn stroke(&self, r: Rect, radius: f32, c: Color, width: f32) {
        let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
        unsafe { self.rt.DrawRoundedRectangle(&rr, self.set(c), width, None) };
    }
    pub fn clip(&self, r: Rect) {
        unsafe { self.rt.PushAxisAlignedClip(&r.d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    }
    pub fn unclip(&self) {
        unsafe { self.rt.PopAxisAlignedClip() };
    }

    /// Testo su una riga, centrato in verticale nel riquadro.
    /// Crea una volta sola il formato per misura, peso e allineamento.
    fn format(&mut self, size: f32, bold: bool, align: Align) -> Option<&IDWriteTextFormat> {
        let key = ((size * 10.0) as u32, bold, align);
        if !self.formats.contains_key(&key) {
            let weight = if bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL };
            let f = unsafe {
                self.dwrite.CreateTextFormat(&self.family, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("it-IT"))
            };
            let f = f.ok()?;
            unsafe {
                let _ = f.SetTextAlignment(match align {
                    Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                    Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                    Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
                });
                let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            }
            self.formats.insert(key, f);
        }
        self.formats.get(&key)
    }

    pub fn text(&mut self, s: &str, r: Rect, size: f32, bold: bool, align: Align, c: Color) {
        let Some(format) = self.format(size, bold, align).cloned() else { return };
        let text: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            self.brush.SetColor(&c.f());
            self.rt.DrawText(&text, &format, &r.d2d(), &self.brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
    }

    /// Carica un'immagine già ridotta quanto basta a coprire `w`x`h` DIP: in memoria resta solo quello.
    pub fn image(&self, path: &std::path::Path, w: f32, h: f32) -> Option<ID2D1Bitmap> {
        let name = HSTRING::from(path.as_os_str());
        unsafe {
            let (mut dx, mut dy) = (96.0, 96.0);
            self.rt.GetDpi(&mut dx, &mut dy);
            let (pw, ph) = (w * dx / 96.0, h * dy / 96.0);
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let decoder = wic.CreateDecoderFromFilename(&name, None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
            let frame = decoder.GetFrame(0).ok()?;
            let (mut iw, mut ih) = (0, 0);
            frame.GetSize(&mut iw, &mut ih).ok()?;
            let k = (pw / iw.max(1) as f32).max(ph / ih.max(1) as f32);
            let scaler = wic.CreateBitmapScaler().ok()?;
            scaler.Initialize(&frame, (iw as f32 * k).ceil() as u32, (ih as f32 * k).ceil() as u32, WICBitmapInterpolationModeFant).ok()?;
            let converter = wic.CreateFormatConverter().ok()?;
            converter.Initialize(&scaler, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT { format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: dx,
                dpiY: dy,
            };
            self.rt.CreateBitmapFromWicBitmap(&converter, Some(&props)).ok()
        }
    }

    /// Un'immagine da punti BGRA premoltiplicati, adattata a riempire `r` (angoli arrotondati).
    pub fn frame(&self, pixels: &[u8], w: u32, h: u32, r: Rect, radius: f32) {
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT { format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        if pixels.len() < (w * h * 4) as usize {
            return;
        }
        unsafe {
            let Ok(b) = self.rt.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(pixels.as_ptr() as *const _), w * 4, &props) else { return };
            let k = (r.w / w as f32).max(r.h / h as f32);
            let brush = D2D1_BRUSH_PROPERTIES {
                opacity: 1.0,
                transform: Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: r.x - (w as f32 * k - r.w) / 2.0, M32: r.y - (h as f32 * k - r.h) / 2.0 },
            };
            let Ok(brush) = self.rt.CreateBitmapBrush(&b, None, Some(&brush)) else { return };
            self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius }, &brush);
        }
    }

    /// Disegna l'immagine centrata in `r`, con gli angoli arrotondati.
    pub fn picture(&self, b: &ID2D1Bitmap, r: Rect, radius: f32) {
        self.picture_moved(b, r, radius, 0.0, 0.0);
    }

    /// Come `picture`, ingrandita di `zoom` (frazione) e spostata di `dx`.
    pub fn picture_moved(&self, b: &ID2D1Bitmap, r: Rect, radius: f32, zoom: f32, dx: f32) {
        unsafe {
            let size = b.GetSize();
            let props = D2D1_BRUSH_PROPERTIES {
                opacity: 1.0,
                transform: Matrix3x2 {
                    M11: 1.0 + zoom,
                    M12: 0.0,
                    M21: 0.0,
                    M22: 1.0 + zoom,
                    M31: r.x - (size.width * (1.0 + zoom) - r.w) / 2.0 + dx,
                    M32: r.y - (size.height * (1.0 + zoom) - r.h) / 2.0,
                },
            };
            let Ok(brush) = self.rt.CreateBitmapBrush(b, None, Some(&props)) else { return };
            let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
            self.rt.FillRoundedRectangle(&rr, &brush);
        }
    }

    pub fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, c: Color, width: f32) {
        unsafe { self.rt.DrawLine(D2D_POINT_2F { x: x0, y: y0 }, D2D_POINT_2F { x: x1, y: y1 }, self.set(c), width, None) };
    }

    /// Immagine di una sfumatura, calcolata una volta sola: `at` dà la posizione (0..1) di ogni punto.
    /// Così la resa non dipende dai pennelli sfumati di Direct2D.
    fn gradient(&self, round: bool, stops: &[(f32, Color)]) -> Option<ID2D1Bitmap> {
        let key = (round, stops.iter().map(|s| (s.0.to_bits(), [s.1 .0, s.1 .1, s.1 .2, s.1 .3])).collect::<Vec<_>>());
        if let Some(b) = self.gradients.borrow().get(&key) {
            return Some(b.clone());
        }
        let (w, h) = if round { (64u32, 64u32) } else { (64, 2) };
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let t = if round {
                    let (dx, dy) = ((x as f32 + 0.5) / 32.0 - 1.0, (y as f32 + 0.5) / 32.0 - 1.0);
                    (dx * dx + dy * dy).sqrt().min(1.0)
                } else {
                    x as f32 / (w - 1) as f32
                };
                pixels.extend_from_slice(&premultiplied(stops, t));
            }
        }
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT { format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let size = D2D_SIZE_U { width: w, height: h };
        let b = unsafe { self.rt.CreateBitmap(size, Some(pixels.as_ptr() as *const _), w * 4, &props) }.ok()?;
        self.gradients.borrow_mut().insert(key, b.clone());
        Some(b)
    }

    fn stretch(&self, b: &ID2D1Bitmap, r: Rect, opacity: f32) {
        unsafe { self.rt.DrawBitmap(b, Some(&r.d2d()), (opacity * self.gain.get()).clamp(0.0, 1.0), D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None) };
    }

    /// Sfumatura a ellisse: il primo colore è al centro (cx, cy), l'ultimo sul bordo.
    pub fn glow(&self, cx: f32, cy: f32, rx: f32, ry: f32, opacity: f32, stops: &[(f32, Color)]) {
        if let Some(b) = self.gradient(true, stops) {
            self.stretch(&b, Rect::new(cx - rx, cy - ry, 2.0 * rx, 2.0 * ry), opacity);
        }
    }

    /// Sfumatura che riempie `r`, con il primo colore sul lato opposto ad `angle` (gradi, 0 = verso destra).
    pub fn ramp(&self, r: Rect, angle: f32, opacity: f32, stops: &[(f32, Color)]) {
        let Some(b) = self.gradient(false, stops) else { return };
        let (s, c) = angle.to_radians().sin_cos();
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        let turn = Matrix3x2 { M11: c, M12: s, M21: -s, M22: c, M31: cx - cx * c + cy * s, M32: cy - cx * s - cy * c };
        // nel sistema ruotato il rettangolo da coprire ha questi lati
        let (w, h) = (r.w * c.abs() + r.h * s.abs(), r.w * s.abs() + r.h * c.abs());
        let turn = match self.mirror.get() {
            Some(cx) => Matrix3x2 { M11: -turn.M11, M12: turn.M12, M21: -turn.M21, M22: turn.M22, M31: 2.0 * cx - turn.M31, M32: turn.M32 },
            None => turn,
        };
        unsafe {
            self.rt.SetTransform(&turn);
            self.stretch(&b, Rect::new(cx - w / 2.0, cy - h / 2.0, w, h), opacity);
            self.rt.SetTransform(&self.base());
        }
    }

    pub fn disc(&self, x: f32, y: f32, radius: f32, c: Color) {
        self.fill(Rect::new(x - radius, y - radius, 2.0 * radius, 2.0 * radius), radius, c);
    }
    pub fn ring(&self, x: f32, y: f32, radius: f32, c: Color, width: f32) {
        self.stroke(Rect::new(x - radius, y - radius, 2.0 * radius, 2.0 * radius), radius, c, width);
    }

    /// Tracciato SVG con origine in (x, y) e scala `k`: pieno, oppure a contorno spesso `stroke` DIP.
    pub fn path(&mut self, d: &'static str, x: f32, y: f32, k: f32, c: Color, stroke: Option<f32>) {
        let key = d.as_ptr() as usize;
        if !self.icons.contains_key(&key) {
            let g = crate::svg::geometry(&self.factory, d).into_iter().collect();
            self.icons.insert(key, g);
        }
        let m = Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: x, M32: y };
        unsafe {
            self.brush.SetColor(&c.f());
            self.rt.SetTransform(&m);
            for g in &self.icons[&key] {
                match stroke {
                    Some(w) => self.rt.DrawGeometry(g, &self.brush, w / k, None),
                    None => self.rt.FillGeometry(g, &self.brush, None),
                }
            }
            self.rt.SetTransform(&Matrix3x2::identity());
        }
    }

    /// Icona 20x20 scalata a `size`, con angolo in alto a sinistra in (x, y).
    pub fn icon(&mut self, paths: &'static [&'static str], x: f32, y: f32, size: f32, c: Color) {
        let key = paths.as_ptr() as usize;
        if !self.icons.contains_key(&key) {
            let g = paths.iter().filter_map(|d| crate::svg::geometry(&self.factory, d).ok()).collect();
            self.icons.insert(key, g);
        }
        let k = size / 20.0;
        let m = Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: x, M32: y };
        unsafe {
            self.brush.SetColor(&c.f());
            self.rt.SetTransform(&m);
            for g in &self.icons[&key] {
                self.rt.FillGeometry(g, &self.brush, None);
            }
            self.rt.SetTransform(&Matrix3x2::identity());
        }
    }
}
