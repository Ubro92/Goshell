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

    /// Disegna l'immagine centrata in `r`, con gli angoli arrotondati.
    pub fn picture(&self, b: &ID2D1Bitmap, r: Rect, radius: f32) {
        unsafe {
            let size = b.GetSize();
            let props = D2D1_BRUSH_PROPERTIES {
                opacity: 1.0,
                transform: Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: r.x - (size.width - r.w) / 2.0, M32: r.y - (size.height - r.h) / 2.0 },
            };
            let Ok(brush) = self.rt.CreateBitmapBrush(b, None, Some(&props)) else { return };
            let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
            self.rt.FillRoundedRectangle(&rr, &brush);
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
