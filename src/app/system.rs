//! OptiScaler, Game Bar e permessi.
use super::*;

impl App {
    pub(super) fn optiscaler(&self, v: &mut Vec<Item>) {
        use crate::icons as ic;
        v.push(Item::info("Non usarlo nei giochi online", "Aggiunge file al gioco: gli anti-cheat possono punirlo"));
        let Some(g) = self.opti_games.get(self.opti_game) else {
            v.push(Item::info("Nessun gioco trovato", "Apri una volta la libreria per cercarli"));
            return;
        };
        v.push(Item::new(Id::OptiGame, Kind::Button("›".into()), g.name.clone()).desc("Gioco: premi per cambiare").icon(ic::GAMES));
        match &self.opti_dir {
            Some(d) => v.push(Item::new(Id::OptiFolder, Kind::Button("›".into()), "Cartella del gioco").desc(tail(d)).icon(ic::EDIT)),
            None => v.push(Item::new(Id::OptiFolder, Kind::Button("›".into()), "Scegli l'eseguibile del gioco").desc("Non riesco a trovarlo da solo").icon(ic::EDIT)),
        }
        v.push(Item::header(match &self.opti_installed {
            Some(i) => format!("Installato: {}", i.version),
            None => "Non installato".into(),
        }));
        if self.opti_busy {
            v.push(Item::info("Attendi…", "Scarico e copio OptiScaler"));
            return;
        }
        v.push(Item::new(Id::OptiProxy, Kind::Seg { options: optiscaler::PROXIES.to_vec(), sel: Some(self.opti_proxy) }, "File proxy").icon(ic::SETTINGS));
        if self.opti_dir.is_none() {
            return;
        }
        let label = if self.opti_installed.is_some() { "Aggiorna all'ultima versione" } else { "Installa l'ultima versione" };
        v.push(Item::new(Id::OptiInstall, Kind::Button("›".into()), label).desc("Dalla pagina ufficiale su GitHub").icon(ic::SYNC));
        if self.opti_installed.is_some() {
            v.push(Item::new(Id::OptiRemove, Kind::Button(String::new()), "Rimuovi dal gioco").desc("Rimette i file di prima").icon(ic::CLOSE));
            v.push(Item::info("Regolazioni nel gioco", "Il menu di OptiScaler si apre col tasto Ins"));
        }
    }

    /// Elenco dei giochi (l'ultimo trovato dalla libreria), i più recenti per primi.
    pub(super) fn load_opti(&mut self) {
        let data = Data::load();
        let mut games = library::data::load_cache();
        data.arrange(&mut games);
        games.retain(|g| !data.hidden.contains(&g.id));
        self.opti_games = games;
        let last = self.settings.get("opti").map(str::to_string);
        self.opti_game = self.opti_games.iter().position(|g| Some(&g.id) == last.as_ref()).unwrap_or(0);
        self.opti_state();
    }

    /// Cartella e stato del gioco scelto: si leggono dal disco solo quando cambiano.
    pub fn opti_state(&mut self) {
        let g = self.opti_games.get(self.opti_game);
        self.opti_installed = g.and_then(|g| optiscaler::installed(&g.id));
        self.opti_dir = g.and_then(optiscaler::game_dir);
        if let Some(i) = &self.opti_installed {
            self.opti_proxy = optiscaler::PROXIES.iter().position(|p| *p == i.proxy).unwrap_or(0);
        }
    }

    pub(super) fn toggle_gamebar(&mut self) {
        let off = !sys::gamebar_disabled();
        for (n, (key, name)) in sys::GAMEBAR.iter().enumerate() {
            let backup = format!("gamebar{n}");
            if off {
                let old = sys::reg_dword(HKEY_CURRENT_USER, key, name).map_or("-".into(), |v| v.to_string());
                self.settings.set(&backup, old);
                sys::reg_set_dword(HKEY_CURRENT_USER, key, name, 0);
            } else {
                match self.settings.get(&backup).and_then(|v| v.parse::<u32>().ok()) {
                    Some(v) if v != 0 => {
                        sys::reg_set_dword(HKEY_CURRENT_USER, key, name, v);
                    }
                    _ => sys::reg_delete(HKEY_CURRENT_USER, key, name),
                }
            }
        }
        self.say("Game Bar: effetto dal prossimo accesso a Windows");
    }

    pub(super) fn toggle_admin(&mut self) {
        if !self.settings.flag("admin", false) || !sys::elevated() {
            self.settings.set("admin", 1);
            self.effects.push(Effect::Elevate);
            return;
        }
        // si disattiva: l'avvio automatico torna alla chiave Run
        let auto = sys::autostart(&self.settings);
        self.settings.set("admin", 0);
        if auto && !sys::set_autostart(&mut self.settings, true) {
            self.say("Impossibile aggiornare l'avvio automatico");
        } else {
            self.say("Dal prossimo avvio senza amministratore");
        }
    }
}
