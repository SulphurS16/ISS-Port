//! What the game asks the PS4 about its user, its language and itself; what it does online; and how far it is installed. On a PC:
//! one player, everything there, nobody signed in.

use crate::say;
use host::{for_game, ours};
use std::sync::atomic::{AtomicI32, Ordering::*};
use std::time::Duration;

/// Names and functions for `host::load`, as in `clib`.
#[macro_export]
macro_rules! system {
    ($($name:ident $(= $ours:expr)?),* $(,)?) => {
        pub fn imports() -> Vec<host::Import> {
            vec![$(host::Import { name: stringify!($name), ours: $crate::system!(@ $name $($ours)?) }),*]
        }
    };
    (@ $name:ident) => { $name as *const () as usize };
    (@ $name:ident $ours:expr) => { $ours };
}

const NO_ADD_ON: i32 = 0x80d9_0005u32 as i32;
/// The one player's number.
pub const PLAYER: i32 = 1;
/// The system's number for a language (1: American English). The game looks in its own files which it has.
pub static LANGUAGE: AtomicI32 = AtomicI32::new(1);

/// The engine's names for them, each at the system's number.
pub const LANGUAGES: [&str; 23] = [
    "japanese", "english", "french", "spanish", "german", "italian", "dutch", "portuguese", "russian", "korean", "chinese", "chinese_s", "finnish", "swedish", "danish",
    "norwegian", "polish", "brazilian", "british", "turkish", "latino", "arabic", "quebecois",
];
/// The numbers that suit a language of the player's system (`de-DE`), the best first.
fn numbers_for(language: &str) -> Vec<i32> {
    let l = language.to_lowercase();
    let (l, land) = l.split_once(['-', '_']).unwrap_or((&l, ""));
    let names: &[&str] = match (l, land) {
        ("ja", _) => &["japanese"],
        ("en", "us" | "ca" | "ph" | "") => &["english", "british"],
        ("en", _) => &["british", "english"],
        ("fr", "ca") => &["quebecois", "french"],
        ("fr", _) => &["french", "quebecois"],
        ("es", "es" | "") => &["spanish", "latino"],
        ("es", _) => &["latino", "spanish"],
        ("de", _) => &["german"],
        ("it", _) => &["italian"],
        ("nl", _) => &["dutch"],
        ("pt", "br") => &["brazilian", "portuguese"],
        ("pt", _) => &["portuguese", "brazilian"],
        ("ru", _) => &["russian"],
        ("ko", _) => &["korean"],
        ("zh", "cn" | "sg" | "hans") => &["chinese_s", "chinese"],
        ("zh", _) => &["chinese", "chinese_s"],
        ("fi", _) => &["finnish"],
        ("sv", _) => &["swedish"],
        ("da", _) => &["danish"],
        ("no" | "nb" | "nn", _) => &["norwegian"],
        ("pl", _) => &["polish"],
        ("tr", _) => &["turkish"],
        ("ar", _) => &["arabic"],
        _ => &[],
    };
    names.iter().filter_map(|n| LANGUAGES.iter().position(|l| l == n)).map(|n| n as i32).collect()
}
/// Whether the player's copy has texts in a language.
fn there(n: i32) -> bool {
    // (In the place of one that isn't in it a few bytes may stand.)
    crate::places::read(&format!("/app0/art/cache/lang_{}_text.xpps", LANGUAGES[n as usize])).and_then(|p| p.metadata().ok()).is_some_and(|m| m.len() > 1000)
}
/// The same by its name, looked at once.
pub fn has(language: &str) -> bool {
    static THERE: [std::sync::OnceLock<bool>; LANGUAGES.len()] = [const { std::sync::OnceLock::new() }; LANGUAGES.len()];
    LANGUAGES.iter().position(|l| *l == language).is_some_and(|n| *THERE[n].get_or_init(|| there(n as i32)))
}
/// The language the player chose (by the engine's name for it), or with "auto" the first of the system's that their copy has texts in. (The game's own option for it
/// stands above that.)
pub fn speak(chosen: &str, systems: &[String]) {
    let one = |name: &str| LANGUAGES.iter().position(|l| *l == name).map(|n| n as i32);
    // (Each with the one it is closest to, where a copy has only that.)
    let near = match chosen { "portuguese" => "brazilian", "spanish" => "latino", "french" => "quebecois", "british" => "english", "english" => "british", c => c };
    let n = [chosen, near].iter().filter_map(|c| one(c)).find(|n| there(*n)).or_else(|| systems.iter().flat_map(|l| numbers_for(l)).find(|n| there(*n)));
    LANGUAGE.store(n.unwrap_or(1), Relaxed);
    say!("the language: {}{}", LANGUAGES[LANGUAGE.load(Relaxed) as usize], if chosen == "auto" { format!(" (the system speaks {})", systems.join(", ")) } else { String::new() });
}

// SAFETY, for all of these: places of the game's own.
for_game! {
    fn sceSystemServiceParamGetInt(what: i32, to: *mut i32) -> i32 {
        // Language; date from the year on, 24 hours, no time zone, no summer time; no parental level.
        let v = match what {
            1 => LANGUAGE.load(Relaxed),
            3 => 1,
            _ => 0,
        };
        unsafe { *to = v };
        0
    }
    fn sceSystemServiceParamGetString(_what: i32, to: *mut u8, room: usize) -> i32 {
        let name = b"PC\0";
        if room >= name.len() {
            unsafe { std::ptr::copy_nonoverlapping(name.as_ptr(), to, name.len()) };
        }
        0
    }
    fn sceUserServiceGetInitialUser(to: *mut i32) -> i32 {
        unsafe { *to = PLAYER };
        0
    }
    fn sceUserServiceGetLoginUserIdList(to: *mut [i32; 4]) -> i32 {
        unsafe { *to = [PLAYER, -1, -1, -1] };
        0
    }
    fn sceUserServiceGetEvent(_to: *mut u64) -> i32 {
        // "No event."
        0x8096_0007u32 as i32
    }
    fn sceSystemServiceGetStatus(to: *mut [u32; 2]) -> i32 {
        // No events waiting, in front.
        unsafe { *to = [0, 0] };
        0
    }
    fn sceSystemServiceGetDisplaySafeAreaInfo(to: *mut f32) -> i32 {
        unsafe { *to = 1.0 };
        0
    }
    fn nothing_to_do() -> i32 {
        0
    }

    // The engine's clock for files counts in a unit of the system's: billionths of a second here.
    fn file_time() -> i64 {
        clib::time::running().as_nanos() as i64
    }
    fn file_time_of(nanoseconds: i64) -> i64 {
        nanoseconds
    }

    /// Whether the player has an add-on (its state 4: installed). The first the game asks for is itself.
    fn add_on(_service: u32, name: *const u8, about: *mut [u8; 24]) -> i32 {
        let name = unsafe { clib::string(name) };
        if name != "UNLOCKAPPLICATIO" && !crate::places::get().add_ons.contains(&name) {
            return NO_ADD_ON;
        }
        let a = unsafe { &mut *about };
        *a = [0; 24];
        a[..name.len().min(16)].copy_from_slice(&name.as_bytes()[..name.len().min(16)]);
        a[20] = 4;
        0
    }

    // How far the game is installed, part by part: wholly. (The engine reads which parts there are in `playgo.pgm`, and with them who this product was made
    // for: its region, its languages.)
    fn scePlayGoOpen(to: *mut i32, _about: usize) -> i32 {
        unsafe { *to = 1 };
        0
    }
    /// Where each of `n` parts lies: on the fastest disk.
    fn scePlayGoGetLocus(_of: i32, _parts: *const u16, n: u32, to: *mut i8) -> i32 {
        (0..n as usize).for_each(|i| unsafe { *to.add(i) = 3 });
        0
    }
    /// How much of them is there, of how much.
    fn scePlayGoGetProgress(_of: i32, _parts: *const u16, _n: u32, to: *mut [u64; 2]) -> i32 {
        unsafe { *to = [1, 1] };
        0
    }
    fn scePlayGoGetEta(_of: i32, _parts: *const u16, _n: u32, to: *mut i64) -> i32 {
        unsafe { *to = 0 };
        0
    }
    /// What is still to be fetched, and in which order: nothing.
    fn scePlayGoGetToDoList(_of: i32, _to: usize, _room: u32, n: *mut u32) -> i32 {
        unsafe { *n = 0 };
        0
    }
    /// Online accounts, leaderboards, the web: not there, and the engine is told so by never hearing of them.
    fn nothing_online() {}
    /// This PC's name and address, for folders on the developers' network: none. (The engine's empty text, which it shares.)
    fn no_address(to: *mut usize) -> *mut usize {
        unsafe { *to = host::at(0x7f91f80) };
        to
    }

    /// Once a frame: whether a file couldn't be read at all. On the PS4 a question comes up that can't be answered.
    fn files_are_fine() {
        let e = unsafe { *(host::at(0xe88020) as *const i32) };
        if e != 0 {
            crate::end(Err(&format!("a file of the game's can't be read ({e:#x})")));
        }
    }
    /// Waits so many microseconds, awake (the engine between two looks at whether something is done; above 500 it sleeps). It read the clock without a rest, which on a
    /// processor with two threads to a core takes from whoever works on the other one, often the very worker it waits for. (From the owner's First Light port,
    /// `compute.rs` there.)
    fn rest(us: u32) {
        if us > 500 {
            return std::thread::sleep(Duration::from_micros(us as u64));
        }
        let (since, us) = (std::time::Instant::now(), us as u128);
        while since.elapsed().as_micros() < us {
            (0..4).for_each(|_| std::hint::spin_loop());
        }
    }
}
ours! {
    start_network: 0x5ed1f0, fn(), nothing_online;
    end_network: 0x5ed4d0, fn(), nothing_online;
    name_on_the_network: 0x5fd180, fn(*mut usize) -> *mut usize, no_address;
    address_on_the_network: 0x5fd200, fn(*mut usize) -> *mut usize, no_address;
    start_web: 0x236970, fn(), nothing_online;
    end_web: 0x236ae0, fn(), nothing_online;
    start_accounts: 0x3e7d60, fn(), nothing_online;
    look_at_accounts: 0x3e8230, fn(), nothing_online;
    files_are_fine: 0x1c0ab0, fn(), files_are_fine;
    rest: 0x53b2b0, fn(u32), rest;
}
system! {
    sceAppContentGetAddcontInfo = add_on as *const () as usize,
    sceSystemServiceParamGetInt, sceSystemServiceParamGetString, sceUserServiceGetInitialUser, sceUserServiceGetLoginUserIdList,
    sceUserServiceGetEvent, sceSystemServiceGetStatus, sceSystemServiceGetDisplaySafeAreaInfo,
    scePlayGoOpen, scePlayGoGetLocus, scePlayGoGetProgress, scePlayGoGetEta, scePlayGoGetToDoList,
    scePlayGoInitialize = nothing_to_do as *const () as usize,
    scePlayGoTerminate = nothing_to_do as *const () as usize,
    scePlayGoClose = nothing_to_do as *const () as usize,
    scePlayGoSetToDoList = nothing_to_do as *const () as usize,
    scePlayGoSetLanguageMask = nothing_to_do as *const () as usize,
    sceUserServiceInitialize = nothing_to_do as *const () as usize,
    sceUserServiceTerminate = nothing_to_do as *const () as usize,
    sceCommonDialogInitialize = nothing_to_do as *const () as usize,
    sceSysmoduleLoadModule = nothing_to_do as *const () as usize,
    sceSysmoduleUnloadModule = nothing_to_do as *const () as usize,
    sceSystemServiceHideSplashScreen = nothing_to_do as *const () as usize,
    sceNpSetNpTitleId = nothing_to_do as *const () as usize,
    sceSaveDataInitialize3 = nothing_to_do as *const () as usize,
    sceKernelIsNeoMode = nothing_to_do as *const () as usize,
    sceFiosTimeGetCurrent = file_time as *const () as usize,
    sceFiosTimeIntervalFromNanoseconds = file_time_of as *const () as usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn languages_by_the_systems_words() {
        let one = |l: &str| numbers_for(l).iter().map(|n| LANGUAGES[*n as usize]).collect::<Vec<_>>();
        assert_eq!([one("de-AT"), one("nb"), one("xx")], [vec!["german"], vec!["norwegian"], vec![]]);
        assert_eq!([one("en-GB")[0], one("en-US")[0], one("pt-BR")[0], one("es-419")[0], one("zh_Hans")[0]], ["british", "english", "brazilian", "latino", "chinese_s"]);
        // (The console's own numbers.)
        assert_eq!((LANGUAGES[16], LANGUAGES[18], LANGUAGES[19]), ("polish", "british", "turkish"));
    }
}
