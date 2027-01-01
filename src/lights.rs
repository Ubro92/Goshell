//! Luci dei controller in goshell.ini e diagnostica dei controller.
//! Il lavoro è nelle librerie `legion-controller`, `legion-rgb` e `legion-gyro`.
use crate::settings::Settings;
use legion_controller::{hid, hid::Dev, SIDES, USAGE_PAGE};
pub use legion_controller::{Controller as Lights, Controls, VIBRATION};
pub use legion_gyro::{Firmware, GYRO_HOLD};
use legion_gyro::{GET_GYRO, GYRO_MAP, GYRO_MOUSE_MAP, GYRO_OUTPUT, GYRO_TRIGGER};
pub use legion_mapping::{Remap, BACK, REMAP};
pub use legion_rgb::*;

/// Vero se l'utente ha già impostato le luci da Goshell.
pub fn managed(s: &Settings) -> bool {
    s.get("light").is_some()
}
pub fn load(s: &Settings) -> Config {
    s.get("light").and_then(Config::parse).unwrap_or_default()
}
pub fn save(c: &Config, s: &mut Settings) {
    s.set("light", c.text());
}

/// Colore dell'icona di notifica: quello scelto, oppure quello del tema
/// (i LED a tinta fissa, altrimenti l'accento di Windows).
pub fn tray_color(s: &Settings) -> (u8, u8, u8) {
    if let Some(c) = s.get("tray_color").and_then(|v| v.parse::<usize>().ok()).and_then(|i| PALETTE.get(i)) {
        return *c;
    }
    let c = load(s);
    if managed(s) && c.on && c.effect < 2 {
        c.rgb()
    } else {
        crate::sys::accent(false)
    }
}

/// Sezione della diagnostica: collezioni HID Lenovo ed esito della prova (sola lettura).
pub fn report() -> String {
    let mut s = String::from("\r\n== HID Lenovo ==\r\n");
    let list = hid::list();
    if list.is_empty() {
        s += "nessun dispositivo\r\n";
    }
    for i in &list {
        s += &format!("PID {:04X}  usage {:04X}:{:04X}  in {}  out {}\r\n", i.pid, i.usage_page, i.usage, i.input_len, i.output_len);
    }
    match Lights::open() {
        None => s += "Luci: nessuna collezione utilizzabile\r\n",
        Some(l) => {
            s += &format!("Luci: protocollo {}\r\n", if l.confirmed { "nuovo (con risposta)" } else { "classico (senza risposta)" });
            if let Some(c) = l.current() {
                s += &format!("Stato letto: {c:?}\r\n");
            }
            s += &format!("{:?}\r\n", l.controls());
            for (side, name) in ["sinistro", "destro"].iter().enumerate() {
                let get = |sub: u8| if l.confirmed { l.request_to(SIDES[side], GET_GYRO, sub, &[]) } else { None };
                let short = |r: Option<Vec<u8>>| r.map(|r| r.into_iter().take(14).collect::<Vec<u8>>());
                s += &format!(
                    "Giroscopio {name}: acceso {:?}, uscita {:?}, mappa mouse {:?}, mappa levetta {:?}, tasto {:?}\r\n",
                    l.imu(side),
                    short(get(GYRO_OUTPUT)),
                    short(get(GYRO_MOUSE_MAP)),
                    short(get(GYRO_MAP)),
                    short(get(GYRO_TRIGGER)),
                );
            }
        }
    }
    // un rapporto di ingresso per collezione, per controllare tasti e cariche
    for i in list.iter().filter(|i| i.usage_page == USAGE_PAGE && i.input_len >= 24) {
        if let Some(r) = Dev::open(i).and_then(|d| d.read(300)) {
            let hex: Vec<String> = r.iter().take(64).map(|b| format!("{b:02X}")).collect();
            s += &format!("Ingresso {:04X}: {}\r\n", i.pid, hex.join(" "));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    #[test]
    fn enumeration_does_not_crash_without_controllers() {
        let _ = super::report();
    }
}
