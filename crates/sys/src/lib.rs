//! What differs between systems, and nothing else: memory, threads, the word a game's thread finds its data through, and a report
//! when the program faults. One part per system with the same functions in each, so that a new system needs only its part. No other
//! crate of the port asks which system it runs on (windows, controllers and sound devices are SDL's).

#[cfg(unix)]
#[path = "unix.rs"]
mod own;
#[cfg(windows)]
#[path = "windows.rs"]
mod own;

pub mod card;
pub mod cores;
pub mod pieces;
#[cfg(windows)]
pub mod sound;
pub mod web;
pub mod spans;

/// What may be done with memory.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Access {
    None,
    Read,
    Write,
    Run,
}

/// Memory in pieces of `PAGE`: address space is taken first, and filled where it is used.
pub mod memory {
    use super::{Access, own};

    /// All places and sizes here are multiples of this (the largest of the systems' own: Apple's).
    pub const PAGE: usize = 0x4000;
    pub const fn pages(size: usize) -> usize {
        (size + PAGE - 1) & !(PAGE - 1)
    }
    /// Address space with nothing in it: exactly there, or anywhere for 0. None: something lies there already.
    pub fn take(at: usize, size: usize) -> Option<usize> {
        own::take(at, pages(size))
    }
    /// The same within the 4 GiB from `window` on: at their beginning, or wherever else in them there is room. The system puts a program's stacks and libraries at places chosen by chance, so whoever
    /// wants one place and no other goes without it once in some thousand starts. (Seen 2026-12-30: what the game writes for each frame had no place of its own then, the card read all of it over the
    /// bus, and the game ran at 14 frames a second until it was started again.)
    pub fn take_within(window: usize, size: usize) -> Option<usize> {
        const STEP: usize = 256 << 20;
        (0..(4 << 30) / STEP).map(|i| window + i * STEP).filter(|at| at + size <= window + (4 << 30)).find_map(|at| take(at, size))
    }
    /// Puts memory into address space taken before: zeroes, and only as much of it as is touched costs anything.
    pub fn fill(at: usize, size: usize, access: Access) -> bool {
        own::fill(at, pages(size), access)
    }
    pub fn set_access(at: usize, size: usize, access: Access) -> bool {
        own::set_access(at, pages(size), access)
    }
    /// What stands there isn't needed any more: whole pages give their memory back to the PC, but stay, and can be read (whatever then) and written.
    pub fn forget(at: usize, size: usize) {
        own::forget(at, size)
    }
    /// Gives the memory back; the address space stays taken.
    pub fn empty(at: usize, size: usize) -> bool {
        own::empty(at, pages(size))
    }
    /// Whether this system promises memory for all that may be touched, used or not, and refuses more than it has. (Elsewhere only what is touched counts.)
    pub const PROMISES: bool = cfg!(windows);
    /// A net under address space that has memory in parts: where something is touched that has none, it gets some and goes on; `caught` counts it. (Not to be
    /// relied on: what a function keeps below its stack pointer, as the PS4's may, can be lost there.) False: there is none here.
    pub fn net(from: usize, to: usize) -> bool {
        own::net(from, to)
    }
    /// How often something fell into it so far, and the first times: what was touched, by code where, called from where (if that code keeps nothing on its stack).
    pub fn caught() -> (u64, Vec<[u64; 3]>) {
        own::caught()
    }
    /// Gives back all that `take` took there.
    pub fn give_back(at: usize, size: usize) -> bool {
        own::give_back(at, pages(size))
    }
    /// For tests: the same as `take` and `fill` in one, and from then on the system notes which pages the processor writes to.
    pub fn take_noted(at: usize, size: usize) -> Option<usize> {
        own::take_noted(at, pages(size))
    }
    /// The pages (4 KB) of such memory written to since it was asked last. Empty: none, or not possible here.
    pub fn written(at: usize, size: usize) -> Vec<usize> {
        own::written(at, pages(size))
    }
    /// Copies what lies there, if all of it may be read: false, not a fault, if not.
    pub fn peek(at: usize, to: &mut [u8]) -> bool {
        own::peek(at, to)
    }
    /// All of this process's memory that is there and may be read and written as ordinary memory (not write-combined, not
    /// uncached), as it is now: where, how long. For looking through the game's memory in tests.
    pub fn writable() -> Vec<(usize, usize)> {
        own::writable()
    }
    /// To be called after code was written, before it runs.
    pub fn code_written(at: usize, size: usize) {
        own::code_written(at, size)
    }
    /// How much memory the PC has (0: not known).
    pub fn installed() -> u64 {
        own::installed()
    }
    /// How much memory this program has been promised, and how much of it is in RAM (bytes). None: the system doesn't say.
    pub fn of_this_program() -> Option<(u64, u64)> {
        own::memory_of_this_program()
    }
}

pub mod file {
    /// Reads from a place in a file, whoever else reads from it; how much came (nothing: its end).
    pub fn read_at(f: &std::fs::File, to: &mut [u8], at: u64) -> std::io::Result<usize> {
        #[cfg(unix)]
        return std::os::unix::fs::FileExt::read_at(f, to, at);
        #[cfg(windows)]
        // (Windows tells the end by an error when nothing is left.)
        return match std::os::windows::fs::FileExt::seek_read(f, to, at) {
            Err(e) if e.raw_os_error() == Some(38) => Ok(0),
            r => r,
        };
    }
}

/// Libraries that lie beside the program, loaded when they are needed and never let go.
pub mod library {
    use super::own;
    use std::path::Path;

    pub struct Library(pub(crate) usize);
    pub fn open(file: &Path) -> Result<Library, String> {
        own::open_library(file).map(Library)
    }
    impl Library {
        /// The address of something of its.
        pub fn get(&self, name: &str) -> Option<usize> {
            let name = std::ffi::CString::new(name).ok()?;
            own::in_library(self.0, &name)
        }
    }
}

pub mod thread {
    use super::own;

    /// Whose turn it is when there are more threads than processors.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum Rank {
        /// Work that can wait.
        Behind,
        Same,
        /// Others wait for it.
        First,
        /// Must never be late, and needs little (sound).
        OnTime,
    }
    /// Starts a thread whose whole stack can be used at once: a game's code goes down its stack without asking.
    pub fn start(name: &str, stack: usize, run: Box<dyn FnOnce() + Send>) -> std::io::Result<()> {
        own::start(name, stack, run)
    }
    /// Numbers too small for the usual form (below 1e-38) count as zero, going in and coming out, and the old number unit calculates
    /// with all its 64 bits: the state in which the PS4 starts every thread. Windows and Linux start them without the first.
    pub fn calculate_as_the_ps4() {
        #[cfg(target_arch = "x86_64")]
        // SAFETY: this thread's own state, every exception masked as before.
        unsafe {
            let (mode, old): (u32, u16) = (0x9FC0, 0x037F);
            std::arch::asm!("ldmxcsr [{0}]", "fldcw [{1}]", in(reg) &mode, in(reg) &old, options(nostack));
        }
    }
    pub fn set_rank(rank: Rank) {
        own::set_rank(rank)
    }

    /// Behind everything else for good, and what it reads waits for whatever others want from the disk, where the system has that.
    pub fn stand_back() {
        own::stand_back()
    }

    /// Where the calling thread's stack lies: its lowest and its highest address.
    pub fn stack() -> (usize, usize) {
        own::stack()
    }

    /// The calling thread's word: a game's code reads it with one instruction, `mov <register>, gs:[word_place()]`, where its own
    /// system has the thread's data. None: this processor has no such way (Apple's).
    pub fn word_place() -> Option<u32> {
        own::word_place()
    }
    pub fn set_word(v: usize) {
        own::set_word(v)
    }
    pub fn word() -> usize {
        own::word()
    }
}

/// For tests: where the threads of this program are, looked at again and again.
pub mod sample {
    use super::own;
    use std::time::Duration;

    /// One way through the code a thread was found at: its name, whether it was running (else it waited), the places from the
    /// innermost out, and how often.
    pub struct Found {
        pub thread: String,
        pub running: bool,
        pub places: Vec<u64>,
        pub times: u32,
    }
    /// `always`: threads looked at while they wait too ("*": all of them); all others only where they ran since the last look. `code`: where a game's code
    /// lies, whose functions keep their frames in the old way. How many looks there were, and what they found (nothing: not possible here).
    pub fn run(long: Duration, every: Duration, always: &[&str], code: (u64, u64)) -> (u32, Vec<Found>) {
        own::sample(long, every, always, code)
    }
    /// Where a thread was found at one look: so long after its frame began.
    pub struct Look {
        pub at: Duration,
        pub thread: std::sync::Arc<str>,
        pub running: bool,
        pub places: Vec<u64>,
    }
    /// A frame that took long: its number, when it began (from the first look on), how long it took, how much of that its first thread was at work, what its threads were found at.
    pub struct Frame {
        pub number: u64,
        pub began: Duration,
        pub took: Duration,
        pub ran: Duration,
        pub looks: Vec<Look>,
    }
    /// The same for the threads of those names alone, waiting or not, looked at so often that single frames can be told apart; `frame` says which one it is now. Only frames in which the
    /// first of them was at work as long as `over` are kept (a PC that others keep busy makes every frame long). (It keeps one processor busy, and holds each of those threads up for some microseconds a look.)
    pub fn frames(long: Duration, every: Duration, over: Duration, names: &[&str], code: (u64, u64), frame: &dyn Fn() -> u64) -> Vec<Frame> {
        own::sample_frames(long, every, over, names, code, frame)
    }
    /// The module and function a place lies in, as far as the system knows it.
    pub fn called(at: u64) -> Option<String> {
        own::called(at)
    }
}

/// Faults aren't a way of working here: they are told, and then the program ends.
pub mod fault {
    use super::own;
    use std::sync::OnceLock;

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum Kind {
        Reading(u64),
        Writing(u64),
        Running(u64),
        Instruction,
        Breakpoint,
        Division,
        Stack,
        Other(u32),
    }
    #[derive(Clone, Copy, Debug)]
    pub struct Fault {
        pub kind: Kind,
        /// Where the code was.
        pub at: u64,
        /// rax, rcx, rdx, rbx, rsp, rbp, rsi, rdi, r8 to r15 (zeroes on other processors).
        pub registers: [u64; 16],
    }
    pub(crate) static TELL: OnceLock<fn(&Fault)> = OnceLock::new();
    pub(crate) static CODE: OnceLock<(u64, u64)> = OnceLock::new();

    /// Where a thread goes on that faulted in somebody else's library, by the fault's code and place: its stack pointer and the address. None: the program ends.
    pub type WayBack = fn(u32, u64) -> Option<(u64, u64)>;
    pub(crate) static BACK: OnceLock<WayBack> = OnceLock::new();
    /// Before the program ends by a fault nobody handled, `back` is asked whether that thread has somewhere to go on (a driver that crashed while it compiled something).
    pub fn sent_back(back: WayBack) {
        _ = BACK.set(back);
    }

    /// Calls `tell` on the thread that faulted, once, before the program ends.
    pub fn tell(tell: fn(&Fault)) {
        if TELL.set(tell).is_ok() {
            own::watch_faults();
        }
    }
    /// For tests: from now on `tell` hears of every write to the eight bytes at an address, made by any thread there is now, right after
    /// it and with the place behind the writing instruction, until it says false. The processor itself watches. False: not possible here.
    /// (What the writing function keeps below its stack pointer may be lost: nothing for a player's run.)
    pub fn watch_writes(at: usize, tell: fn(&Fault) -> bool) -> bool {
        own::watch_writes(at, tell)
    }
    /// As `watch_writes`, but reads are told too (as `Kind::Writing`, the processor doesn't say which).
    pub fn watch_access(at: usize, tell: fn(&Fault) -> bool) -> bool {
        own::watch_access(at, tell)
    }
    /// The game's code, from where to where: faults in it are told at once. (Elsewhere a library may have its own way with them.) The system also learns how to follow the stack through it, so
    /// that a fault nobody handles in a library it called is told as well.
    pub fn code(from: u64, to: u64) {
        if CODE.set((from, to)).is_ok() {
            own::follow_through(from as usize, to as usize);
        }
    }
}

/// Files of the system's fonts that have the letters of a language of the East, which font in it, the best first. (`language`: japanese, korean, chinese as in Taiwan, chinese_s as on the
/// mainland. After the owner's Bloodborne port, `crates/launcher/src/words.rs`.)
pub fn fonts_of_the_east(language: &str, bold: bool) -> Vec<(std::path::PathBuf, u32)> {
    let pick = |plain: &'static str, strong: &'static str| if bold { strong } else { plain };
    if cfg!(windows) {
        let folder = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or("C:/Windows".into())).join("Fonts");
        let own = match language {
            "japanese" => pick("YuGothM.ttc", "YuGothB.ttc"),
            "korean" => pick("malgun.ttf", "malgunbd.ttf"),
            "chinese" => pick("msjh.ttc", "msjhbd.ttc"),
            _ => pick("msyh.ttc", "msyhbd.ttc"),
        };
        return [own, "msyh.ttc", "YuGothM.ttc", "msgothic.ttc", "malgun.ttf"].iter().map(|f| (folder.join(f), 0)).collect();
    }
    if cfg!(target_os = "macos") {
        let own = match language {
            "japanese" => pick("ヒラギノ角ゴシック W3.ttc", "ヒラギノ角ゴシック W6.ttc"),
            "korean" => "AppleSDGothicNeo.ttc",
            _ => "PingFang.ttc",
        };
        return [own, "STHeiti Light.ttc", "Hiragino Sans GB.ttc"].iter().map(|f| (std::path::Path::new("/System/Library/Fonts").join(f), 0)).collect();
    }
    // (One file has all four, a font each.)
    let which = ["japanese", "korean", "chinese_s", "chinese"].iter().position(|l| *l == language).unwrap_or(0) as u32;
    let name = pick("NotoSansCJK-Regular.ttc", "NotoSansCJK-Bold.ttc");
    ["opentype/noto", "noto-cjk", "google-noto-cjk", "google-noto-sans-cjk-fonts", "noto"].iter().map(|d| (std::path::Path::new("/usr/share/fonts").join(d).join(name), which)).collect()
}

/// A moment (seconds since 1970) as clocks here show it: year, month, day, hour, minute.
pub fn local_time(seconds: i64) -> [i32; 5] {
    own::local_time(seconds)
}

/// The library or program a place in memory belongs to, by its file's name alone, and how far behind its beginning the place is.
pub fn module(at: usize) -> Option<(String, usize)> {
    own::module(at)
}

/// How long the processor's cores have worked for this program, all together. None: the system doesn't say.
pub fn worked() -> Option<std::time::Duration> {
    own::worked()
}

/// The same for every program together: what others had of the processor meanwhile is that less `worked`. (From the owner's First Light port, `crates/sys/src/cores.rs`.)
pub fn worked_by_all() -> Option<std::time::Duration> {
    own::worked_by_all()
}

/// Ends the program at once, whatever its threads are doing: a game's go on until the last moment, and what they use must not be
/// taken away from under them. (Nothing is tidied up: files that matter have to be written before.)
pub fn leave(code: i32) -> ! {
    own::leave(code)
}

/// The system's steady clock, as it is known to others too (a graphics card's time can be related to it), and the clock on the wall.
pub mod time {
    use super::own;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Clock {
        PerformanceCounter,
        MonotonicRaw,
    }
    /// Its ticks now; `per_second` of them make a second.
    pub fn ticks() -> u64 {
        own::ticks()
    }
    pub fn per_second() -> u64 {
        own::per_second()
    }
    pub fn clock() -> Clock {
        own::clock()
    }
    /// Whoever waits in this program is woken as exactly as the system can, whatever it waits for and whether or not its window is covered. False: the system won't.
    ///
    /// Windows wakes by a beat of 15.6 ms unless a program asks for more, and Windows 11 forgets that wish while the window is covered. The port's own waits don't go by it (`sleep_until`), others' in it
    /// do: **NVIDIA's driver, which holds each frame with Reflex**. As soon as the card had a little more to do than fits between two pictures it held a frame for one beat, and the game fell from any rate
    /// to 64 pictures a second (issue 2: 144 to 63 with an RTX 5080 wherever there was smoke; found 2026-12-31).
    pub fn exact() -> bool {
        own::exact()
    }
    /// Seconds of a processor's time the calling thread has had so far, whatever else ran meanwhile. (From one of these to the next; None: not to be had here.)
    pub fn of_this_thread() -> Option<f64> {
        own::of_this_thread()
    }
    /// Sleeps until then, to a few microseconds. (The system's own sleep is good to half a millisecond or so: the rest is waited for awake.)
    pub fn sleep_until(then: std::time::Instant) {
        use std::time::{Duration, Instant};
        loop {
            let left = then.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            if left > Duration::from_micros(1500) {
                std::thread::sleep(left - Duration::from_micros(1000));
            } else {
                std::thread::yield_now();
            }
        }
    }
    /// A moment by the clock on the player's wall: year, month, day, hour, minute.
    pub fn on_the_wall(t: std::time::SystemTime) -> Option<[u32; 5]> {
        let s = t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
        Some(super::local_time(i64::try_from(s).ok()?).map(|n| n.max(0) as u32))
    }
}

/// Shortcuts to a program, where the player's system has places for them.
pub mod shortcut {
    use super::own;
    use std::path::{Path, PathBuf};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Where {
        Desktop,
        /// The system's menu of programs.
        Menu,
    }
    /// The folder shortcuts lie in; None: this system has no such place.
    pub fn folder(w: Where) -> Option<PathBuf> {
        own::shortcuts(w)
    }
    /// How a shortcut's file is called.
    pub fn file(name: &str) -> String {
        format!("{name}.{}", if cfg!(windows) { "lnk" } else { "desktop" })
    }
    /// Makes one, or makes it anew. (`icon`: a picture's file, for systems that don't take the program's own.)
    pub fn make(at: &Path, name: &str, program: &Path, icon: Option<&Path>) -> Result<(), String> {
        if let Some(d) = at.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        own::shortcut(at, name, program, icon)
    }
}

/// This PC in a line, for a log: processor, memory, system. Nothing that says whose it is.
pub fn about() -> String {
    let threads = std::thread::available_parallelism().map_or(0, |n| n.get());
    format!("{}, {threads} threads, {:.0} GB of memory, {}", processor(), memory::installed() as f64 / (1u64 << 30) as f64, own::system())
}
/// What the processor's maker calls it.
fn processor() -> String {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::__cpuid;
        if __cpuid(0x8000_0000).eax >= 0x8000_0004 {
            let b: Vec<u8> = (0x8000_0002..=0x8000_0004u32).flat_map(|n| { let r = __cpuid(n); [r.eax, r.ebx, r.ecx, r.edx].into_iter().flat_map(u32::to_le_bytes) }).collect();
            return String::from_utf8_lossy(&b).trim_matches(['\0', ' ']).split_whitespace().collect::<Vec<_>>().join(" ");
        }
    }
    std::env::consts::ARCH.into()
}
/// Instructions that code made for the PS4's processor uses and this one doesn't have (none on other kinds of processor, where such code is translated).
pub fn lacks() -> Vec<&'static str> {
    #[cfg(target_arch = "x86_64")]
    return [
        ("AVX", is_x86_feature_detected!("avx")),
        ("F16C", is_x86_feature_detected!("f16c")),
        ("BMI1", is_x86_feature_detected!("bmi1")),
        ("LZCNT", is_x86_feature_detected!("lzcnt")),
        ("POPCNT", is_x86_feature_detected!("popcnt")),
        ("MOVBE", is_x86_feature_detected!("movbe")),
        ("AES", is_x86_feature_detected!("aes")),
    ]
    .into_iter()
    .filter(|x| !x.1)
    .map(|x| x.0)
    .collect();
    #[cfg(not(target_arch = "x86_64"))]
    Vec::new()
}
/// For a program that has no console of its own and is asked something from one: answers appear there. (Where they already go somewhere they stay.)
pub fn console() {
    own::console()
}

/// Puts a window behind all others, without taking the keyboard from any. (`handle`: what the system calls it. Only Windows has a way;
/// elsewhere such a window stays where it is.)
pub fn window_behind(handle: usize) {
    #[cfg(windows)]
    own::window_behind(handle);
    #[cfg(unix)]
    let _ = handle;
}

/// Lets another program put its window in front: one this program started while its own window was. (Windows alone asks for that; without it the new window comes up behind.)
pub fn let_in_front(process: u32) {
    #[cfg(windows)]
    own::let_in_front(process);
    #[cfg(unix)]
    let _ = process;
}

/// A window's frame as light as what is in it, whatever the player's own colours for windows are. (Windows; elsewhere the frame is the system's.)
pub fn light_frame(handle: usize) {
    #[cfg(windows)]
    own::light_frame(handle);
    #[cfg(unix)]
    let _ = handle;
}

/// Whether a program with this number runs just now.
pub fn runs(process: u32) -> bool {
    own::runs(process)
}

/// The newest entries of one of Windows' lists of events that a question of its own kind fits, `most` of them, as they are written (XML).
#[cfg(windows)]
pub fn events(list: &str, which: &str, most: usize) -> Vec<String> {
    own::events(list, which, most)
}

/// A program of ours that is to run without a console window of its own.
pub fn quiet(c: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    let _ = c;
}

/// Words as the system itself writes them in its dialogs: its font, with the player's own settings for text. Only Windows has a way that needs no window's toolkit.
pub struct Words(own::Words);
impl Words {
    pub fn new() -> Option<Words> {
        own::Words::new().map(Words)
    }
    /// How wide a line is in pixels, `k` of them for a ninety-sixth of an inch. `bold`: the words that matter most, a little larger.
    pub fn width(&self, text: &str, k: f32, bold: bool) -> f32 {
        self.0.width(text, k, bold)
    }
    /// Writes a line into a picture (red, green, blue, alpha a pixel, `size` its width and height) from `x` on, its middle at the height `y`, inside `clip`
    /// (left, top, right, bottom).
    #[allow(clippy::too_many_arguments)]
    pub fn write(&self, pixels: &mut [u8], size: [u32; 2], text: &str, [x, y]: [f32; 2], k: f32, bold: bool, colour: [f32; 4], clip: [f32; 4]) {
        assert!(pixels.len() >= size[0] as usize * size[1] as usize * 4);
        self.0.write(pixels, size, text, [x, y], k, bold, colour, clip)
    }
}

/// How many times a second the processor's own counter counts, measured against the system's clock.
pub fn counter_frequency() -> u64 {
    static F: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *F.get_or_init(|| {
        let pair = || {
            // The closest of several: something may come between the two.
            (0..32)
                .map(|_| {
                    let (a, t, b) = (counter(), std::time::Instant::now(), counter());
                    (b - a, t, a + (b - a) / 2)
                })
                .min_by_key(|p| p.0)
                .map(|p| (p.1, p.2))
                .unwrap()
        };
        let (t0, c0) = pair();
        std::thread::sleep(std::time::Duration::from_millis(40));
        let (t1, c1) = pair();
        ((c1 - c0) as f64 / (t1 - t0).as_secs_f64()) as u64
    })
}
/// The processor's own counter, as the game's code reads it.
pub fn counter() -> u64 {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: every x86-64 processor has it.
    unsafe {
        std::arch::x86_64::_rdtsc()
    }
    #[cfg(target_arch = "aarch64")]
    {
        let v: u64;
        // SAFETY: readable by programs on all systems.
        unsafe { std::arch::asm!("mrs {}, cntvct_el0", out(reg) v) };
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_that_is_taken_isnt_the_only_one() {
        const WINDOW: usize = 0x27_0000_0000;
        let (n, mine) = (160 << 20, 0x1_0000);
        // Something of the system's in the first place and in the second.
        let theirs: Vec<usize> = [32 << 20, (256 << 20) + (1 << 20)].iter().filter_map(|o| memory::take(WINDOW + o, mine)).collect();
        let at = memory::take_within(WINDOW, n).unwrap();
        assert!(at >= WINDOW + (512 << 20) && at + n <= WINDOW + (4 << 30));
        assert!(memory::fill(at, n, Access::Write) && memory::give_back(at, n));
        theirs.into_iter().for_each(|t| assert!(memory::give_back(t, mine)));
        let at = memory::take_within(WINDOW, n).unwrap();
        assert!(at == WINDOW && memory::give_back(at, n));
    }

    #[test]
    fn memory_is_taken_filled_and_given_back() {
        let n = 8 * memory::PAGE;
        let at = memory::take(0, n).unwrap();
        assert!(memory::take(at, n).is_none());
        assert!(memory::fill(at + memory::PAGE, memory::PAGE, Access::Write));
        let p = (at + memory::PAGE) as *mut u64;
        // SAFETY: filled above.
        unsafe {
            assert_eq!(p.read(), 0);
            p.write(7);
        }
        let mut b = [0; 8];
        assert!(memory::peek(p as usize, &mut b) && b == 7u64.to_ne_bytes());
        assert!(!memory::peek(at, &mut b) && !memory::peek(at + 2 * memory::PAGE - 4, &mut b) && !memory::peek(8, &mut b));
        assert!(memory::set_access(at + memory::PAGE, memory::PAGE, Access::Read));
        assert_eq!(unsafe { p.read() }, 7);
        assert!(memory::empty(at + memory::PAGE, memory::PAGE));
        assert!(memory::fill(at + memory::PAGE, memory::PAGE, Access::Write));
        assert_eq!(unsafe { p.read() }, 0);
        assert!(memory::give_back(at, n));
    }

    #[test]
    fn threads_use_all_of_their_stack_and_have_their_own_word() {
        thread::set_word(1);
        let (a, b) = std::sync::mpsc::channel();
        thread::start(
            "test",
            4 << 20,
            Box::new(move || {
                thread::set_word(2);
                let here = 0u8;
                // SAFETY: three megabytes down a stack of four, without touching what lies between.
                unsafe { ((&raw const here as usize - (3 << 20)) as *mut u8).write_volatile(1) };
                a.send(read_word()).unwrap();
            }),
        )
        .unwrap();
        assert_eq!(b.recv().unwrap(), 2);
        assert_eq!(read_word(), 1);
    }
    #[test]
    fn a_thread_knows_its_stack() {
        let go = || {
            let here = 0u8;
            let ((low, high), at) = (thread::stack(), &raw const here as usize);
            assert!((low..high).contains(&at), "{low:#x} {at:#x} {high:#x}");
            // SAFETY: the highest word of the stack is memory.
            unsafe { ((high - 8) as *const u64).read_volatile() };
        };
        go();
        std::thread::spawn(go).join().unwrap();
    }
    /// As the game's code reads it.
    fn read_word() -> usize {
        #[cfg(target_arch = "x86_64")]
        if let Some(d) = thread::word_place() {
            let v: usize;
            // SAFETY: the place `word_place` names.
            unsafe { std::arch::asm!("mov {v}, gs:[{d}]", v = out(reg) v, d = in(reg) d as u64) };
            assert_eq!(v, thread::word());
            return v;
        }
        thread::word()
    }

    /// The system follows the stack through code of the game's kind once it knows how its frames chain. (Else a fault in a library that code called ends the program without a word.)
    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn the_stack_goes_on_through_the_games_code() {
        use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, RtlCaptureContext, RtlLookupFunctionEntry, RtlVirtualUnwind};
        // (Step by step, as the system goes when something faults.)
        extern "system" fn depth() -> usize {
            #[repr(align(16))]
            struct Aligned(CONTEXT);
            // SAFETY: plain numbers, filled by the system; it follows its own tables up this thread's stack.
            unsafe {
                let mut c: Aligned = std::mem::zeroed();
                RtlCaptureContext(&mut c.0);
                for n in 0..60 {
                    let (mut base, mut data, mut frame) = (0, std::ptr::null_mut(), 0);
                    let e = RtlLookupFunctionEntry(c.0.Rip, &mut base, std::ptr::null_mut());
                    if e.is_null() || c.0.Rip == 0 {
                        return n;
                    }
                    RtlVirtualUnwind(0, base, c.0.Rip, e, &mut c.0, &mut data, &mut frame, std::ptr::null_mut());
                }
                60
            }
        }
        // `push rbp`, `mov rbp, rsp`, `push rbx`, `sub rsp, 0x38`, `mov rax, rcx`, `call rax`, `add rsp, 0x38`, `pop rbx`, `pop rbp`, `ret`.
        const CODE: [u8; 21] = [0x55, 0x48, 0x89, 0xe5, 0x53, 0x48, 0x83, 0xec, 0x38, 0x48, 0x89, 0xc8, 0xff, 0xd0, 0x48, 0x83, 0xc4, 0x38, 0x5b, 0x5d, 0xc3];
        let at = memory::take(0, memory::PAGE).unwrap();
        assert!(memory::fill(at, memory::PAGE, Access::Write));
        // SAFETY: the page just taken; then a function that calls the one it is given.
        let through: extern "system" fn(extern "system" fn() -> usize) -> usize = unsafe {
            (at as *mut [u8; 21]).write(CODE);
            assert!(memory::fill(at, memory::PAGE, Access::Run));
            std::mem::transmute(at)
        };
        let before = through(depth);
        assert!(own::follow_through(at, at + memory::PAGE));
        let after = through(depth);
        assert!(after > before + 2, "{before} steps back before, {after} after");
    }

    #[test]
    fn a_place_belongs_to_its_library() {
        let (name, at) = module(a_place_belongs_to_its_library as *const () as usize).unwrap();
        assert!(name.starts_with("sys") && !name.contains(['/', '\\']) && at > 0, "{name}+{at:#x}");
        assert_eq!(module(16), None);
    }
    #[test]
    fn the_counter_runs_evenly() {
        let f = counter_frequency();
        let (t, c) = (std::time::Instant::now(), counter());
        std::thread::sleep(std::time::Duration::from_millis(50));
        let (dt, dc) = (t.elapsed().as_secs_f64(), counter() - c);
        assert!((dc as f64 / f as f64 - dt).abs() < 0.002, "{f} {dc} {dt}");
    }
}
