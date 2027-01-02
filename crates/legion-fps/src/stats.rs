//! Dagli istanti dei fotogrammi alle cifre mostrate.

/// Un secondo nell'unità degli istanti (100 ns).
const SECOND: i64 = 10_000_000;
/// Quanto indietro si guarda per media, minimi e massimo.
pub const WINDOW: i64 = 60 * SECOND;
/// Oltre questo intervallo non è un fotogramma lento: è una pausa.
const PAUSE: i64 = 2 * SECOND;
/// Tempi dei fotogrammi tenuti per il grafico.
const RECENT: usize = 120;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    /// Dell'ultimo secondo.
    pub fps: f32,
    /// Durata media di un fotogramma nell'ultimo secondo, in millisecondi.
    pub frame_ms: f32,
    /// Dell'ultimo minuto.
    pub average: f32,
    /// FPS dell'1 % e dello 0,1 % di fotogrammi più lenti.
    pub low1: f32,
    pub low01: f32,
    /// Il secondo migliore.
    pub max: f32,
    /// Ultimi tempi dei fotogrammi in millisecondi.
    pub times: Vec<f32>,
}

/// Fotogrammi al secondo di `count` intervalli lunghi in tutto `total`.
fn rate(count: usize, total: i64) -> f32 {
    if total > 0 { count as f32 * SECOND as f32 / total as f32 } else { 0.0 }
}

impl Stats {
    /// `stamps` in ordine di tempo; `now` è l'istante della lettura.
    pub fn from(stamps: impl Iterator<Item = i64>, now: i64) -> Option<Stats> {
        let stamps: Vec<i64> = stamps.filter(|&t| now - t <= WINDOW).collect();
        let last = *stamps.last()?;
        // fermo: menu di sistema, gioco sospeso
        if now - last > PAUSE {
            return None;
        }
        let frames: Vec<(i64, i64)> = stamps.windows(2).map(|w| (w[1], w[1] - w[0])).filter(|f| f.1 > 0 && f.1 <= PAUSE).collect();
        if frames.is_empty() {
            return None;
        }
        let total: i64 = frames.iter().map(|f| f.1).sum();
        let recent: Vec<i64> = frames.iter().filter(|f| last - f.0 < SECOND).map(|f| f.1).collect();
        let recent_total: i64 = recent.iter().sum();

        let mut slow: Vec<i64> = frames.iter().map(|f| f.1).collect();
        slow.sort_unstable_by(|a, b| b.cmp(a));
        let low = |part: usize| {
            let n = (slow.len() / part).max(1);
            rate(n, slow[..n].iter().sum())
        };

        // un secondo alla volta, a ritroso; i secondi a metà non contano
        let (mut max, mut count, mut sum, mut end) = (0.0f32, 0usize, 0i64, last);
        for &(at, d) in frames.iter().rev() {
            if end - at >= SECOND {
                (count, sum, end) = (0, 0, at);
            }
            count += 1;
            sum += d;
            if sum >= SECOND / 2 {
                max = max.max(rate(count, sum));
            }
        }

        let fps = rate(recent.len(), recent_total);
        Some(Stats {
            fps,
            frame_ms: if fps > 0.0 { 1000.0 / fps } else { 0.0 },
            average: rate(frames.len(), total),
            low1: low(100),
            low01: low(1000),
            max: max.max(fps),
            times: frames[frames.len().saturating_sub(RECENT)..].iter().map(|f| f.1 as f32 / 10_000.0).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamps(intervals: impl Iterator<Item = i64>) -> Vec<i64> {
        intervals.scan(0, |t, d| {
            *t += d;
            Some(*t)
        })
        .collect()
    }

    #[test]
    fn steady_sixty() {
        let s = stamps(std::iter::repeat(SECOND / 60).take(600));
        let r = Stats::from(s.iter().copied(), *s.last().unwrap()).unwrap();
        for v in [r.fps, r.average, r.low1, r.low01, r.max] {
            assert!((v - 60.0).abs() < 0.1, "{r:?}");
        }
        assert!((r.frame_ms - 16.67).abs() < 0.1);
        assert_eq!(r.times.len(), RECENT);
    }

    #[test]
    fn one_slow_frame_shows_in_the_lows_only() {
        let s = stamps((0..2000).map(|i| if i == 1000 { SECOND / 10 } else { SECOND / 100 }));
        let r = Stats::from(s.iter().copied(), *s.last().unwrap()).unwrap();
        assert!((r.fps - 100.0).abs() < 0.5);
        assert!((r.low01 - 10.0).abs() < 0.1, "{r:?}");
        assert!(r.low1 > 60.0 && r.low1 < 100.0);
        assert!(r.average > 99.0);
    }

    #[test]
    fn nothing_drawn_lately_means_no_value() {
        let s = stamps(std::iter::repeat(SECOND / 60).take(60));
        assert_eq!(Stats::from(s.iter().copied(), *s.last().unwrap() + 3 * SECOND), None);
        assert_eq!(Stats::from(std::iter::empty(), 0), None);
    }
}
