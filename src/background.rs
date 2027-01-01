//! Lavori del processo residente: ventola, luci e tasti dei controller.
use super::*;

/// Dopo un riavvio il firmware può tornare alla sua curva: si riscrive quella scelta,
/// solo se la modalità è già Personal. (non si cambia profilo di nascosto).
pub(super) fn apply_fan() {
    with_app(|a| {
        let profile = a.settings.get("fan").unwrap_or("");
        let Some(curve) = lenovo::chosen_curve(profile, a.settings.get("fan_mine")) else { return };
        if let Some(l) = lenovo::Lenovo::open() {
            if l.mode() == Some(lenovo::CUSTOM) && l.full_fan() != Some(true) {
                l.set_fan_curve(&curve);
            }
        }
    });
}

/// Riapplica le luci scelte in Goshell; non tocca nulla se non sono mai state impostate.
pub(super) fn apply_lights() {
    let mut ok = true;
    let mut config = None;
    with_app(|a| {
        if !lights::managed(&a.settings) {
            return;
        }
        let c = lights::load(&a.settings);
        config = Some(c);
        // a tendina chiusa il dispositivo si apre solo per il tempo necessario
        let temporary = if a.lights.is_none() { lights::Lights::open() } else { None };
        if let Some(l) = a.lights.as_ref().or(temporary.as_ref()) {
            ok = l.apply(&c);
        }
    });
    animate(config.filter(lights::Config::animated));
    if !ok && drawer_hwnd().is_some() {
        with_app(|a| a.say("Il controller non ha accettato le luci"));
    }
}

/// Avvia, aggiorna o ferma l'effetto "I miei".
pub(super) fn animate(config: Option<lights::Config>) {
    let running = ANIM.with(|x| {
        let mut x = x.borrow_mut();
        let Some(config) = config else {
            *x = None;
            return false;
        };
        match x.as_mut() {
            Some(a) => a.config = config,
            None => *x = lights::Lights::open().map(|lights| Anim { lights, config, start: Instant::now() }),
        }
        x.is_some()
    });
    unsafe {
        if running {
            SetTimer(MAIN.get(), TIMER_ANIM, 100, None);
        } else {
            let _ = KillTimer(MAIN.get(), TIMER_ANIM);
        }
    }
}

pub(super) fn animation_frame() {
    let ok = ANIM.with(|x| {
        x.borrow().as_ref().is_none_or(|a| a.lights.frame(&a.config, a.config.cycle(a.start.elapsed().as_secs_f32())))
    });
    // controller scollegato o sospeso: si riapre fra qualche secondo
    if !ok {
        animate(None);
        unsafe {
            SetTimer(MAIN.get(), TIMER_LIGHTS, 3000, None);
        }
    }
}

// ---------- tasti dei controller ----------
/// Evita che HID e XInput, leggendo la stessa pressione, la contino due volte.
pub(super) fn toggle_drawer() {
    if TOGGLED.get().is_some_and(|t| t.elapsed() < Duration::from_millis(450)) {
        return;
    }
    TOGGLED.set(Some(Instant::now()));
    ui_command(role::TOGGLE_MENU);
}

pub(super) fn shortcut(a: keys::Action) {
    use keys::Action as K;
    let chord: &[VIRTUAL_KEY] = match a {
        K::None => return,
        K::Menu => return toggle_drawer(),
        K::Library => return ui_command(role::TOGGLE_LIBRARY),
        K::Thermal => return next_thermal_mode(),
        K::Press(m, k) => return sys::key(m, k, true),
        K::Release(m, k) => return sys::key(m, k, false),
        K::Key(m, k) => {
            sys::key(m, k, true);
            // tenuto un attimo: i giochi leggono la tastiera a fotogrammi
            std::thread::sleep(Duration::from_millis(40));
            return sys::key(m, k, false);
        }
        K::Keyboard => &[VK_LWIN, VK_CONTROL, VIRTUAL_KEY(b'O' as u16)],
        K::Screenshot => &[VK_LWIN, VK_SNAPSHOT],
        K::Capture => &[VK_LWIN, VK_SHIFT, VIRTUAL_KEY(b'S' as u16)],
        K::Tasks => &[VK_CONTROL, VK_SHIFT, VK_ESCAPE],
        K::AltTab => &[VK_MENU, VK_TAB],
        K::Desktop => &[VK_LWIN, VIRTUAL_KEY(b'D' as u16)],
    };
    run(Effect::KeysAfterClose(chord.to_vec()));
}

pub(super) fn next_thermal_mode() {
    let Some(l) = lenovo::Lenovo::open() else {
        balloon("Per cambiare modalità termica serve il Controllo TDP attivo");
        return;
    };
    let next = l.mode().map_or(0, |m| (m + 1) % lenovo::MODES.len());
    if l.set_mode(next) {
        balloon(&format!("Modalità termica: {}", lenovo::MODES[next].0));
    }
}

pub(super) fn pad_keys(old: u32, new: u32) {
    let (mut legion, mut combo) = (true, true);
    let mut actions = vec![];
    with_app(|a| {
        legion = a.settings.flag("legion", true);
        combo = a.settings.flag("combo", true);
        actions = LEGION.with(|k| k.borrow_mut().update(|n| keys::action(&a.settings, n), old, new, legion, combo, Instant::now()));
        // la prova dei tasti si aggiorna mentre si preme
        if a.open && matches!(a.sub, app::Sub::Map) {
            a.refresh();
        }
    });
    // nell'interfaccia i tasti servono solo alla prova: le azioni le fa il residente
    if role::is_ui() {
        return;
    }
    for a in actions {
        shortcut(a);
    }
}
