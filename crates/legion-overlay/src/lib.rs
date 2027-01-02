//! Misure per l'overlay, con le sole interfacce di Windows (le stesse di
//! Gestione attività): nessun driver e nessun programma esterno.
//! Un valore che il sistema non dà resta `None`, non si inventa.
use windows::core::{w, PCWSTR};
use windows::Win32::System::Performance::*;
use windows::Win32::System::Power::{CallNtPowerInformation, GetSystemPowerStatus, SystemBatteryState, SYSTEM_BATTERY_STATE, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

#[derive(Default, Clone, Debug)]
pub struct Battery {
    pub percent: u32,
    pub plugged: bool,
    /// Watt in uscita (positivi) o in entrata (negativi).
    pub watts: Option<f32>,
    /// Minuti di autonomia al consumo attuale.
    pub minutes: Option<u32>,
}

#[derive(Default, Clone, Debug)]
pub struct Sample {
    /// Percentuale totale.
    pub cpu: Option<f32>,
    /// Percentuale di ogni thread, in ordine.
    pub threads: Vec<f32>,
    pub ghz: Option<f32>,
    pub gpu: Option<f32>,
    /// Memoria video dedicata in uso, in GB.
    pub vram: Option<f32>,
    /// (in uso, totale) in GB.
    pub ram: Option<(f32, f32)>,
    /// Percentuale d'uso del file di paging.
    pub paging: Option<f32>,
    pub battery: Option<Battery>,
}

struct Query {
    query: isize,
    threads: Option<isize>,
    performance: Option<isize>,
    engines: Option<isize>,
    video: Option<isize>,
    paging: Option<isize>,
}

pub struct Sampler {
    query: Option<Query>,
    base_mhz: u32,
}

fn base_mhz() -> u32 {
    let (mut v, mut len) = (0u32, 4u32);
    let r = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"), w!("~MHz"),
            RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut _), Some(&mut len))
    };
    if r.is_ok() { v } else { 0 }
}

impl Query {
    fn open() -> Option<Query> {
        let mut query = 0isize;
        if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) } != 0 {
            return None;
        }
        let add = |path: PCWSTR| {
            let mut counter = 0isize;
            (unsafe { PdhAddEnglishCounterW(query, path, 0, &mut counter) } == 0).then_some(counter)
        };
        let q = Query {
            query,
            threads: add(w!(r"\Processor Information(*)\% Processor Time")),
            performance: add(w!(r"\Processor Information(_Total)\% Processor Performance")),
            engines: add(w!(r"\GPU Engine(*)\Utilization Percentage")),
            video: add(w!(r"\GPU Adapter Memory(*)\Dedicated Usage")),
            paging: add(w!(r"\Paging File(_Total)\% Usage")),
        };
        // le percentuali sono differenze: serve una prima lettura
        unsafe { PdhCollectQueryData(query) };
        Some(q)
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

fn single(counter: Option<isize>) -> Option<f64> {
    let mut v = PDH_FMT_COUNTERVALUE::default();
    let ok = unsafe { PdhGetFormattedCounterValue(counter?, PDH_FMT_DOUBLE, None, &mut v) } == 0;
    ok.then(|| unsafe { v.Anonymous.doubleValue })
}

/// (nome dell'istanza, valore) di un contatore con asterisco.
fn many(counter: Option<isize>) -> Vec<(String, f64)> {
    let Some(counter) = counter else { return vec![] };
    let (mut size, mut count) = (0u32, 0u32);
    unsafe { PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, None) };
    if size == 0 {
        return vec![];
    }
    // allineato a 8 byte, come le voci che riceve
    let mut buf = vec![0u64; (size as usize).div_ceil(8)];
    let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
    if unsafe { PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, Some(items)) } != 0 {
        return vec![];
    }
    unsafe { std::slice::from_raw_parts(items, count as usize) }
        .iter()
        .filter(|i| i.FmtValue.CStatus <= 1)
        .map(|i| (unsafe { i.szName.to_string() }.unwrap_or_default(), unsafe { i.FmtValue.Anonymous.doubleValue }))
        .collect()
}

/// Dalle istanze "0,3" (gruppo, thread) le percentuali in ordine; "_Total" escluso.
fn per_thread(list: &[(String, f64)]) -> Vec<f32> {
    let mut out: Vec<((u32, u32), f32)> = list
        .iter()
        .filter_map(|(name, v)| {
            let (g, n) = name.split_once(',')?;
            Some(((g.parse().ok()?, n.parse().ok()?), v.clamp(0.0, 100.0) as f32))
        })
        .collect();
    out.sort_by_key(|t| t.0);
    out.into_iter().map(|t| t.1).collect()
}

/// Carico della GPU come in Gestione attività: per ogni tipo di motore si
/// sommano i processi, e vale il motore più occupato.
fn busiest(list: &[(String, f64)]) -> Option<f32> {
    let mut sums: Vec<(&str, f64)> = vec![];
    for (name, v) in list {
        // il motore è la coda del nome, dopo il processo
        let engine = name.find("luid_").map_or(name.as_str(), |i| &name[i..]);
        match sums.iter_mut().find(|s| s.0 == engine) {
            Some(s) => s.1 += v,
            None => sums.push((engine, *v)),
        }
    }
    sums.iter().map(|s| s.1).reduce(f64::max).map(|v| v.clamp(0.0, 100.0) as f32)
}

fn gb(bytes: f64) -> f32 {
    (bytes / (1u64 << 30) as f64) as f32
}

fn ram() -> Option<(f32, f32)> {
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut m) }.ok()?;
    Some((gb((m.ullTotalPhys - m.ullAvailPhys) as f64), gb(m.ullTotalPhys as f64)))
}

fn battery() -> Option<Battery> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
    if s.BatteryLifePercent > 100 {
        return None;
    }
    let mut b = Battery { percent: s.BatteryLifePercent as u32, plugged: s.ACLineStatus == 1, ..Default::default() };
    let mut state = SYSTEM_BATTERY_STATE::default();
    let size = std::mem::size_of::<SYSTEM_BATTERY_STATE>() as u32;
    let read = unsafe { CallNtPowerInformation(SystemBatteryState, None, 0, Some(&mut state as *mut _ as *mut _), size) };
    if read.is_ok() {
        // mW con segno: negativi a batteria
        let rate = state.Rate as i32;
        if rate != 0 && rate.unsigned_abs() < 500_000 {
            b.watts = Some(-rate as f32 / 1000.0);
            if rate < 0 {
                b.minutes = Some((state.RemainingCapacity as u64 * 60 / rate.unsigned_abs() as u64) as u32);
            }
        }
    }
    Some(b)
}

impl Default for Sampler {
    fn default() -> Self {
        Sampler { query: Query::open(), base_mhz: base_mhz() }
    }
}

impl Sampler {
    /// Le percentuali valgono dall'ultima chiamata: va bene ogni secondo circa.
    pub fn sample(&mut self) -> Sample {
        let mut s = Sample { ram: ram(), battery: battery(), ..Default::default() };
        let Some(q) = &self.query else { return s };
        unsafe { PdhCollectQueryData(q.query) };
        let list = many(q.threads);
        s.cpu = list.iter().find(|t| t.0 == "_Total").map(|t| t.1.clamp(0.0, 100.0) as f32);
        s.threads = per_thread(&list);
        s.ghz = single(q.performance).filter(|_| self.base_mhz > 0).map(|p| self.base_mhz as f32 * p as f32 / 100_000.0);
        s.gpu = busiest(&many(q.engines));
        s.vram = many(q.video).iter().map(|v| v.1).reduce(f64::max).map(gb);
        s.paging = single(q.paging).map(|v| v as f32);
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threads_are_sorted_by_number_and_total_is_left_out() {
        let list: Vec<(String, f64)> = [("0,10", 10.0), ("0,2", 2.0), ("_Total", 50.0), ("0,_Total", 50.0)].map(|(n, v)| (n.into(), v)).into();
        assert_eq!(per_thread(&list), [2.0, 10.0]);
    }

    #[test]
    fn gpu_load_is_the_busiest_engine_summed_over_processes() {
        let list: Vec<(String, f64)> = [
            ("pid_1_luid_0x0_0x1_phys_0_eng_0_engtype_3D", 30.0),
            ("pid_2_luid_0x0_0x1_phys_0_eng_0_engtype_3D", 25.0),
            ("pid_1_luid_0x0_0x1_phys_0_eng_3_engtype_Copy", 40.0),
        ]
        .map(|(n, v)| (n.into(), v))
        .into();
        assert_eq!(busiest(&list), Some(55.0));
        assert_eq!(busiest(&[]), None);
    }

    #[test]
    fn sampling_does_not_crash() {
        let mut s = Sampler::default();
        let _ = s.sample();
        assert!(s.sample().ram.is_some());
    }
}
