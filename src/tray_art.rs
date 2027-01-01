//! Disegno dell'icona di notifica: maschere del marchio colorate al momento.
//! `assets/tray.bin` ha, per ogni misura, cinque maschere: controller, raggi,
//! dettagli, G e sola G.

const MASKS: &[u8] = include_bytes!("../assets/tray.bin");
const SIZES: [usize; 6] = [16, 20, 24, 32, 40, 48];
const LAYERS: usize = 5;

type Rgb = (u8, u8, u8);

/// Misura disponibile più vicina, per eccesso, a quella chiesta da Windows.
pub fn size(wanted: i32) -> usize {
    SIZES.into_iter().find(|&s| s as i32 >= wanted).unwrap_or(48)
}

fn shade((r, g, b): Rgb, k: f32) -> Rgb {
    let f = |v: u8| (v as f32 * k) as u8;
    (f(r), f(g), f(b))
}

/// Immagine BGRA a colori non premoltiplicati, `size`×`size`.
/// `light`: barra di Windows chiara, quindi G scura.
pub fn draw(size: usize, color: Rgb, only_g: bool, light: bool) -> Vec<u8> {
    let start: usize = SIZES.iter().take_while(|&&s| s != size).map(|s| s * s * LAYERS).sum();
    let mask = |n: usize| &MASKS[start + n * size * size..][..size * size];
    let ink = if light { (27, 32, 41) } else { (255, 255, 255) };
    let layers: &[(usize, Rgb)] = &if only_g {
        vec![(4, color)]
    } else {
        vec![(0, color), (1, shade(color, 0.55)), (2, shade(color, 0.35)), (3, ink)]
    };
    let mut out = vec![0u8; size * size * 4];
    for (px, dst) in out.chunks_exact_mut(4).enumerate() {
        let (mut r, mut g, mut b, mut a) = (0f32, 0f32, 0f32, 0f32);
        for &(n, c) in layers {
            let k = mask(n)[px] as f32 / 255.0;
            r = c.0 as f32 * k + r * (1.0 - k);
            g = c.1 as f32 * k + g * (1.0 - k);
            b = c.2 as f32 * k + b * (1.0 - k);
            a = k + a * (1.0 - k);
        }
        if a > 0.0 {
            dst.copy_from_slice(&[(b / a).round() as u8, (g / a).round() as u8, (r / a).round() as u8, (a * 255.0).round() as u8]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_size_draws_with_the_chosen_color() {
        assert_eq!(MASKS.len(), SIZES.iter().map(|s| s * s * LAYERS).sum::<usize>());
        for s in SIZES {
            for only_g in [false, true] {
                let img = draw(s, (10, 200, 30), only_g, false);
                assert!(img.chunks_exact(4).any(|p| p == [30, 200, 10, 255]), "{s} {only_g}");
                assert_eq!(img[3], 0, "angolo trasparente");
            }
        }
        assert_eq!((size(15), size(28), size(99)), (16, 32, 48));
    }
}
