//! Icona dell'eseguibile (`assets/goshell.res`).
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=assets/goshell.res");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let res = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default()).join("assets/goshell.res");
    // il linker di Microsoft legge il .res; quello GNU vuole un oggetto
    let arg = if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        res
    } else {
        let obj = PathBuf::from(std::env::var("OUT_DIR").unwrap_or_default()).join("goshell-res.o");
        let done = std::process::Command::new("x86_64-w64-mingw32-windres").args(["-J", "res", "-O", "coff", "-i"]).arg(&res).arg("-o").arg(&obj).status();
        if !done.is_ok_and(|s| s.success()) {
            println!("cargo:warning=windres non disponibile: eseguibile senza icona");
            return;
        }
        obj
    };
    println!("cargo:rustc-link-arg-bins={}", arg.display());
}
