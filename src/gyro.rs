//! Giroscopio del corpo tablet usato come mouse, letto con i sensori di Windows.
//! I due controller hanno il proprio, gestito dal firmware (vedi `lights`).
use crate::input;
use crate::settings::Settings;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use windows::Devices::Sensors::Gyrometer;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_MOVE, MOUSEINPUT};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Config {
    pub on: bool,
    /// Indice in `lights::GYRO_HOLD`.
    pub hold: usize,
    pub sensitivity: u32,
    pub invert_x: bool,
    pub invert_y: bool,
    /// Scambia gli assi: il pannello nasce verticale e non tutti i driver lo compensano.
    pub swap: bool,
}

impl Config {
    pub fn load(s: &Settings) -> Config {
        let num = |k: &str, d: u32| s.get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
        Config {
            on: s.flag("tablet_gyro", false),
            hold: num("tablet_gyro_hold", 0).min(4) as usize,
            sensitivity: num("tablet_gyro_sens", 50).clamp(1, 100),
            invert_x: s.flag("tablet_gyro_x", false),
            invert_y: s.flag("tablet_gyro_y", false),
            swap: s.flag("tablet_gyro_swap", false),
        }
    }
    fn pack(self) -> u32 {
        self.on as u32 | (self.swap as u32) << 1 | (self.invert_x as u32) << 2 | (self.invert_y as u32) << 3 | (self.hold as u32) << 4 | self.sensitivity << 8
    }
    fn unpack(v: u32) -> Config {
        Config {
            on: v & 1 != 0,
            swap: v & 2 != 0,
            invert_x: v & 4 != 0,
            invert_y: v & 8 != 0,
            hold: (v >> 4 & 7) as usize,
            sensitivity: v >> 8 & 0xff,
        }
    }
}

static CONFIG: AtomicU32 = AtomicU32::new(0);
static RUNNING: AtomicBool = AtomicBool::new(false);

/// Chiamata dal processo residente, l'unico che muove il puntatore.
/// Il thread esiste solo mentre il giroscopio del tablet è acceso.
pub fn configure(s: &Settings) {
    let c = Config::load(s);
    CONFIG.store(c.pack(), Ordering::Relaxed);
    if c.on && !RUNNING.swap(true, Ordering::SeqCst) {
        let started = std::thread::Builder::new().stack_size(128 * 1024).spawn(|| {
            run();
            RUNNING.store(false, Ordering::SeqCst);
        });
        if started.is_err() {
            RUNNING.store(false, Ordering::SeqCst);
        }
    }
}

fn current() -> Config {
    Config::unpack(CONFIG.load(Ordering::Relaxed))
}

/// Gradi al secondo sui tre assi.
fn read(g: &Gyrometer) -> Option<[f32; 3]> {
    let r = g.GetCurrentReading().ok()?;
    Some([r.AngularVelocityX().ok()? as f32, r.AngularVelocityY().ok()? as f32, r.AngularVelocityZ().ok()? as f32])
}

fn run() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut motion = Motion::default();
    let mut sensor: Option<Gyrometer> = None;
    let mut last = Instant::now();
    while current().on {
        let Some(g) = &sensor else {
            sensor = Gyrometer::GetDefault().ok();
            match &sensor {
                Some(g) => {
                    let _ = g.SetReportInterval(g.MinimumReportInterval().unwrap_or(16).max(8));
                }
                None => std::thread::sleep(Duration::from_secs(2)),
            }
            continue;
        };
        std::thread::sleep(Duration::from_millis(8));
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f32().min(0.05);
        last = now;
        let Some(rate) = read(g) else {
            sensor = None;
            std::thread::sleep(Duration::from_secs(1));
            continue;
        };
        let c = current();
        let (dx, dy) = motion.step(rate, dt, &c);
        if (dx, dy) != (0, 0) && held(c.hold) {
            let ev = [INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, dwFlags: MOUSEEVENTF_MOVE, ..Default::default() } } }];
            unsafe {
                SendInput(&ev, std::mem::size_of::<INPUT>() as i32);
            }
        }
    }
    // si restituisce al sensore il suo ritmo
    if let Some(g) = sensor {
        let _ = g.SetReportInterval(0);
    }
}

fn held(hold: usize) -> bool {
    let buttons = || input::state().map_or(0, |r| r.buttons);
    match hold {
        1 => input::triggers().0 > 40,
        2 => input::triggers().1 > 40,
        3 => buttons() & input::LB != 0,
        4 => buttons() & input::RB != 0,
        _ => true,
    }
}

#[derive(Default)]
struct Motion {
    /// Deriva a riposo, stimata quando il tablet è quasi fermo.
    bias: (f32, f32),
    /// Frazioni di pixel non ancora inviate.
    rest: (f32, f32),
}

impl Motion {
    fn step(&mut self, rate: [f32; 3], dt: f32, c: &Config) -> (i32, i32) {
        // tenuto in orizzontale, l'asse verticale dello schermo è la X del pannello
        let (h, v) = if c.swap { (rate[1], rate[0]) } else { (rate[0], rate[1]) };
        let (mut x, mut y) = (-h - self.bias.0, -v - self.bias.1);
        if x.abs() < 2.5 && y.abs() < 2.5 {
            self.bias.0 += x * 0.01;
            self.bias.1 += y * 0.01;
        }
        // zona morta di 1 °/s, per il tremolio delle mani
        let dead = |v: f32| v.signum() * (v.abs() - 1.0).max(0.0);
        (x, y) = (dead(x), dead(y));
        // 50 di sensibilità = 15 pixel per grado
        let k = dt * c.sensitivity as f32 * 0.3;
        let sign = |inv: bool| if inv { -1.0 } else { 1.0 };
        self.rest.0 += x * k * sign(c.invert_x);
        self.rest.1 += y * k * sign(c.invert_y);
        let out = (self.rest.0 as i32, self.rest.1 as i32);
        self.rest.0 -= out.0 as f32;
        self.rest.1 -= out.1 as f32;
        out
    }
}

/// Per la diagnostica: dice se Windows vede un giroscopio nel tablet.
pub fn report() -> String {
    let mut s = String::from("\r\n== Giroscopio del tablet ==\r\n");
    match Gyrometer::GetDefault() {
        Ok(g) => {
            s += &format!("presente, intervallo minimo {:?} ms, id {:?}\r\n", g.MinimumReportInterval(), g.DeviceId().map(|i| i.to_string()));
            for _ in 0..3 {
                std::thread::sleep(Duration::from_millis(100));
                s += &format!("lettura {:?}\r\n", read(&g));
            }
        }
        Err(e) => s += &format!("Windows non ne trova ({})\r\n", e.code().0),
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: Config = Config { on: true, hold: 3, sensitivity: 50, invert_x: false, invert_y: true, swap: false };

    #[test]
    fn config_round_trip() {
        assert_eq!(Config::unpack(C.pack()), C);
    }

    #[test]
    fn rest_is_still_and_turning_moves() {
        let mut m = Motion::default();
        for _ in 0..500 {
            assert_eq!(m.step([0.7, -0.5, 0.0], 0.008, &C), (0, 0));
        }
        // 90 °/s per un secondo: 90° * 15 pixel
        let mut total = (0, 0);
        for _ in 0..125 {
            let d = m.step([-90.0, -90.0, 0.0], 0.008, &C);
            total = (total.0 + d.0, total.1 + d.1);
        }
        assert!((1250..1450).contains(&total.0), "{total:?}");
        assert!(total.1 < -1250);
    }
}
