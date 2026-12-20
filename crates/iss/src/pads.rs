//! The controller as the engine reads it: one, always there. What it holds comes from the port (`hold`): scripts now, the player's
//! own devices later.

use host::for_game;
use std::sync::Mutex;

/// The DUALSHOCK 4's buttons, as the engine knows them.
#[allow(dead_code)]
pub mod button {
    pub const L3: u32 = 0x2;
    pub const R3: u32 = 0x4;
    pub const OPTIONS: u32 = 0x8;
    pub const UP: u32 = 0x10;
    pub const RIGHT: u32 = 0x20;
    pub const DOWN: u32 = 0x40;
    pub const LEFT: u32 = 0x80;
    pub const L2: u32 = 0x100;
    pub const R2: u32 = 0x200;
    pub const L1: u32 = 0x400;
    pub const R1: u32 = 0x800;
    pub const TRIANGLE: u32 = 0x1000;
    pub const CIRCLE: u32 = 0x2000;
    pub const CROSS: u32 = 0x4000;
    pub const SQUARE: u32 = 0x8000;
    pub const TOUCHPAD: u32 = 0x10_0000;
}

/// What the player holds.
#[derive(Clone, Copy)]
pub struct Held {
    pub buttons: u32,
    /// Left X, left Y, right X, right Y: -1 to 1, down is 1.
    pub sticks: [f32; 4],
    /// L2 and R2, 0 to 1.
    pub triggers: [f32; 2],
    /// Up to two fingers on the touchpad: its number, where (0 to 1 each way).
    pub fingers: [Option<(u8, f32, f32)>; 2],
    /// How the controller is held (x, y, z, w), how it is pulled (in g), how fast it turns (radians a second).
    pub turned: [f32; 4],
    pub pulled: [f32; 3],
    pub turning: [f32; 3],
}
impl Held {
    pub const NOTHING: Held = Held { buttons: 0, sticks: [0.0; 4], triggers: [0.0; 2], fingers: [None; 2], turned: [0.0, 0.0, 0.0, 1.0], pulled: [0.0, 1.0, 0.0], turning: [0.0; 3] };
}
static HELD: Mutex<Held> = Mutex::new(Held::NOTHING);
#[allow(dead_code)]
pub fn hold(h: Held) {
    *HELD.lock().unwrap() = h;
}

const WIDTH: f32 = 1920.0;
const HEIGHT: f32 = 942.0;

/// The system's description of a controller's state.
#[repr(C)]
struct State {
    buttons: u32,
    sticks: [u8; 4],
    triggers: [u8; 2],
    _a: [u8; 2],
    turned: [f32; 4],
    pulled: [f32; 3],
    turning: [f32; 3],
    fingers: u8,
    _b: [u8; 7],
    finger: [Finger; 2],
    there: u8,
    _c: [u8; 3],
    time: u64,
    _more: [u8; 16],
    /// Goes up each time one is plugged in.
    times: u8,
    _d: [u8; 2],
    _e: [u8; 13],
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Finger {
    x: u16,
    y: u16,
    number: u8,
    _a: [u8; 3],
}
const _: () = assert!(std::mem::offset_of!(State, there) == 0x4c && std::mem::offset_of!(State, times) == 0x68 && size_of::<State>() == 0x78);

/// And of the controller itself.
#[repr(C)]
struct About {
    /// Touchpad: dots a millimetre, size.
    density: f32,
    size: [u16; 2],
    /// How far the sticks' middle may be off.
    dead: [u8; 2],
    /// 0: one that is bound to the console, 1: one over the network.
    how: u8,
    times: u8,
    there: u8,
    _a: [u8; 3],
    kind: i32,
    _b: [u8; 8],
}

// SAFETY, for all of these: the game's own places.
for_game! {
    fn fine() -> i32 {
        0
    }
    fn open() -> i32 {
        1
    }
    fn read(_pad: i32, to: *mut State) -> i32 {
        let h = *HELD.lock().unwrap();
        let stick = |v: f32| ((v.clamp(-1.0, 1.0) * 127.5) + 127.5).round() as u8;
        let trigger = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let mut finger = [Finger { x: 0, y: 0, number: 0, _a: [0; 3] }; 2];
        let mut n = 0;
        for (number, x, y) in h.fingers.into_iter().flatten() {
            finger[n] = Finger { x: (x.clamp(0.0, 1.0) * (WIDTH - 1.0)) as u16, y: (y.clamp(0.0, 1.0) * (HEIGHT - 1.0)) as u16, number, _a: [0; 3] };
            n += 1;
        }
        // (Nothing held is the middle, which is 128 and not 127.5.)
        let sticks = h.sticks.map(|v| if v == 0.0 { 128 } else { stick(v) });
        let s = State {
            buttons: h.buttons,
            sticks,
            triggers: h.triggers.map(trigger),
            _a: [0; 2],
            turned: h.turned,
            pulled: h.pulled,
            turning: h.turning,
            fingers: n as u8,
            _b: [0; 7],
            finger,
            there: 1,
            _c: [0; 3],
            time: clib::time::running().as_micros() as u64,
            _more: [0; 16],
            times: 1,
            _d: [0; 2],
            _e: [0; 13],
        };
        unsafe { to.write(s) };
        0
    }
    fn about(_pad: i32, to: *mut About) -> i32 {
        unsafe { to.write(About { density: 44.86, size: [WIDTH as u16, HEIGHT as u16], dead: [13, 13], how: 0, times: 1, there: 1, _a: [0; 3], kind: 0, _b: [0; 8] }) };
        0
    }
}
crate::system! {
    scePadInit = fine as *const () as usize,
    scePadOpen = open as *const () as usize,
    scePadClose = fine as *const () as usize,
    scePadReadState = read as *const () as usize,
    scePadGetControllerInformation = about as *const () as usize,
    scePadSetVibration = fine as *const () as usize,
    scePadSetLightBar = fine as *const () as usize,
}
