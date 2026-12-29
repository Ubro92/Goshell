//! OptiScaler nei giochi: scarica l'ultima Release ufficiale, la copia accanto all'eseguibile
//! del gioco e tiene l'elenco dei file, per poterla rimuovere rimettendo quelli di prima.
use crate::library::data;
use crate::library::scan::{self, Game};
use crate::update;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const API: &str = "https://api.github.com/repos/optiscaler/OptiScaler/releases/latest";
const DOWNLOADS: &str = "https://github.com/optiscaler/OptiScaler/releases/download/";
const MAX: usize = 300 * 1024 * 1024;
const BACKUP: &str = ".goshell-bak";
pub const PROXIES: [&str; 3] = ["dxgi.dll", "winmm.dll", "version.dll"];

/// Cosa è stato messo in un gioco.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Install {
    pub dir: PathBuf,
    pub version: String,
    pub proxy: String,
    /// Percorsi relativi a `dir`.
    pub files: Vec<String>,
}

fn base() -> PathBuf {
    data::dir().join("optiscaler")
}
fn register() -> PathBuf {
    data::dir().join("optiscaler.json")
}
fn read_register() -> Value {
    scan::json(&register()).unwrap_or_else(|| json!({}))
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

pub fn installed(id: &str) -> Option<Install> {
    let all = read_register();
    let v = &all[id];
    let dir = text(v, "dir");
    (!dir.is_empty() && !text(v, "version").is_empty()).then(|| Install {
        dir: dir.into(),
        version: text(v, "version").into(),
        proxy: text(v, "proxy").into(),
        files: v["files"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect(),
    })
}

/// Cartella scelta a mano per un gioco.
pub fn chosen_dir(id: &str) -> Option<PathBuf> {
    let all = read_register();
    Some(text(&all[id], "dir")).filter(|d| !d.is_empty()).map(PathBuf::from)
}

fn write_entry(id: &str, entry: Value) -> Result<(), String> {
    let mut all = read_register();
    all[id] = entry;
    let _ = std::fs::create_dir_all(data::dir());
    std::fs::write(register(), all.to_string()).map_err(|_| "cartella di Goshell non scrivibile".into())
}

pub fn choose_dir(id: &str, dir: &Path) -> Result<(), String> {
    write_entry(id, json!({ "dir": dir }))
}

/// Cartella dell'eseguibile principale: quella "Shipping" di Unreal, altrimenti l'exe più grande.
pub fn main_exe_dir(root: &Path) -> Option<PathBuf> {
    fn walk(dir: &Path, depth: u32, best: &mut Option<(bool, u64, PathBuf)>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().to_lowercase();
            if path.is_dir() {
                if depth < 5 && !["_commonredist", "redist", "engine", "easyanticheat", "battleye", "directx"].contains(&name.as_str()) {
                    walk(&path, depth + 1, best);
                }
            } else if name.ends_with(".exe") && !["unins", "setup", "crash", "redist", "launcher", "anticheat"].iter().any(|x| name.contains(x)) {
                let size = e.metadata().map_or(0, |m| m.len());
                let shipping = name.contains("-shipping");
                if best.as_ref().is_none_or(|b| (shipping, size) > (b.0, b.1)) {
                    *best = Some((shipping, size, dir.to_path_buf()));
                }
            }
        }
    }
    let mut best = None;
    walk(root, 0, &mut best);
    best.map(|b| b.2)
}

/// Dove mettere i file per questo gioco, se si riesce a capirlo da soli.
pub fn game_dir(g: &Game) -> Option<PathBuf> {
    if let Some(d) = chosen_dir(&g.id) {
        return Some(d);
    }
    if let Some(app) = g.id.strip_prefix("steam:") {
        return main_exe_dir(&scan::steam_install_dir(app)?);
    }
    if g.kind == "exe" {
        let target = Path::new(&g.target);
        if Path::new(&g.work_dir).is_dir() {
            return main_exe_dir(Path::new(&g.work_dir));
        }
        return target.parent().filter(|p| p.is_dir()).map(Path::to_path_buf);
    }
    None
}

/// I giochi con anti-cheat vanno lasciati stare: si rischia il ban.
pub fn anticheat(dir: &Path) -> bool {
    dir.ancestors().take(4).any(|d| ["EasyAntiCheat", "BattlEye", "EasyAntiCheat_EOS"].iter().any(|n| d.join(n).is_dir()))
}

fn has_package(dir: &Path) -> bool {
    dir.join("OptiScaler.dll").is_file()
}

/// Il pacchetto già estratto più recente (anche messo a mano in `library\optiscaler\<nome>`).
fn cached() -> Option<(String, PathBuf)> {
    std::fs::read_dir(base())
        .ok()?
        .flatten()
        .filter(|e| has_package(&e.path()))
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
}

/// Ultima versione pubblicata, scaricata ed estratta: (versione, cartella).
fn latest() -> Result<(String, PathBuf), String> {
    let (code, body) = update::get(API)?;
    if code != 200 {
        return Err(format!("GitHub ha risposto {code}"));
    }
    let v: Value = serde_json::from_slice(&body).map_err(|_| "risposta non leggibile")?;
    let tag: String = text(&v, "tag_name").chars().filter(|c| c.is_alphanumeric() || ".-_".contains(*c)).collect();
    if tag.is_empty() || tag.starts_with('.') {
        return Err("versione non leggibile".into());
    }
    let dir = base().join(&tag);
    if has_package(&dir) {
        return Ok((tag, dir));
    }
    let asset = v["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|a| text(a, "name").ends_with(".7z") && text(a, "browser_download_url").starts_with(DOWNLOADS))
        .ok_or("nella release manca il pacchetto")?;
    let (code, bytes) = update::get_max(text(asset, "browser_download_url"), MAX)?;
    if code != 200 {
        return Err("download non riuscito".into());
    }
    if let Some(expected) = text(asset, "digest").strip_prefix("sha256:") {
        if update::sha256_hex(&bytes).as_deref() != Some(expected) {
            return Err("impronta SHA-256 non corrispondente".into());
        }
    }
    std::fs::create_dir_all(&dir).map_err(|_| "cartella di Goshell non scrivibile")?;
    let archive = base().join("download.7z");
    std::fs::write(&archive, bytes).map_err(|_| "cartella di Goshell non scrivibile")?;
    // tar.exe di Windows 11 (libarchive) sa leggere i 7z
    let tar = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join("System32").join("tar.exe");
    let status = std::os::windows::process::CommandExt::creation_flags(&mut std::process::Command::new(tar), 0x0800_0000)
        .arg("-xf")
        .arg(&archive)
        .arg("-C")
        .arg(&dir)
        .status();
    let _ = std::fs::remove_file(&archive);
    if !status.is_ok_and(|s| s.success()) || !has_package(&dir) {
        let _ = std::fs::remove_dir_all(&dir);
        return Err("Windows non riesce a estrarre il pacchetto".into());
    }
    Ok((tag, dir))
}

fn relative_files(root: &Path, sub: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(root.join(sub)).into_iter().flatten().flatten() {
        let rel = sub.join(e.file_name());
        if e.path().is_dir() {
            relative_files(root, &rel, out);
        } else {
            out.push(rel);
        }
    }
}

/// Copia il pacchetto in `dir`; i file del gioco sostituiti vengono messi da parte.
pub fn copy_into(package: &Path, dir: &Path, proxy: &str, version: &str, previous: Option<&Install>) -> Result<Install, String> {
    let mut files = vec![];
    relative_files(package, Path::new(""), &mut files);
    let mut done = Install { dir: dir.into(), version: version.into(), proxy: proxy.into(), files: vec![] };
    for rel in files {
        let lower = rel.to_string_lossy().to_lowercase();
        // script di installazione e note non servono nella cartella del gioco
        if [".bat", ".sh", ".md", ".txt"].iter().any(|e| lower.ends_with(e)) && !lower.contains("license") {
            continue;
        }
        let name = if lower == "optiscaler.dll" { proxy.to_string() } else { rel.to_string_lossy().into_owned() };
        let to = dir.join(&name);
        let ours = previous.is_some_and(|p| p.files.contains(&name));
        // le impostazioni fatte dal menu di OptiScaler restano
        if ours && lower == "optiscaler.ini" {
            done.files.push(name);
            continue;
        }
        if to.is_file() && !ours {
            std::fs::rename(&to, dir.join(format!("{name}{BACKUP}"))).map_err(|_| format!("impossibile salvare {name}: il gioco è aperto?"))?;
        }
        if let Some(parent) = to.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        done.files.push(name.clone());
        if std::fs::copy(package.join(&rel), &to).is_err() {
            remove_files(&done);
            return Err(format!("impossibile copiare {name}: il gioco è aperto?"));
        }
    }
    Ok(done)
}

/// Falso se qualche file non si è potuto cancellare (di solito perché il gioco è aperto).
fn remove_files(i: &Install) -> bool {
    let mut all = true;
    for name in &i.files {
        let file = i.dir.join(name);
        if file.is_file() && std::fs::remove_file(&file).is_err() {
            all = false;
            continue;
        }
        let backup = i.dir.join(format!("{name}{BACKUP}"));
        if backup.is_file() {
            all &= std::fs::rename(backup, &file).is_ok();
        } else if let Some(parent) = file.parent().filter(|p| *p != i.dir) {
            // sottocartelle rimaste vuote
            let _ = std::fs::remove_dir(parent);
        }
    }
    all
}

/// Installa o aggiorna. Restituisce la versione.
pub fn install(id: &str, dir: &Path, proxy: &str) -> Result<String, String> {
    if anticheat(dir) {
        return Err("il gioco usa un anti-cheat".into());
    }
    let (version, package) = latest().or_else(|e| cached().ok_or(e))?;
    let mut previous = installed(id);
    // cambiando nome del proxy, quello vecchio va tolto
    if let Some(p) = previous.as_mut().filter(|p| p.proxy != proxy || p.dir != dir) {
        remove_files(p);
        previous = None;
    }
    let done = copy_into(&package, dir, proxy, &version, previous.as_ref())?;
    write_entry(id, json!({ "dir": done.dir, "version": done.version, "proxy": done.proxy, "files": done.files }))?;
    Ok(version)
}

pub fn remove(id: &str) -> Result<(), String> {
    let i = installed(id).ok_or("non installato")?;
    if !remove_files(&i) {
        return Err("alcuni file sono in uso: chiudi il gioco".into());
    }
    write_entry(id, json!({ "dir": i.dir }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_keeps_game_files_and_removal_restores_them() {
        let root = std::env::temp_dir().join(format!("goshell-opti-{}", std::process::id()));
        let (package, game) = (root.join("pkg"), root.join("game"));
        std::fs::create_dir_all(package.join("sub")).unwrap();
        std::fs::create_dir_all(&game).unwrap();
        for f in ["OptiScaler.dll", "OptiScaler.ini", "setup.bat", "sub/a.dll"] {
            std::fs::write(package.join(f), "nuovo").unwrap();
        }
        std::fs::write(game.join("dxgi.dll"), "del gioco").unwrap();
        let done = copy_into(&package, &game, "dxgi.dll", "v1", None).unwrap();
        assert_eq!(done.files.len(), 3);
        assert_eq!(std::fs::read_to_string(game.join("dxgi.dll")).unwrap(), "nuovo");
        std::fs::write(game.join("OptiScaler.ini"), "mio").unwrap();
        let updated = copy_into(&package, &game, "dxgi.dll", "v2", Some(&done)).unwrap();
        assert_eq!(std::fs::read_to_string(game.join("OptiScaler.ini")).unwrap(), "mio");
        remove_files(&updated);
        assert_eq!(std::fs::read_to_string(game.join("dxgi.dll")).unwrap(), "del gioco");
        assert!(!game.join("OptiScaler.ini").exists() && !game.join("sub").exists() && !game.join("setup.bat").exists());
        let _ = std::fs::remove_dir_all(root);
    }
}
