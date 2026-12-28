//! Avvio automatico da amministratore: un'attività pianificata all'accesso.
//! (La chiave Run non avvia i programmi elevati.) Creata da XML perché i valori
//! predefiniti di `schtasks` non la farebbero partire a batteria.
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

const NO_WINDOW: u32 = 0x0800_0000;

fn schtasks(args: &[&str]) -> bool {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    Command::new(format!(r"{root}\System32\schtasks.exe"))
        .args(args)
        .creation_flags(NO_WINDOW)
        .status()
        .is_ok_and(|s| s.success())
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn xml(exe: &Path, user: &str) -> String {
    let (exe, user) = (escape(&exe.to_string_lossy()), escape(user));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers><LogonTrigger><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="a"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="a"><Exec><Command>{exe}</Command><Arguments>--hidden</Arguments></Exec></Actions>
</Task>
"#
    )
}

pub fn create(name: &str, exe: &Path) -> bool {
    let user = format!("{}\\{}", std::env::var("USERDOMAIN").unwrap_or_default(), std::env::var("USERNAME").unwrap_or_default());
    let file = std::env::temp_dir().join(format!("goshell-task-{}.xml", std::process::id()));
    let bytes: Vec<u8> = std::iter::once(0xFEFFu16).chain(xml(exe, &user).encode_utf16()).flat_map(u16::to_le_bytes).collect();
    if std::fs::write(&file, bytes).is_err() {
        return false;
    }
    let ok = schtasks(&["/create", "/tn", name, "/xml", &file.to_string_lossy(), "/f"]);
    let _ = std::fs::remove_file(file);
    ok
}

pub fn delete(name: &str) -> bool {
    schtasks(&["/delete", "/tn", name, "/f"])
}

#[cfg(test)]
mod tests {
    #[test]
    fn task_is_accepted_by_windows() {
        let exe = std::env::current_exe().unwrap();
        assert!(super::create("GoshellTest", &exe));
        assert!(super::schtasks(&["/query", "/tn", "GoshellTest"]));
        assert!(super::delete("GoshellTest"));
    }
}
