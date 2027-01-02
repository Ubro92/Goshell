//! Temperatura, frequenze, consumo e tensione della GPU da AMD ADLX, la libreria
//! che il driver grafico installa in System32. Le interfacce sono tabelle di
//! funzioni: i numeri sotto sono le posizioni nelle intestazioni di ADLX (MIT,
//! github.com/GPUOpen-LibrariesAndSDKs/ADLX).
use std::ffi::c_void;
use windows::core::{s, w};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

type Object = *mut c_void;

/// Versione delle intestazioni usate: 2.0.0.125.
const VERSION: u64 = 2 << 48 | 125;

// posizioni nelle tabelle
const RELEASE: usize = 1;
const SYSTEM_GPUS: usize = 1;
const SYSTEM_PERFORMANCE: usize = 9;
const LIST_AT: usize = 11;
const CURRENT_METRICS: usize = 18;
const USAGE: usize = 4;
const CLOCK: usize = 5;
const MEMORY_CLOCK: usize = 6;
const TEMPERATURE: usize = 7;
const HOTSPOT: usize = 8;
const POWER: usize = 9;
const BOARD_POWER: usize = 10;
const VRAM: usize = 12;
const VOLTAGE: usize = 13;

/// Quello che il driver non dà resta `None`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Reading {
    pub usage: Option<f32>,
    /// MHz.
    pub clock: Option<u32>,
    pub memory_clock: Option<u32>,
    /// °C.
    pub temperature: Option<f32>,
    pub hotspot: Option<f32>,
    /// Watt.
    pub power: Option<f32>,
    pub board_power: Option<f32>,
    /// MB.
    pub vram: Option<u32>,
    /// mV.
    pub voltage: Option<u32>,
}

/// La funzione in posizione `index` della tabella di `object`.
unsafe fn method<F: Copy>(object: Object, index: usize) -> F {
    let table = *(object as *const *const *const c_void);
    std::mem::transmute_copy(&*table.add(index))
}

/// Chiede a `object` un altro oggetto.
unsafe fn object(from: Object, index: usize) -> Option<Object> {
    let f: unsafe extern "system" fn(Object, *mut Object) -> i32 = method(from, index);
    let mut out: Object = std::ptr::null_mut();
    (f(from, &mut out) == 0 && !out.is_null()).then_some(out)
}

unsafe fn release(o: Object) {
    let f: unsafe extern "system" fn(Object) -> i32 = method(o, RELEASE);
    f(o);
}

unsafe fn value<T: Default>(metrics: Object, index: usize) -> Option<T> {
    let f: unsafe extern "system" fn(Object, *mut T) -> i32 = method(metrics, index);
    let mut v = T::default();
    (f(metrics, &mut v) == 0).then_some(v)
}

pub struct Gpu {
    services: Object,
    gpu: Object,
    terminate: Option<unsafe extern "C" fn() -> i32>,
}

impl Gpu {
    /// `None` senza un driver AMD recente.
    pub fn open() -> Option<Gpu> {
        unsafe {
            let dll = LoadLibraryExW(w!("amdadlx64.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let initialize = GetProcAddress(dll, s!("ADLXInitialize"))?;
            let initialize: unsafe extern "C" fn(u64, *mut Object) -> i32 = std::mem::transmute(initialize);
            let terminate = GetProcAddress(dll, s!("ADLXTerminate")).map(|f| std::mem::transmute(f));
            let mut system: Object = std::ptr::null_mut();
            let r = initialize(VERSION, &mut system);
            // 0 riuscito, 2 già avviata
            if !(r == 0 || r == 2) || system.is_null() {
                return None;
            }
            let services = object(system, SYSTEM_PERFORMANCE)?;
            let list = object(system, SYSTEM_GPUS)?;
            let at: unsafe extern "system" fn(Object, u32, *mut Object) -> i32 = method(list, LIST_AT);
            let mut gpu: Object = std::ptr::null_mut();
            let found = at(list, 0, &mut gpu) == 0 && !gpu.is_null();
            release(list);
            if !found {
                release(services);
                return None;
            }
            Some(Gpu { services, gpu, terminate })
        }
    }

    pub fn read(&self) -> Option<Reading> {
        unsafe {
            let f: unsafe extern "system" fn(Object, Object, *mut Object) -> i32 = method(self.services, CURRENT_METRICS);
            let mut m: Object = std::ptr::null_mut();
            if f(self.services, self.gpu, &mut m) != 0 || m.is_null() {
                return None;
            }
            let real = |i| value::<f64>(m, i).map(|v| v as f32).filter(|v| *v > 0.0);
            let whole = |i| value::<i32>(m, i).filter(|v| *v > 0).map(|v| v as u32);
            let r = Reading {
                usage: value::<f64>(m, USAGE).map(|v| v as f32),
                clock: whole(CLOCK),
                memory_clock: whole(MEMORY_CLOCK),
                temperature: real(TEMPERATURE),
                hotspot: real(HOTSPOT),
                power: real(POWER),
                board_power: real(BOARD_POWER),
                vram: whole(VRAM),
                voltage: whole(VOLTAGE),
            };
            release(m);
            Some(r)
        }
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        unsafe {
            release(self.gpu);
            release(self.services);
            if let Some(f) = self.terminate {
                f();
            }
        }
    }
}
