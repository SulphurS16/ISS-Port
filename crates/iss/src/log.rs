//! What the port tells: lines with the time and the thread, in a file and (asked for) on the console. Nothing personal: folders of
//! the player's are named by what they are, not by their paths.

use std::collections::VecDeque;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

struct Log {
    start: Instant,
    file: Mutex<Option<File>>,
    console: bool,
}
static LOG: OnceLock<Log> = OnceLock::new();

/// Starts a new file; the last one is kept beside it.
pub fn start(folder: &Path, console: bool) {
    let (new, old) = (folder.join("iss.log"), folder.join("iss-before.log"));
    let _ = std::fs::create_dir_all(folder);
    let _ = std::fs::rename(&new, &old);
    let _ = LOG.set(Log { start: Instant::now(), file: Mutex::new(File::create(new).ok()), console });
}
/// Since the start, as the lines have it.
pub fn seconds() -> f64 {
    LOG.get().map_or(0.0, |l| l.start.elapsed().as_secs_f64())
}
pub fn line(text: std::fmt::Arguments) {
    let Some(l) = LOG.get() else { return eprintln!("{text}") };
    let t = l.start.elapsed().as_secs_f64();
    let who = clib::threads::name().map(str::to_string).or_else(|| std::thread::current().name().map(str::to_string)).unwrap_or_default();
    let s = format!("{t:9.3} [{who}] {text}\n");
    if let Ok(mut f) = l.file.lock()
        && let Some(f) = f.as_mut()
    {
        let _ = f.write_all(s.as_bytes());
    }
    if l.console {
        eprint!("{s}");
    }
    // (Not what a script says of itself: it names the texts it waits for.)
    if let Ok(mut k) = KEPT.lock()
        && let Some(k) = k.as_mut()
        && !s.contains("] > ")
    {
        k.push_back(s);
        if k.len() > 100_000 {
            k.pop_front();
        }
        NEW.notify_all();
    }
}

/// For test runs: the lines since the last one `until` found.
static KEPT: Mutex<Option<VecDeque<String>>> = Mutex::new(None);
static NEW: Condvar = Condvar::new();
pub fn keep() {
    *KEPT.lock().unwrap() = Some(VecDeque::new());
    // (Onto the disk itself every second, so that the lines are there even when the whole PC goes down.)
    let go = || loop {
        std::thread::sleep(Duration::from_secs(1));
        let f = LOG.get().and_then(|l| l.file.lock().ok()?.as_ref()?.try_clone().ok());
        if let Some(f) = f {
            let _ = f.sync_data();
        }
    };
    let _ = std::thread::Builder::new().name("log".into()).spawn(go);
}
/// Waits until a line has a text, so long at most. It may have come already, if after the line that was waited for last.
/// False: it didn't come.
pub fn until(text: &str, most: Duration) -> bool {
    let (mut k, r) = NEW.wait_timeout_while(KEPT.lock().unwrap(), most, |k| !k.as_ref().is_some_and(|k| k.iter().any(|l| l.contains(text)))).unwrap();
    if let Some(k) = k.as_mut()
        && let Some(i) = k.iter().position(|l| l.contains(text))
    {
        k.drain(..=i);
    }
    !r.timed_out()
}
/// Does something and waits for a line that comes of it.
pub fn wait_for(text: &str, most: Duration, act: impl FnOnce()) -> bool {
    let before = KEPT.lock().unwrap().as_ref().map_or(0, |k| k.len());
    act();
    let (_k, r) = NEW.wait_timeout_while(KEPT.lock().unwrap(), most, |k| !k.as_ref().is_some_and(|k| k.iter().skip(before).any(|l| l.contains(text)))).unwrap();
    !r.timed_out()
}
#[macro_export]
macro_rules! say {
    ($($t:tt)*) => { $crate::log::line(format_args!($($t)*)) };
}

/// What the game prints itself, a line at a time.
pub fn games(text: &str) {
    static REST: Mutex<String> = Mutex::new(String::new());
    let mut r = REST.lock().unwrap();
    r.push_str(text);
    while let Some(i) = r.find('\n') {
        let l: String = r.drain(..=i).collect();
        if !l.trim().is_empty() {
            say!("game: {}", l.trim_end());
        }
    }
}
