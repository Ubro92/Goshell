//! Modalità termiche e limiti di potenza tramite le classi WMI di Lenovo (root\WMI).
//! Identificativi: driver Linux `lenovo-wmi-gamezone` e `lenovo-wmi-other`.
//! Le chiamate richiedono i permessi di amministratore.
mod wmi;

use wmi::{number, Wmi};
use windows::core::{HSTRING, VARIANT};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
use windows::Win32::UI::Shell::IsUserAnAdmin;

const GAMEZONE: &str = "LENOVO_GAMEZONE_DATA";
const OTHER: &str = "LENOVO_OTHER_METHOD";
const FAN: &str = "LENOVO_FAN_METHOD";

/// Curva prudente (percentuale a 10, 20 ... 100 °C): è il minimo usato da hhd sulla Legion Go.
pub const SAFE_CURVE: [u32; 10] = [44, 48, 55, 60, 71, 79, 87, 87, 100, 100];

/// Profili pronti della curva: (chiave in goshell.ini, curva). «Standard» è `SAFE_CURVE`.
pub const PROFILES: [(&str, [u32; 10]); 3] = [
    ("silent", [44, 48, 48, 51, 51, 55, 60, 71, 87, 87]),
    ("standard", SAFE_CURVE),
    ("cool", [60, 60, 65, 70, 80, 90, 100, 100, 100, 100]),
];
pub const PROFILE_NAMES: [&str; 4] = ["Silenziosa", "Standard", "Fresca", "Mia"];
/// Sotto questi valori non si scende: 60% a 80 °C, 80% a 90 °C, 85% a 100 °C.
const FLOOR: [u32; 10] = [20, 20, 20, 20, 20, 20, 20, 60, 80, 85];

/// Sposta un punto della curva: resta sopra il minimo e la curva non scende mai col caldo.
pub fn shape(mut curve: [u32; 10], i: usize, v: u32) -> [u32; 10] {
    let v = v.clamp(FLOOR[i], 100);
    for (j, p) in curve.iter_mut().enumerate() {
        *p = match j.cmp(&i) {
            std::cmp::Ordering::Less => (*p).min(v),
            std::cmp::Ordering::Equal => v,
            std::cmp::Ordering::Greater => (*p).max(v),
        }
        .clamp(FLOOR[j], 100);
    }
    curve
}

/// Curva salvata come "44,48,...": solo se completa e rispetta i minimi.
pub fn parse_curve(s: &str) -> Option<[u32; 10]> {
    let v: Vec<u32> = s.split(',').map(|x| x.trim().parse().ok()).collect::<Option<_>>()?;
    let c: [u32; 10] = v.try_into().ok()?;
    c.iter().enumerate().all(|(i, &p)| p >= FLOOR[i] && p <= 100 && (i == 0 || p >= c[i - 1])).then_some(c)
}

/// La curva scelta in Goshell, se ce n'è una.
pub fn chosen_curve(profile: &str, mine: Option<&str>) -> Option<[u32; 10]> {
    if profile == "mine" {
        return parse_curve(mine?);
    }
    PROFILES.iter().find(|p| p.0 == profile).map(|p| p.1)
}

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

/// Un valore di HARDWARE\DESCRIPTION\System\BIOS.
pub fn bios(name: &str) -> String {
    let mut buf = [0u16; 256];
    let mut len = std::mem::size_of_val(&buf) as u32;
    let r = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, &HSTRING::from(r"HARDWARE\DESCRIPTION\System\BIOS"), &HSTRING::from(name),
            RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut len))
    };
    if r.is_err() {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)])
}

fn elevated() -> bool {
    unsafe { IsUserAnAdmin() }.as_bool()
}
pub fn supported_model() -> bool {
    bios("SystemProductName").trim() == MODEL
}

impl Lenovo {
    pub fn open() -> Option<Self> {
        if !supported_model() || !elevated() {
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
    /// Il controllore applica «al massimo» quando entra nella modalità personalizzata:
    /// ci si (ri)entra dopo aver scritto il valore, conservando i limiti di potenza in uso.
    pub fn set_full_fan(&self, on: bool) -> bool {
        if !self.set_feature(FULL_FAN, on as u32) || self.full_fan() != Some(on) {
            return false;
        }
        !on || self.enter_custom()
    }

    fn enter_custom(&self) -> bool {
        let limits: [Option<u32>; 3] = std::array::from_fn(|i| self.limit(i));
        if self.mode() == Some(CUSTOM) {
            self.set_mode(1);
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        if !self.set_mode(CUSTOM) {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        for (i, v) in limits.into_iter().enumerate() {
            if let (Some(r), Some(v)) = (self.ranges[i], v) {
                self.write_limit(i, v.clamp(r.min, r.max));
            }
        }
        true
    }

    /// (percentuali, temperature) della curva in uso.
    pub fn fan_table(&self) -> Option<(Vec<u32>, Vec<u32>)> {
        let path = self.wmi.instance(FAN)?;
        let o = self.wmi.exec(FAN, &path, "Fan_Get_Table", &[("FanID", VARIANT::from(1u8)), ("SensorID", VARIANT::from(0u8))]).ok()??;
        Some((wmi::numbers(&o, "FanTable")?, wmi::numbers(&o, "SensorTable")?))
    }

    /// Scrive la curva (serve la modalità Personal.) e rilegge per conferma.
    pub fn set_fan_curve(&self, curve: &[u32; 10]) -> bool {
        let Some(path) = self.wmi.instance(FAN) else { return false };
        let Ok(table) = wmi::bytes(&curve_bytes(curve)) else { return false };
        // «al massimo» avrebbe la precedenza sulla curva
        let full = self.full_fan() == Some(true);
        if full && !self.set_feature(FULL_FAN, 0) {
            return false;
        }
        if (full || self.mode() != Some(CUSTOM)) && !self.enter_custom() {
            return false;
        }
        if self.wmi.exec(FAN, &path, "Fan_Set_Table", &[("FanTable", table)]).is_err() {
            return false;
        }
        self.fan_table().is_some_and(|(speeds, _)| speeds == curve)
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

/// Formato di `Fan_Set_Table` verificato su 83E1: ventola 1, sensore 0, dieci valori a 16 bit dal byte 6.
fn curve_bytes(speeds: &[u32; 10]) -> [u8; 64] {
    let mut b = [0u8; 64];
    b[0] = 1;
    for (i, &v) in speeds.iter().enumerate() {
        b[6 + i * 2..8 + i * 2].copy_from_slice(&(v as u16).to_le_bytes());
    }
    b
}

fn range(wmi: &Wmi, id: u32) -> Option<Range> {
    let o = wmi.first(&format!("SELECT * FROM LENOVO_CAPABILITY_DATA_01 WHERE IDs={id}"))?;
    let (min, max) = (number(&o, "MinValue")?, number(&o, "MaxValue")?);
    let step = number(&o, "Step").unwrap_or(1).max(1);
    // valori fuori da quanto ha senso per un handheld: meglio non scrivere
    (min > 0 && min < max && max <= 60).then_some(Range { min, max, step })
}

/// Stato di WMI e letture, da allegare a una segnalazione. Solo letture.
pub fn report() -> String {
    let mut s = String::new();
    match Wmi::connect("ROOT\\WMI") {
        Err(e) => s += &format!("WMI non disponibile: {e}\n"),
        Ok(w) => {
            for class in [GAMEZONE, OTHER, FAN] {
                s += &format!("{class}: {}\n", if w.instance(class).is_some() { "presente" } else { "assente o non accessibile" });
            }
        }
    }
    match Lenovo::open() {
        None => s += "Controllo prestazioni: non attivo\n",
        Some(l) => {
            s += &format!("Limite ricarica: {:?}\nVentola al massimo: {:?}\n", l.charge_limit(), l.full_fan());
            s += &format!("Modalità: {:?}\nTemperatura CPU: {:?}\nVentola rpm: {:?}\n", l.mode(), l.cpu_temp(), l.fan_rpm());
            s += &match l.fan_table() {
                Some((speeds, temps)) => format!("Curva ventola: {speeds:?} %\nSoglie: {temps:?} °C\n"),
                None => "Curva ventola: non leggibile\n".into(),
            };
            for (i, (name, _)) in LIMITS.iter().enumerate() {
                let r = l.ranges[i].map(|r| (r.min, r.max, r.step));
                s += &format!("{name}: {:?} W, intervallo {r:?}\n", l.limit(i));
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fan_curve_layout() {
        let b = curve_bytes(&SAFE_CURVE);
        assert_eq!(&b[..10], &[1, 0, 0, 0, 0, 0, 44, 0, 48, 0]);
        assert_eq!(&b[24..28], &[100, 0, 0, 0]);
    }

    #[test]
    fn fan_curves_stay_safe() {
        for (_, c) in PROFILES {
            let text = c.map(|v| v.to_string()).join(",");
            assert_eq!(parse_curve(&text), Some(c));
        }
        // abbassando l'ultimo punto, quelli prima non possono restare più alti
        let low = shape(SAFE_CURVE, 9, 0);
        assert_eq!((low[7], low[8], low[9]), (85, 85, 85));
        assert_eq!(shape(SAFE_CURVE, 7, 0)[7], 60);
        assert_eq!(shape(SAFE_CURVE, 8, 0)[8], 80);
        let high = shape(SAFE_CURVE, 0, 90);
        assert!(high.windows(2).all(|w| w[0] <= w[1]) && high[0] == 90);
        assert_eq!(parse_curve("0,0,0,0,0,0,0,0,0,0"), None);
    }
}
