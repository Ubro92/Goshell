//! Lo sfondo, uguale per menu e libreria: tema, nero, tinta accent o un'immagine.
use crate::draw::{Canvas, Color, Rect};
use crate::settings::Settings;
use crate::ui::Theme;
use std::path::PathBuf;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;

pub const NAMES: [&str; 4] = ["Tema", "Nero", "Tinta", "Immagine"];
pub const IMAGE: usize = 3;

pub fn mode(s: &Settings) -> usize {
    s.get("bg").and_then(|v| v.parse().ok()).unwrap_or(0).min(NAMES.len() - 1)
}

/// L'immagine scelta, copiata nella cartella `library`.
pub fn file() -> Option<PathBuf> {
    let dir = crate::library::data::dir();
    ["background.png", "background.jpg"].iter().map(|n| dir.join(n)).find(|p| p.is_file())
}

/// Sostituisce l'immagine di sfondo con quella scelta.
pub fn choose(source: &str) -> bool {
    let dir = crate::library::data::dir();
    let _ = std::fs::create_dir_all(&dir);
    for n in ["background.png", "background.jpg"] {
        let _ = std::fs::remove_file(dir.join(n));
    }
    let name = if source.to_lowercase().ends_with(".png") { "background.png" } else { "background.jpg" };
    std::fs::copy(source, dir.join(name)).is_ok()
}

/// L'immagine pronta per una finestra di queste dimensioni.
#[derive(Default)]
pub struct Cache(Option<(u32, u32, Option<ID2D1Bitmap>)>);

impl Cache {
    pub fn clear(&mut self) {
        self.0 = None;
    }
}

pub fn paint(cv: &mut Canvas, t: &Theme, mode: usize, cache: &mut Cache, width: f32, height: f32) {
    let all = Rect::new(0.0, 0.0, width, height);
    let flat = match mode {
        1 => Color::rgb(0, 0, 0),
        2 => {
            let mix = |a: u8, b: u8| ((a as u32 * 82 + b as u32 * 18) / 100) as u8;
            Color::rgb(mix(t.bg.0, t.ac.0), mix(t.bg.1, t.ac.1), mix(t.bg.2, t.ac.2))
        }
        _ => t.bg,
    };
    cv.fill(all, 0.0, flat);
    if mode != IMAGE {
        return;
    }
    let size = (width as u32, height as u32);
    if cache.0.as_ref().is_none_or(|c| (c.0, c.1) != size) {
        let image = file().and_then(|p| cv.image(&p, width, height));
        cache.0 = Some((size.0, size.1, image));
    }
    if let Some((_, _, Some(b))) = &cache.0 {
        cv.picture(b, all, 0.0);
        // velo del colore del tema, perché le scritte restino leggibili
        cv.fill(all, 0.0, Color(t.bg.0, t.bg.1, t.bg.2, 150));
    }
}
