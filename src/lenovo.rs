//! Modalità e limiti di potenza: libreria `legion-power`, più la diagnostica di Goshell.
use crate::sys;
pub use legion_power::*;

pub fn diagnostics() -> String {
    let mut s = format!(
        "Goshell {}\nModello: {}\nBIOS: {}\nAmministratore: {}\n",
        crate::update::CURRENT,
        bios("SystemProductName"),
        bios("BIOSVersion"),
        sys::elevated()
    );
    if let Some(m) = sys::current_mode() {
        s += &format!("Schermo: {}x{} {} Hz\n", m.dmPelsWidth, m.dmPelsHeight, m.dmDisplayFrequency);
    }
    s + &format!("DeviceForm: {:?}\n", sys::device_form()) + &report()
}
