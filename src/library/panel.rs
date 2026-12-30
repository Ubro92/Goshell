//! I riquadri sopra la libreria: menu del gioco, opzioni, categorie, testo.
use super::data::{self, Data, Look};
use super::fx;
use super::scan::{self, Game};

#[derive(Clone, Copy, PartialEq)]
pub enum Purpose {
    Rename,
    Category,
    Target,
    Args,
    Url,
    Key,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Game,
    Options,
    Categories,
    Sources,
    Edit,
    Online,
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
    Level,
    Flip,
    Fire,
    Smoke,
    Gif,
    Online,
    OnlineUse,
    Key,
    Edit,
    EditTarget,
    EditFile,
    EditArgs,
    AddUrl,
    Backup,
    Restore,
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

/// Regola un'opzione dell'effetto del gioco.
pub fn cycle_opt(d: &mut Data, id: &str, a: Act, step: i32) {
    let o = d.opts.entry(id.into()).or_default();
    let next = |list: &[(&str, &str)], now: &str| {
        let i = list.iter().position(|x| x.0 == now).unwrap_or(0) as i32;
        list[(i + step).rem_euclid(list.len() as i32) as usize].0.to_string()
    };
    match a {
        Act::Level => o.level = (o.level as i32 + 25 * step).clamp(25, 200) as u32,
        Act::Flip => o.flip = !o.flip,
        Act::Fire => o.fire = next(&fx::FIRE, &o.fire),
        Act::Smoke => o.smoke = next(&fx::SMOKE, &o.smoke),
        _ => {}
    }
}

/// La fine di un testo lungo.
fn short(t: &str) -> String {
    let n = t.chars().count();
    if n <= 18 {
        t.into()
    } else {
        format!("…{}", t.chars().skip(n - 17).collect::<String>())
    }
}

pub fn rows(p: &Panel, d: &Data, game: Option<&Game>) -> Vec<Row> {
    let row = |label: &str, value: &str, a: Act| (label.to_string(), value.to_string(), a);
    let yes = |v: bool| if v { "Sì" } else { "No" };
    match p.page {
        Page::Game => {
            let Some(g) = game else { return vec![row("Chiudi", "", Act::Close)] };
            let own = d.effects.get(&g.id).copied();
            let kind = fx::EFFECTS[own.unwrap_or(d.look.effect)].0;
            let pick = |list: &[(&str, &str)], v: &str| format!("‹ {} ›", list.iter().find(|x| x.0 == v).map_or("Personalizzato", |x| x.1));
            let mut out = vec![
                row("Gioca", "", Act::Play),
                row("Preferito", yes(d.favorites.contains(&g.id)), Act::Favorite),
                row("Effetto", &own.map_or("‹ Come tutti ›".into(), |n| format!("‹ {} ›", fx::EFFECTS[n].1)), Act::GameEffect),
            ];
            if !matches!(kind, "none" | "glow") {
                let o = d.opts.get(&g.id).cloned().unwrap_or_default();
                out.push(row("Intensità", &format!("‹ {}% ›", o.level), Act::Level));
                out.push(row("Specchia l'effetto", yes(o.flip), Act::Flip));
                if kind == "embers" {
                    out.push(row("Colore fiamme", &pick(&fx::FIRE, &o.fire), Act::Fire));
                    out.push(row("Colore fumo", &pick(&fx::SMOKE, &o.smoke), Act::Smoke));
                }
            }
            let gif = d.gif(&g.id, d.look.shape).is_some();
            out.extend([
                row("Cerca copertina online", "SteamGridDB ›", Act::Online),
                row("Copertina da file", "›", Act::Cover),
                row("GIF animata", if gif { "Togli" } else { "da file ›" }, Act::Gif),
                row("Copertina automatica", "", Act::CoverReset),
                row("Categorie", "›", Act::Categories),
                row("Rinomina", "›", Act::Rename),
            ]);
            if g.source == "manual" {
                out.push(row("Modifica avvio", "›", Act::Edit));
            }
            out.push(row(if d.hidden.contains(&g.id) { "Mostra di nuovo" } else { "Nascondi" }, "", Act::Hide));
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
                row("Aggiungi da indirizzo", "›", Act::AddUrl),
                row("Chiave SteamGridDB", "›", Act::Key),
                row("Salva backup", "›", Act::Backup),
                row("Ripristina backup", "›", Act::Restore),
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
        Page::Edit => {
            let Some(g) = game else { return vec![row("Chiudi", "", Act::Close)] };
            vec![
                row("Programma o indirizzo", &short(&g.target), Act::EditTarget),
                row("Scegli il programma", "da file ›", Act::EditFile),
                row("Argomenti", &short(&g.args), Act::EditArgs),
            ]
        }
        Page::Online => vec![row("Usa questa copertina", "A", Act::OnlineUse)],
        Page::Text(_) => vec![row("Conferma", "Invio", Act::Confirm), row("Tastiera a schermo", "", Act::Keyboard)],
    }
}
