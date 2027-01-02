//! Giroscopio gestito dal firmware: accensione dei sensori, uscita (mouse o levetta),
//! sensibilità, assi e tasto che lo attiva. Comandi ricavati da Legion Space.
use legion_controller::{Controller, SIDES};

// giroscopio: comandi di lettura e scrittura e le loro voci
pub const GET_GYRO: u8 = 0x0D;
const SET_GYRO: u8 = 0x0E;
pub const GYRO_OUTPUT: u8 = 0x02;
pub const GYRO_MAP: u8 = 0x03;
pub const GYRO_MOUSE_MAP: u8 = 0x04;
pub const GYRO_TRIGGER: u8 = 0x05;
/// Quando il giroscopio agisce: (nome, codice del tasto; 0 = sempre).
pub const GYRO_HOLD: [(&str, u8); 5] = [("Sempre", 0x00), ("LT", 0x17), ("RT", 0x19), ("LB", 0x16), ("RB", 0x18)];

/// Come si comporta il giroscopio di un controller.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Output {
    /// Puntatore, mosso dal PC con i dati dei sensori.
    Mouse,
    /// Levette emulate dal firmware.
    LeftStick,
    RightStick,
    /// Nessuna mappatura: sensori accesi e inviati al PC, per i programmi che li leggono.
    Free,
}

impl Output {
    pub const ALL: [Output; 4] = [Output::Mouse, Output::LeftStick, Output::RightStick, Output::Free];
    /// Uscita da chiedere al firmware; il mouse non passa da lì.
    fn target(self) -> usize {
        match self {
            Output::Mouse | Output::Free => 0,
            Output::LeftStick => 1,
            Output::RightStick => 2,
        }
    }
}

/// Stato del giroscopio di un controller, letto dal firmware.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Gyro {
    /// 0 spento, 1 levetta sinistra, 2 levetta destra, 3 mouse: l'ordine di
    /// `GyroAsDevice` in Legion Space (il firmware vuole +1).
    pub target: usize,
    pub sensitivity: u32,
    pub invert_x: bool,
    pub invert_y: bool,
    /// Indice in `GYRO_HOLD`.
    pub hold: usize,
}

/// I 12 byte della mappa come li manda Legion Space: i campi a zero restano com'erano.
fn gyro_map(sensitivity: u32, invert: Option<(bool, bool)>) -> [u8; 12] {
    let mut m = [0, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0, 0, 0xff];
    let s = sensitivity.min(100) as u8;
    (m[3], m[4]) = (s, s);
    if let Some((x, y)) = invert {
        (m[9], m[10]) = (x as u8 + 1, y as u8 + 1);
    }
    m
}

/// Programma nel firmware la levetta scelta, con tasto, sensibilità e assi; `None` o il
/// mouse la liberano, «libero» lascia accesi i sensori. Falso se il controller non ha confermato.
pub fn set_stick(c: &Controller, side: usize, stick: Option<(Output, &crate::Config)>) -> bool {
    match stick.filter(|s| s.0 != Output::Mouse) {
        Some((Output::Free, _)) => c.set_imu(side, true) && c.set_gyro_target(side, 0),
        Some((out, cfg)) => {
            c.set_imu(side, true)
                && c.set_gyro_target(side, out.target())
                && c.set_gyro_hold(side, cfg.hold)
                && c.set_gyro_sensitivity(side, cfg.sensitivity)
                && c.set_gyro_invert(side, cfg.invert_x, cfg.invert_y)
        }
        None => c.set_gyro_target(side, 0),
    }
}

/// I comandi del giroscopio di un controller aperto. `side`: 0 sinistro, 1 destro.
pub trait Firmware {
    /// `side`: 0 sinistro, 1 destro. Vale solo col protocollo nuovo.
    fn gyro(&self, side: usize) -> Option<Gyro>;
    /// Sensori di movimento accesi (`GetGyroEnable` di Legion Space).
    fn imu(&self, side: usize) -> Option<bool>;
    fn set_imu(&self, side: usize, on: bool) -> bool;
    /// `SetGyroSensorDataReport2SpaceEnable`: senza, i sensori non arrivano al PC.
    fn set_imu_report(&self, side: usize, on: bool) -> bool;
    fn set_gyro_target(&self, side: usize, target: usize) -> bool;
    fn set_gyro_hold(&self, side: usize, hold: usize) -> bool;
    fn set_gyro_sensitivity(&self, side: usize, v: u32) -> bool;
    fn set_gyro_invert(&self, side: usize, x: bool, y: bool) -> bool;
}

impl Firmware for Controller {
    /// `side`: 0 sinistro, 1 destro. Vale solo col protocollo nuovo.
    fn gyro(&self, side: usize) -> Option<Gyro> {
        if !self.confirmed {
            return None;
        }
        let get = |sub: u8| self.request_to(SIDES[side], GET_GYRO, sub, &[]);
        let target = *get(GYRO_OUTPUT)?.first()?;
        if !(1..=4).contains(&target) {
            return None;
        }
        let map = get(GYRO_MAP).unwrap_or_default();
        let at = |i: usize| map.get(i).copied().unwrap_or(0);
        // [numero di tasti + 1, codice]
        let trigger = get(GYRO_TRIGGER).unwrap_or_default();
        let code = if trigger.first() == Some(&2) { trigger.get(1).copied().unwrap_or(0) } else { 0 };
        Some(Gyro {
            target: target as usize - 1,
            sensitivity: Some(at(3) as u32).filter(|s| (1..=100).contains(s)).unwrap_or(50),
            invert_x: at(9) == 2,
            invert_y: at(10) == 2,
            hold: GYRO_HOLD.iter().position(|h| h.1 == code).unwrap_or(0),
        })
    }

    /// Sensori di movimento accesi (`GetGyroEnable` di Legion Space).
    fn imu(&self, side: usize) -> Option<bool> {
        if !self.confirmed {
            return None;
        }
        match self.request_to(SIDES[side], 0x03, 0x05, &[])?.first()? {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        }
    }
    fn set_imu(&self, side: usize, on: bool) -> bool {
        self.confirmed && self.request_to(SIDES[side], 0x04, 0x05, &[if on { 1 } else { 2 }]).is_some()
    }

    /// `SetGyroSensorDataReport2SpaceEnable`: senza, i sensori non arrivano al PC.
    fn set_imu_report(&self, side: usize, on: bool) -> bool {
        self.confirmed && self.request_to(SIDES[side], 0x04, 0x03, &[if on { 1 } else { 2 }]).is_some()
    }

    fn set_gyro_target(&self, side: usize, target: usize) -> bool {
        gyro_set(self, side, GYRO_OUTPUT, &[target.min(3) as u8 + 1])
    }

    fn set_gyro_hold(&self, side: usize, hold: usize) -> bool {
        match GYRO_HOLD[hold.min(GYRO_HOLD.len() - 1)].1 {
            0 => gyro_set(self, side, GYRO_TRIGGER, &[1]),
            code => gyro_set(self, side, GYRO_TRIGGER, &[2, code]),
        }
    }

    fn set_gyro_sensitivity(&self, side: usize, v: u32) -> bool {
        gyro_set(self, side, GYRO_MAP, &gyro_map(v.max(1), None))
    }

    fn set_gyro_invert(&self, side: usize, x: bool, y: bool) -> bool {
        gyro_set(self, side, GYRO_MAP, &gyro_map(0, Some((x, y))))
    }
}

fn gyro_set(c: &Controller, side: usize, sub: u8, data: &[u8]) -> bool {
    c.confirmed && c.request_to(SIDES[side], SET_GYRO, sub, data).is_some_and(|d| d.first() == Some(&0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stick_targets_follow_legion_space() {
        assert_eq!(Output::ALL.map(Output::target), [0, 1, 2, 0]);
    }

    #[test]
    fn gyro_map_leaves_other_fields_unchanged() {
        assert_eq!(gyro_map(40, None), [0, 0, 0, 40, 40, 255, 255, 255, 255, 0, 0, 255]);
        assert_eq!(gyro_map(0, Some((true, false))), [0, 0, 0, 0, 0, 255, 255, 255, 255, 2, 1, 255]);
    }
}
