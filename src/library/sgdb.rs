//! Copertine da SteamGridDB (serve la chiave API gratuita dell'utente).
use super::covers;
use super::data::WIDE;
use super::scan::{s, Game};
use serde_json::Value;

const BASE: &str = "https://www.steamgriddb.com/api/v2/";

/// (immagine intera, anteprima)
pub type Choice = (String, String);

fn get(key: &str, path: &str) -> Result<Value, String> {
    let (status, body) = crate::update::get_auth(&format!("{BASE}{path}"), key)?;
    match status {
        200 => serde_json::from_slice(&body).map_err(|e| e.to_string()),
        401 | 403 => Err("Chiave SteamGridDB non valida".into()),
        n => Err(format!("SteamGridDB: errore {n}")),
    }
}

/// Copertine del formato scelto (indice in `data::SHAPES`): per appid, altrimenti per nome.
pub fn search(key: &str, g: &Game, shape: usize) -> Result<Vec<Choice>, String> {
    let dims = match shape {
        WIDE => "460x215,920x430",
        1 => "512x512,1024x1024",
        _ => "600x900,342x482,660x930",
    };
    let tail = format!("?dimensions={dims}&types=static&nsfw=false&humor=false&mimes=image/png,image/jpeg");
    let list = |v: Value| -> Vec<Choice> {
        v["data"].as_array().into_iter().flatten().map(|i| (s(i, "url").to_string(), s(i, "thumb").to_string())).filter(|c| !c.0.is_empty()).take(30).collect()
    };
    if let Some(id) = g.id.strip_prefix("steam:") {
        let found = list(get(key, &format!("grids/steam/{id}{tail}"))?);
        if !found.is_empty() {
            return Ok(found);
        }
    }
    let games = get(key, &format!("search/autocomplete/{}", covers::encode(&g.name)))?;
    match games["data"][0]["id"].as_u64() {
        Some(id) => Ok(list(get(key, &format!("grids/game/{id}{tail}"))?)),
        None => Ok(vec![]),
    }
}
