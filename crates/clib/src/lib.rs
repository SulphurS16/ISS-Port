//! What a PS4 program asks its C library and its kernel for, and every system has: text, numbers, files by the C functions, time,
//! memory, locks, threads. Small native functions of ours; nothing of the console's library runs. What the engine has a layer of
//! its own for is taken over there instead, by the port.
//!
//! Wide characters have 16 bits on the PS4.

// (The functions have the names the program asks for.)
#![allow(non_snake_case)]

pub mod heap;
pub mod math;
pub mod number;
pub mod print;
pub mod run;
pub mod scan;
pub mod stdio;
pub mod text;
pub mod threads;
pub mod time;
pub mod wait;

/// Names and functions for `host::load`.
macro_rules! names {
    ($($name:ident $(= $ours:expr)?),* $(,)?) => {
        pub fn imports() -> Vec<host::Import> {
            vec![$(host::Import { name: stringify!($name), ours: names!(@ $name $($ours)?) }),*]
        }
    };
    (@ $name:ident) => { $name as *const () as usize };
    (@ $name:ident $ours:expr) => { $ours };
}
pub(crate) use names;

/// All of them.
pub fn imports() -> Vec<host::Import> {
    [heap::imports(), math::imports(), number::imports(), print::imports(), run::imports(), scan::imports(), stdio::imports(), text::imports(), threads::imports(), time::imports(), wait::imports()].concat()
}

/// Where what the program prints goes.
static SAY: std::sync::OnceLock<fn(&str)> = std::sync::OnceLock::new();
pub fn say_with(say: fn(&str)) {
    let _ = SAY.set(say);
}
fn say(text: &[u8]) {
    let t = String::from_utf8_lossy(text);
    match SAY.get() {
        Some(f) => f(&t),
        None => eprint!("{t}"),
    }
}

/// The bytes of a text that ends with a zero (none for a null pointer).
///
/// # Safety
/// A text of the program's.
pub unsafe fn bytes<'a>(s: *const u8) -> &'a [u8] {
    if s.is_null() {
        return &[];
    }
    // SAFETY: the caller's word.
    unsafe { std::ffi::CStr::from_ptr(s.cast()) }.to_bytes()
}
/// The same as text of ours.
///
/// # Safety
/// As `bytes`.
pub unsafe fn string(s: *const u8) -> String {
    // SAFETY: the caller's word.
    String::from_utf8_lossy(unsafe { bytes(s) }).into_owned()
}
