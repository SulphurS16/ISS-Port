//! Controllers, through SDL 3: Xbox, DUALSHOCK 4, DualSense and what else it knows, by cable or Bluetooth, connected any time. From any thread.
//! (After the owner's First Light port, `crates/sdl`.)

use crate::error;
use sdl3_sys::everything::*;
use std::ffi::{CStr, c_int};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Xbox,
    Ps4,
    Ps5,
    Other,
}
/// How a controller stands.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stand {
    /// A bit for each button, in SDL's order (A, B, X, Y, Back, Guide, Start, LS, RS, LB, RB, up, down, left, right, Share, four paddles, the touchpad).
    pub buttons: u32,
    /// Left x and y, right x and y (down is more), left and right trigger (0 to 32767).
    pub axes: [i16; 6],
    /// Fingers on its touchpad, from 0 to 1 each way.
    pub fingers: [Option<(f32, f32)>; 2],
    /// Radians a second round its axes; metres a second squared along them.
    pub turning: Option<[f32; 3]>,
    pub pushed: Option<[f32; 3]>,
}
pub const BUTTONS: u32 = 21;

pub struct Pad {
    raw: *mut SDL_Gamepad,
    pub id: u32,
    pub name: String,
    pub kind: Kind,
    sensors: [bool; 2],
}
// SAFETY: SDL locks its controllers itself.
unsafe impl Send for Pad {}
unsafe impl Sync for Pad {}

const SENSORS: [SDL_SensorType; 2] = [SDL_SENSOR_GYRO, SDL_SENSOR_ACCEL];

impl Pad {
    pub fn open(id: u32) -> Result<Pad, String> {
        // SAFETY: closed only when this is dropped (here and below).
        unsafe {
            let raw = SDL_OpenGamepad(SDL_JoystickID(id));
            if raw.is_null() {
                return Err(error("the controller can't be opened"));
            }
            let name = SDL_GetGamepadName(raw);
            let name = if name.is_null() { "a controller".into() } else { CStr::from_ptr(name).to_string_lossy().into_owned() };
            let kind = match SDL_GetGamepadType(raw) {
                SDL_GAMEPAD_TYPE_XBOX360 | SDL_GAMEPAD_TYPE_XBOXONE => Kind::Xbox,
                SDL_GAMEPAD_TYPE_PS4 => Kind::Ps4,
                SDL_GAMEPAD_TYPE_PS5 => Kind::Ps5,
                _ => Kind::Other,
            };
            let sensors = SENSORS.map(|s| SDL_GamepadHasSensor(raw, s) && SDL_SetGamepadSensorEnabled(raw, s, true));
            Ok(Pad { raw, id, name, kind, sensors })
        }
    }
    pub fn stand(&self) -> Stand {
        // SAFETY: open; numbers and places of ours.
        unsafe {
            let buttons = (0..BUTTONS).filter(|b| SDL_GetGamepadButton(self.raw, SDL_GamepadButton(*b as c_int))).fold(0, |a, b| a | 1 << b);
            let axes = std::array::from_fn(|i| SDL_GetGamepadAxis(self.raw, SDL_GamepadAxis(i as c_int)));
            let fingers = std::array::from_fn(|i| {
                let (mut down, mut x, mut y, mut p) = (false, 0.0, 0.0, 0.0);
                (SDL_GetGamepadTouchpadFinger(self.raw, 0, i as c_int, &mut down, &mut x, &mut y, &mut p) && down).then_some((x, y))
            });
            let sensor = |n: usize| {
                let mut v = [0f32; 3];
                (self.sensors[n] && SDL_GetGamepadSensorData(self.raw, SENSORS[n], v.as_mut_ptr(), 3)).then_some(v)
            };
            Stand { buttons, axes, fingers, turning: sensor(0), pushed: sensor(1) }
        }
    }
    /// Shakes it: the large motor and the small one, until told otherwise (at most two seconds).
    pub fn rumble(&self, large: u8, small: u8) {
        // SAFETY: open.
        unsafe { SDL_RumbleGamepad(self.raw, large as u16 * 257, small as u16 * 257, 2000) };
    }
    pub fn light(&self, [r, g, b]: [u8; 3]) {
        // SAFETY: open.
        unsafe { SDL_SetGamepadLED(self.raw, r, g, b) };
    }
}
impl Drop for Pad {
    fn drop(&mut self) {
        // SAFETY: ours, used no more.
        unsafe { SDL_CloseGamepad(self.raw) }
    }
}
/// Asks all controllers how they stand just now.
pub fn read() {
    // SAFETY: from any thread, as SDL says.
    unsafe { SDL_UpdateGamepads() }
}
