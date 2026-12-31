//! Lettura dei controller XInput.
use crate::app::Nav;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::XboxController::*;

#[derive(Default)]
pub struct Pad {
    prev: u16,
    repeat: Option<Instant>,
    held_since: Option<Instant>,
    retry: [Option<Instant>; 4],
    combo_down: bool,
    wait_release: bool,
}

pub struct Events {
    pub combo: bool,
    pub nav: Vec<Nav>,
}

const LEFT_STICK: i16 = 18000;

impl Pad {
    fn buttons(&mut self) -> u16 {
        let now = Instant::now();
        let mut all = 0u16;
        for i in 0..4 {
            // interrogare slot vuoti costa: si riprova ogni 2 secondi
            if self.retry[i].is_some_and(|t| now < t) {
                continue;
            }
            let mut s = XINPUT_STATE::default();
            if unsafe { XInputGetState(i as u32, &mut s) } != 0 {
                self.retry[i] = Some(now + Duration::from_secs(2));
                continue;
            }
            self.retry[i] = None;
            let g = s.Gamepad;
            all |= g.wButtons.0;
            if g.sThumbLY > LEFT_STICK {
                all |= XINPUT_GAMEPAD_DPAD_UP.0;
            }
            if g.sThumbLY < -LEFT_STICK {
                all |= XINPUT_GAMEPAD_DPAD_DOWN.0;
            }
            if g.sThumbLX > LEFT_STICK {
                all |= XINPUT_GAMEPAD_DPAD_RIGHT.0;
            }
            if g.sThumbLX < -LEFT_STICK {
                all |= XINPUT_GAMEPAD_DPAD_LEFT.0;
            }
        }
        all
    }

    pub fn poll(&mut self, open: bool) -> Events {
        let b = self.buttons();
        let combo_mask = XINPUT_GAMEPAD_BACK.0 | XINPUT_GAMEPAD_START.0;
        let combo = b & combo_mask == combo_mask;
        let mut ev = Events { combo: combo && !self.combo_down, nav: vec![] };
        self.combo_down = combo;
        if combo {
            self.wait_release = true;
        }
        if self.wait_release {
            self.wait_release = b != 0;
            self.prev = b;
            return ev;
        }
        if open {
            let pressed = b & !self.prev;
            let map = [
                (XINPUT_GAMEPAD_DPAD_UP, Nav::Up),
                (XINPUT_GAMEPAD_DPAD_DOWN, Nav::Down),
                (XINPUT_GAMEPAD_DPAD_LEFT, Nav::Left),
                (XINPUT_GAMEPAD_DPAD_RIGHT, Nav::Right),
                (XINPUT_GAMEPAD_A, Nav::Ok),
                (XINPUT_GAMEPAD_B, Nav::Back),
                (XINPUT_GAMEPAD_LEFT_SHOULDER, Nav::PrevTab),
                (XINPUT_GAMEPAD_RIGHT_SHOULDER, Nav::NextTab),
                (XINPUT_GAMEPAD_Y, Nav::Edit),
                (XINPUT_GAMEPAD_X, Nav::Refresh),
                (XINPUT_GAMEPAD_START, Nav::Options),
            ];
            let now = Instant::now();
            for (i, (bit, nav)) in map.iter().enumerate() {
                if pressed & bit.0 != 0 {
                    ev.nav.push(*nav);
                    if i < 4 {
                        self.repeat = Some(now + Duration::from_millis(400));
                        self.held_since = Some(now);
                    }
                } else if i < 4 && b & bit.0 != 0 && self.repeat.is_some_and(|t| now >= t) {
                    ev.nav.push(*nav);
                    // sinistra e destra muovono di 1: dopo un secondo si va più svelti
                    let long = i >= 2 && self.held_since.is_some_and(|t| now - t > Duration::from_millis(1200));
                    self.repeat = Some(now + Duration::from_millis(if long { 35 } else { 120 }));
                }
            }
        }
        self.prev = b;
        ev
    }
}
