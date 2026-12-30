//! goshell.ini accanto all'eseguibile (portable).
use std::collections::BTreeMap;
use std::path::PathBuf;

fn read() -> Option<BTreeMap<String, String>> {
    let text = std::fs::read_to_string(path()?).ok()?;
    Some(text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim().into(), v.trim().into())).collect())
}

pub struct Settings {
    map: BTreeMap<String, String>,
}

fn path() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name("goshell.ini"))
}

impl Settings {
    #[cfg(test)]
    pub fn empty() -> Self {
        Settings { map: Default::default() }
    }
    pub fn load() -> Self {
        Settings { map: read().unwrap_or_default() }
    }
    /// Rilegge il file: lo scrivono entrambi i processi di Goshell.
    pub fn reload(&mut self) {
        #[cfg(not(test))]
        if let Some(map) = read() {
            self.map = map;
        }
    }
    pub fn get(&self, k: &str) -> Option<&str> {
        self.map.get(k).map(String::as_str)
    }
    pub fn flag(&self, k: &str, default: bool) -> bool {
        self.get(k).map_or(default, |v| v == "1")
    }
    pub fn set(&mut self, k: &str, v: impl ToString) {
        self.reload();
        self.map.insert(k.into(), v.to_string());
        self.save();
    }
    pub fn remove(&mut self, k: &str) {
        self.reload();
        self.map.remove(k);
        self.save();
    }
    fn save(&self) {
        if let Some(p) = path() {
            let text: String = self.map.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
            let _ = std::fs::write(p, text);
            crate::role::tell_resident(crate::role::WM_RELOAD);
        }
    }
}
