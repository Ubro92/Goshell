//! Impostazioni del giroscopio in goshell.ini; il lavoro lo fa la libreria `legion-gyro`.
use crate::input;
use crate::settings::Settings;
pub use legion_gyro::*;

/// Sorgenti: controller sinistro, destro, tablet.
pub const PREFIX: [&str; 3] = ["pad0_gyro", "pad1_gyro", "tablet_gyro"];

pub fn load(s: &Settings, source: usize) -> Config {
    let p = PREFIX[source];
    let num = |k: &str, d: u32| s.get(&format!("{p}{k}")).and_then(|v| v.parse().ok()).unwrap_or(d);
    let flag = |k: &str| s.flag(&format!("{p}{k}"), false);
    Config {
        on: flag(""),
        hold: num("_hold", 0).min(4) as usize,
        sensitivity: num("_sens", 50).clamp(1, 100),
        invert_x: flag("_x"),
        invert_y: flag("_y"),
        swap: flag("_swap"),
    }
}

/// Passa alla libreria quello che c'è scritto in goshell.ini.
pub fn apply(s: &Settings) {
    configure([load(s, 0), load(s, 1), load(s, 2)], held);
}

pub fn held(hold: usize) -> bool {
    let buttons = || input::state().map_or(0, |r| r.buttons);
    match hold {
        1 => input::triggers().0 > 40,
        2 => input::triggers().1 > 40,
        3 => buttons() & input::LB != 0,
        4 => buttons() & input::RB != 0,
        _ => true,
    }
}
