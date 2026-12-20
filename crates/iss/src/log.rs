//! What the port tells: lines with the time and the thread, in a file and (asked for) on the console. Nothing personal: folders of
//! the player's are named by what they are, not by their paths.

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
    if let Ok(mut w) = WATCHED.lock()
        && w.as_ref().is_some_and(|w| s.contains(w.as_str()))
    {
        *w = None;
        SEEN.notify_all();
    }
}

/// A text a test run waits for in the lines to come.
static WATCHED: Mutex<Option<String>> = Mutex::new(None);
static SEEN: Condvar = Condvar::new();
/// Does something and waits for a line with a text that comes of it (or just comes), so long at most. False: it didn't come.
pub fn wait_for(text: &str, most: Duration, act: impl FnOnce()) -> bool {
    *WATCHED.lock().unwrap() = Some(text.into());
    act();
    let (mut w, _) = SEEN.wait_timeout_while(WATCHED.lock().unwrap(), most, |w| w.is_some()).unwrap();
    w.take().is_none()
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
