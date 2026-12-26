//! The table of the program's functions that ours stand in for, and a way to call those that stay.

use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};

/// One of the program's functions and ours.
pub struct Replace {
    /// Offset in the program.
    pub at: u32,
    pub name: &'static str,
    pub ours: usize,
    /// Where the program's own can still be called, and how many words of what it is given may lie on the stack (`on_the_stack`); None: replaced for good.
    pub own: Option<(&'static AtomicUsize, usize)>,
}
/// How many words of what a function is given lie on the stack at most, by the program's calling convention: `given` are the sizes of all of it, `back` of what it gives back. (Six words go in
/// registers whatever they are; numbers with a point have eight more of their own, which nobody can tell by a size. What is larger than two words lies on the stack, what is given back so
/// large needs a word that says where to.)
pub const fn on_the_stack(given: &[usize], back: usize) -> usize {
    let (mut small, mut large, mut i) = ((back > 16) as usize, 0, 0);
    while i < given.len() {
        let words = given[i].div_ceil(8);
        *(if words > 2 { &mut large } else { &mut small }) += words;
        i += 1;
    }
    large + small.saturating_sub(6)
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
    pub ours: usize,
}

/// A place in the program's code that turns whole ticks of one of its clocks since something began into a number (`vcvtsi2sd` of a register), for seconds or for a share. There
/// the time as it really was comes out, in ticks too: with what the clock had left over in this frame, less what it had left over in the frame that thing began in (nothing,
/// if that was no frame's time). Every other register and the flags stay. Nothing in the program may jump to one of the instructions right behind it (within five bytes).
pub struct Since {
    /// Offset of the instruction.
    pub at: u32,
    /// The clock (or the one of two, the likelier first: the one that has a frame at that tick).
    pub clocks: &'static [&'static Frames],
    /// Counted and switched, for tests.
    pub watched: Option<&'static Watched>,
}
/// How many ticks back what a clock had left over is known: at least 2.8 s.
pub const TICKS: usize = 4096;
/// When a clock's last frames really were. A tick's place is its number's end.
#[repr(C)]
pub struct Frames {
    latest: AtomicI32,
    _none: [i32; 3],
    left: [Left; TICKS],
}
#[repr(C)]
struct Left {
    tick: AtomicI32,
    _none: i32,
    /// In ticks (an f64's bits).
    over: AtomicU64,
}
impl Frames {
    pub const fn new() -> Frames {
        Frames { latest: AtomicI32::new(0), _none: [0; 3], left: [const { Left { tick: AtomicI32::new(-1), _none: 0, over: AtomicU64::new(0) } }; TICKS] }
    }
    /// The clock stands at that tick now, with so much left over (in parts of a tick). Where it stood there the frame before already (a frame shorter than a tick), what was left over then
    /// holds: what began then hasn't moved since.
    pub fn now(&self, tick: i32, over: f64) {
        let l = &self.left[tick as usize % TICKS];
        if l.tick.load(Relaxed) != tick {
            l.over.store(over.to_bits(), Relaxed);
            l.tick.store(tick, Relaxed);
        }
        self.latest.store(tick, Relaxed);
    }
    /// What it has left over now, in parts of a tick.
    pub fn over(&self) -> f64 {
        f64::from_bits(self.left[self.latest.load(Relaxed) as usize % TICKS].over.load(Relaxed))
    }
}
impl Default for Frames {
    fn default() -> Self {
        Self::new()
    }
}
/// Of one such place: whether it goes by the whole time, and how often it was come by.
#[repr(C)]
pub struct Watched {
    pub on: AtomicU32,
    _none: u32,
    pub seen: AtomicU64,
}
impl Watched {
    pub const fn new(on: bool) -> Watched {
        Watched { on: AtomicU32::new(on as u32), _none: 0, seen: AtomicU64::new(0) }
    }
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
                own: $crate::ours_place!([$($also)?] $name [$(::core::mem::size_of::<$t>()),*] $crate::size_back!($($r)?)),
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
    ([] $name:ident $given:tt $back:expr) => { None };
    ([also] $name:ident $given:tt $back:expr) => { Some((&own::at::$name, const { $crate::on_the_stack(&$given, $back) })) };
}
#[doc(hidden)]
#[macro_export]
macro_rules! size_back {
    () => { 0 };
    ($r:ty) => { ::core::mem::size_of::<$r>() };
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
                static WAY: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
                let a = $crate::way(&WAY, $at, const { $crate::on_the_stack(&[$(::core::mem::size_of::<$t>()),*], $crate::size_back!($($r)?)) });
                // SAFETY: a function of the program, with the arguments read from its code.
                unsafe { std::mem::transmute::<usize, $crate::game_fn!(fn($($t),*) $(-> $r)?)>(a) }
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

#[cfg(test)]
mod tests {
    use super::on_the_stack;
    #[test]
    fn what_lies_on_the_stack() {
        assert_eq!(on_the_stack(&[], 0), 0);
        assert_eq!(on_the_stack(&[8, 4, 4, 1, 8, 8], 16), 0);
        // One more, a place for what comes back, something large.
        assert_eq!((on_the_stack(&[8; 7], 0), on_the_stack(&[8; 6], 24), on_the_stack(&[8, 32], 0)), (1, 1, 4));
        assert_eq!(on_the_stack(&[4, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8], 0), 7);
    }
}
