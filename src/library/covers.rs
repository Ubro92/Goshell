//! Dove trovare la copertina verticale di un gioco e, se manca, come scaricarla.
use super::data::{self, Data};
use super::scan::{self, Game};
use std::path::PathBuf;

/// Stesso nome file di GameShelf: lettere e cifre, il resto "_".
pub fn safe(id: &str) -> String {
    id.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect()
}

fn downloaded(g: &Game) -> PathBuf {
    data::dir().join("covers").join(safe(&g.id) + ".jpg")
}

/// Copertina già presente sul PC, nell'ordine: scelta a mano, GameShelf, store, scaricata.
pub fn local(g: &Game, d: &Data) -> Option<PathBuf> {
    let own = data::dir().join("covers");
    let manual = ["custom.png", "custom.jpg"].iter().map(|e| own.join(format!("{}.{e}", safe(&g.id))));
    let chosen = d.chosen.get(&g.id).map(PathBuf::from);
    let shelf = d.gameshelf_covers.as_ref().map(|c| c.join(format!("{}_vertical.img", safe(&g.id))));
    let store = Some(PathBuf::from(&g.cover)).filter(|_| !g.cover.is_empty());
    manual
        .chain(chosen)
        .chain(shelf)
        .chain(steam_cache(g))
        .chain(store)
        .chain([downloaded(g)])
        .find(|p| p.is_file())
}

/// Copertine che Steam tiene in `appcache\librarycache`.
fn steam_cache(g: &Game) -> Option<PathBuf> {
    let id = g.id.strip_prefix("steam:")?;
    let cache = scan::steam_root()?.join("appcache").join("librarycache");
    let name = "library_600x900.jpg";
    let flat = cache.join(format!("{id}_{name}"));
    if flat.is_file() {
        return Some(flat);
    }
    let game = cache.join(id);
    // direttamente, oppure in una sottocartella con un nome a caso
    Some(game.join(name)).filter(|p| p.is_file()).or_else(|| {
        std::fs::read_dir(&game).ok()?.flatten().map(|e| e.path().join(name)).find(|p| p.is_file())
    })
}

fn image(url: &str) -> Option<Vec<u8>> {
    match crate::update::get(url) {
        Ok((200, body)) if body.len() > 1000 => Some(body),
        _ => None,
    }
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Il gioco sul negozio Steam, solo se il titolo coincide (meglio nessuna copertina che una sbagliata).
fn steam_id(name: &str) -> Option<u64> {
    let url = format!("https://store.steampowered.com/api/storesearch/?term={}&cc=us&l=english", encode(name));
    let (_, body) = crate::update::get(&url).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&body).ok()?;
    let wanted = norm(name);
    v["items"].as_array()?.iter().find(|i| norm(scan::s(i, "name")) == wanted)?["id"].as_u64()
}

/// Per i titoli recenti l'indirizzo della copertina ha un hash: lo si chiede al negozio.
fn hashed_url(id: u64) -> Option<String> {
    let input = format!(r#"{{"ids":[{{"appid":{id}}}],"context":{{"language":"english","country_code":"US"}},"data_request":{{"include_assets":true}}}}"#);
    let (_, body) = crate::update::get(&format!("https://api.steampowered.com/IStoreBrowseService/GetItems/v1?input_json={}", encode(&input))).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&body).ok()?;
    let assets = &v["response"]["store_items"][0]["assets"];
    let file = assets["library_capsule"].as_str()?;
    let path = assets["asset_url_format"].as_str()?.replace("${FILENAME}", file);
    Some(format!("https://shared.fastly.steamstatic.com/store_item_assets/{path}"))
}

/// Scarica la copertina mancante. Vero se ora esiste.
pub fn fetch(g: &Game) -> bool {
    let id = match g.id.strip_prefix("steam:") {
        Some(id) => id.parse().ok(),
        None => steam_id(&g.name),
    };
    let Some(id) = id else { return false };
    let bytes = image(&format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/library_600x900.jpg"))
        .or_else(|| image(&hashed_url(id)?));
    let Some(bytes) = bytes else { return false };
    let file = downloaded(g);
    let _ = std::fs::create_dir_all(data::dir().join("covers"));
    std::fs::write(file, bytes).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_gameshelf() {
        assert_eq!(safe("epic:ab-c"), "epic_ab_c");
        assert_eq!(norm("Portal 2: Il ritorno!"), "portal2ilritorno");
        assert_eq!(encode("A & B"), "A%20%26%20B");
    }
}
