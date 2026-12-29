//! Giochi installati, letti dai dati dei singoli store (porting di `Scanners.cs` di GameShelf).
use crate::sys;
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER as HKCU, HKEY_LOCAL_MACHINE as HKLM};

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Game {
    /// Stesso formato di GameShelf ("steam:620"), così i dati dell'utente restano validi.
    pub id: String,
    pub name: String,
    pub source: String,
    /// "uri", "exe" o "xbox".
    pub kind: String,
    pub target: String,
    pub args: String,
    pub work_dir: String,
    /// Copertina verticale già presente sul PC.
    pub cover: String,
}

pub const SOURCES: [(&str, &str); 8] = [
    ("steam", "Steam"),
    ("epic", "Epic"),
    ("xbox", "Xbox"),
    ("gog", "GOG"),
    ("ubisoft", "Ubisoft"),
    ("ea", "EA"),
    ("rockstar", "Rockstar"),
    ("manual", "Aggiunti"),
];

pub fn source_name(id: &str) -> &'static str {
    SOURCES.iter().find(|s| s.0 == id).map_or("Altro", |s| s.1)
}

fn game(source: &str, key: &str, name: &str, kind: &str, target: impl Into<String>) -> Game {
    Game { id: format!("{source}:{key}"), name: clean(name), source: source.into(), kind: kind.into(), target: target.into(), ..Default::default() }
}

pub fn clean(t: &str) -> String {
    t.replace(['\u{2122}', '\u{AE}'], "").replace('_', " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn json(path: &Path) -> Option<Value> {
    let t = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(t.trim_start_matches('\u{feff}')).ok()
}

/// Testo di un campo, "" se assente.
pub fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn dirs(path: impl AsRef<Path>) -> Vec<PathBuf> {
    std::fs::read_dir(path).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()
}
fn files(path: impl AsRef<Path>) -> Vec<PathBuf> {
    std::fs::read_dir(path).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect()
}
fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}
fn env(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).unwrap_or_default())
}
fn reg(root: HKEY, key: &str, name: &str) -> Option<String> {
    sys::reg_string(root, key, name).filter(|v| !v.is_empty())
}
/// Le due viste del registro a 32 e 64 bit.
fn hklm(key: &str) -> [String; 2] {
    [format!(r"SOFTWARE\WOW6432Node\{key}"), format!(r"SOFTWARE\{key}")]
}

/// Tutti i giochi trovati, senza doppioni.
pub fn all() -> Vec<Game> {
    let mut out = vec![];
    steam(&mut out);
    epic(&mut out);
    xbox(&mut out);
    gog(&mut out);
    ubisoft(&mut out);
    ea(&mut out);
    rockstar(&mut out);
    let mut seen = HashSet::new();
    out.retain(|g| !g.name.is_empty() && seen.insert(g.id.clone()));
    out
}

// ---------- Steam ----------
pub fn steam_root() -> Option<PathBuf> {
    reg(HKCU, r"Software\Valve\Steam", "SteamPath")
        .or_else(|| reg(HKLM, r"SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath"))
        .map(|p| PathBuf::from(p.replace('/', "\\")))
}

/// Valori di `"chiave" "valore"` nei file VDF/ACF di Steam.
fn vdf<'a>(text: &'a str, key: &'a str) -> impl Iterator<Item = String> + 'a {
    text.lines().filter_map(move |l| {
        let mut p = l.split('"');
        let k = p.nth(1)?;
        let v = p.nth(1)?;
        k.eq_ignore_ascii_case(key).then(|| v.replace("\\\\", "\\"))
    })
}

fn steam_libraries() -> Vec<PathBuf> {
    let Some(root) = steam_root() else { return vec![] };
    let mut libs = vec![root.clone()];
    if let Ok(t) = std::fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")) {
        libs.extend(vdf(&t, "path").map(PathBuf::from));
    }
    libs
}

/// Cartella in cui è installato un gioco di Steam.
pub fn steam_install_dir(app: &str) -> Option<PathBuf> {
    steam_libraries().into_iter().find_map(|lib| {
        let apps = lib.join("steamapps");
        let t = std::fs::read_to_string(apps.join(format!("appmanifest_{app}.acf"))).ok()?;
        let name = vdf(&t, "installdir").next()?;
        Some(apps.join("common").join(name)).filter(|p| p.is_dir())
    })
}

fn steam(out: &mut Vec<Game>) {
    for lib in steam_libraries() {
        for f in files(lib.join("steamapps")) {
            let n = file_name(&f);
            if !n.starts_with("appmanifest_") || !n.ends_with(".acf") {
                continue;
            }
            let Ok(t) = std::fs::read_to_string(&f) else { continue };
            if let Some(g) = steam_manifest(&t) {
                out.push(g);
            }
        }
    }
}

fn steam_manifest(t: &str) -> Option<Game> {
    let id = vdf(t, "appid").next()?;
    let name = vdf(t, "name").next()?;
    let installed = vdf(t, "StateFlags").next().and_then(|v| v.parse::<u32>().ok()).is_none_or(|f| f & 4 != 0);
    let tool = id == "228980" || ["Proton", "Steam Linux Runtime", "Steamworks"].iter().any(|p| name.starts_with(p));
    (installed && !tool).then(|| game("steam", &id, &name, "uri", format!("steam://rungameid/{id}")))
}

// ---------- Epic ----------
fn epic_game(app: &str, ns: &str, item: &str, name: &str, location: &str) -> Game {
    let name = if name.is_empty() {
        Path::new(location).file_name().map(|n| spaced(&n.to_string_lossy())).unwrap_or_else(|| app.to_string())
    } else {
        name.to_string()
    };
    let what = if ns.is_empty() || item.is_empty() { app.to_string() } else { format!("{ns}%3A{item}%3A{app}") };
    game("epic", app, &name, "uri", format!("com.epicgames.launcher://apps/{what}?action=launch"))
}

fn epic(out: &mut Vec<Game>) {
    let data = env("ProgramData").join("Epic");
    let mut manifests = vec![data.join(r"EpicGamesLauncher\Data\Manifests")];
    for k in hklm(r"Epic Games\EpicGamesLauncher") {
        if let Some(p) = reg(HKLM, &k, "AppDataPath") {
            manifests.push(Path::new(&p).join("Manifests"));
        }
    }
    let start = out.len();
    let known = |out: &[Game], app: &str| out[start..].iter().any(|g| g.id == format!("epic:{app}"));
    // 1) manifest del launcher classico
    for f in manifests.iter().flat_map(files).filter(|f| f.extension().is_some_and(|e| e == "item")) {
        let Some(j) = json(&f) else { continue };
        if j["bIsIncompleteInstall"].as_bool() == Some(true) {
            continue;
        }
        let cats: Vec<String> = j["AppCategories"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_lowercase).collect();
        if cats.iter().any(|c| ["addons", "plugins", "digitalextras", "engines"].contains(&c.as_str())) {
            continue;
        }
        let (app, main) = (s(&j, "AppName"), s(&j, "MainGameAppName"));
        if app.is_empty() || (!main.is_empty() && !main.eq_ignore_ascii_case(app) && !cats.iter().any(|c| c == "games")) || known(out, app) {
            continue;
        }
        out.push(epic_game(app, s(&j, "CatalogNamespace"), s(&j, "CatalogItemId"), s(&j, "DisplayName"), s(&j, "InstallLocation")));
    }
    // 2) elenco delle installazioni
    if let Some(j) = json(&data.join(r"UnrealEngineLauncher\LauncherInstalled.dat")) {
        for x in j["InstallationList"].as_array().into_iter().flatten() {
            let app = s(x, "AppName");
            if !app.is_empty() && !app.starts_with("UE_") && !known(out, app) {
                out.push(epic_game(app, s(x, "NamespaceId"), s(x, "ItemId"), "", s(x, "InstallLocation")));
            }
        }
    }
    // 3) launcher in anteprima: un registro con più righe per installazione, vale l'ultima completa
    let dir = env("LOCALAPPDATA").join("com.epicgames.eglv2");
    let Ok(log) = std::fs::read_to_string(dir.join("installations.jsonl")) else { return };
    let mut latest: Vec<(String, Value)> = vec![];
    for j in log.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        let id = s(&j, "installationId").to_string();
        if id.is_empty() || j["complete"].as_bool() != Some(true) {
            continue;
        }
        latest.retain(|l| l.0 != id);
        latest.push((id, j));
    }
    if latest.is_empty() {
        return;
    }
    let catalog = epic_catalog(&dir);
    for (_, j) in latest {
        let pick = |a: &str, b: &str| Some(s(&j, a)).filter(|v| !v.is_empty()).unwrap_or_else(|| s(&j, b)).to_string();
        let item = pick("itemId", "catalogItemId");
        let app = Some(pick("artifactId", "appName")).filter(|a| !a.is_empty()).unwrap_or_else(|| item.clone());
        let location = pick("dir", "installLocation");
        if app.is_empty() || known(out, &app) || (!location.is_empty() && !Path::new(&location).is_dir()) {
            continue;
        }
        let cached = catalog.iter().find(|c| c.0 == item);
        let title = Some(pick("displayName", "title")).filter(|t| !t.is_empty()).or_else(|| cached.map(|c| c.1.clone())).unwrap_or_default();
        let mut g = epic_game(&app, &pick("namespace", "catalogNamespace"), &item, &title, &location);
        if let Some(c) = cached {
            g.cover = c.2.clone();
        }
        out.push(g);
    }
}

/// (itemId, titolo, percorso della copertina verticale) dalla cache del launcher in anteprima.
fn epic_catalog(dir: &Path) -> Vec<(String, String, String)> {
    fn walk(v: &Value, depth: u32, images: &Path, out: &mut Vec<(String, String, String)>) {
        if depth > 12 {
            return;
        }
        match v {
            Value::Object(o) => {
                let (id, title) = (s(v, "id"), s(v, "title"));
                if id.len() == 32 && !title.is_empty() && !out.iter().any(|x| x.0 == id) {
                    let cover = ["OfferImageTall", "DieselStoreFrontTall", "DieselGameBoxTall"].iter().find_map(|kind| {
                        let img = v["keyImages"].as_array()?.iter().find(|i| s(i, "type") == *kind)?;
                        let md5 = s(img, "md5");
                        if md5.is_empty() {
                            return None;
                        }
                        files(images).into_iter().find(|f| f.file_stem().is_some_and(|n| n.eq_ignore_ascii_case(md5)))
                    });
                    out.push((id.into(), title.trim().into(), cover.map(|p| p.display().to_string()).unwrap_or_default()));
                }
                o.values().for_each(|x| walk(x, depth + 1, images, out));
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, depth + 1, images, out)),
            _ => {}
        }
    }
    let mut out = vec![];
    let mut stack = vec![dir.join("cache")];
    while let Some(d) = stack.pop() {
        stack.extend(dirs(&d));
        let f = d.join("catalog-cache.json");
        if std::fs::metadata(&f).is_ok_and(|m| m.len() < 80 << 20) {
            if let Some(j) = json(&f) {
                walk(&j, 0, &dir.join("images"), &mut out);
            }
        }
    }
    out
}

// ---------- Xbox / Microsoft Store ----------
const PACKAGES: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";

/// Valore di un attributo XML, cercato dentro il primo elemento `tag`.
fn attribute<'a>(xml: &'a str, tag: &str, name: &str) -> Option<&'a str> {
    let start = xml.find(&format!("<{tag}"))?;
    let element = &xml[start..start + xml[start..].find('>')?];
    let pat = format!("{name}=\"");
    let at = element.match_indices(&pat).find(|(i, _)| element[..*i].ends_with(char::is_whitespace))?.0 + pat.len();
    element[at..].split('"').next()
}

/// I giochi GDK hanno `MicrosoftGame.config` nella cartella del pacchetto.
fn xbox(out: &mut Vec<Game>) {
    for full in sys::reg_subkeys(HKCU, PACKAGES) {
        let key = format!(r"{PACKAGES}\{full}");
        let Some(root) = reg(HKCU, &key, "PackageRootFolder") else { continue };
        let root = PathBuf::from(root);
        let Ok(xml) = std::fs::read_to_string(root.join("MicrosoftGame.config")) else { continue };
        // nome completo: Nome_versione_architettura_risorsa_editore
        let (Some(name), Some(publisher)) = (full.split('_').next(), full.rsplit('_').next()) else { continue };
        if ["Microsoft.GamingApp", "Microsoft.Xbox", "Microsoft.GamingServices"].iter().any(|p| name.starts_with(p)) {
            continue;
        }
        let app = attribute(&xml, "Executable ", "Id").unwrap_or("Game");
        let title = attribute(&xml, "ShellVisuals", "DefaultDisplayName")
            .map(str::to_string)
            .or_else(|| reg(HKCU, &key, "DisplayName"))
            .filter(|t| !t.starts_with("ms-resource") && !t.starts_with('@'))
            .unwrap_or_else(|| spaced(name.rsplit('.').next().unwrap_or(name)));
        let family = format!("{name}_{publisher}");
        let mut g = game("xbox", &family, &title.replace("&amp;", "&").replace("&apos;", "'"), "xbox", format!(r"shell:AppsFolder\{family}!{app}"));
        if let Some(logo) = attribute(&xml, "ShellVisuals", "Square480x480Logo") {
            g.cover = root.join(logo).display().to_string();
        }
        out.push(g);
    }
}

// ---------- GOG ----------
fn gog(out: &mut Vec<Game>) {
    for base in hklm(r"GOG.com\Games") {
        for id in sys::reg_subkeys(HKLM, &base) {
            let key = format!(r"{base}\{id}");
            let v = |n| reg(HKLM, &key, n).unwrap_or_default();
            let (name, exe) = (v("gameName"), v("exe"));
            // i contenuti aggiuntivi hanno dependsOn
            if name.is_empty() || !Path::new(&exe).is_file() || !v("dependsOn").is_empty() {
                continue;
            }
            let mut g = game("gog", &id, &name, "exe", exe);
            g.args = v("launchParam");
            g.work_dir = Some(v("workingDir")).filter(|w| !w.is_empty()).unwrap_or_else(|| v("path"));
            out.push(g);
        }
    }
}

// ---------- Ubisoft Connect ----------
fn ubisoft(out: &mut Vec<Game>) {
    for base in hklm(r"Ubisoft\Launcher\Installs") {
        for id in sys::reg_subkeys(HKLM, &base) {
            let Some(dir) = reg(HKLM, &format!(r"{base}\{id}"), "InstallDir") else { continue };
            let dir = PathBuf::from(dir.replace('/', "\\").trim_end_matches('\\'));
            if !dir.is_dir() {
                continue;
            }
            // il registro non ha il titolo: vale il nome della cartella
            out.push(game("ubisoft", &id, &spaced(&file_name(&dir)), "uri", format!("uplay://launch/{id}/0")));
        }
    }
}

// ---------- EA ----------
fn ea(out: &mut Vec<Game>) {
    let mut found: Vec<PathBuf> = vec![];
    for base in [env("ProgramW6432"), env("ProgramFiles(x86)")] {
        for name in ["EA Games", "Origin Games", "Electronic Arts"] {
            found.extend(dirs(base.join(name)));
        }
    }
    for drive in b'C'..=b'Z' {
        for name in ["EA Games", r"Games\EA Games", r"Games\EA", "Origin Games"] {
            found.extend(dirs(format!(r"{}:\{name}", drive as char)));
        }
    }
    for base in hklm("EA Games") {
        found.extend(sys::reg_subkeys(HKLM, &base).iter().filter_map(|n| reg(HKLM, &format!(r"{base}\{n}"), "Install Dir")).map(PathBuf::from));
    }
    let mut seen = HashSet::new();
    for dir in found {
        // il marcatore che EA lascia in ogni gioco
        let Ok(xml) = std::fs::read_to_string(dir.join(r"__Installer\installerdata.xml")) else { continue };
        let folder = file_name(&dir);
        if !seen.insert(folder.to_lowercase()) {
            continue;
        }
        let Some(exe) = biggest_exe(&dir, 4) else { continue };
        let title = xml
            .split("<gameTitle")
            .nth(1)
            .and_then(|t| t.split_once('>')?.1.split('<').next())
            .filter(|t| !t.trim().is_empty())
            .map_or_else(|| spaced(&folder), str::to_string);
        let mut g = game("ea", &folder, &title, "exe", exe.display().to_string());
        g.work_dir = exe.parent().map(|p| p.display().to_string()).unwrap_or_default();
        out.push(g);
    }
}

// ---------- Rockstar ----------
fn rockstar(out: &mut Vec<Game>) {
    for base in hklm("Rockstar Games") {
        for title in sys::reg_subkeys(HKLM, &base) {
            let low = title.to_lowercase();
            if ["launcher", "social club", "rockstar games"].iter().any(|x| low.contains(x)) {
                continue;
            }
            let Some(dir) = reg(HKLM, &format!(r"{base}\{title}"), "InstallFolder") else { continue };
            let dir = PathBuf::from(dir.trim_matches('"').trim_end_matches('\\'));
            // le copie Steam ed Epic compaiono già dal loro store
            if !dir.is_dir() || dir.to_string_lossy().to_lowercase().contains(r"\steamapps\") || dir.join(".egstore").is_dir() {
                continue;
            }
            let play = files(&dir).into_iter().find(|f| {
                let n = file_name(f).to_lowercase();
                n.starts_with("play") && n.ends_with(".exe")
            });
            let Some(exe) = play.or_else(|| biggest_exe(&dir, 2)) else { continue };
            let key: String = title.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
            let mut g = game("rockstar", &key, &title, "exe", exe.display().to_string());
            g.work_dir = dir.display().to_string();
            out.push(g);
        }
    }
}

/// L'eseguibile più grande, escludendo installatori e strumenti.
fn biggest_exe(dir: &Path, depth: u32) -> Option<PathBuf> {
    const SKIP: [&str; 10] = ["unins", "crash", "redist", "setup", "install", "dxsetup", "dotnet", "cleanup", "touchup", "anticheat"];
    let mut best: Option<(u64, PathBuf)> = None;
    let mut stack = vec![(dir.to_path_buf(), 0)];
    while let Some((d, level)) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let (p, name) = (e.path(), e.file_name().to_string_lossy().to_lowercase());
            if p.is_dir() {
                if level < depth && !["__installer", "redist", "_commonredist", "directx", "support"].contains(&name.as_str()) {
                    stack.push((p, level + 1));
                }
            } else if name.ends_with(".exe") && !SKIP.iter().any(|x| name.contains(x)) {
                let size = e.metadata().map_or(0, |m| m.len());
                if best.as_ref().is_none_or(|b| size > b.0) {
                    best = Some((size, p));
                }
            }
        }
    }
    best.map(|b| b.1)
}

/// "DeadCells" -> "Dead Cells"; i nomi con spazi restano come sono.
pub fn spaced(name: &str) -> String {
    let name = clean(name);
    if name.contains(' ') {
        return name;
    }
    let c: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for i in 0..c.len() {
        let boundary = i > 0
            && c[i].is_uppercase()
            && (c[i - 1].is_lowercase() || c[i - 1].is_numeric() || (c[i - 1].is_uppercase() && c.get(i + 1).is_some_and(|n| n.is_lowercase())));
        if boundary {
            out.push(' ');
        }
        out.push(c[i]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_manifest_is_read_and_filtered() {
        let t = "\"AppState\"\n{\n\t\"appid\"\t\t\"620\"\n\t\"name\"\t\t\"Portal 2\u{2122}\"\n\t\"StateFlags\"\t\t\"4\"\n}";
        let g = steam_manifest(t).unwrap();
        assert_eq!((g.id.as_str(), g.name.as_str(), g.target.as_str()), ("steam:620", "Portal 2", "steam://rungameid/620"));
        assert_eq!(steam_manifest(&t.replace("\"4\"", "\"1026\"")), None);
        assert_eq!(steam_manifest(&t.replace("620", "228980")), None);
    }

    #[test]
    fn names_and_xml_attributes() {
        assert_eq!(spaced("DeadCells"), "Dead Cells");
        assert_eq!(spaced("GTAVice"), "GTA Vice");
        let x = "<Game><ExecutableList><Executable Name=\"a.exe\" Id=\"Main\"/></ExecutableList><ShellVisuals DefaultDisplayName=\"Forza\" /></Game>";
        assert_eq!(attribute(x, "Executable ", "Id"), Some("Main"));
        assert_eq!(attribute(x, "ShellVisuals", "DefaultDisplayName"), Some("Forza"));
    }

    #[test]
    fn scanning_an_empty_machine_does_not_fail() {
        let _ = all();
    }
}
