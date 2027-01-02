//! Accesso a Windows: stato del sistema, audio, schermo, registro.
use crate::settings::Settings;
use std::ffi::c_void;
use windows::core::{w, GUID, HSTRING, PCSTR, PCWSTR};
use windows::Win32::Foundation::RECT;
use windows::Win32::Foundation::{FILETIME, HWND};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eCapture, eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Power::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Shell::{ITaskbarList2, ShellExecuteW, TaskbarList};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, IsWindowVisible, ShowWindowAsync, SW_HIDE, SW_SHOWNA,
    GetForegroundWindow, GetWindowThreadProcessId, IsHungAppWindow, SetForegroundWindow, SetWindowPos, HWND_TOPMOST,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOWNORMAL,
};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------- registro ----------
/// Ora locale "hh:mm".
pub fn clock() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:02}:{:02}", t.wHour, t.wMinute)
}

pub fn reg_dword(root: HKEY, key: &str, name: &str) -> Option<u32> {
    let mut v = 0u32;
    let mut len = 4u32;
    let r = unsafe {
        RegGetValueW(root, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_DWORD, None,
            Some(&mut v as *mut u32 as *mut c_void), Some(&mut len))
    };
    r.is_ok().then_some(v)
}

pub fn reg_bytes(root: HKEY, key: &str, name: &str) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; 2048];
    let mut len = buf.len() as u32;
    let r = unsafe {
        RegGetValueW(root, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_ANY, None,
            Some(buf.as_mut_ptr() as *mut c_void), Some(&mut len))
    };
    r.is_ok().then(|| {
        buf.truncate(len as usize);
        buf
    })
}

pub fn reg_string(root: HKEY, key: &str, name: &str) -> Option<String> {
    let b = reg_bytes(root, key, name)?;
    let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
    Some(String::from_utf16_lossy(&u))
}

fn reg_set(root: HKEY, key: &str, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> bool {
    unsafe {
        RegSetKeyValueW(root, &HSTRING::from(key), &HSTRING::from(name), kind.0,
            Some(data.as_ptr() as *const c_void), data.len() as u32)
        .is_ok()
    }
}
pub fn reg_set_dword(root: HKEY, key: &str, name: &str, v: u32) -> bool {
    reg_set(root, key, name, REG_DWORD, &v.to_le_bytes())
}
pub fn reg_set_string(root: HKEY, key: &str, name: &str, v: &str) -> bool {
    let b: Vec<u8> = wide(v).iter().flat_map(|c| c.to_le_bytes()).collect();
    reg_set(root, key, name, REG_SZ, &b)
}
pub fn reg_delete(root: HKEY, key: &str, name: &str) {
    unsafe {
        let _ = RegDeleteKeyValueW(root, &HSTRING::from(key), &HSTRING::from(name));
    }
}

// ---------- avvio automatico ----------
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub fn elevated() -> bool {
    unsafe { windows::Win32::UI::Shell::IsUserAnAdmin() }.as_bool()
}

fn run_command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\" --hidden", exe.display()))
}
/// Con `admin=1` serve un'attività pianificata (ricordata in `task`), altrimenti la chiave Run.
pub fn autostart(s: &Settings) -> bool {
    s.get("task").is_some() || reg_string(HKEY_CURRENT_USER, RUN, "Goshell").is_some()
}
pub fn set_autostart(s: &mut Settings, on: bool) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    if s.get("task").is_some() {
        // l'attività si può togliere solo da amministratore
        if !elevated() || !crate::task::delete("Goshell") {
            return false;
        }
        s.remove("task");
    }
    reg_delete(HKEY_CURRENT_USER, RUN, "Goshell");
    if !on {
        return true;
    }
    if elevated() && s.flag("admin", false) {
        let ok = crate::task::create("Goshell", &exe);
        if ok {
            s.set("task", exe.display());
        }
        ok
    } else {
        run_command().is_some_and(|c| reg_set_string(HKEY_CURRENT_USER, RUN, "Goshell", &c))
    }
}
/// Portable: se la cartella è stata spostata o i permessi sono cambiati, riallinea l'avvio.
pub fn refresh_autostart(s: &mut Settings) {
    let Ok(exe) = std::env::current_exe() else { return };
    let moved_run = reg_string(HKEY_CURRENT_USER, RUN, "Goshell").is_some_and(|old| Some(old) != run_command() || (elevated() && s.flag("admin", false)));
    let moved_task = elevated() && s.get("task").is_some_and(|p| p != exe.display().to_string());
    if moved_run || moved_task {
        set_autostart(s, true);
    }
}

// ---------- Game Bar ----------
pub const GAMEBAR: [(&str, &str); 3] = [
    (r"Software\Microsoft\Windows\CurrentVersion\GameDVR", "AppCaptureEnabled"),
    (r"System\GameConfigStore", "GameDVR_Enabled"),
    (r"Software\Microsoft\GameBar", "UseNexusForGameBarEnabled"),
];
pub fn gamebar_disabled() -> bool {
    GAMEBAR.iter().all(|(k, n)| reg_dword(HKEY_CURRENT_USER, k, n) == Some(0))
}

/// 0x2E = modalità handheld (Xbox full screen experience).
pub fn device_form() -> Option<u32> {
    reg_dword(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\OEM", "DeviceForm")
}

// ---------- aspetto ----------
pub fn light_theme() -> bool {
    reg_dword(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme") == Some(1)
}
pub fn accent(light: bool) -> (u8, u8, u8) {
    // AccentPalette: 8 colori RGBA, dal più chiaro al più scuro; il 4° è l'accent.
    let i = if light { 4 } else { 1 } * 4;
    match reg_bytes(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent", "AccentPalette") {
        Some(p) if p.len() >= i + 3 => (p[i], p[i + 1], p[i + 2]),
        _ if light => (0, 95, 184),
        _ => (96, 205, 255),
    }
}

// ---------- risorse ----------
#[derive(Default)]
pub struct Cpu {
    idle: u64,
    total: u64,
    pub percent: u32,
}
impl Cpu {
    pub fn sample(&mut self) {
        let (mut i, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        if unsafe { GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u)) }.is_err() {
            return;
        }
        let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
        let (idle, total) = (t(i), t(k) + t(u));
        let (di, dt) = (idle.saturating_sub(self.idle), total.saturating_sub(self.total));
        if self.total != 0 && dt > 0 {
            self.percent = (100 - (di * 100 / dt).min(100)) as u32;
        }
        self.idle = idle;
        self.total = total;
    }
}

pub fn ram_percent() -> u32 {
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    let _ = unsafe { GlobalMemoryStatusEx(&mut m) };
    m.dwMemoryLoad
}

/// (percentuale, in carica)
pub fn battery() -> Option<(u32, bool)> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
    (s.BatteryLifePercent <= 100).then(|| (s.BatteryLifePercent as u32, s.ACLineStatus == 1))
}

// ---------- luminosità (piano energetico, schermo interno) ----------
const SUB_VIDEO: GUID = GUID::from_u128(0x7516b95f_f776_4464_8c53_06167f40cc99);
const BRIGHTNESS: GUID = GUID::from_u128(0xaded5e82_b909_4619_9949_f5d71dac0bcb);

unsafe fn scheme() -> Option<GUID> {
    let mut p: *mut GUID = std::ptr::null_mut();
    if PowerGetActiveScheme(None, &mut p).is_err() || p.is_null() {
        return None;
    }
    let g = *p;
    let _ = windows::Win32::Foundation::LocalFree(windows::Win32::Foundation::HLOCAL(p as *mut c_void));
    Some(g)
}
fn on_ac() -> bool {
    battery().map_or(true, |b| b.1)
}
pub fn brightness() -> Option<u32> {
    unsafe {
        let s = scheme()?;
        let mut v = 0u32;
        let ok = if on_ac() {
            PowerReadACValueIndex(None, Some(&s), Some(&SUB_VIDEO), Some(&BRIGHTNESS), &mut v).is_ok()
        } else {
            PowerReadDCValueIndex(None, Some(&s), Some(&SUB_VIDEO), Some(&BRIGHTNESS), &mut v) == 0
        };
        ok.then_some(v.min(100))
    }
}
pub fn set_brightness(v: u32) {
    unsafe {
        let Some(s) = scheme() else { return };
        if on_ac() {
            let _ = PowerWriteACValueIndex(None, &s, Some(&SUB_VIDEO), Some(&BRIGHTNESS), v);
        } else {
            let _ = PowerWriteDCValueIndex(None, &s, Some(&SUB_VIDEO), Some(&BRIGHTNESS), v);
        }
        let _ = PowerSetActiveScheme(None, Some(&s));
    }
}

// ---------- modalità energetica di Windows ----------
pub const POWER_MODES: [(&str, u128); 3] = [
    ("Risparmio", 0x961cc777_2547_4f9d_8174_7d86181b8a7a),
    ("Bilanciato", 0),
    ("Prestazioni", 0xded574b5_45a0_4f42_8737_46345c09c238),
];
unsafe fn powrprof(name: &[u8]) -> Option<unsafe extern "system" fn() -> isize> {
    let lib = LoadLibraryW(w!("powrprof.dll")).ok()?;
    GetProcAddress(lib, PCSTR(name.as_ptr()))
}
pub fn power_mode() -> Option<usize> {
    unsafe {
        let f = powrprof(b"PowerGetEffectiveOverlayScheme\0")?;
        let f: unsafe extern "system" fn(*mut GUID) -> u32 = std::mem::transmute(f);
        let mut g = GUID::zeroed();
        if f(&mut g) != 0 {
            return None;
        }
        POWER_MODES.iter().position(|m| GUID::from_u128(m.1) == g)
    }
}
pub fn set_power_mode(i: usize) -> bool {
    unsafe {
        let Some(f) = powrprof(b"PowerSetActiveOverlayScheme\0") else { return false };
        // La GUID (16 byte) passa per riferimento nella convenzione x64.
        let f: unsafe extern "system" fn(GUID) -> u32 = std::mem::transmute(f);
        f(GUID::from_u128(POWER_MODES[i].1)) == 0
    }
}

// ---------- audio ----------
fn endpoint(capture: bool) -> windows::core::Result<IAudioEndpointVolume> {
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let d = e.GetDefaultAudioEndpoint(if capture { eCapture } else { eRender }, eConsole)?;
        d.Activate(CLSCTX_ALL, None)
    }
}
pub fn volume() -> Option<u32> {
    unsafe { endpoint(false).ok()?.GetMasterVolumeLevelScalar().ok().map(|v| (v * 100.0).round() as u32) }
}
pub fn set_volume(v: u32) {
    if let Ok(e) = endpoint(false) {
        unsafe {
            let _ = e.SetMasterVolumeLevelScalar(v as f32 / 100.0, std::ptr::null());
        }
    }
}
pub fn muted(capture: bool) -> Option<bool> {
    unsafe { endpoint(capture).ok()?.GetMute().ok().map(|b| b.as_bool()) }
}
pub fn set_muted(capture: bool, m: bool) {
    if let Ok(e) = endpoint(capture) {
        unsafe {
            let _ = e.SetMute(m, std::ptr::null());
        }
    }
}

// ---------- schermo ----------
pub fn current_mode() -> Option<DEVMODEW> {
    let mut m = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
    unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut m) }.as_bool().then_some(m)
}
/// Modi compatibili con quello attuale: stesso orientamento e profondità colore.
pub fn modes() -> Vec<DEVMODEW> {
    let Some(cur) = current_mode() else { return vec![] };
    let portrait = cur.dmPelsHeight > cur.dmPelsWidth;
    let mut out = vec![];
    for i in 0.. {
        let mut m = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
        if !unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_DISPLAY_SETTINGS_MODE(i), &mut m) }.as_bool() {
            break;
        }
        if m.dmBitsPerPel == cur.dmBitsPerPel && (m.dmPelsHeight > m.dmPelsWidth) == portrait {
            out.push(m);
        }
    }
    out
}
/// `keep` salva nel registro; senza, un riavvio ripristina l'impostazione precedente.
pub fn apply_mode(w: u32, h: u32, hz: u32, keep: bool) -> bool {
    let Some(mut m) = current_mode() else { return false };
    m.dmPelsWidth = w;
    m.dmPelsHeight = h;
    m.dmDisplayFrequency = hz;
    m.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
    unsafe {
        if ChangeDisplaySettingsExW(PCWSTR::null(), Some(&m), None, CDS_TEST, None) != DISP_CHANGE_SUCCESSFUL {
            return false;
        }
        let flags = if keep { CDS_UPDATEREGISTRY } else { CDS_TYPE(0) };
        ChangeDisplaySettingsExW(PCWSTR::null(), Some(&m), None, flags, None) == DISP_CHANGE_SUCCESSFUL
    }
}

// ---------- azioni rapide ----------
/// Un tasto con i suoi modificatori, premuto o rilasciato. Con lo scan code,
/// che molti giochi richiedono.
pub fn key(mods: u8, vk: u16, down: bool) {
    let mut keys: Vec<u16> = crate::keys::MODS.iter().filter(|m| mods & m.0 != 0).map(|m| m.2).collect();
    keys.push(vk);
    if !down {
        keys.reverse();
    }
    let v: Vec<INPUT> = keys
        .into_iter()
        .map(|k| {
            let mut flags = KEYBD_EVENT_FLAGS(0);
            // frecce, Ins/Canc, Home/Fine, pagine, Win e multimediali sono "estesi"
            if matches!(k, 0x21..=0x28 | 0x2C..=0x2E | 0x5B | 0xAD..=0xB3) {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            if !down {
                flags |= KEYEVENTF_KEYUP;
            }
            let scan = unsafe { MapVirtualKeyW(k as u32, MAPVK_VK_TO_VSC) } as u16;
            INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(k), wScan: scan, dwFlags: flags, ..Default::default() } } }
        })
        .collect();
    unsafe {
        SendInput(&v, std::mem::size_of::<INPUT>() as i32);
    }
}

pub fn send_keys(keys: &[VIRTUAL_KEY]) {
    let ev = |vk, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: vk, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, ..Default::default() },
        },
    };
    let mut v: Vec<INPUT> = keys.iter().map(|&k| ev(k, false)).collect();
    v.extend(keys.iter().rev().map(|&k| ev(k, true)));
    unsafe {
        SendInput(&v, std::mem::size_of::<INPUT>() as i32);
    }
}
pub fn open(target: &str) {
    unsafe {
        ShellExecuteW(HWND::default(), w!("open"), &HSTRING::from(target), None, None, SW_SHOWNORMAL);
    }
}

/// Nomi delle sottochiavi (vuoto se la chiave non esiste).
pub fn reg_subkeys(root: HKEY, key: &str) -> Vec<String> {
    let mut out = vec![];
    unsafe {
        let mut h = HKEY::default();
        if RegOpenKeyExW(root, &HSTRING::from(key), 0, KEY_READ, &mut h).is_err() {
            return out;
        }
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            if RegEnumKeyExW(h, i, windows::core::PWSTR(name.as_mut_ptr()), &mut len, None, windows::core::PWSTR::null(), None, None).is_err() {
                break;
            }
            out.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        let _ = RegCloseKey(h);
    }
    out
}

// ---------- barra di Windows ----------
/// La barra si ridisegna spesso sopra le finestre in primo piano: finché il menu
/// o la libreria sono aperti la si nasconde, poi la si rimette.
pub fn taskbar(hidden: bool) {
    unsafe {
        for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
            let mut h = HWND::default();
            while let Ok(next) = FindWindowExW(HWND::default(), h, class, PCWSTR::null()) {
                if next.is_invalid() {
                    break;
                }
                h = next;
                if IsWindowVisible(h).as_bool() == hidden {
                    let _ = ShowWindowAsync(h, if hidden { SW_HIDE } else { SW_SHOWNA });
                }
            }
        }
    }
}

/// Riquadro, in pixel, del monitor su cui sta la finestra.
pub fn monitor_rect(hwnd: HWND) -> RECT {
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY), &mut info);
    }
    info.rcMonitor
}

// ---------- primo piano ----------
thread_local! {
    static TASKBAR: std::cell::OnceCell<Option<ITaskbarList2>> = const { std::cell::OnceCell::new() };
}

/// Dice alla barra delle applicazioni che la finestra occupa lo schermo (o non più).
pub fn mark_fullscreen(hwnd: HWND, on: bool) {
    TASKBAR.with(|t| {
        let list = t.get_or_init(|| unsafe {
            let list: ITaskbarList2 = CoCreateInstance(&TaskbarList, None, CLSCTX_ALL).ok()?;
            list.HrInit().ok()?;
            Some(list)
        });
        if let Some(list) = list {
            unsafe {
                let _ = list.MarkFullscreenWindow(hwnd, on);
            }
        }
    });
}

/// Porta la finestra davanti a tutto, barra delle applicazioni compresa.
pub fn claim_front(hwnd: HWND) {
    unsafe {
        // Aperta dal controller, Windows negherebbe il primo piano: un movimento
        // del mouse nullo conta come input recente di questo processo.
        let nothing = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: MOUSEEVENTF_MOVE, ..Default::default() } } };
        SendInput(&[nothing], std::mem::size_of::<INPUT>() as i32);
        if !SetForegroundWindow(hwnd).as_bool() {
            // secondo tentativo agganciando l'input di chi è in primo piano
            let front = GetForegroundWindow();
            let other = GetWindowThreadProcessId(front, None);
            let mine = GetCurrentThreadId();
            if other != 0 && other != mine && !IsHungAppWindow(front).as_bool() && AttachThreadInput(mine, other, true).as_bool() {
                let _ = SetForegroundWindow(hwnd);
                let _ = AttachThreadInput(mine, other, false);
            }
        }
    }
    raise(hwnd);
}

/// Solo l'ordine di sovrapposizione, senza toccare il fuoco.
pub fn raise(hwnd: HWND) {
    unsafe {
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    mark_fullscreen(hwnd, true);
}
