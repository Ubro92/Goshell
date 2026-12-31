//! Giroscopio usato come mouse. Il firmware sa muovere solo le levette: qui si leggono
//! i sensori nel rapporto di ingresso dei controller e si sposta il puntatore.
//! Disposizione dei byte da Handheld Daemon; l'attivazione dei sensori è quella del
//! driver Linux `hid-lenovo-go`.
use crate::input;
use crate::lights::Lights;
use crate::settings::Settings;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_MOVE, MOUSEINPUT};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Config {
    pub on: bool,
    /// 0 sinistro, 1 destro.
    pub side: usize,
    /// Indice in `lights::GYRO_HOLD`.
    pub hold: usize,
    pub sensitivity: u32,
    pub invert_x: bool,
    pub invert_y: bool,
}

impl Config {
    pub fn load(s: &Settings) -> Config {
        let num = |k: &str, d: u32| s.get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
        Config {
            on: s.flag("gyro_mouse", false),
            side: num("gyro_mouse_side", 1).min(1) as usize,
            hold: num("gyro_mouse_hold", 0).min(4) as usize,
            sensitivity: num("gyro_mouse_sens", 50).clamp(1, 100),
            invert_x: s.flag("gyro_mouse_x", false),
            invert_y: s.flag("gyro_mouse_y", false),
        }
    }
    fn pack(self) -> u32 {
        self.on as u32 | (self.side as u32) << 1 | (self.invert_x as u32) << 2 | (self.invert_y as u32) << 3 | (self.hold as u32) << 4 | self.sensitivity << 8
    }
    fn unpack(v: u32) -> Config {
        Config {
            on: v & 1 != 0,
            side: (v >> 1 & 1) as usize,
            invert_x: v & 4 != 0,
            invert_y: v & 8 != 0,
            hold: (v >> 4 & 7) as usize,
            sensitivity: v >> 8 & 0xff,
        }
    }
}

static CONFIG: AtomicU32 = AtomicU32::new(0);

/// Chiamata dal processo residente, l'unico che muove il puntatore.
pub fn configure(s: &Settings) {
    CONFIG.store(Config::load(s).pack(), Ordering::Relaxed);
}

/// Con il mouse attivo si legge ogni rapporto, senza pause.
pub fn active() -> bool {
    CONFIG.load(Ordering::Relaxed) & 1 != 0
}

/// (orizzontale, verticale) grezzi del lato scelto, già nel verso del puntatore.
fn rates(r: &[u8], side: usize) -> Option<(f32, f32)> {
    let (h, v) = if side == 0 { (45, 41) } else { (58, 56) };
    let at = |i: usize| Some(i16::from_be_bytes([*r.get(i)?, *r.get(i + 1)?]) as f32);
    Some((at(h)?, at(v)?))
}

fn held(r: &[u8], buttons: u32, hold: usize) -> bool {
    match hold {
        1 => r[23] > 40,
        2 => r[22] > 40,
        3 => buttons & input::LB != 0,
        4 => buttons & input::RB != 0,
        _ => true,
    }
}

/// Gradi al secondo per unità del sensore (fondo scala 2000 °/s).
const DPS: f32 = 0.061;

#[derive(Default)]
struct Motion {
    /// Deriva a riposo, stimata quando il controller è quasi fermo.
    bias: (f32, f32),
    /// Frazioni di pixel non ancora inviate.
    rest: (f32, f32),
}

impl Motion {
    fn step(&mut self, raw: (f32, f32), dt: f32, c: &Config) -> (i32, i32) {
        let (mut x, mut y) = (raw.0 - self.bias.0, raw.1 - self.bias.1);
        if x.abs() < 40.0 && y.abs() < 40.0 {
            self.bias.0 += x * 0.01;
            self.bias.1 += y * 0.01;
        }
        // zona morta di circa 1 °/s, per il tremolio delle mani
        let dead = |v: f32| v.signum() * (v.abs() - 16.0).max(0.0);
        (x, y) = (dead(x), dead(y));
        // 50 di sensibilità = 15 pixel per grado
        let k = DPS * dt * c.sensitivity as f32 * 0.3;
        let sign = |inv: bool| if inv { -1.0 } else { 1.0 };
        self.rest.0 += x * k * sign(c.invert_x);
        self.rest.1 += y * k * sign(c.invert_y);
        let out = (self.rest.0 as i32, self.rest.1 as i32);
        self.rest.0 -= out.0 as f32;
        self.rest.1 -= out.1 as f32;
        out
    }
}

/// Stato del thread che legge i controller.
#[derive(Default)]
pub struct Driver {
    motion: Motion,
    last: Option<Instant>,
    /// Lato preparato e se i suoi sensori erano già accesi.
    ready: Option<(usize, bool)>,
    retry: Option<Instant>,
    silent_since: Option<Instant>,
}

impl Driver {
    /// Accende i sensori del lato scelto e, spento il mouse, li rimette come erano.
    fn prepare(&mut self, c: &Config) {
        let wanted = c.on.then_some(c.side);
        if self.ready.map(|r| r.0) == wanted || self.retry.is_some_and(|t| Instant::now() < t) {
            return;
        }
        self.retry = Some(Instant::now() + Duration::from_secs(3));
        let Some(l) = Lights::open() else { return };
        if let Some((side, was_on)) = self.ready {
            // si spengono solo se il firmware non li sta usando per una levetta
            if !was_on && l.gyro(side).is_some_and(|g| g.target == 0) && !l.set_imu(side, false) {
                return;
            }
            self.ready = None;
            self.retry = None;
        }
        if let Some(side) = wanted {
            let was_on = l.imu(side).unwrap_or(false);
            // il movimento non deve arrivare anche alla levetta
            l.set_gyro_target(side, 0);
            if was_on || l.set_imu(side, true) {
                self.ready = Some((side, was_on));
                self.retry = None;
            }
        }
    }

    pub fn feed(&mut self, r: &[u8]) {
        let c = Config::unpack(CONFIG.load(Ordering::Relaxed));
        self.prepare(&c);
        let now = Instant::now();
        let dt = self.last.replace(now).map_or(0.0, |t| now.duration_since(t).as_secs_f32()).min(0.05);
        if !c.on {
            return;
        }
        let Some(report) = input::parse(r) else { return };
        let Some(raw) = rates(r, c.side) else { return };
        // sensori muti a lungo (controller riacceso): si riattivano
        if raw == (0.0, 0.0) {
            let since = *self.silent_since.get_or_insert(now);
            if now.duration_since(since) > Duration::from_secs(3) {
                self.silent_since = Some(now);
                self.ready = None;
            }
            return;
        }
        self.silent_since = None;
        let (dx, dy) = self.motion.step(raw, dt, &c);
        if (dx, dy) != (0, 0) && held(r, report.buttons, c.hold) {
            let ev = [INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, dwFlags: MOUSEEVENTF_MOVE, ..Default::default() } } }];
            unsafe {
                SendInput(&ev, std::mem::size_of::<INPUT>() as i32);
            }
        }
    }

    /// Controller sparito: alla ripresa i sensori vanno riaccesi.
    pub fn lost(&mut self) {
        *self = Driver::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: Config = Config { on: true, side: 1, hold: 3, sensitivity: 50, invert_x: false, invert_y: true };

    #[test]
    fn config_round_trip() {
        assert_eq!(Config::unpack(C.pack()), C);
    }

    #[test]
    fn rest_is_still_and_turning_moves() {
        let mut m = Motion::default();
        for _ in 0..500 {
            assert_eq!(m.step((12.0, -9.0), 0.008, &C), (0, 0));
        }
        // circa 90 °/s per un secondo: 90° * 15 pixel
        let mut total = (0, 0);
        for _ in 0..125 {
            let d = m.step((1475.0, 1475.0), 0.008, &C);
            total = (total.0 + d.0, total.1 + d.1);
        }
        assert!((1250..1450).contains(&total.0), "{total:?}");
        assert!(total.1 < -1250);
    }

    #[test]
    fn reads_the_chosen_controller() {
        let mut r = [0u8; 64];
        r[58..60].copy_from_slice(&300i16.to_be_bytes());
        r[41..43].copy_from_slice(&(-7i16).to_be_bytes());
        assert_eq!(rates(&r, 1), Some((300.0, 0.0)));
        assert_eq!(rates(&r, 0), Some((0.0, -7.0)));
        assert_eq!(rates(&r[..32], 0), None);
    }
}
