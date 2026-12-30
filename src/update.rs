//! "Cerca aggiornamenti": ultima Release del repo, verifica SHA-256, sostituzione dell'exe.
use crate::sys::wide;
use std::ffi::c_void;
use windows::core::{w, PCWSTR};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};

const API: &str = "https://api.github.com/repos/Ubro92/Goshell/releases/latest";
const DOWNLOADS: &str = "https://github.com/Ubro92/Goshell/releases/download/";
const MAX: usize = 50 * 1024 * 1024;

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

pub enum Outcome {
    UpToDate,
    NoRelease,
    Installed(String),
    Failed(String),
}

struct Handle(*mut c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// GET https. Restituisce (codice HTTP, corpo). I reindirizzamenti li segue WinHTTP.
pub fn get(url: &str) -> Result<(u32, Vec<u8>), String> {
    get_max(url, MAX)
}

pub fn get_max(url: &str, max: usize) -> Result<(u32, Vec<u8>), String> {
    request(url, max, "")
}

/// Come `get`, con la chiave dell'utente nell'intestazione.
pub fn get_auth(url: &str, token: &str) -> Result<(u32, Vec<u8>), String> {
    // una chiave con caratteri strani non deve poter aggiungere intestazioni
    let token: String = token.chars().filter(char::is_ascii_alphanumeric).collect();
    request(url, 4 << 20, &format!("Authorization: Bearer {token}\r\n"))
}

pub fn request(url: &str, max: usize, headers: &str) -> Result<(u32, Vec<u8>), String> {
    let rest = url.strip_prefix("https://").ok_or("indirizzo non https")?;
    let (host, path) = rest.split_once('/').ok_or("indirizzo non valido")?;
    let err = |_| "connessione non riuscita".to_string();
    unsafe {
        let session = Handle(WinHttpOpen(w!("Goshell"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0));
        if session.0.is_null() {
            return Err("WinHTTP non disponibile".into());
        }
        let _ = WinHttpSetTimeouts(session.0, 10_000, 10_000, 20_000, 30_000);
        let host = wide(host);
        let conn = Handle(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), 443, 0));
        let path = wide(&format!("/{path}"));
        let req = Handle(WinHttpOpenRequest(conn.0, w!("GET"), PCWSTR(path.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE));
        if conn.0.is_null() || req.0.is_null() {
            return Err("connessione non riuscita".into());
        }
        let headers: Vec<u16> = headers.encode_utf16().collect();
        WinHttpSendRequest(req.0, (!headers.is_empty()).then_some(&headers[..]), None, 0, 0, 0).map_err(err)?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut()).map_err(err)?;
        let (mut code, mut len) = (0u32, 4u32);
        WinHttpQueryHeaders(req.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(),
            Some(&mut code as *mut u32 as *mut c_void), &mut len, std::ptr::null_mut()).map_err(err)?;
        let mut body = Vec::new();
        let mut chunk = vec![0u8; 32 * 1024];
        loop {
            let mut n = 0u32;
            WinHttpReadData(req.0, chunk.as_mut_ptr() as *mut c_void, chunk.len() as u32, &mut n).map_err(err)?;
            if n == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..n as usize]);
            if body.len() > max {
                return Err("file troppo grande".into());
            }
        }
        Ok((code, body))
    }
}

/// Tutti i valori stringa di `"key": "..."` in un JSON (bastano tag e URL, senza escape).
fn json_strings<'a>(json: &'a str, key: &str) -> Vec<&'a str> {
    let pat = format!("\"{key}\"");
    json.split(pat.as_str())
        .skip(1)
        .filter_map(|s| s.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?.split('"').next())
        .collect()
}

fn version(s: &str) -> Option<(u32, u32, u32)> {
    let mut p = s.trim().trim_start_matches('v').split('.').map(|x| x.parse().ok());
    Some((p.next()??, p.next()??, p.next()??))
}

pub fn sha256_hex(data: &[u8]) -> Option<String> {
    let mut h = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut h) }.ok().ok()?;
    Some(h.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn run() -> Outcome {
    match install() {
        Ok(o) => o,
        Err(e) => Outcome::Failed(e),
    }
}

fn install() -> Result<Outcome, String> {
    let (code, body) = get(API)?;
    if code == 404 {
        return Ok(Outcome::NoRelease);
    }
    if code != 200 {
        return Err(format!("GitHub ha risposto {code}"));
    }
    let json = String::from_utf8_lossy(&body);
    let tag = json_strings(&json, "tag_name").first().copied().ok_or("release senza versione")?;
    let new = version(tag).ok_or("versione non leggibile")?;
    if Some(new) <= version(CURRENT) {
        return Ok(Outcome::UpToDate);
    }
    let urls = json_strings(&json, "browser_download_url");
    let asset = |name: &str| {
        urls.iter()
            .find(|u| u.starts_with(DOWNLOADS) && u.ends_with(name))
            .copied()
            .ok_or(format!("nella release manca {name}"))
    };
    let (c1, sum) = get(asset("/goshell.exe.sha256")?)?;
    let (c2, exe) = get(asset("/goshell.exe")?)?;
    if c1 != 200 || c2 != 200 {
        return Err("download non riuscito".into());
    }
    let expected = String::from_utf8_lossy(&sum).split_whitespace().next().unwrap_or("").to_lowercase();
    if sha256_hex(&exe).as_deref() != Some(expected.as_str()) || !exe.starts_with(b"MZ") {
        return Err("impronta SHA-256 non corrispondente".into());
    }
    replace_exe(&exe)?;
    Ok(Outcome::Installed(tag.to_string()))
}

/// Un exe in esecuzione non si può sovrascrivere, ma si può rinominare.
fn replace_exe(data: &[u8]) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let new = exe.with_extension("new");
    let old = exe.with_extension("old");
    std::fs::write(&new, data).map_err(|_| "cartella non scrivibile".to_string())?;
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).map_err(|_| "impossibile rinominare l'eseguibile".to_string())?;
    if std::fs::rename(&new, &exe).is_err() {
        let _ = std::fs::rename(&old, &exe);
        return Err("impossibile installare il nuovo eseguibile".into());
    }
    Ok(())
}

pub fn cleanup() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(exe.with_extension("old"));
    }
}
