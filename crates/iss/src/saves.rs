//! The game's saves: a folder for each in the port's own, with the game's file, its picture and what it says about itself. Ours
//! stand where the engine looks for them, lists them and opens one; it reads and writes the file itself, at the path we name.
//!
//! **None gets lost** (2026-12-29): one that is written goes into a folder beside its place, counts as soon as it is whole and moves over file by file, whoever holds one of them just then (`saves::place`). What
//! can't be kept is told: the engine writes a save (0x1e7640) without looking whether it was closed well, and showed its own message for a failed one only where opening had failed.

use crate::say;
use clib::string;
use config::keeping::{NAMES, ours as is_ours};
use host::{for_game, ours, theirs};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};
use std::sync::{Mutex, TryLockError};
use std::time::{Duration, Instant};

/// The engine's errors for these.
const NOT_FOUND: i32 = 0x809f_0008u32 as i32;
const NO_ROOM: i32 = 0x809f_000au32 as i32;
const CANT_WRITE: i32 = 0x809f_000bu32 as i32;
/// Where the engine finds an opened save.
const ROOT: &str = "/save/";
/// The game's own file in each.
const DATA: &str = "dis.dat";

const NAME: usize = 32;
/// The engine's list of saves: names, and how many.
#[repr(C)]
struct List {
    names: [[u8; NAME]; 14],
    n: i32,
}
/// The engine's object for an opened one.
#[repr(C)]
struct Opened {
    number: i32,
    _a: i32,
    /// Its path.
    at: [u8; NAME],
    _b: [u8; NAME],
    error: i32,
}
/// The engine's texts: a count of their users, then the text.
#[repr(C)]
struct Text {
    users: u16,
    text: [u8; 0],
}

theirs! {
    /// Its number, by its name; -1: not one of the game's.
    number_of: 0x1e50a0, fn(*const u8) -> i32;
}

/// What the engine calls the one of this number.
fn name_of(number: i32) -> String {
    usize::try_from(number).ok().and_then(|n| NAMES.get(n)).map_or_else(|| format!("infamousssNil{number}"), |n| n.to_string())
}
/// Where they lie: the player's folder for them.
use crate::keeping::folder;
/// Where the engine's path for an opened save lies.
pub fn place(rest: &str) -> PathBuf {
    let (all, at) = (folder(), folder().join(rest));
    match (at.parent(), at.file_name().and_then(|f| f.to_str())) {
        (Some(save), Some(file)) if save != all => saves::lies(save, file),
        _ => at,
    }
}
fn there_is(name: &str) -> bool {
    let at = folder().join(name);
    is_ours(name, &at) && saves::is_there(&at, DATA)
}
/// The engine's error for one of the system's.
fn error_for(e: &std::io::Error) -> i32 {
    match e.kind() {
        std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => NO_ROOM,
        _ => CANT_WRITE,
    }
}
fn put(to: &mut [u8; NAME], s: &str) {
    *to = [0; NAME];
    let n = s.len().min(NAME - 1);
    to[..n].copy_from_slice(&s.as_bytes()[..n]);
}
/// One of the engine's texts.
unsafe fn text(t: *const *const Text) -> String {
    // SAFETY: the caller's word.
    unsafe { if t.is_null() || (*t).is_null() { String::new() } else { string((&raw const (**t).text).cast()) } }
}

/// What a save says about itself: its title and what else, whether the game or the player made it, and when.
#[derive(Default, Debug)]
pub struct About {
    pub title: String,
    pub detail: String,
    pub kind: String,
    pub when: String,
}
pub fn about(name: &str) -> About {
    let at = folder().join(name);
    let text = std::fs::read_to_string(saves::lies(&at, "about.txt")).unwrap_or_default();
    let mut lines = text.lines().map(|l| l.trim().to_string());
    let (title, detail) = (lines.next().unwrap_or_default(), lines.filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n"));
    let kind = if name.contains("Auto") { "Saved by the game at a checkpoint." } else { "Saved by you." };
    let when = std::fs::metadata(saves::lies(&at, DATA)).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    // (Year, month, day: the same everywhere.)
    let when = when.map(|t| sys::local_time(t.as_secs() as i64)).map_or(String::new(), |[y, m, d, h, n]| format!("{y}-{m:02}-{d:02}, {h:02}:{n:02}"));
    About { title: if title.is_empty() { name.into() } else { title }, detail, kind: kind.into(), when }
}
/// The saves there are whose name is like this: % stands for anything.
pub fn like(pattern: &str) -> Vec<String> {
    let mut l = saves::names(&folder(), DATA, is_ours);
    l.retain(|n| is_like(n, pattern));
    l
}
fn is_like(name: &str, pattern: &str) -> bool {
    match pattern.split_once('%') {
        None => name == pattern,
        Some((before, rest)) => name.strip_prefix(before).is_some_and(|n| rest.is_empty() || (0..=n.len()).filter(|i| n.is_char_boundary(*i)).any(|i| is_like(&n[i..], rest))),
    }
}

/// One is being written: how many writes of the game's had failed when it began.
static WRITES: Mutex<Option<u32>> = Mutex::new(None);
/// None is being written while this is held. Waited for so long at the most.
pub fn quiet(long: Duration) -> Option<impl Drop> {
    let since = Instant::now();
    loop {
        match WRITES.try_lock() {
            Ok(w) if w.is_none() => return Some(w),
            Err(TryLockError::Poisoned(w)) => return Some(w.into_inner()),
            // (Let go of before the rest: the match held it all the while, and whoever is at the save needs it. Found by the owner's First Light port, d77b826.)
            w => drop(w),
        }
        if since.elapsed() >= long {
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
/// The game ends: what is being written gets the time it needs to be kept.
pub fn at_the_end() {
    let since = Instant::now();
    let kept = quiet(Duration::from_secs(5)).is_some();
    if !kept || since.elapsed() > Duration::from_millis(5) {
        say!("the end waited {:.0} ms for a save{}", since.elapsed().as_secs_f64() * 1e3, if kept { "" } else { " that isn't kept yet" });
    }
}
/// A file as it is to be on the disk.
fn written(at: PathBuf, what: &[u8]) -> std::io::Result<()> {
    let mut f = std::fs::File::create(at)?;
    f.write_all(what)?;
    f.sync_all()
}
/// Makes the folder a save is written into.
fn begin(name: &str, title: &str, detail: &str) -> std::io::Result<String> {
    // (Where another game's of the same name lies, none of ours comes: the player is told.)
    saves::is_free(&folder(), name, is_ours)?;
    let new = saves::beside(&folder().join(name))?;
    written(new.join("about.txt"), format!("{title}\n{detail}\n").as_bytes())?;
    // SAFETY: the game's picture for its saves, loaded at its start.
    let icon = unsafe {
        let (p, n) = (*(host::at(0xf1b7e8) as *const *const u8), *(host::at(0xf1b7e0) as *const i32));
        if p.is_null() || n <= 0 { &[] } else { std::slice::from_raw_parts(p, n as usize) }
    };
    if !icon.is_empty() {
        written(new.join("icon.png"), icon)?;
    }
    Ok(format!("{ROOT}{}", new.file_name().unwrap_or_default().to_string_lossy()))
}
/// A save that was written is the one there is from now on.
fn finish(path: &str) -> std::io::Result<()> {
    // (One that was read is closed too.)
    let Some(new) = path.strip_prefix(ROOT).filter(|n| saves::is_beside(n)).map(|n| folder().join(n)) else { return Ok(()) };
    let mut writes = WRITES.lock().unwrap();
    let failed = writes.take().is_some_and(|n| n != clib::stdio::failed());
    if failed || std::fs::metadata(new.join(DATA)).map_or(0, |m| m.len()) == 0 {
        // (The engine doesn't look at that either.)
        return Err(clib::stdio::why().filter(|_| failed).unwrap_or_else(|| std::io::Error::other("it has no data")));
    }
    crate::keeping::before_a_change();
    let (at, since) = (saves::place_of(&new), Instant::now());
    let waits = saves::put(&new, &at, false)?;
    let name = at.file_name().unwrap_or_default().to_string_lossy();
    say!("the save {name} is kept ({:.0} ms)", since.elapsed().as_secs_f64() * 1e3);
    if let Some(e) = waits {
        say!("  but not in its place yet, another program is in the way: {e}");
    }
    Ok(())
}
/// What waits beside its place since the last time goes there, and what was begun and never finished goes away.
pub fn start() {
    for (at, e) in saves::settle_all(&folder(), true, is_ours) {
        say!("the save {} still isn't in its place: {e}", at.display());
    }
    // (Versions before 2026-12-29 gave whole folders another name: after a stop in between the one before may lie beside its place.)
    for p in std::fs::read_dir(folder()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "before")) {
        let at = p.with_extension("");
        if !at.file_name().and_then(|n| n.to_str()).is_some_and(|n| is_ours(n, &p)) {
            continue;
        }
        if at.join(DATA).is_file() {
            let _ = std::fs::remove_dir_all(&p);
        } else if std::fs::rename(&p, &at).is_ok() {
            say!("a save was only half written the last time; the one before it is back");
        }
    }
}

/// Why the save that was closed last isn't kept (the engine's error; 0: it is).
static LOST: AtomicI32 = AtomicI32::new(0);

// SAFETY, for all of these: the engine's own objects.
for_game! {
    fn there(name: *const u8) -> bool {
        there_is(&unsafe { string(name) })
    }
    /// All of one kind (0: the player's own, 1: the game's own, 2: settings, 3: the player's and the game's; else all).
    fn list(to: *mut List, kind: u32) {
        let (from, until) = match kind {
            0 => (2, 12),
            1 => (0, 2),
            2 => (12, 14),
            3 => (0, 12),
            _ => (0, 14),
        };
        let l = unsafe { &mut *to };
        (l.names, l.n) = ([[0; NAME]; 14], 0);
        let mut all: Vec<(i32, String)> = saves::names(&folder(), DATA, is_ours).into_iter()
            .filter_map(|n| std::ffi::CString::new(n.as_str()).ok().map(|c| (theirs::number_of()(c.as_ptr().cast()), n)))
            .filter(|(i, n)| (from..until).contains(i) && *n == name_of(*i))
            .collect();
        all.sort();
        for (_, n) in all.iter().take(14) {
            put(&mut l.names[l.n as usize], n);
            l.n += 1;
        }
    }
    /// Opens one to read it, or with a title to write it.
    fn open(to: *mut Opened, number: i32, title: *const *const Text, detail: *const *const Text) {
        let o = unsafe { &mut *to };
        (o.number, o.at, o._b) = (number, [0; NAME], [0; NAME]);
        let (name, title) = (name_of(number), unsafe { text(title) });
        let at = if title.is_empty() {
            // (One that waited for another program has its chance here.)
            let _ = saves::settle(&folder().join(&name));
            // (One that can't be read just now isn't damaged: the engine would go on with an older one.)
            let _ = ::files::patiently(saves::SHORT, || std::fs::File::open(saves::lies(&folder().join(&name), DATA)));
            if there_is(&name) { Ok(format!("{ROOT}{name}")) } else { Err(NOT_FOUND) }
        } else {
            let mut writes = WRITES.lock().unwrap();
            let r = begin(&name, &title, &unsafe { text(detail) });
            *writes = r.is_ok().then(clib::stdio::failed);
            r.map_err(|e| {
                say!("the save {name} can't be written: {e}");
                error_for(&e)
            })
        };
        o.error = match at {
            Ok(a) => {
                put(&mut o.at, &a);
                // (The engine counts those that are open.)
                unsafe { *(host::at(0xf1b800) as *mut i32) += 1 };
                0
            }
            Err(e) => e,
        };
    }
    fn close(at: *const u8) -> i32 {
        let path = unsafe { string(at) };
        match finish(&path) {
            Ok(()) => 0,
            Err(e) => {
                say!("the save {path} isn't kept: {e}");
                let e = error_for(&e);
                LOST.store(e, Relaxed);
                e
            }
        }
    }
    /// Writes one: 0, or an error, which the engine tells the player.
    fn write(saved: usize, number: i32, blocks: *mut i32) -> i32 {
        /// What was told last of the saves the game makes by itself.
        static TOLD: AtomicI32 = AtomicI32::new(0);
        LOST.store(0, Relaxed);
        let mut r = own::write_save()(saved, number, blocks);
        if r == 0 {
            r = LOST.swap(0, Relaxed);
            // (The engine tells each error once until one is kept, not at every checkpoint. What it goes by for that it has just emptied, taking this one for kept.)
            if number < 2 && TOLD.swap(r, Relaxed) == r {
                r = 0;
            }
        }
        // SAFETY: the caller's place for how much room it takes, which the engine sets only where there is too little, and hands on for every error.
        if r != 0 && !blocks.is_null() {
            unsafe { *blocks = 0 };
        }
        r
    }
}
ours! {
    save_is_there: 0x1e51f0, fn(*const u8) -> bool, there;
    list_saves: 0x1e52a0, fn(*mut List, u32), list;
    open_save: 0x1e78f0, fn(*mut Opened, i32, *const *const Text, *const *const Text), open;
    write_save(also): 0x1e7640, fn(usize, i32, *mut i32) -> i32, write;
}
crate::system! {
    sceSaveDataUmount = close as *const () as usize,
}
const _: () = assert!(std::mem::offset_of!(Opened, at) == 8 && std::mem::offset_of!(Opened, error) == 0x48 && std::mem::offset_of!(List, n) == 0x1c0 && std::mem::offset_of!(Text, text) == 2);

#[cfg(test)]
mod tests {
    use super::*;
    /// Whoever waits until no save is being written leaves the one who is at it alone.
    #[test]
    fn waiting_holds_no_save_up() {
        *WRITES.lock().unwrap() = Some(0);
        let waits = std::thread::spawn(|| quiet(Duration::from_secs(3)).is_some());
        std::thread::sleep(Duration::from_millis(60));
        let since = Instant::now();
        WRITES.lock().unwrap().take();
        let held = since.elapsed();
        assert!(waits.join().unwrap() && held < Duration::from_millis(200), "held up for {held:?}");
    }
    #[test]
    fn names_are_like_patterns() {
        assert!(is_like("infamousssUser3", "infamousssUser3") && !is_like("infamousssUser3", "infamousssUser"));
        assert!(is_like("infamousssUser3", "infamousss%") && is_like("infamousssUser3", "%User%") && is_like("a", "%") && !is_like("infamousssAuto0", "%User%"));
    }
}
