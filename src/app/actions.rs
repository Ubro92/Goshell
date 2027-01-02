//! Comandi dell'utente: tocco, controller, cursori.
use super::*;

impl App {
    fn record(&mut self, act: record::Act) {
        match record::keys(&self.settings, act) {
            Ok(k) => self.chord(&k),
            Err(why) => self.say(why),
        }
    }

    pub(super) fn set_slider(&mut self, id: Id, v: u32) {
        match id {
            Id::Limit(i) => {
                // si scrive solo se il valore cambia: il trascinamento genera molti eventi
                let ok = self.lenovo.as_ref().is_none_or(|l| l.limit(i) == Some(v) || l.set_limit(i, v));
                if !ok {
                    self.say("Il firmware non ha accettato il limite");
                }
            }
            Id::Brightness => sys::set_brightness(v),
            Id::OvAlpha => self.settings.set("ov_alpha", v),
            Id::FanPoint(i) => {
                let Some(cur) = self.fan else { return };
                let next = lenovo::shape(cur, i, v);
                if next != cur && self.write_fan(&next) {
                    self.settings.set("fan_mine", next.map(|p| p.to_string()).join(","));
                    self.settings.set("fan", "mine");
                }
            }
            Id::Volume => sys::set_volume(v),
            Id::LightBri => self.set_light(|c| c.brightness = v),
            Id::GyroSens => self.change_gyro(self.gyro_side, "_sens", v.max(1)),
            Id::LightSpeed => self.set_light(|c| c.speed = v),
            Id::PadSleep => {
                if self.controls.sleep != Some(v) {
                    if self.lights.as_ref().is_some_and(|l| l.set_sleep(v)) {
                        self.controls.sleep = Some(v);
                    } else {
                        self.say("Il controller non ha accettato il tempo");
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn activate(&mut self, id: Id) {
        match id {
            Id::Mute => sys::set_muted(false, !sys::muted(false).unwrap_or(false)),
            Id::Mic => sys::set_muted(true, !sys::muted(true).unwrap_or(false)),
            Id::Res => self.set_sub(Sub::Res),
            Id::SizeOn(i) => self.toggle_size(i),
            Id::Hz => self.set_sub(Sub::Hz),
            Id::PickRes(w, h) => self.pick_mode(Some((w, h)), None),
            Id::PickHz(hz) => self.pick_mode(None, Some(hz)),
            Id::Keep => {
                if let Sub::Keep { new, .. } = self.sub {
                    sys::apply_mode(new.0, new.1, new.2, true);
                    self.set_sub(Sub::None);
                }
            }
            Id::Revert => self.cancel_keep(),
            Id::Keyboard => self.effects.push(Effect::KeysAfterClose(vec![VK_LWIN, VK_CONTROL, VIRTUAL_KEY(b'O' as u16)])),
            Id::Screenshot => self.effects.push(Effect::KeysAfterClose(vec![VK_LWIN, VK_SNAPSHOT])),
            Id::Desktop => self.effects.push(Effect::KeysAfterClose(vec![VK_LWIN, VIRTUAL_KEY(b'D' as u16)])),
            Id::Tasks => self.effects.push(Effect::KeysAfterClose(vec![VK_LWIN, VK_TAB])),
            Id::Clip => self.chord(&[VK_LWIN, VK_SHIFT, VIRTUAL_KEY(b'S' as u16)]),
            Id::Record => self.record(record::Act::Toggle),
            Id::Wifi => radio::toggle(radio::WIFI),
            Id::Bluetooth => radio::toggle(radio::BLUETOOTH),
            Id::RecordLast => self.record(record::Act::Last),
            Id::RecordShot => self.record(record::Act::Shot),
            Id::RecordFolder => {
                sys::open(&record::folder(&self.settings));
                self.effects.push(Effect::Hide);
            }
            Id::Notifications => self.chord(&[VK_LWIN, VIRTUAL_KEY(b'N' as u16)]),
            Id::Project => self.chord(&[VK_LWIN, VIRTUAL_KEY(b'P' as u16)]),
            Id::CloseApp => self.chord(&[VK_MENU, VK_F4]),
            Id::WinSettings => {
                sys::open("ms-settings:");
                self.effects.push(Effect::Hide);
            }
            Id::Tile(n) => {
                let mut q = self.tiles();
                if let Some(e) = q.get_mut(n) {
                    e.1 = !e.1;
                }
                self.settings.set("tiles", joined(&q, &TILES));
            }
            Id::GyroQuick(n) => self.toggle_gyro(n),
            Id::GyroOn => self.toggle_gyro(self.gyro_side),
            Id::DisplaySettings => {
                sys::open("ms-settings:display");
                self.effects.push(Effect::Hide);
            }
            Id::Autostart => {
                let on = !sys::autostart(&self.settings);
                if !sys::set_autostart(&mut self.settings, on) {
                    self.say("Impossibile modificare l'avvio automatico");
                }
            }
            Id::Combo => {
                let v = !self.settings.flag("combo", true);
                self.settings.set("combo", v as u8);
            }
            Id::GameBar => self.toggle_gamebar(),
            Id::LightOn => self.set_light(|c| c.on = !c.on),
            Id::LightAccent => self.set_light(|c| c.accent = !c.accent),
            Id::Admin => self.toggle_admin(),
            Id::Touchpad => {
                let on = !self.controls.touchpad.unwrap_or(true);
                if self.lights.as_ref().is_some_and(|l| l.set_touchpad(on)) {
                    self.controls.touchpad = Some(on);
                    self.settings.set("touchpad", on as u8);
                } else {
                    self.say("Il controller non ha accettato il comando");
                }
            }
            Id::ChargeLimit => {
                if !self.lenovo.as_ref().is_some_and(|l| l.charge_limit().is_some_and(|on| l.set_charge_limit(!on))) {
                    self.say("Il firmware non ha accettato il limite di ricarica");
                }
            }
            Id::FullFan => {
                if !self.lenovo.as_ref().is_some_and(|l| l.full_fan().is_some_and(|on| l.set_full_fan(!on))) {
                    self.say("Il firmware non ha accettato la ventola");
                }
            }
            Id::FanEdit => self.set_sub(Sub::Fan),
            Id::Library => self.effects.push(Effect::Library),
            Id::TrayFollow => {
                if self.settings.get("tray_color").is_some() {
                    self.settings.remove("tray_color");
                } else {
                    // si parte dal colore scelto per i LED
                    let now = lights::load(&self.settings).color;
                    self.settings.set("tray_color", now);
                }
            }
            Id::Covers => {
                let v = !self.settings.flag("covers", true);
                self.settings.set("covers", v as u8);
            }
            Id::Diag => {
                let ok = std::env::current_exe().is_ok_and(|e| std::fs::write(e.with_file_name("goshell-diag.txt"), lenovo::diagnostics() + &lights::report() + &gyro::report()).is_ok());
                self.say(if ok { "Salvata in goshell-diag.txt" } else { "Impossibile salvare la diagnostica" });
            }
            Id::Update => {
                self.say("Controllo in corso…");
                self.effects.push(Effect::CheckUpdate);
            }
            Id::Quit => self.effects.push(Effect::Quit),
            Id::Background => self.pick_segment(id, (crate::wallpaper::mode(&self.settings) + 1) % crate::wallpaper::NAMES.len()),
            Id::Wallpaper => self.effects.push(Effect::Wallpaper),
            Id::Quick(n) => {
                let mut q = self.quick();
                if let Some(e) = q.get_mut(n) {
                    e.1 = !e.1;
                }
                self.save_quick(&q);
            }
            Id::PowerMode | Id::LenovoMode | Id::Limit(_) | Id::FanProfile | Id::FanPoint(_) | Id::Brightness | Id::Volume | Id::ResQuick | Id::None => {}
            Id::Overlay => {
                let on = !self.settings.flag("ov_on", false);
                self.settings.set("ov_on", on as u8);
            }
            Id::RecSource | Id::OvFull | Id::OvStyle | Id::OvPos | Id::OvAlpha => {}
            Id::TrayStyle | Id::TrayColor | Id::LightFx | Id::LightColor | Id::LightBri | Id::LightSpeed | Id::Vibration | Id::PadSleep => {}
            Id::OptiGame => {
                self.set_sub(Sub::OptiGame);
                self.focus = self.opti_game;
            }
            Id::OptiPick(n) => {
                self.opti_game = n;
                if let Some(g) = self.opti_games.get(n) {
                    self.settings.set("opti", &g.id);
                }
                self.opti_proxy = 0;
                self.opti_state();
                self.set_sub(Sub::None);
            }
            Id::OptiFolder => {
                if let Some(g) = self.opti_games.get(self.opti_game) {
                    self.effects.push(Effect::OptiFolder(g.id.clone()));
                }
            }
            Id::OptiInstall => {
                if let (false, Some(g), Some(d)) = (self.opti_busy, self.opti_games.get(self.opti_game), &self.opti_dir) {
                    self.opti_busy = true;
                    self.effects.push(Effect::OptiInstall(g.id.clone(), d.clone(), optiscaler::PROXIES[self.opti_proxy]));
                }
            }
            Id::OptiRemove => {
                if let Some(g) = self.opti_games.get(self.opti_game) {
                    let message = match optiscaler::remove(&g.id) {
                        Ok(()) => "OptiScaler rimosso".to_string(),
                        Err(e) => format!("Non rimosso: {e}"),
                    };
                    self.opti_state();
                    self.say(message);
                }
            }
            Id::OptiProxy => {}
            Id::SleepSet => self.set_slider(Id::PadSleep, 15),
            Id::LightVivid => self.set_light(|c| c.vivid = !c.vivid),
            Id::GyroInvertX | Id::GyroInvertY | Id::GyroSwap => {
                let c = gyro::load(&self.settings, self.gyro_side);
                let (suffix, now) = match id {
                    Id::GyroInvertX => ("_x", c.invert_x),
                    Id::GyroInvertY => ("_y", c.invert_y),
                    _ => ("_swap", c.swap),
                };
                self.change_gyro(self.gyro_side, suffix, !now as u8);
            }
            Id::GyroSide => self.pick_segment(id, (self.gyro_side + 1) % GYRO_SOURCES.len()),
            Id::GyroTarget | Id::GyroHold | Id::GyroSens => {}
            Id::LightPulse => self.set_light(|c| c.pulse = !c.pulse),
            Id::LightMine => {
                let i = self.mine_cursor;
                self.pick_segment(Id::LightMine, i);
            }
            Id::Map => {
                self.map_at = (0, 0.0);
                self.set_sub(Sub::Map);
            }
            Id::MapPage => self.pick_segment(id, (self.map_page + 1) % MAP_PAGES.len()),
            Id::Short(n) => {
                self.map_at = (self.focus, self.scroll);
                self.set_sub(Sub::Short(n));
            }
            Id::PickPad => {
                if let Sub::Short(s) = self.sub {
                    self.set_sub(Sub::PickPad(s));
                }
            }
            Id::PickKeys => {
                if let Sub::Short(s) = self.sub {
                    self.mods = match keys::action(&self.settings, s) {
                        keys::Action::Key(m, _) => m,
                        _ => 0,
                    };
                    self.set_sub(Sub::PickKeys(s));
                }
            }
            Id::PickFuncs => {
                if let Sub::Short(s) = self.sub {
                    self.set_sub(Sub::PickFuncs(s));
                }
            }
            Id::Mod(n) => self.mods ^= keys::MODS[n].0,
            Id::PickKey(k) => {
                if let Sub::PickKeys(s) = self.sub {
                    self.assign(s, keys::Action::Key(self.mods, k));
                }
            }
            Id::PickShort(n) => {
                if let Sub::Short(s) | Sub::PickFuncs(s) = self.sub {
                    // "Niente" toglie anche l'eventuale tasto del controller
                    self.assign(s, keys::ACTIONS[n].0);
                }
            }
            Id::PickBack(n) => {
                if let Sub::PickPad(s) = self.sub {
                    let b = s - keys::BACKS.start;
                    if self.remap(b, n) {
                        self.settings.set(&format!("back{b}"), n);
                        self.settings.set(keys::SHORTCUTS[s].0, "none");
                        self.to_map();
                    }
                }
            }
            Id::ResetBack => {
                if (0..lights::BACK.len()).all(|b| self.remap(b, 0)) {
                    for (b, n) in keys::BACKS.enumerate() {
                        self.settings.remove(&format!("back{b}"));
                        self.settings.remove(keys::SHORTCUTS[n].0);
                    }
                    self.say("Tasti posteriori azzerati");
                }
            }
            Id::Legion => {
                let v = !self.settings.flag("legion", true);
                self.settings.set("legion", v as u8);
            }
            Id::FwSwap => {
                self.open_lights();
                let on = !self.settings.flag("fwswap", false);
                if self.lights.as_ref().is_some_and(|l| l.swap_legion(on)) {
                    self.settings.set("fwswap", on as u8);
                } else {
                    self.say("Il controller non ha accettato lo scambio");
                }
            }
        }
    }

    /// Muove un cursore: il disegno cambia subito. Luminosità e volume si applicano
    /// mentre si muove; il resto (che interroga firmware e controller) quando ci si ferma.
    pub(super) fn slide(&mut self, row: usize, value: u32) {
        let Some(item) = self.items.get_mut(row) else { return };
        let id = item.id;
        let Kind::Slider { v, .. } = &mut item.kind else { return };
        if *v == value {
            return;
        }
        *v = value;
        if matches!(id, Id::Brightness | Id::Volume) {
            self.set_slider(id, value);
        } else {
            self.pending = Some((id, value));
            self.effects.push(Effect::ApplySoon);
        }
        self.redraw();
    }

    /// Scrive il valore rimasto in sospeso e rilegge lo stato.
    pub fn flush(&mut self) {
        if let Some((id, v)) = self.pending.take() {
            self.set_slider(id, v);
            self.refresh();
        }
    }

    pub(super) fn adjust(&mut self, dir: i32) {
        let Some((row, _)) = self.focused() else { return };
        let Some(item) = self.items.get(row) else { return };
        let id = item.id;
        match &item.kind {
            Kind::Slider { v, min, max, .. } => {
                let v = (*v as i32 + dir).clamp(*min as i32, *max as i32) as u32;
                self.slide(row, v);
            }
            Kind::Seg { options, sel } => {
                let n = options.len() as i32;
                let i = sel.map_or(0, |s| (s as i32 + dir).clamp(0, n - 1)) as usize;
                self.pick_segment(id, i);
            }
            Kind::Mine { colors, cursor, .. } => {
                self.mine_cursor = (*cursor as i32 + dir).clamp(0, colors.len() as i32 - 1) as usize;
            }
            Kind::Swatches { colors, sel } => {
                let i = (*sel as i32 + dir).clamp(0, colors.len() as i32 - 1) as usize;
                self.pick_segment(id, i);
            }
            _ => {
                if let Id::Tile(n) = id {
                    let mut q = self.tiles();
                    let to = n as i32 + dir;
                    if to >= 0 && (to as usize) < q.len() {
                        q.swap(n, to as usize);
                        self.settings.set("tiles", joined(&q, &TILES));
                        // prima ci sono le righe della Home
                        self.focus = QUICK.len() + to as usize;
                        self.follow_focus = true;
                    }
                }
                if let Id::Quick(n) = id {
                    let mut q = self.quick();
                    let to = n as i32 + dir;
                    if to >= 0 && (to as usize) < q.len() {
                        q.swap(n, to as usize);
                        self.save_quick(&q);
                        self.focus = to as usize;
                        self.follow_focus = true;
                    }
                }
            }
        }
    }

    pub(super) fn pick_segment(&mut self, id: Id, i: usize) {
        match id {
            Id::LightFx => self.set_light(|c| c.effect = i),
            Id::ResQuick => {
                if let (Some(&n), Some(m)) = (self.shown_sizes().get(i), sys::current_mode()) {
                    let (w, h, ..) = SIZES[n];
                    // le misure si chiedono nell'orientamento attuale dello schermo
                    let size = if m.dmPelsHeight > m.dmPelsWidth { (h, w) } else { (w, h) };
                    self.pick_mode(Some(size), None);
                }
            }
            Id::LightColor => self.set_light(|c| c.color = i),
            Id::RecSource => self.settings.set("rec_src", i),
            Id::OvFull => self.settings.set("ov_full", (i == 1) as u8),
            Id::OvStyle => self.settings.set("ov_style", i),
            // in basso per la riga, a destra per la colonna
            Id::OvPos => {
                let key = if self.settings.flag("ov_full", false) { "ov_right" } else { "ov_bottom" };
                self.settings.set(key, (i == 1) as u8);
            }
            Id::TrayStyle => self.settings.set("tray_g", (i == 1) as u8),
            Id::TrayColor => self.settings.set("tray_color", i),
            Id::FanProfile => {
                let key = lenovo::PROFILES.get(i).map_or("mine", |p| p.0);
                // «Mia» senza punti salvati parte dalla curva in uso
                if key == "mine" && self.settings.get("fan_mine").and_then(lenovo::parse_curve).is_none() {
                    self.set_sub(Sub::Fan);
                } else if let Some(c) = lenovo::chosen_curve(key, self.settings.get("fan_mine")) {
                    if self.write_fan(&c) {
                        self.settings.set("fan", key);
                    }
                }
            }
            Id::OptiProxy => self.opti_proxy = i,
            Id::GyroSide => {
                self.gyro_side = i;
                self.settings.set("gyro_side", i);
            }
            Id::GyroTarget => self.change_gyro(self.gyro_side, "_out", i),
            Id::GyroHold => self.change_gyro(self.gyro_side, "_hold", i),
            Id::MapPage => self.map_page = i,
            Id::Background => {
                self.settings.set("bg", i);
                if i == crate::wallpaper::IMAGE && crate::wallpaper::file().is_none() {
                    self.effects.push(Effect::Wallpaper);
                }
            }
            Id::LightMine => {
                self.mine_cursor = i;
                // almeno un colore resta sempre scelto
                self.set_light(|c| {
                    if c.mine ^ 1 << i != 0 {
                        c.mine ^= 1 << i;
                    }
                });
            }
            Id::Vibration => {
                if self.lights.as_ref().is_some_and(|l| l.set_vibration(i)) {
                    self.controls.vibration = Some(i);
                    self.settings.set("vibration", i);
                } else {
                    self.say("Il controller non ha accettato la vibrazione");
                }
            }
            Id::PowerMode if !sys::set_power_mode(i) => self.say("Windows non ha accettato la modalità"),
            Id::LenovoMode if !self.lenovo.as_ref().is_some_and(|l| l.set_mode(i)) => self.say("Il firmware non ha accettato la modalità"),
            _ => {}
        }
    }

    pub(super) fn ok(&mut self) {
        let Some((row, k)) = self.focused() else { return };
        let Some(item) = self.items.get(row) else { return };
        match &item.kind {
            Kind::Tiles(t) => {
                if let Some(t) = t.get(k) {
                    self.activate(t.0);
                }
            }
            Kind::Grid(g) => {
                if let Some(c) = g.get(k) {
                    self.activate(c.0);
                }
            }
            Kind::Seg { options, sel } => {
                let (id, i) = (item.id, sel.map_or(0, |s| (s + 1) % options.len()));
                self.pick_segment(id, i);
            }
            Kind::Swatches { colors, sel } => {
                let (id, i) = (item.id, (sel + 1) % colors.len());
                self.pick_segment(id, i);
            }
            _ => self.activate(item.id),
        }
    }

    pub fn nav(&mut self, n: Nav) {
        if !matches!(n, Nav::Left | Nav::Right) {
            self.flush();
        }
        let count = self.layout.focus.len();
        match n {
            Nav::Up | Nav::Down => {
                // nelle griglie si salta di una riga, restando nella colonna
                if let Some((row, k)) = self.focused() {
                    if matches!(self.items.get(row), Some(Item { kind: Kind::Grid(_) | Kind::Tiles(_), .. })) {
                        let down = matches!(n, Nav::Down);
                        let next = if down {
                            self.layout.focus.iter().position(|&(r, _)| r > row)
                        } else {
                            self.layout.focus.iter().rposition(|&(r, _)| r < row)
                        };
                        if let Some(at) = next {
                            let target = self.layout.focus[at].0;
                            let cells: Vec<usize> = (0..count).filter(|&i| self.layout.focus[i].0 == target).collect();
                            self.focus = cells[k.min(cells.len() - 1)];
                            self.follow_focus = true;
                            self.refresh();
                            return;
                        }
                    }
                }
                if count > 0 {
                    let d = if matches!(n, Nav::Up) { count - 1 } else { 1 };
                    self.focus = (self.focus + d) % count;
                    self.follow_focus = true;
                }
            }
            Nav::Left | Nav::Right => {
                let d = if matches!(n, Nav::Left) { -1 } else { 1 };
                if matches!(self.focused().and_then(|(r, _)| self.items.get(r)), Some(Item { kind: Kind::Slider { .. }, .. })) {
                    self.adjust(d);
                    return;
                }
                // nella griglia sinistra/destra spostano il fuoco
                match self.focused().and_then(|(r, _)| self.items.get(r)) {
                    Some(Item { kind: Kind::Tiles(_) | Kind::Grid(_), .. }) => {
                        self.focus = (self.focus as i32 + d).clamp(0, count as i32 - 1) as usize;
                    }
                    _ => self.adjust(d),
                }
            }
            Nav::Ok => self.ok(),
            Nav::Back => match self.sub {
                Sub::None => self.effects.push(Effect::Hide),
                Sub::Keep { .. } => self.cancel_keep(),
                Sub::Short(_) => self.to_map(),
                Sub::PickPad(s) | Sub::PickKeys(s) | Sub::PickFuncs(s) => self.set_sub(Sub::Short(s)),
                _ => self.set_sub(Sub::None),
            },
            Nav::PrevTab => return self.set_tab(self.tab + ui::TABS.len() - 1),
            Nav::NextTab => return self.set_tab(self.tab + 1),
            Nav::Refresh | Nav::Options => {}
            Nav::Edit => {
                if self.tab == 0 {
                    let s = if self.sub == Sub::Customize { Sub::None } else { Sub::Customize };
                    self.cancel_keep();
                    self.set_sub(s);
                }
            }
        }
        self.refresh();
    }

    /// Tocco o clic. `frac` è la posizione sul cursore, se si tocca un cursore.
    pub fn press(&mut self, focus: usize, part: Part, frac: f32) {
        self.focus = focus;
        let Some((row, _)) = self.focused() else { return };
        let Some(item) = self.items.get(row) else { return };
        let id = item.id;
        match part {
            Part::Seg(i) => match id {
                // frecce delle righe riordinabili
                Id::Quick(_) | Id::Tile(_) => self.adjust(if i == 0 { -1 } else { 1 }),
                _ => self.pick_segment(id, i),
            },
            Part::Slider => {
                if let Kind::Slider { min, max, .. } = item.kind {
                    let raw = frac.clamp(0.0, 1.0) * (max - min) as f32;
                    self.slide(row, min + raw.round() as u32);
                }
                // niente rilettura completa: rallenterebbe il trascinamento
                return;
            }
            Part::Body => {
                if !matches!(item.kind, Kind::Slider { .. } | Kind::Seg { .. } | Kind::Swatches { .. } | Kind::Mine { .. }) {
                    self.ok();
                }
            }
        }
        self.refresh();
    }
}
