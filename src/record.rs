//! Registrazione: Game Bar di Windows oppure AMD Software. In entrambi i casi si
//! inviano le scorciatoie; quelle di AMD si leggono dal registro, perché si possono cambiare.
use crate::settings::Settings;
use crate::sys;
use windows::core::{w, PWSTR};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub const SOURCES: [&str; 2] = ["Game Bar", "AMD"];
const AMD_KEY: &str = r"SOFTWARE\AMD\DVR";

pub fn amd(s: &Settings) -> bool {
    s.get("rec_src") == Some("1")
}

#[derive(Clone, Copy)]
pub enum Act {
    Toggle,
    Last,
    Shot,
}

impl Act {
    /// (valore nel registro di AMD, tasto predefinito insieme a Ctrl+Maiusc)
    fn amd(self) -> (&'static str, u8) {
        match self {
            Act::Toggle => ("ToggleDvrRecordingHotkey", b'E'),
            Act::Last => ("SaveInstantReplayHotkey", b'S'),
            Act::Shot => ("TakeScreenshotHotkey", b'I'),
        }
    }
    fn gamebar(self) -> [VIRTUAL_KEY; 3] {
        let last = match self {
            Act::Toggle => VIRTUAL_KEY(b'R' as u16),
            Act::Last => VIRTUAL_KEY(b'G' as u16),
            Act::Shot => VK_SNAPSHOT,
        };
        [VK_LWIN, VK_MENU, last]
    }
}

#[derive(Debug, PartialEq)]
enum Hotkey {
    Off,
    Keys(Vec<u16>),
}

/// "Ctrl+Shift+E" e varianti; `None` se la scritta non si capisce.
fn parse(text: &str) -> Option<Hotkey> {
    if text.trim().eq_ignore_ascii_case("none") {
        return Some(Hotkey::Off);
    }
    let mut keys = vec![];
    for token in text.split(['+', ',', ' ']).filter(|t| !t.is_empty()) {
        let t = token.to_ascii_uppercase();
        let vk = match t.as_str() {
            "CTRL" | "CONTROL" | "LCTRL" => VK_CONTROL.0,
            "SHIFT" | "LSHIFT" => VK_SHIFT.0,
            "ALT" | "LALT" => VK_MENU.0,
            "WIN" | "LWIN" => VK_LWIN.0,
            "PRTSC" | "PRTSCN" | "PRINTSCREEN" | "SNAPSHOT" => VK_SNAPSHOT.0,
            _ if t.len() == 1 && t.as_bytes()[0].is_ascii_alphanumeric() => t.as_bytes()[0] as u16,
            _ => {
                let n: u16 = t.strip_prefix('F')?.parse().ok()?;
                if !(1..=24).contains(&n) {
                    return None;
                }
                VK_F1.0 + n - 1
            }
        };
        keys.push(vk);
    }
    (!keys.is_empty()).then_some(Hotkey::Keys(keys))
}

/// I tasti da inviare, o il motivo per cui non si può.
pub fn keys(s: &Settings, act: Act) -> Result<Vec<VIRTUAL_KEY>, &'static str> {
    if !amd(s) {
        if sys::gamebar_disabled() {
            return Err("Game Bar disattivata: riattivala dalla scheda Sistema");
        }
        return Ok(act.gamebar().to_vec());
    }
    let (name, default) = act.amd();
    match sys::reg_string(HKEY_CURRENT_USER, AMD_KEY, name).as_deref().and_then(parse) {
        Some(Hotkey::Off) => Err("Scorciatoia disattivata in AMD Software"),
        Some(Hotkey::Keys(k)) => Ok(k.into_iter().map(VIRTUAL_KEY).collect()),
        None => Ok(vec![VK_CONTROL, VK_SHIFT, VIRTUAL_KEY(default as u16)]),
    }
}

pub fn folder(s: &Settings) -> String {
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let name = if amd(s) { "Radeon ReLive" } else { "Captures" };
    format!("{home}\\Videos\\{name}")
}

/// Per la diagnostica: tutto quello che AMD tiene nella chiave della registrazione.
pub fn report() -> String {
    let mut out = format!("\n[Registrazione AMD: HKCU\\{AMD_KEY}]\n");
    let mut key = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, w!(r"SOFTWARE\AMD\DVR"), 0, KEY_READ, &mut key) }.is_err() {
        return out + "chiave assente\n";
    }
    for i in 0.. {
        let mut name = [0u16; 256];
        let mut len = name.len() as u32;
        if unsafe { RegEnumValueW(key, i, PWSTR(name.as_mut_ptr()), &mut len, None, None, None, None) }.is_err() {
            break;
        }
        let name = String::from_utf16_lossy(&name[..len as usize]);
        let value = sys::reg_dword(HKEY_CURRENT_USER, AMD_KEY, &name)
            .map(|v| v.to_string())
            .or_else(|| sys::reg_string(HKEY_CURRENT_USER, AMD_KEY, &name))
            .unwrap_or_default();
        out += &format!("{name} = {value}\n");
    }
    let _ = unsafe { RegCloseKey(key) };
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amd_hotkeys_are_read_or_left_to_the_default() {
        assert_eq!(parse("Ctrl+Shift+E"), Some(Hotkey::Keys(vec![0x11, 0x10, 0x45])));
        assert_eq!(parse("Alt,F10"), Some(Hotkey::Keys(vec![0x12, 0x79])));
        assert_eq!(parse("None"), Some(Hotkey::Off));
        assert_eq!(parse("Ctrl+Boh"), None);
        assert_eq!(parse(""), None);
    }
}
