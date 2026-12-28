//! Disegno con Direct2D/DirectWrite. Le risorse esistono solo mentre la tendina è aperta.
use std::collections::HashMap;
use windows::core::{w, HSTRING};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{BOOL, HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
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

pub struct Canvas {
    factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    pub rt: ID2D1HwndRenderTarget,
    brush: ID2D1SolidColorBrush,
    family: HSTRING,
    formats: HashMap<(u32, bool, Align), IDWriteTextFormat>,
    icons: HashMap<usize, Vec<ID2D1PathGeometry>>,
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
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };
            let rt = factory.CreateHwndRenderTarget(&props, &hprops)?;
            let brush = rt.CreateSolidColorBrush(&Color::rgb(0, 0, 0).f(), None)?;
            let family = family(&dwrite);
            Ok(Canvas { factory, dwrite, rt, brush, family, formats: HashMap::new(), icons: HashMap::new() })
        }
    }

    fn set(&self, c: Color) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&c.f()) };
        &self.brush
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
    pub fn text(&mut self, s: &str, r: Rect, size: f32, bold: bool, align: Align, c: Color) {
        let key = ((size * 10.0) as u32, bold, align);
        if !self.formats.contains_key(&key) {
            let weight = if bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL };
            let f = unsafe {
                self.dwrite.CreateTextFormat(&self.family, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("it-IT"))
            };
            let Ok(f) = f else { return };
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
        let text: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            self.brush.SetColor(&c.f());
            self.rt.DrawText(&text, &self.formats[&key], &r.d2d(), &self.brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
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
