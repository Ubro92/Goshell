//! Aggiornamento, istanza unica e permessi.
use super::*;

pub(super) static CHECKING: AtomicBool = AtomicBool::new(false);

pub(super) fn check_update() {
    if CHECKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let main = MAIN.get().0 as isize;
    std::thread::spawn(move || {
        let result = Box::into_raw(Box::new(update::run()));
        unsafe {
            if PostMessageW(HWND(main as *mut c_void), WM_UPDATE, WPARAM(0), LPARAM(result as isize)).is_err() {
                drop(Box::from_raw(result));
            }
        }
    });
}

pub(super) fn update_result(o: update::Outcome) {
    use update::Outcome::*;
    // dopo un'installazione non si controlla di nuovo: si sta per riavviare
    if !matches!(o, Installed(_)) {
        CHECKING.store(false, Ordering::SeqCst);
    }
    let text = match o {
        UpToDate => format!("Sei già alla versione più recente (v{})", update::CURRENT),
        NoRelease => "Nessuna versione pubblicata sul repo".into(),
        Failed(e) => format!("Aggiornamento non riuscito: {e}"),
        Installed(tag) => return restart(&tag),
    };
    let code = if text.starts_with("Sei già") { 0 } else if text.starts_with("Nessuna") { 1 } else { 2 };
    if !role::post(role::ui(), role::WM_UPDSTATUS, code) {
        balloon(&text);
    }
}

pub(super) fn restart(tag: &str) {
    let open = role::ui().is_some();
    // l'interfaccia in corso è della versione vecchia
    role::post(role::ui(), role::WM_UI_CMD, role::EXIT);
    unsafe {
        // il nuovo processo deve poter prendere il posto di questo
        let _ = CloseHandle(MUTEX.replace(HANDLE::default()));
    }
    // dopo la rinomina si riusa il nome originale
    let child = std::env::current_exe().ok().map(|p| p.with_extension("exe")).and_then(|p| {
        std::process::Command::new(p).arg("--updated").arg(if open { "--show" } else { "--hidden" }).spawn().ok()
    });
    match child {
        Some(c) => {
            unsafe {
                let _ = AllowSetForegroundWindow(c.id());
            }
            run(Effect::Quit);
        }
        None => balloon(&format!("Aggiornato a {tag}: riavvia Goshell")),
    }
}

/// Parametri che permettono alla nuova istanza di aspettare l'uscita di questa.
pub(super) const HANDOVER: &str = "--updated";

pub(super) fn acquire_mutex() -> bool {
    unsafe {
        let Ok(m) = CreateMutexW(None, true, w!("Local\\Goshell")) else { return false };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(m);
            return false;
        }
        MUTEX.set(m);
        true
    }
}

/// Avvia una copia elevata di questo programma (compare la richiesta di Windows).
pub(super) fn run_as_admin(args: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    unsafe {
        let r = ShellExecuteW(HWND::default(), w!("runas"), &HSTRING::from(exe.as_os_str()), &HSTRING::from(args), PCWSTR::null(), SW_SHOWNORMAL);
        r.0 as usize > 32
    }
}

pub(super) fn elevate() {
    role::post(role::ui(), role::WM_UI_CMD, role::EXIT);
    unsafe {
        let _ = CloseHandle(MUTEX.replace(HANDLE::default()));
    }
    if run_as_admin(&format!("{HANDOVER} --show")) {
        run(Effect::Quit);
    } else {
        acquire_mutex();
        with_app(|a| a.settings.set("admin", 0));
        balloon("Permesso negato: TDP non attivato");
    }
}
