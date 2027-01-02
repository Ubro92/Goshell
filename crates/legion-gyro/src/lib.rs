//! I tre giroscopi della Legion Go usati come mouse: i due controller (dai sensori nel
//! rapporto di ingresso) e il corpo tablet (dai sensori di Windows). Le levette restano
//! al firmware (vedi `Firmware`).
mod firmware;
pub use firmware::*;

use legion_controller::Controller;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use windows::Devices::Sensors::Gyrometer;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_MOVE, MOUSEINPUT};

/// Dice se il tasto di attivazione (indice in `GYRO_HOLD`) è premuto.
pub type Held = fn(usize) -> bool;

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
    /// Il firmware o un altro programma usano i sensori: non vanno spenti.
    pub stick: bool,
    /// I sensori vanno inviati al PC anche se Goshell non muove il puntatore.
    pub share: bool,
}

const TABLET: usize = 2;

impl Config {
    fn pack(self) -> u32 {
        self.on as u32 | (self.swap as u32) << 1 | (self.invert_x as u32) << 2 | (self.invert_y as u32) << 3 | (self.hold as u32) << 4 | self.sensitivity << 8 | (self.stick as u32) << 16 | (self.share as u32) << 17
    }
    fn unpack(v: u32) -> Config {
        Config {
            on: v & 1 != 0,
            swap: v & 2 != 0,
            invert_x: v & 4 != 0,
            invert_y: v & 8 != 0,
            hold: (v >> 4 & 7) as usize,
            sensitivity: v >> 8 & 0xff,
            stick: v & 1 << 16 != 0,
            share: v & 1 << 17 != 0,
        }
    }
}

static CONFIG: [AtomicU32; 3] = [AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0)];
static RUNNING: AtomicBool = AtomicBool::new(false);

/// Imposta le tre sorgenti (sinistro, destro, tablet). La chiama un solo processo,
/// quello che muove il puntatore.
/// Il thread del tablet esiste solo mentre il suo giroscopio è acceso.
pub fn configure(configs: [Config; 3], held: Held) {
    for (slot, c) in CONFIG.iter().zip(configs) {
        slot.store(c.pack(), Ordering::Relaxed);
    }
    if current(TABLET).on && !RUNNING.swap(true, Ordering::SeqCst) {
        let started = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || {
            run(held);
            RUNNING.store(false, Ordering::SeqCst);
        });
        if started.is_err() {
            RUNNING.store(false, Ordering::SeqCst);
        }
    }
}

/// Con il mouse di un controller attivo si legge ogni rapporto, senza pause.
pub fn pads_active() -> bool {
    current(0).on || current(1).on
}

fn current(source: usize) -> Config {
    Config::unpack(CONFIG[source].load(Ordering::Relaxed))
}

fn move_pointer(dx: i32, dy: i32) {
    let ev = [INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, dwFlags: MOUSEEVENTF_MOVE, ..Default::default() } } }];
    unsafe {
        SendInput(&ev, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Gradi al secondo sui tre assi.
fn read(g: &Gyrometer) -> Option<[f32; 3]> {
    let r = g.GetCurrentReading().ok()?;
    Some([r.AngularVelocityX().ok()? as f32, r.AngularVelocityY().ok()? as f32, r.AngularVelocityZ().ok()? as f32])
}

fn run(held: Held) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut motion = Motion::default();
    let mut sensor: Option<Gyrometer> = None;
    let mut last = Instant::now();
    while current(TABLET).on {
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
        let c = current(TABLET);
        // tenuto in orizzontale, l'asse verticale dello schermo è la X del pannello
        let (h, v) = if c.swap { (rate[1], rate[0]) } else { (rate[0], rate[1]) };
        let (dx, dy) = motion.step((-h, -v), dt, &c);
        if (dx, dy) != (0, 0) && held(c.hold) {
            move_pointer(dx, dy);
        }
    }
    // si restituisce al sensore il suo ritmo
    if let Some(g) = sensor {
        let _ = g.SetReportInterval(0);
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
    /// `rate` in gradi al secondo, già nel verso del puntatore.
    fn step(&mut self, rate: (f32, f32), dt: f32, c: &Config) -> (i32, i32) {
        let (mut x, mut y) = (rate.0 - self.bias.0, rate.1 - self.bias.1);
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

/// Gradi al secondo per unità del sensore dei controller (fondo scala 2000 °/s).
const DPS: f32 = 0.061;

/// (orizzontale, verticale) grezzi di un controller, già nel verso del puntatore.
fn pad_rates(r: &[u8], side: usize) -> Option<(f32, f32)> {
    let (h, v) = if side == 0 { (45, 41) } else { (58, 56) };
    let at = |i: usize| Some(i16::from_be_bytes([*r.get(i)?, *r.get(i + 1)?]) as f32);
    Some((at(h)?, at(v)?))
}

#[derive(Default)]
struct Pad {
    motion: Motion,
    /// Controller preparato a mandare i sensori.
    ready: bool,
    retry: Option<Instant>,
    silent_since: Option<Instant>,
}

impl Pad {
    /// Accende i sensori e il loro invio al PC; quando non servono più, li spegne.
    fn prepare(&mut self, side: usize, mouse: bool, share: bool, stick: bool) {
        let on = mouse || share;
        if self.ready == on || self.retry.is_some_and(|t| Instant::now() < t) {
            return;
        }
        self.retry = Some(Instant::now() + Duration::from_secs(3));
        let Some(l) = Controller::open() else { return };
        let done = if on {
            // il movimento non lo gestisce il firmware
            l.set_gyro_target(side, 0);
            l.set_imu(side, true) && l.set_imu_report(side, true)
        } else {
            let sent = l.set_imu_report(side, false);
            // se una levetta li usa, i sensori restano accesi
            if !stick {
                l.set_imu(side, false);
            }
            sent
        };
        if done {
            self.ready = on;
            self.retry = None;
        }
    }
}

/// Stato dei due controller, tenuto dal thread che li legge.
#[derive(Default)]
pub struct Pads {
    pads: [Pad; 2],
    last: Option<Instant>,
}

impl Pads {
    pub fn feed(&mut self, r: &[u8], held: Held) {
        let now = Instant::now();
        let dt = self.last.replace(now).map_or(0.0, |t| now.duration_since(t).as_secs_f32()).min(0.05);
        for (side, pad) in self.pads.iter_mut().enumerate() {
            let c = current(side);
            pad.prepare(side, c.on, c.share, c.stick);
            if !c.on {
                continue;
            }
            let Some(raw) = pad_rates(r, side) else { continue };
            // sensori muti a lungo (controller riacceso): si riattivano
            if raw == (0.0, 0.0) {
                let since = *pad.silent_since.get_or_insert(now);
                if now.duration_since(since) > Duration::from_secs(3) {
                    pad.silent_since = Some(now);
                    pad.ready = false;
                }
                continue;
            }
            pad.silent_since = None;
            let (dx, dy) = pad.motion.step((raw.0 * DPS, raw.1 * DPS), dt, &c);
            if (dx, dy) != (0, 0) && held(c.hold) {
                move_pointer(dx, dy);
            }
        }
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

    const C: Config = Config { on: true, hold: 3, sensitivity: 50, invert_x: false, invert_y: true, swap: false, stick: true, share: true };

    #[test]
    fn config_round_trip() {
        assert_eq!(Config::unpack(C.pack()), C);
    }

    #[test]
    fn rest_is_still_and_turning_moves() {
        let mut m = Motion::default();
        for _ in 0..500 {
            assert_eq!(m.step((0.7, -0.5), 0.008, &C), (0, 0));
        }
        // 90 °/s per un secondo: 90° * 15 pixel
        let mut total = (0, 0);
        for _ in 0..125 {
            let d = m.step((90.0, 90.0), 0.008, &C);
            total = (total.0 + d.0, total.1 + d.1);
        }
        assert!((1250..1450).contains(&total.0), "{total:?}");
        assert!(total.1 < -1250);
    }

    #[test]
    fn reads_each_controller() {
        let mut r = [0u8; 64];
        r[58..60].copy_from_slice(&300i16.to_be_bytes());
        r[41..43].copy_from_slice(&(-7i16).to_be_bytes());
        assert_eq!(pad_rates(&r, 1), Some((300.0, 0.0)));
        assert_eq!(pad_rates(&r, 0), Some((0.0, -7.0)));
        assert_eq!(pad_rates(&r[..32], 0), None);
    }
}
