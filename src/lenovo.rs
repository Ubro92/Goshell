//! Modalità termiche e limiti di potenza tramite le classi WMI di Lenovo (root\WMI).
//! Identificativi: driver Linux `lenovo-wmi-gamezone` e `lenovo-wmi-other`.
//! Le chiamate richiedono i permessi di amministratore.
use crate::sys;
use crate::wmi::{number, Wmi};
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;

const GAMEZONE: &str = "LENOVO_GAMEZONE_DATA";
const OTHER: &str = "LENOVO_OTHER_METHOD";

/// Modello su cui le scritture sono abilitate.
pub const MODEL: &str = "83E1";

pub const MODES: [(&str, u32); 4] = [("Silenzioso", 1), ("Bilanciato", 2), ("Prestazioni", 3), ("Personal.", 255)];
pub const CUSTOM: usize = 3;

/// (nome, id): dispositivo CPU, funzione, modalità personalizzata (0xFF).
pub const LIMITS: [(&str, u32); 3] = [("TDP (SPL)", 0x0102_FF00), ("Picco breve (SPPT)", 0x0101_FF00), ("Picco istantaneo (FPPT)", 0x0103_FF00)];
const FAN_RPM: u32 = 0x0403_0001;
const CHARGE_LIMIT: u32 = 0x0301_0001;
const FULL_FAN: u32 = 0x0402_0000;

#[derive(Clone, Copy)]
pub struct Range {
    pub min: u32,
    pub max: u32,
    pub step: u32,
}

pub struct Lenovo {
    wmi: Wmi,
    gamezone: String,
    other: Option<String>,
    /// Intervalli dichiarati dal firmware; senza, il limite non si tocca.
    pub ranges: [Option<Range>; 3],
}

fn bios(name: &str) -> String {
    sys::reg_string(HKEY_LOCAL_MACHINE, r"HARDWARE\DESCRIPTION\System\BIOS", name).unwrap_or_default()
}
pub fn supported_model() -> bool {
    bios("SystemProductName").trim() == MODEL
}

impl Lenovo {
    pub fn open() -> Option<Self> {
        if !supported_model() || !sys::elevated() {
            return None;
        }
        let wmi = Wmi::connect("ROOT\\WMI").ok()?;
        let gamezone = wmi.instance(GAMEZONE)?;
        let other = wmi.instance(OTHER);
        let ranges = LIMITS.map(|(_, id)| range(&wmi, id));
        Some(Lenovo { wmi, gamezone, other, ranges })
    }

    fn zone(&self, method: &str, inputs: &[(&str, u32)], output: Option<&str>) -> windows::core::Result<Option<u32>> {
        self.wmi.call(GAMEZONE, &self.gamezone, method, inputs, output)
    }

    /// Indice in `MODES`.
    pub fn mode(&self) -> Option<usize> {
        let v = self.zone("GetSmartFanMode", &[], Some("Data")).ok()??;
        MODES.iter().position(|m| m.1 == v)
    }
    pub fn set_mode(&self, i: usize) -> bool {
        self.zone("SetSmartFanMode", &[("Data", MODES[i].1)], None).is_ok()
    }
    pub fn cpu_temp(&self) -> Option<u32> {
        self.zone("GetCPUTemp", &[], Some("Data")).ok()?.filter(|&t| t > 0 && t < 130)
    }
    fn feature(&self, id: u32) -> Option<u32> {
        self.wmi.call(OTHER, self.other.as_ref()?, "GetFeatureValue", &[("IDs", id)], Some("Value")).ok()?
    }
    pub fn fan_rpm(&self) -> Option<u32> {
        self.feature(FAN_RPM).filter(|&r| r < 20_000)
    }
    /// Ricarica fermata all'80% (`None` se il firmware non lo prevede).
    pub fn charge_limit(&self) -> Option<bool> {
        self.feature(CHARGE_LIMIT).filter(|&v| v <= 1).map(|v| v == 1)
    }
    pub fn full_fan(&self) -> Option<bool> {
        self.feature(FULL_FAN).filter(|&v| v <= 1).map(|v| v == 1)
    }
    pub fn set_charge_limit(&self, on: bool) -> bool {
        self.set_feature(CHARGE_LIMIT, on as u32)
    }
    pub fn set_full_fan(&self, on: bool) -> bool {
        self.set_feature(FULL_FAN, on as u32)
    }
    fn set_feature(&self, id: u32, v: u32) -> bool {
        let Some(path) = self.other.as_ref() else { return false };
        self.wmi.call(OTHER, path, "SetFeatureValue", &[("IDs", id), ("value", v)], None).is_ok()
    }
    pub fn limit(&self, i: usize) -> Option<u32> {
        self.feature(LIMITS[i].1)
    }
    fn write_limit(&self, i: usize, v: u32) -> bool {
        self.set_feature(LIMITS[i].1, v)
    }

    /// Imposta un limite mantenendo SPL <= SPPT <= FPPT, sempre dentro gli intervalli del firmware.
    pub fn set_limit(&self, i: usize, v: u32) -> bool {
        let Some(r) = self.ranges[i] else { return false };
        let v = v.clamp(r.min, r.max);
        if !self.write_limit(i, v) {
            return false;
        }
        for j in 0..LIMITS.len() {
            let (Some(rj), Some(cur)) = (self.ranges[j], self.limit(j)) else { continue };
            if (j > i && cur < v) || (j < i && cur > v) {
                self.write_limit(j, v.clamp(rj.min, rj.max));
            }
        }
        true
    }
}

fn range(wmi: &Wmi, id: u32) -> Option<Range> {
    let o = wmi.first(&format!("SELECT * FROM LENOVO_CAPABILITY_DATA_01 WHERE IDs={id}"))?;
    let (min, max) = (number(&o, "MinValue")?, number(&o, "MaxValue")?);
    let step = number(&o, "Step").unwrap_or(1).max(1);
    // valori fuori da quanto ha senso per un handheld: meglio non scrivere
    (min > 0 && min < max && max <= 60).then_some(Range { min, max, step })
}

/// Testo da allegare a una segnalazione. Solo letture.
pub fn report() -> String {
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
    s += &format!("DeviceForm: {:?}\n", sys::device_form());
    match Wmi::connect("ROOT\\WMI") {
        Err(e) => s += &format!("WMI non disponibile: {e}\n"),
        Ok(w) => {
            for class in [GAMEZONE, OTHER] {
                s += &format!("{class}: {}\n", if w.instance(class).is_some() { "presente" } else { "assente o non accessibile" });
            }
        }
    }
    match Lenovo::open() {
        None => s += "Controllo prestazioni: non attivo\n",
        Some(l) => {
            s += &format!("Limite ricarica: {:?}\nVentola al massimo: {:?}\n", l.charge_limit(), l.full_fan());
            s += &format!("Modalità: {:?}\nTemperatura CPU: {:?}\nVentola rpm: {:?}\n", l.mode(), l.cpu_temp(), l.fan_rpm());
            for (i, (name, _)) in LIMITS.iter().enumerate() {
                let r = l.ranges[i].map(|r| (r.min, r.max, r.step));
                s += &format!("{name}: {:?} W, intervallo {r:?}\n", l.limit(i));
            }
        }
    }
    s
}
