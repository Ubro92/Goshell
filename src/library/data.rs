//! Cartella `library` accanto al programma, più i dati di GameShelf (solo in lettura).
use super::scan::{self, json, s, Game};
use serde_json::{json as j, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Default)]
pub struct Data {
    /// Titoli corretti (id gioco -> titolo).
    pub titles: HashMap<String, String>,
    pub hidden: HashSet<String>,
    /// Ultimo avvio, in tick .NET come in GameShelf.
    pub recent: HashMap<String, u64>,
    pub alpha: bool,
    /// Store spenti.
    pub off: HashSet<String>,
    /// Giochi aggiunti a mano in GameShelf.
    pub manual: Vec<Game>,
    /// Copertine verticali scelte a mano in GameShelf (id -> file).
    pub chosen: HashMap<String, String>,
    /// Cartella delle copertine già scaricate da GameShelf.
    pub gameshelf_covers: Option<PathBuf>,
    pub favorites: HashSet<String>,
    /// Categorie dell'utente, in ordine: (nome, id dei giochi).
    pub cats: Vec<(String, HashSet<String>)>,
    /// Titoli, giochi aggiunti e rimossi da Goshell (i soli che riscrive).
    pub own_titles: HashMap<String, String>,
    pub own_manual: Vec<Game>,
    pub removed: HashSet<String>,
    pub look: Look,
    /// Effetto scelto per un singolo gioco (indice in `fx::EFFECTS`).
    pub effects: HashMap<String, usize>,
    /// Intensità, specchiatura e colori dell'effetto per gioco.
    pub opts: HashMap<String, super::fx::Opt>,
    /// GIF scelte: id gioco (o "id|formato") -> file; "" = nessuna.
    pub gifs: HashMap<String, String>,
    /// Chiave SteamGridDB già impostata in GameShelf.
    pub gameshelf_key: String,
    /// Giochi a cui è stato tolto l'effetto proprio.
    pub cleared: HashSet<String>,
    /// Copertine orizzontali scelte a mano in GameShelf.
    pub chosen_wide: HashMap<String, String>,
}

/// Aspetto della griglia: indici nelle rispettive liste di scelte.
#[derive(Default, Clone, Copy)]
pub struct Look {
    pub size: usize,
    pub shape: usize,
    /// Effetto per tutti i giochi (indice in `fx::EFFECTS`).
    pub effect: usize,
    pub background: usize,
    pub titles: bool,
    /// Dove scrivere lo store sulla copertina (indice in `BADGES`).
    pub badge: usize,
}

pub const SIZES: [(&str, f32); 3] = [("Medie", 148.0), ("Grandi", 190.0), ("Piccole", 118.0)];
pub const SHAPES: [(&str, f32); 3] = [("Verticali", 1.5), ("Quadrate", 1.0), ("Orizzontali", 215.0 / 460.0)];
pub const WIDE: usize = 2;
pub const BADGES: [&str; 5] = ["Nascosta", "In alto a sinistra", "In alto a destra", "In basso a sinistra", "In basso a destra"];

fn manual_game(m: &Value) -> Option<Game> {
    let g = Game {
        id: s(m, "Id").into(),
        name: s(m, "Name").into(),
        source: "manual".into(),
        kind: s(m, "Kind").into(),
        target: s(m, "Target").into(),
        args: s(m, "Args").into(),
        work_dir: s(m, "WorkDir").into(),
        cover: String::new(),
    };
    (!g.id.is_empty() && !g.target.is_empty()).then_some(g)
}

pub fn dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("library"))).unwrap_or_else(|| "library".into())
}

pub fn ticks() -> u64 {
    let unix = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    (unix + 62_135_596_800) * 10_000_000
}

/// `LocalState` del widget GameShelf, se è installato.
pub fn gameshelf() -> Option<PathBuf> {
    let packages = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Packages");
    std::fs::read_dir(packages)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("GameShelf.Widget_"))
        .map(|e| e.path().join("LocalState"))
        .find(|p| p.join("user.json").is_file())
}

fn strings(v: &Value) -> impl Iterator<Item = String> + '_ {
    v.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string)
}

impl Data {
    /// Prima i dati di GameShelf, poi quelli scritti da Goshell, che hanno la precedenza.
    pub fn load() -> Data {
        let mut d = Data::default();
        d.look.effect = 1; // Bagliore
        if let Some(gs) = gameshelf() {
            if let Some(u) = json(&gs.join("user.json")) {
                d.merge_gameshelf(&u);
            }
            d.gameshelf_covers = Some(gs.join("covers"));
        }
        if let Some(own) = json(&dir().join("user.json")) {
            d.merge_own(&own);
        }
        d
    }

    fn merge_gameshelf(&mut self, u: &Value) {
        for (id, t) in u["Titles"].as_object().into_iter().flatten() {
            if let Some(t) = t.as_str() {
                self.titles.insert(id.clone(), t.into());
            }
        }
        self.hidden.extend(strings(&u["Hidden"]));
        for (id, fx) in u["Effects"].as_object().into_iter().flatten() {
            if let Some(n) = fx.as_str().and_then(super::fx::find) {
                self.effects.insert(id.clone(), n);
            }
        }
        for (id, v) in u["FxLevel"].as_object().into_iter().flatten() {
            self.opts.entry(id.clone()).or_default().level = v.as_u64().unwrap_or(100) as u32;
        }
        for id in strings(&u["FxFlip"]) {
            self.opts.entry(id).or_default().flip = true;
        }
        for (id, v) in u["FxOpt"].as_object().into_iter().flatten() {
            let o = self.opts.entry(id.clone()).or_default();
            for part in v.as_str().unwrap_or("").split(';') {
                match part.split_once('=') {
                    Some(("f", v)) => o.fire = v.into(),
                    Some(("s", v)) => o.smoke = v.into(),
                    _ => {}
                }
            }
        }
        let off: HashSet<String> = strings(&u["GifOff"]).collect();
        for (key, path) in u["GifPaths"].as_object().into_iter().flatten() {
            if let Some(p) = path.as_str().filter(|_| !off.contains(key)) {
                self.gifs.insert(key.clone(), p.into());
            }
        }
        self.gameshelf_key = s(u, "SgdbKey").into();
        for (id, t) in u["Recent"].as_object().into_iter().flatten() {
            self.recent.insert(id.clone(), t.as_u64().unwrap_or(0));
        }
        self.alpha = s(u, "TileSort") == "alpha";
        if let Some(n) = super::fx::find(s(u, "EffectAll")) {
            self.look.effect = n;
        }
        self.off.extend(u["Sources"].as_object().into_iter().flatten().filter(|(_, on)| on.as_bool() == Some(false)).map(|(k, _)| k.clone()));
        self.manual.extend(u["Manual"].as_array().into_iter().flatten().filter_map(manual_game));
        for c in u["Cats"].as_array().into_iter().flatten() {
            if !s(c, "Name").is_empty() {
                self.cats.push((s(c, "Name").into(), strings(&c["Games"]).collect()));
            }
        }
        for (key, path) in u["CoverPaths"].as_object().into_iter().flatten() {
            if let (Some((id, format)), Some(p)) = (key.rsplit_once('|'), path.as_str()) {
                match format {
                    "vertical" => self.chosen.insert(id.into(), p.into()),
                    "horizontal" => self.chosen_wide.insert(id.into(), p.into()),
                    _ => None,
                };
            }
        }
    }

    fn merge_own(&mut self, u: &Value) {
        self.hidden.extend(strings(&u["hidden"]));
        for id in strings(&u["shown"]) {
            self.hidden.remove(&id);
        }
        for (id, t) in u["recent"].as_object().into_iter().flatten() {
            let t = t.as_u64().unwrap_or(0);
            let e = self.recent.entry(id.clone()).or_insert(t);
            *e = (*e).max(t);
        }
        if let Some(a) = u["alpha"].as_bool() {
            self.alpha = a;
        }
        self.favorites.extend(strings(&u["favorites"]));
        for (id, fx) in u["effects"].as_object().into_iter().flatten() {
            match fx.as_str() {
                // "" = tolto qui: torna come gli altri, anche se GameShelf ne ha uno
                Some("") => {
                    self.cleared.insert(id.clone());
                    self.effects.remove(id);
                }
                Some(t) => {
                    if let Some(n) = super::fx::find(t) {
                        self.effects.insert(id.clone(), n);
                    }
                }
                None => {}
            }
        }
        for (id, o) in u["fxopt"].as_object().into_iter().flatten() {
            let text = |k: &str, d: &str| o[k].as_str().unwrap_or(d).to_string();
            let opt = super::fx::Opt {
                level: o["level"].as_u64().unwrap_or(100) as u32,
                flip: o["flip"].as_bool().unwrap_or(false),
                fire: text("fire", "fire"),
                smoke: text("smoke", "soot"),
            };
            self.opts.insert(id.clone(), opt);
        }
        for (key, path) in u["gifs"].as_object().into_iter().flatten() {
            if let Some(p) = path.as_str() {
                self.gifs.insert(key.clone(), p.into());
            }
        }
        // una volta salvate da Goshell, le categorie sono quelle di Goshell
        if let Some(c) = u["cats"].as_array() {
            self.cats = c.iter().map(|c| (s(c, "name").to_string(), strings(&c["games"]).collect())).collect();
        }
        for (id, t) in u["titles"].as_object().into_iter().flatten() {
            if let Some(t) = t.as_str() {
                self.own_titles.insert(id.clone(), t.into());
                self.titles.insert(id.clone(), t.into());
            }
        }
        self.own_manual = u["manual"].as_array().into_iter().flatten().filter_map(manual_game).collect();
        // un gioco modificato qui sostituisce quello di GameShelf
        self.manual.retain(|g| !self.own_manual.iter().any(|o| o.id == g.id));
        self.manual.extend(self.own_manual.iter().cloned());
        self.removed.extend(strings(&u["removed"]));
        let n = |k: &str, len: usize| (u["look"][k].as_u64().unwrap_or(0) as usize).min(len - 1);
        self.look = Look {
            size: n("size", SIZES.len()),
            shape: n("shape", SHAPES.len()),
            effect: u["look"]["fx"].as_str().and_then(super::fx::find).unwrap_or(self.look.effect),
            background: 0,
            titles: u["look"]["titles"].as_bool().unwrap_or(false),
            badge: n("badge", BADGES.len()),
        };
        for (id, on) in u["sources"].as_object().into_iter().flatten() {
            if on.as_bool() == Some(false) {
                self.off.insert(id.clone());
            } else {
                self.off.remove(id);
            }
        }
    }

    /// Scrive solo quello che appartiene a Goshell; GameShelf non viene mai modificato.
    pub fn save(&self, shown: &HashSet<String>) {
        let cats: Vec<Value> = self.cats.iter().map(|(n, g)| j!({"name": n, "games": g})).collect();
        let manual: Vec<Value> = self
            .own_manual
            .iter()
            .map(|g| j!({"Id": g.id, "Name": g.name, "Kind": g.kind, "Target": g.target, "Args": g.args, "WorkDir": g.work_dir}))
            .collect();
        let l = self.look;
        let mut effects: serde_json::Map<String, Value> =
            self.effects.iter().map(|(id, &n)| (id.clone(), j!(super::fx::EFFECTS[n].0))).collect();
        for id in &self.cleared {
            effects.insert(id.clone(), j!(""));
        }
        let sources: serde_json::Map<String, Value> =
            scan::SOURCES.iter().map(|s| (s.0.to_string(), j!(!self.off.contains(s.0)))).collect();
        let fxopt: serde_json::Map<String, Value> = self
            .opts
            .iter()
            .map(|(id, o)| (id.clone(), j!({"level": o.level, "flip": o.flip, "fire": o.fire, "smoke": o.smoke})))
            .collect();
        let v = j!({
            "fxopt": fxopt,
            "gifs": self.gifs,
            "effects": effects,
            "sources": sources,
            "hidden": self.hidden, "shown": shown, "recent": self.recent, "alpha": self.alpha,
            "favorites": self.favorites, "cats": cats, "titles": self.own_titles, "manual": manual, "removed": self.removed,
            "look": { "size": l.size, "shape": l.shape, "fx": super::fx::EFFECTS[l.effect].0, "titles": l.titles, "badge": l.badge },
        });
        let _ = std::fs::create_dir_all(dir());
        let _ = std::fs::write(dir().join("user.json"), v.to_string());
    }

    /// La GIF di un gioco nel formato scelto, se c'è.
    pub fn gif(&self, id: &str, shape: usize) -> Option<&str> {
        let format = ["vertical", "square", "horizontal"][shape.min(2)];
        self.gifs.get(id).or_else(|| self.gifs.get(&format!("{id}|{format}"))).map(String::as_str).filter(|p| !p.is_empty())
    }

    /// Id che Goshell ha rimesso in vista (serve a non farli tornare nascosti da GameShelf).
    pub fn shown() -> HashSet<String> {
        json(&dir().join("user.json")).map(|u| strings(&u["shown"]).collect()).unwrap_or_default()
    }

    /// Aggiunge i giochi manuali e i titoli corretti, poi ordina.
    pub fn arrange(&self, games: &mut Vec<Game>) {
        for m in &self.manual {
            if !self.removed.contains(&m.id) && !games.iter().any(|g| g.id == m.id) {
                games.push(m.clone());
            }
        }
        games.retain(|g| !self.removed.contains(&g.id));
        for g in games.iter_mut() {
            if let Some(t) = self.titles.get(&g.id) {
                g.name = t.clone();
            }
        }
        games.sort_by_cached_key(|g| {
            let recent = if self.alpha { 0 } else { self.recent.get(&g.id).copied().unwrap_or(0) };
            (std::cmp::Reverse(recent), g.name.to_lowercase())
        });
    }
}

/// Ultimo elenco trovato: si mostra subito mentre la nuova ricerca lavora.
pub fn load_cache() -> Vec<Game> {
    let v = json(&dir().join("games.json")).unwrap_or_default();
    v.as_array()
        .into_iter()
        .flatten()
        .map(|g| {
            let f = |k| s(g, k).to_string();
            Game { id: f("id"), name: f("name"), source: f("source"), kind: f("kind"), target: f("target"), args: f("args"), work_dir: f("work_dir"), cover: f("cover") }
        })
        .collect()
}

pub fn save_cache(games: &[scan::Game]) {
    let v: Vec<Value> = games
        .iter()
        .map(|g| j!({"id": g.id, "name": g.name, "source": g.source, "kind": g.kind, "target": g.target, "args": g.args, "work_dir": g.work_dir, "cover": g.cover}))
        .collect();
    let _ = std::fs::create_dir_all(dir());
    let _ = std::fs::write(dir().join("games.json"), Value::Array(v).to_string());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gameshelf_choices_are_imported_and_own_data_wins() {
        let mut d = Data::default();
        d.merge_gameshelf(&j!({
            "Titles": {"epic:abc": "Nome giusto"}, "Hidden": ["steam:1", "steam:2"],
            "Recent": {"steam:3": 50u64}, "TileSort": "recent", "Sources": {"ea": false, "gog": true},
            "Manual": [{"Id": "manual:x", "Name": "Emulatore", "Kind": "exe", "Target": "C:\\e.exe"}],
            "CoverPaths": {"steam:3|vertical": "D:\\c.jpg", "steam:3|horizontal": "D:\\h.jpg"}
        }));
        d.merge_own(&j!({"shown": ["steam:2"], "recent": {"steam:3": 10u64}}));
        assert!(d.hidden.contains("steam:1") && !d.hidden.contains("steam:2"));
        assert_eq!((d.recent["steam:3"], d.off.contains("ea"), d.off.contains("gog")), (50, true, false));
        assert_eq!(d.chosen["steam:3"], "D:\\c.jpg");
        let game = |id: &str, name: &str| Game { id: id.into(), name: name.into(), ..Default::default() };
        let mut games = vec![game("epic:abc", "zzz"), game("steam:3", "Ultimo giocato")];
        d.arrange(&mut games);
        assert_eq!(games.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["Ultimo giocato", "Emulatore", "Nome giusto"]);
    }
}
