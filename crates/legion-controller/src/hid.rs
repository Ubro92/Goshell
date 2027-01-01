//! Accesso minimo ai dispositivi HID dei controller Lenovo (solo VID 17EF).
use windows::core::{GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::HumanInterfaceDevice::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};
use windows::Win32::System::IO::{CancelIo, GetOverlappedResult, OVERLAPPED};

pub const VID: u16 = 0x17EF;
pub const REPORT: usize = 64;

#[derive(Clone)]
pub struct Info {
    pub path: Vec<u16>,
    pub pid: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub input_len: u16,
    pub output_len: u16,
}

/// Collezioni HID dei dispositivi Lenovo presenti.
pub fn list() -> Vec<Info> {
    let mut out = vec![];
    unsafe {
        let guid: GUID = HidD_GetHidGuid();
        let Ok(set) = SetupDiGetClassDevsW(Some(&guid), PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE) else { return out };
        for i in 0.. {
            let mut face = SP_DEVICE_INTERFACE_DATA { cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
            if SetupDiEnumDeviceInterfaces(set, None, &guid, i, &mut face).is_err() {
                break;
            }
            let mut need = 0u32;
            let _ = SetupDiGetDeviceInterfaceDetailW(set, &face, None, 0, Some(&mut need), None);
            if need < 8 {
                continue;
            }
            // buffer allineato: la struttura ha un u32 seguito dal percorso
            let mut buf = vec![0u32; (need as usize).div_ceil(4)];
            let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(set, &face, Some(detail), need, None, None).is_err() {
                continue;
            }
            let start = std::ptr::addr_of!((*detail).DevicePath) as *const u16;
            let mut len = 0;
            while *start.add(len) != 0 {
                len += 1;
            }
            let mut path = std::slice::from_raw_parts(start, len).to_vec();
            path.push(0);
            if let Some(info) = inspect(path) {
                out.push(info);
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
    }
    out
}

/// Legge attributi e dimensioni senza chiedere l'accesso in lettura o scrittura.
unsafe fn inspect(path: Vec<u16>) -> Option<Info> {
    let h = CreateFileW(PCWSTR(path.as_ptr()), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok()?;
    let mut a = HIDD_ATTRIBUTES { Size: std::mem::size_of::<HIDD_ATTRIBUTES>() as u32, ..Default::default() };
    let mut info = None;
    if HidD_GetAttributes(h, &mut a).as_bool() && a.VendorID == VID {
        let mut data = PHIDP_PREPARSED_DATA::default();
        if HidD_GetPreparsedData(h, &mut data).as_bool() {
            let mut c = HIDP_CAPS::default();
            if HidP_GetCaps(data, &mut c) == HIDP_STATUS_SUCCESS {
                info = Some(Info { path: path.clone(), pid: a.ProductID, usage_page: c.UsagePage, usage: c.Usage, input_len: c.InputReportByteLength, output_len: c.OutputReportByteLength });
            }
            let _ = HidD_FreePreparsedData(data);
        }
    }
    let _ = CloseHandle(h);
    info
}

pub struct Dev {
    handle: HANDLE,
    event: HANDLE,
    input_len: usize,
    output_len: usize,
}

impl Dev {
    pub fn open(i: &Info) -> Option<Dev> {
        unsafe {
            let handle = CreateFileW(PCWSTR(i.path.as_ptr()), (GENERIC_READ | GENERIC_WRITE).0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, None).ok()?;
            let Ok(event) = CreateEventW(None, true, false, None) else {
                let _ = CloseHandle(handle);
                return None;
            };
            Some(Dev { handle, event, input_len: (i.input_len as usize).max(REPORT), output_len: i.output_len as usize })
        }
    }

    /// Attende la fine di un'operazione; allo scadere la annulla.
    unsafe fn finish(&self, o: &mut OVERLAPPED, started: windows::core::Result<()>, ms: u32) -> Option<usize> {
        if let Err(e) = started {
            if e.code() != ERROR_IO_PENDING.to_hresult() {
                return None;
            }
        }
        if WaitForSingleObject(self.event, ms) != WAIT_OBJECT_0 {
            let _ = CancelIo(self.handle);
        }
        let mut n = 0;
        GetOverlappedResult(self.handle, o, &mut n, true).ok()?;
        Some(n as usize)
    }

    /// Invia un rapporto, riempito fino alla lunghezza richiesta con `pad`.
    pub fn write(&self, bytes: &[u8], pad: u8) -> bool {
        let mut buf = vec![pad; self.output_len.max(bytes.len())];
        buf[..bytes.len()].copy_from_slice(bytes);
        unsafe {
            let _ = ResetEvent(self.event);
            let mut o = OVERLAPPED { hEvent: self.event, ..Default::default() };
            let r = WriteFile(self.handle, Some(&buf), None, Some(&mut o));
            self.finish(&mut o, r, 300) == Some(buf.len())
        }
    }

    pub fn read(&self, ms: u32) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; self.input_len];
        unsafe {
            let _ = ResetEvent(self.event);
            let mut o = OVERLAPPED { hEvent: self.event, ..Default::default() };
            let r = ReadFile(self.handle, Some(&mut buf), None, Some(&mut o));
            let n = self.finish(&mut o, r, ms)?;
            buf.truncate(n);
        }
        Some(buf)
    }

    /// Butta i rapporti già in coda, per non scambiarli per una risposta.
    pub fn flush(&self) {
        unsafe {
            let _ = HidD_FlushQueue(self.handle);
        }
    }
}

impl Drop for Dev {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.event);
            let _ = CloseHandle(self.handle);
        }
    }
}
