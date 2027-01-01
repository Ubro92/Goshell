//! Scorciatoie salvate in goshell.ini; la logica è nella libreria `legion-mapping`.
use crate::settings::Settings;
pub use legion_mapping::*;

pub fn action(s: &Settings, n: usize) -> Action {
    s.get(SHORTCUTS[n].0).and_then(parse).unwrap_or_else(|| default_action(n))
}
