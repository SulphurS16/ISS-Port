//! The table of the program's functions that ours stand in for, and a way to call those that stay.

use std::sync::atomic::AtomicUsize;

/// One of the program's functions and ours.
pub struct Replace {
    /// Offset in the program.
    pub at: u32,
    pub name: &'static str,
    pub ours: usize,
    /// Where the program's own can still be called; None: replaced for good.
    pub own: Option<&'static AtomicUsize>,
}

/// One call in the program's code that goes to a function of ours instead.
pub struct Call {
    /// Offset of the call.
    pub at: u32,
    /// What it calls in the program.
    pub from: u32,
    pub ours: usize,
}

/// A few instructions in the program's code that become a call of a function of ours: the call where they began, the rest of their
/// bytes nothing (`nop`). Ours is reached with every register as those instructions found them and must leave them, and the flags, as
/// those instructions would have. They must lie in a function that calls others: one that calls nothing may keep things just below the
/// top of the stack, where the call puts its return address.
pub struct Swap {
    /// Offset of the first instruction.
    pub at: u32,
    /// How many bytes the instructions take, at least 5; nothing in the program may jump in between.
    pub len: u32,
    /// The SHA-256 of those bytes as the program has them, so that nothing else is written over.
    pub sha256: &'static str,
    pub ours: usize,
}

/// A number in the program's code that is to be another one: how large a table is, where a part of it begins.
pub struct Number {
    /// Offset of its four bytes.
    pub at: u32,
    pub was: u32,
    pub is: u32,
}

/// Functions of the program that ours stand in for: `name: offset, fn(types) -> type, ours;`. Makes `table()`, and for those marked
/// `also`, whose own function ours go on to, `own::<name>()`.
#[macro_export]
macro_rules! ours {
    ($($name:ident $(($also:ident))?: $at:literal, fn($($t:ty),* $(,)?) $(-> $r:ty)?, $ours:path;)*) => {
        #[allow(non_upper_case_globals, dead_code, unused_imports)]
        pub mod own {
            use super::*;
            pub mod at {
                $(pub static $name: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);)*
            }
            $($crate::ours_own!([$($also)?] $name fn($($t),*) $(-> $r)?);)*
        }
        pub fn table() -> Vec<$crate::Replace> {
            vec![$($crate::Replace {
                at: $at,
                name: stringify!($name),
                ours: $ours as $crate::game_fn!(fn($($t),*) $(-> $r)?) as usize,
                own: $crate::ours_place!([$($also)?] $name),
            }),*]
        }
    };
}
#[doc(hidden)]
#[macro_export]
macro_rules! ours_own {
    ([] $($rest:tt)*) => {};
    ([also] $name:ident fn($($t:ty),*) $(-> $r:ty)?) => {
        pub fn $name() -> $crate::game_fn!(fn($($t),*) $(-> $r)?) {
            let a = at::$name.load(std::sync::atomic::Ordering::Relaxed);
            debug_assert!(a != 0, "not loaded yet");
            // SAFETY: the way to the program's own that was made when ours was put in its place.
            unsafe { std::mem::transmute::<usize, $crate::game_fn!(fn($($t),*) $(-> $r)?)>(a) }
        }
    };
}
#[doc(hidden)]
#[macro_export]
macro_rules! ours_place {
    ([] $name:ident) => { None };
    ([also] $name:ident) => { Some(&own::at::$name) };
}

/// Functions of the program that ours call: `name: offset, fn(types) -> type;`. Each becomes `theirs::<name>()`.
#[macro_export]
macro_rules! theirs {
    ($($(#[$m:meta])* $name:ident: $at:literal, fn($($t:ty),* $(,)?) $(-> $r:ty)?;)*) => {
        #[allow(dead_code, unused_imports)]
        pub mod theirs {
            use super::*;
            $($(#[$m])* #[inline]
            pub fn $name() -> $crate::game_fn!(fn($($t),*) $(-> $r)?) {
                debug_assert!($crate::base() != 0, "not loaded yet");
                // SAFETY: a function of the program, with the arguments read from its code.
                unsafe { std::mem::transmute::<usize, $crate::game_fn!(fn($($t),*) $(-> $r)?)>($crate::at($at)) }
            })*
        }
    };
}

/// The type of a function that follows the program's calling convention.
#[cfg(target_arch = "x86_64")]
#[macro_export]
macro_rules! game_fn {
    (fn($($t:ty),*) $(-> $r:ty)?) => { extern "sysv64" fn($($t),*) $(-> $r)? };
}
#[cfg(not(target_arch = "x86_64"))]
#[macro_export]
macro_rules! game_fn {
    (fn($($t:ty),*) $(-> $r:ty)?) => { extern "C" fn($($t),*) $(-> $r)? };
}

/// Defines functions the program calls: ordinary Rust functions with its calling convention.
#[cfg(target_arch = "x86_64")]
#[macro_export]
macro_rules! for_game {
    ($($(#[$m:meta])* $v:vis fn $name:ident($($a:ident: $t:ty),* $(,)?) $(-> $r:ty)? $b:block)*) => {
        $($(#[$m])* #[allow(clippy::not_unsafe_ptr_arg_deref)] $v extern "sysv64" fn $name($($a: $t),*) $(-> $r)? $b)*
    };
}
#[cfg(not(target_arch = "x86_64"))]
#[macro_export]
macro_rules! for_game {
    ($($(#[$m:meta])* $v:vis fn $name:ident($($a:ident: $t:ty),* $(,)?) $(-> $r:ty)? $b:block)*) => {
        $($(#[$m])* #[allow(clippy::not_unsafe_ptr_arg_deref)] $v extern "C" fn $name($($a: $t),*) $(-> $r)? $b)*
    };
}
