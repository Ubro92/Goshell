//! FPS come li misura PresentMon: si ascoltano gli eventi «Present» che Windows
//! già registra (DXGI, Direct3D 9 e, per Vulkan e OpenGL, il kernel grafico).
//! Nulla entra nel processo del gioco. Serve un processo amministratore.
mod stats;

pub use stats::{Generated, Stats, Tech, WINDOW};

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use windows::core::{GUID, HSTRING, PCWSTR, PWSTR};
use windows::Win32::System::Diagnostics::Etw::*;

const DXGI: GUID = GUID::from_u128(0xCA11C036_0102_4A2D_A6AD_F03CFED5D3C9);
const D3D9: GUID = GUID::from_u128(0x783ACA0A_790E_4D7F_8451_AA850511C6B9);
const DXGKRNL: GUID = GUID::from_u128(0x802EC45A_1E99_4B83_9920_87C98277BA9D);

/// Il nome è di Intel, ma ci scrivono anche i driver: dicono quali fotogrammi sono generati.
const FRAME_TYPES: GUID = GUID::from_u128(0xECAA4712_4644_442F_B94C_A32F6CF8A499);
/// Provider, parole chiave e numeri dei soli eventi richiesti.
const PROVIDERS: [(GUID, u64, &[u16]); 4] = [
    // Present e PresentMultiplaneOverlay
    (DXGI, 0x8000_0000_0000_0002, &[0x2a, 0x37]),
    (D3D9, 0x8000_0000_0000_0002, &[0x01]),
    // Present_Info
    (DXGKRNL, 0x0800_0001, &[0xb8]),
    // tipo del fotogramma: dichiarato dal programma (1) o dal driver alla consegna (2)
    (FRAME_TYPES, 0x1, &[1, 2]),
];

#[derive(Default)]
struct Log {
    /// Istanti in decimi di microsecondo: quelli del programma e quelli del kernel.
    runtime: VecDeque<i64>,
    kernel: VecDeque<i64>,
    /// Fotogrammi generati: dal driver (AFMF) e nel gioco (dichiarati alla consegna o dal programma).
    driver: VecDeque<i64>,
    delivered: VecDeque<i64>,
    declared: VecDeque<i64>,
}

#[derive(Default)]
struct Shared {
    /// Processo di cui si tengono i fotogrammi.
    target: AtomicU32,
    seen: AtomicU32,
    /// Eventi generati visti, per tecnica: AFMF, FSR, XeSS.
    made: [AtomicU32; 3],
    log: Mutex<Log>,
}

pub struct Session {
    name: HSTRING,
    handle: CONTROLTRACE_HANDLE,
    consumer: PROCESSTRACE_HANDLE,
    thread: Option<std::thread::JoinHandle<()>>,
    shared: Arc<Shared>,
}

/// Le proprietà vogliono in coda lo spazio per il nome.
#[repr(C)]
struct Properties {
    p: EVENT_TRACE_PROPERTIES,
    name: [u16; 64],
}

fn properties() -> Box<Properties> {
    let mut b: Box<Properties> = Box::new(unsafe { std::mem::zeroed() });
    b.p.Wnode.BufferSize = std::mem::size_of::<Properties>() as u32;
    b.p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    // orologio ad alta risoluzione
    b.p.Wnode.ClientContext = 1;
    b.p.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    b.p.LoggerNameOffset = std::mem::size_of::<EVENT_TRACE_PROPERTIES>() as u32;
    b
}

fn stop(name: &HSTRING) {
    let mut p = properties();
    let _ = unsafe { ControlTraceW(CONTROLTRACE_HANDLE::default(), PCWSTR(name.as_ptr()), &mut p.p, EVENT_TRACE_CONTROL_STOP) };
}

fn enable(handle: CONTROLTRACE_HANDLE, provider: &GUID, keyword: u64, ids: &[u16]) -> u32 {
    // EVENT_FILTER_EVENT_ID: filtra dentro, quanti, numeri
    let mut filter: Vec<u16> = vec![1, ids.len() as u16];
    filter.extend_from_slice(ids);
    let mut desc = EVENT_FILTER_DESCRIPTOR { Ptr: filter.as_ptr() as u64, Size: (filter.len() * 2) as u32, Type: EVENT_FILTER_TYPE_EVENT_ID };
    let params = ENABLE_TRACE_PARAMETERS {
        Version: ENABLE_TRACE_PARAMETERS_VERSION_2,
        EnableProperty: EVENT_ENABLE_PROPERTY_IGNORE_KEYWORD_0,
        EnableFilterDesc: &mut desc,
        FilterDescCount: 1,
        ..Default::default()
    };
    unsafe { EnableTraceEx2(handle, provider, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, TRACE_LEVEL_VERBOSE as u8, keyword, 0, 0, Some(&params)).0 }
}

unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    let Some(r) = record.as_ref() else { return };
    let Some(shared) = (r.UserContext as *const Shared).as_ref() else { return };
    let h = &r.EventHeader;
    let kernel = h.ProviderId == DXGKRNL;
    let known = PROVIDERS.iter().any(|p| p.0 == h.ProviderId && p.2.contains(&h.EventDescriptor.Id));
    if !known {
        return;
    }
    let mine = h.ProcessId == shared.target.load(Ordering::Relaxed);
    if h.ProviderId == FRAME_TYPES {
        let data = if r.UserData.is_null() { &[][..] } else { std::slice::from_raw_parts(r.UserData as *const u8, r.UserDataLength as usize) };
        let flip = h.EventDescriptor.Id == 2;
        let Some(tech) = stats::frame_tech(data, flip) else { return };
        shared.made[tech as usize].fetch_add(1, Ordering::Relaxed);
        // la consegna avviene nel contesto del driver, non del gioco
        if !flip && !mine {
            return;
        }
        let Ok(mut log) = shared.log.lock() else { return };
        let list = match (tech, flip) {
            (Tech::Afmf, _) => &mut log.driver,
            (_, true) => &mut log.delivered,
            (_, false) => &mut log.declared,
        };
        keep(list, h.TimeStamp);
        return;
    }
    shared.seen.fetch_add(1, Ordering::Relaxed);
    if !mine {
        return;
    }
    let Ok(mut log) = shared.log.lock() else { return };
    keep(if kernel { &mut log.kernel } else { &mut log.runtime }, h.TimeStamp);
}

/// Aggiunge un istante e scarta quelli troppo vecchi.
fn keep(list: &mut VecDeque<i64>, at: i64) {
    list.push_back(at);
    while list.front().is_some_and(|&t| at - t > WINDOW) {
        list.pop_front();
    }
}

impl Session {
    /// `name` distingue la sessione; una rimasta da un'esecuzione interrotta si chiude.
    /// In caso di rifiuto torna il codice di errore di Windows (5 = serve l'amministratore).
    pub fn start(name: &str) -> Result<Session, u32> {
        let name = HSTRING::from(name);
        stop(&name);
        let mut p = properties();
        let mut handle = CONTROLTRACE_HANDLE::default();
        let r = unsafe { StartTraceW(&mut handle, PCWSTR(name.as_ptr()), &mut p.p) };
        if r.0 != 0 {
            return Err(r.0);
        }
        for (provider, keyword, ids) in &PROVIDERS {
            let r = enable(handle, provider, *keyword, ids);
            if r != 0 {
                stop(&name);
                return Err(r);
            }
        }
        let shared = Arc::new(Shared::default());
        let mut file = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(name.as_ptr() as *mut _), ..Default::default() };
        file.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        file.Anonymous2.EventRecordCallback = Some(on_event);
        file.Context = Arc::as_ptr(&shared) as *mut _;
        let consumer = unsafe { OpenTraceW(&mut file) };
        if consumer.Value == u64::MAX {
            let e = unsafe { windows::Win32::Foundation::GetLastError() }.0;
            stop(&name);
            return Err(e);
        }
        let kept = shared.clone();
        let thread = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || {
            // ritorna quando la sessione viene chiusa
            let _ = unsafe { ProcessTrace(&[consumer], None, None) };
            drop(kept);
        });
        let Ok(thread) = thread else {
            stop(&name);
            return Err(8);
        };
        Ok(Session { name, handle, consumer, thread: Some(thread), shared })
    }

    /// Cambia il processo osservato; i fotogrammi del precedente si scartano.
    pub fn watch(&self, pid: u32) {
        if self.shared.target.swap(pid, Ordering::Relaxed) != pid {
            if let Ok(mut log) = self.shared.log.lock() {
                *log = Log::default();
            }
        }
    }

    /// Le misure degli ultimi secondi; `None` se il processo non sta disegnando.
    pub fn stats(&self) -> Option<Stats> {
        // i buffer altrimenti si svuotano solo quando sono pieni
        let mut p = properties();
        let _ = unsafe { ControlTraceW(self.handle, PCWSTR::null(), &mut p.p, EVENT_TRACE_CONTROL_FLUSH) };
        let t = unsafe { windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime() };
        let now = ((t.dwHighDateTime as i64) << 32) | t.dwLowDateTime as i64;
        let log = self.shared.log.lock().ok()?;
        // chi passa da DXGI o D3D9 ha anche gli eventi del kernel: basta il primo
        let list = if log.runtime.len() > 1 { &log.runtime } else { &log.kernel };
        let mut stats = Stats::from(list.iter().copied(), now)?;
        let last_second = |l: &VecDeque<i64>| l.iter().rev().take_while(|&&t| now - t <= stats::SECOND).count() as f32;
        let in_game = last_second(&log.delivered).max(last_second(&log.declared));
        stats.generated = Generated::from(stats.fps, last_second(&log.driver), in_game);
        Some(stats)
    }

    /// Per la diagnostica: quanti eventi «Present» sono arrivati, di tutti i processi.
    pub fn seen(&self) -> u32 {
        self.shared.seen.load(Ordering::Relaxed)
    }

    /// Per la diagnostica: fotogrammi generati segnalati finora (AFMF, FSR, XeSS).
    pub fn made(&self) -> [u32; 3] {
        [0, 1, 2].map(|i| self.shared.made[i].load(Ordering::Relaxed))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        stop(&self.name);
        let _ = unsafe { CloseTrace(self.consumer) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
