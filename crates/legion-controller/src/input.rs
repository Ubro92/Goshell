//! Rapporti di ingresso dei controller: tasti Legion L/R, tasti posteriori, grilletti e cariche.
//! Disposizione dei byte da Handheld Daemon (`legion_go/tablet/const.py`).

pub const LEGION_L: u32 = 1 << 0;
pub const LEGION_R: u32 = 1 << 1;
pub const VIEW: u32 = 1 << 2;
pub const MENU: u32 = 1 << 3;
pub const A: u32 = 1 << 4;
pub const B: u32 = 1 << 5;
pub const X: u32 = 1 << 6;
pub const Y: u32 = 1 << 7;
pub const LB: u32 = 1 << 8;
pub const RB: u32 = 1 << 9;
/// Tasti posteriori: cinque bit, nell'ordine in cui compaiono nel rapporto.
pub const BACK1: u32 = 1 << 10;

pub const NAMES: [(u32, &str); 15] = [
    (LEGION_L, "Legion L"), (LEGION_R, "Legion R"), (VIEW, "Vista"), (MENU, "Menu"),
    (A, "A"), (B, "B"), (X, "X"), (Y, "Y"), (LB, "LB"), (RB, "RB"),
    (BACK1, "Y1"), (BACK1 << 1, "Y2"), (BACK1 << 2, "Y3"), (BACK1 << 3, "M2"), (BACK1 << 4, "M3"),
];

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Report {
    pub buttons: u32,
    pub left: Option<u8>,
    pub right: Option<u8>,
}

/// `None` se non è un rapporto di ingresso dei controller.
pub fn parse(r: &[u8]) -> Option<Report> {
    if r.len() < 24 || r[2] != 0x74 {
        return None;
    }
    const MAP: [(usize, u8, u32); 15] = [
        (18, 0x80, LEGION_L), (18, 0x40, LEGION_R), (20, 0x02, VIEW), (20, 0x01, MENU),
        (19, 0x80, A), (19, 0x40, B), (19, 0x20, X), (19, 0x10, Y), (19, 0x08, LB), (19, 0x02, RB),
        (20, 0x80, BACK1), (20, 0x40, BACK1 << 1), (20, 0x20, BACK1 << 2), (20, 0x04, BACK1 << 3), (20, 0x08, BACK1 << 4),
    ];
    let buttons = MAP.iter().filter(|m| r[m.0] & m.1 != 0).fold(0, |a, m| a | m.2);
    let charge = |v: u8| (1..=100).contains(&v).then_some(v);
    Some(Report { buttons, left: charge(r[5]), right: charge(r[7]) })
}

/// (LT, RT) da 0 a 255, da un rapporto già riconosciuto da `parse`.
pub fn triggers(r: &[u8]) -> (u8, u8) {
    (r[23], r[22])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_buttons_and_charge() {
        let mut r = [0u8; 64];
        r[2] = 0x74;
        r[5] = 80;
        r[7] = 255;
        r[18] = 0x80;
        r[20] = 0x80 | 0x02;
        assert_eq!(parse(&r), Some(Report { buttons: LEGION_L | VIEW | BACK1, left: Some(80), right: None }));
        r[2] = 0x0f;
        assert_eq!(parse(&r), None);
    }
}
