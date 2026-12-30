//! I riquadri sopra la libreria: menu del gioco, opzioni, categorie, testo.
use super::data::{self, Data, Look};
use super::fx;
use super::scan::{self, Game};

#[derive(Clone, Copy, PartialEq)]
pub enum Purpose {
    Rename,
    Category,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Game,
    Options,
    Categories,
    Sources,
    Text(Purpose),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Close,
    Play,
    Favorite,
    Rename,
    Cover,
    CoverReset,
    Categories,
    Category(usize),
    NewCategory,
    DeleteCategories,
    Hide,
    Remove,
    Size,
    Shape,
    Titles,
    Effect,
    GameEffect,
    Badge,
    Sources,
    Source(usize),
    Background,
    Wallpaper,
    Sort,
    Add,
    Refresh,
    Confirm,
    Keyboard,
}

/// (voce, valore a destra, azione)
pub type Row = (String, String, Act);

pub struct Panel {
    pub page: Page,
    /// Gioco a cui si riferisce (vuoto se la libreria è vuota).
    pub game: String,
    pub focus: usize,
    pub buffer: String,
}

impl Panel {
    pub fn new(page: Page, game: &str) -> Self {
        Panel { page, game: game.into(), focus: 0, buffer: String::new() }
    }
    pub fn text(game: &str, purpose: Purpose, initial: &str) -> Self {
        Panel { buffer: initial.into(), ..Panel::new(Page::Text(purpose), game) }
    }
}

pub fn cycle(look: &mut Look, a: Act, d: i32) {
    let step = |v: &mut usize, len: usize| *v = (*v as i32 + d).rem_euclid(len as i32) as usize;
    match a {
        Act::Size => step(&mut look.size, data::SIZES.len()),
        Act::Shape => step(&mut look.shape, data::SHAPES.len()),
        Act::Effect => step(&mut look.effect, fx::EFFECTS.len()),
        Act::Badge => step(&mut look.badge, data::BADGES.len()),
        Act::Background => step(&mut look.background, crate::wallpaper::NAMES.len()),
        Act::Titles => look.titles = !look.titles,
        _ => {}
    }
}

/// L'effetto del singolo gioco: "come tutti" (nessuno proprio) oppure uno della lista.
pub fn cycle_game(d: &mut Data, id: &str, step: i32) {
    let len = fx::EFFECTS.len() as i32 + 1;
    let now = d.effects.get(id).map_or(0, |&n| n as i32 + 1);
    match (now + step).rem_euclid(len) {
        0 => {
            d.effects.remove(id);
            d.cleared.insert(id.into());
        }
        n => {
            d.cleared.remove(id);
            d.effects.insert(id.into(), n as usize - 1);
        }
    }
}

pub fn rows(p: &Panel, d: &Data, game: Option<&Game>) -> Vec<Row> {
    let row = |label: &str, value: &str, a: Act| (label.to_string(), value.to_string(), a);
    let yes = |v: bool| if v { "Sì" } else { "No" };
    match p.page {
        Page::Game => {
            let Some(g) = game else { return vec![row("Chiudi", "", Act::Close)] };
            let mut out = vec![
                row("Gioca", "", Act::Play),
                row("Preferito", yes(d.favorites.contains(&g.id)), Act::Favorite),
                row("Effetto", &d.effects.get(&g.id).map_or("‹ Come tutti ›".into(), |&n| format!("‹ {} ›", fx::EFFECTS[n].1)), Act::GameEffect),
                row("Categorie", "›", Act::Categories),
                row("Rinomina", "›", Act::Rename),
                row("Cambia copertina", "da file ›", Act::Cover),
                row("Copertina automatica", "", Act::CoverReset),
                row(if d.hidden.contains(&g.id) { "Mostra di nuovo" } else { "Nascondi" }, "", Act::Hide),
            ];
            if g.source == "manual" {
                out.push(row("Rimuovi dalla libreria", "", Act::Remove));
            }
            out
        }
        Page::Options => {
            let l = d.look;
            vec![
                row("Copertine", data::SIZES[l.size].0, Act::Size),
                row("Formato", data::SHAPES[l.shape].0, Act::Shape),
                row("Titoli sotto le copertine", yes(l.titles), Act::Titles),
                row("Effetto per tutti i giochi", &format!("‹ {} ›", fx::EFFECTS[l.effect].1), Act::Effect),
                row("Nome dello store sulle copertine", data::BADGES[l.badge], Act::Badge),
                row("Sorgenti", "›", Act::Sources),
                row("Sfondo (menu e libreria)", crate::wallpaper::NAMES[l.background], Act::Background),
                row("Immagine di sfondo", "scegli ›", Act::Wallpaper),
                row("Ordine", if d.alpha { "Alfabetico" } else { "Ultimi giocati" }, Act::Sort),
                row("Aggiungi un gioco", "›", Act::Add),
                row("Cerca di nuovo i giochi", "", Act::Refresh),
                row("Chiudi", "", Act::Close),
            ]
        }
        Page::Categories => {
            let mut out: Vec<Row> = d
                .cats
                .iter()
                .enumerate()
                .map(|(i, (name, games))| row(name, if games.contains(&p.game) { "✓" } else { "" }, Act::Category(i)))
                .collect();
            out.push(row("Nuova categoria", "›", Act::NewCategory));
            if d.cats.iter().any(|c| c.1.is_empty()) {
                out.push(row("Elimina le categorie vuote", "", Act::DeleteCategories));
            }
            out
        }
        Page::Sources => scan::SOURCES.iter().enumerate().map(|(i, (id, name))| row(name, yes(!d.off.contains(*id)), Act::Source(i))).collect(),
        Page::Text(_) => vec![row("Conferma", "Invio", Act::Confirm), row("Tastiera a schermo", "", Act::Keyboard)],
    }
}
