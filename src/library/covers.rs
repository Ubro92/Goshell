//! Dove trovare la copertina verticale di un gioco e, se manca, come scaricarla.
use super::data::{self, Data};
use super::scan::{self, Game};
use std::path::PathBuf;

/// Stesso nome file di GameShelf: lettere e cifre, il resto "_".
pub fn safe(id: &str) -> String {
    id.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect()
}

fn downloaded(g: &Game, wide: bool) -> PathBuf {
    let suffix = if wide { ".wide-dl.jpg" } else { ".jpg" };
    data::dir().join("covers").join(safe(&g.id) + suffix)
}

/// Copertina già presente sul PC, nell'ordine: scelta a mano, GameShelf, store, scaricata.
/// `wide` = formato orizzontale.
pub fn local(g: &Game, d: &Data, wide: bool) -> Option<PathBuf> {
    let own = data::dir().join("covers");
    let kind = if wide { "wide." } else { "custom." };
    let manual = ["png", "jpg"].iter().map(|e| own.join(format!("{}.{kind}{e}", safe(&g.id))));
    let chosen = if wide { &d.chosen_wide } else { &d.chosen }.get(&g.id).map(PathBuf::from);
    let format = if wide { "horizontal" } else { "vertical" };
    let shelf = d.gameshelf_covers.as_ref().map(|c| c.join(format!("{}_{format}.img", safe(&g.id))));
    // l'immagine che lo store lascia sul disco è quella verticale
    let store = Some(PathBuf::from(&g.cover)).filter(|_| !g.cover.is_empty() && !wide);
    manual
        .chain(chosen)
        .chain(shelf)
        .chain(steam_cache(g, wide))
        .chain(store)
        .chain([downloaded(g, wide)])
        .find(|p| p.is_file())
}

/// Copertine che Steam tiene in `appcache\librarycache`.
fn steam_cache(g: &Game, wide: bool) -> Option<PathBuf> {
    let id = g.id.strip_prefix("steam:")?;
    let cache = scan::steam_root()?.join("appcache").join("librarycache");
    let names: &[&str] = if wide { &["header.jpg", "library_header.jpg"] } else { &["library_600x900.jpg"] };
    let game = cache.join(id);
    names.iter().find_map(|name| {
        let flat = cache.join(format!("{id}_{name}"));
        if flat.is_file() {
            return Some(flat);
        }
        // direttamente, oppure in una sottocartella con un nome a caso
        Some(game.join(name)).filter(|p| p.is_file()).or_else(|| {
            std::fs::read_dir(&game).ok()?.flatten().map(|e| e.path().join(name)).find(|p| p.is_file())
        })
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

pub fn encode(s: &str) -> String {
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
fn hashed_url(id: u64, key: &str) -> Option<String> {
    let input = format!(r#"{{"ids":[{{"appid":{id}}}],"context":{{"language":"english","country_code":"US"}},"data_request":{{"include_assets":true}}}}"#);
    let (_, body) = crate::update::get(&format!("https://api.steampowered.com/IStoreBrowseService/GetItems/v1?input_json={}", encode(&input))).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&body).ok()?;
    let assets = &v["response"]["store_items"][0]["assets"];
    let file = assets[key].as_str()?;
    let path = assets["asset_url_format"].as_str()?.replace("${FILENAME}", file);
    Some(format!("https://shared.fastly.steamstatic.com/store_item_assets/{path}"))
}

/// Scarica la copertina mancante. Vero se ora esiste.
pub fn fetch(g: &Game, wide: bool) -> bool {
    let id = match g.id.strip_prefix("steam:") {
        Some(id) => id.parse().ok(),
        None => steam_id(&g.name),
    };
    let Some(id) = id else { return false };
    let (name, key) = if wide { ("header.jpg", "header") } else { ("library_600x900.jpg", "library_capsule") };
    let bytes = image(&format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/{name}"))
        .or_else(|| image(&hashed_url(id, key)?));
    let Some(bytes) = bytes else { return false };
    let file = downloaded(g, wide);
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
