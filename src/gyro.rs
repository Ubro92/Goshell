//! Impostazioni del giroscopio in goshell.ini; il lavoro lo fa la libreria `legion-gyro`.
//! Per ogni sensore si salvano a parte: acceso o spento, comportamento e regolazioni.
use crate::input;
use crate::settings::Settings;
use legion_controller::Controller;
pub use legion_gyro::*;

/// Sorgenti: controller sinistro, destro, tablet.
pub const PREFIX: [&str; 3] = ["pad0_gyro", "pad1_gyro", "tablet_gyro"];
pub const TABLET: usize = 2;

pub fn enabled(s: &Settings, source: usize) -> bool {
    s.flag(PREFIX[source], false)
}

/// Il tablet muove solo il mouse: come levetta servirebbe un controller virtuale.
pub fn output(s: &Settings, source: usize) -> Output {
    let n: usize = s.get(&format!("{}_out", PREFIX[source])).and_then(|v| v.parse().ok()).unwrap_or(0);
    if source == TABLET { Output::Mouse } else { Output::ALL[n.min(3)] }
}

/// Le regolazioni del sensore; `on` vale solo quando è Goshell a muovere il puntatore.
pub fn load(s: &Settings, source: usize) -> Config {
    let p = PREFIX[source];
    let num = |k: &str, d: u32| s.get(&format!("{p}{k}")).and_then(|v| v.parse().ok()).unwrap_or(d);
    let flag = |k: &str| s.flag(&format!("{p}{k}"), false);
    Config {
        on: enabled(s, source) && output(s, source) == Output::Mouse,
        hold: num("_hold", 0).min(4) as usize,
        sensitivity: num("_sens", 50).clamp(1, 100),
        invert_x: flag("_x"),
        invert_y: flag("_y"),
        swap: flag("_swap"),
        stick: enabled(s, source) && output(s, source) != Output::Mouse,
        share: enabled(s, source) && output(s, source) == Output::Free,
    }
}

/// Porta al firmware di un controller quello che c'è scritto in goshell.ini.
pub fn send(c: &Controller, s: &Settings, side: usize) -> bool {
    let cfg = load(s, side);
    set_stick(c, side, enabled(s, side).then(|| (output(s, side), &cfg)))
}

/// All'avvio: il puntatore riparte e le levette scelte tornano nel firmware.
/// I controller mai toccati da Goshell restano come sono.
pub fn restore(s: &Settings) {
    apply(s);
    let used: Vec<usize> = (0..TABLET).filter(|&i| s.get(PREFIX[i]).is_some()).collect();
    if used.is_empty() {
        return;
    }
    if let Some(c) = Controller::open() {
        for side in used {
            send(&c, s, side);
        }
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
