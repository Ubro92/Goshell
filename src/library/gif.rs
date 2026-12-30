//! Copertina animata: un solo fotogramma in memoria, composto e aggiornato a ogni passo.
use windows::core::{HSTRING, PCWSTR, PROPVARIANT};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

pub struct Gif {
    wic: IWICImagingFactory,
    decoder: IWICBitmapDecoder,
    frames: u32,
    next: u32,
    pub w: u32,
    pub h: u32,
    /// Il fotogramma composto, BGRA premoltiplicato.
    pub pixels: Vec<u8>,
    /// Quando passare al successivo (secondi).
    due: f32,
    /// Zona da svuotare prima del prossimo fotogramma (x, y, larghezza, altezza).
    clear: Option<(u32, u32, u32, u32)>,
}

fn number(reader: &IWICMetadataQueryReader, name: &str) -> Option<u32> {
    let mut v = PROPVARIANT::default();
    let name = HSTRING::from(name);
    unsafe { reader.GetMetadataByName(PCWSTR(name.as_ptr()), &mut v) }.ok()?;
    u32::try_from(&v).ok()
}

impl Gif {
    pub fn open(path: &std::path::Path) -> Option<Gif> {
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let name = HSTRING::from(path.as_os_str());
            let decoder = wic.CreateDecoderFromFilename(&name, None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
            let frames = decoder.GetFrameCount().ok()?;
            let screen = decoder.GetMetadataQueryReader().ok();
            let (mut w, mut h) = (0, 0);
            decoder.GetFrame(0).ok()?.GetSize(&mut w, &mut h).ok()?;
            if let Some(s) = &screen {
                w = number(s, "/logscrdesc/Width").unwrap_or(w);
                h = number(s, "/logscrdesc/Height").unwrap_or(h);
            }
            // GIF enormi peserebbero troppo in memoria
            if frames < 2 || w == 0 || h == 0 || w > 2048 || h > 2048 {
                return None;
            }
            Some(Gif { wic, decoder, frames, next: 0, w, h, pixels: vec![0; (w * h * 4) as usize], due: 0.0, clear: None })
        }
    }

    /// Vero se il fotogramma è cambiato.
    pub fn advance(&mut self, now: f32) -> bool {
        if now < self.due {
            return false;
        }
        let delay = self.compose().unwrap_or(100);
        self.due = now + delay as f32 / 1000.0;
        self.next = (self.next + 1) % self.frames;
        true
    }

    /// Aggiunge il fotogramma `next` e ne restituisce la durata in millisecondi.
    fn compose(&mut self) -> Option<u32> {
        if self.next == 0 {
            self.pixels.fill(0);
            self.clear = None;
        }
        if let Some((x, y, w, h)) = self.clear.take() {
            for row in y..(y + h).min(self.h) {
                let a = ((row * self.w + x.min(self.w)) * 4) as usize;
                let b = ((row * self.w + (x + w).min(self.w)) * 4) as usize;
                self.pixels[a..b].fill(0);
            }
        }
        unsafe {
            let frame = self.decoder.GetFrame(self.next).ok()?;
            let meta = frame.GetMetadataQueryReader().ok();
            let value = |n: &str| meta.as_ref().and_then(|m| number(m, n)).unwrap_or(0);
            let (left, top) = (value("/imgdesc/Left"), value("/imgdesc/Top"));
            let converter = self.wic.CreateFormatConverter().ok()?;
            converter.Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
            let (mut fw, mut fh) = (0, 0);
            converter.GetSize(&mut fw, &mut fh).ok()?;
            if fw == 0 || fh == 0 || fw > self.w || fh > self.h {
                return None;
            }
            let mut data = vec![0u8; (fw * fh * 4) as usize];
            converter.CopyPixels(std::ptr::null(), fw * 4, &mut data).ok()?;
            for row in 0..fh.min(self.h.saturating_sub(top)) {
                for col in 0..fw.min(self.w.saturating_sub(left)) {
                    let s = ((row * fw + col) * 4) as usize;
                    // i punti trasparenti lasciano quello che c'era
                    if data[s + 3] > 0 {
                        let d = (((row + top) * self.w + col + left) * 4) as usize;
                        self.pixels[d..d + 4].copy_from_slice(&data[s..s + 4]);
                    }
                }
            }
            if value("/grctlext/Disposal") == 2 {
                self.clear = Some((left, top, fw, fh));
            }
            let delay = value("/grctlext/Delay") * 10;
            Some(if delay < 20 { 100 } else { delay })
        }
    }
}
