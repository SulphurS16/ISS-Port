//! A program's settings: each defined once, with its name, what it does and what it may be; kept in a text file of the player's, which may
//! be edited while the program runs; read and changed from anywhere.
//!
//! Nothing here knows which settings there are or what they do: the program gives its list (`Setting`), reads values where it needs them and
//! puts into use what changed (`set` and `look` say which).
//!
//! **Nothing of the player's gets lost.** Lines the list doesn't know (a newer version's, say) stay in the file. A value that can't be is told
//! and not used, the rest counts. The file is written beside the old one and takes its place at once, so a crash leaves one of the two whole.
//! Before a reset a copy is kept, and `back` brings it back. What is wished for one run only (`only_now`: a command line, a test) is never
//! written down.
//!
//! (After the owner's Bloodborne port, `crates/runtime/src/settings.rs`.)

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::time::{SystemTime, UNIX_EPOCH};

/// What a setting may be.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    /// `on` or `off`.
    Switch,
    /// One of these words.
    Choice(&'static [&'static str]),
    /// One of these words, or a whole number from the one to the other.
    Number(&'static [&'static str], i32, i32),
    /// One of these words, or a width and a height, as `2560x1440`.
    Size(&'static [&'static str]),
    /// A text the program checks itself, and writes its own way (names of keys, say).
    Checked(fn(&str) -> Result<String, String>),
    Text,
}
/// One setting.
#[derive(Clone, Copy)]
pub struct Setting {
    /// `section.name`, as it stands in the file.
    pub key: &'static str,
    pub label: &'static str,
    /// What it does, in a sentence or two, for the player. (Nothing: its section's note says it for all of them.)
    pub help: &'static str,
    pub kind: Kind,
    pub default: &'static str,
    /// It counts from the program's next start on (else at once).
    pub next_start: bool,
}

#[derive(Default)]
struct State {
    /// What the file says, where that isn't what the setting comes with.
    values: BTreeMap<&'static str, String>,
    /// Wished for this run alone: counts before the file.
    now: BTreeMap<&'static str, String>,
    /// Lines of the file nobody here knows: `section.name` and the value.
    unknown: Vec<(String, String)>,
    /// The file as it was last read or written, and when it was changed then.
    text: String,
    stamp: Option<SystemTime>,
}
pub struct Settings {
    list: &'static [Setting],
    /// The file's first lines, and what stands at the beginning of a section.
    title: &'static str,
    notes: &'static [(&'static str, &'static str)],
    file: PathBuf,
    state: Mutex<State>,
    changes: AtomicU32,
    first: bool,
    /// The file is there and couldn't be read: nothing is written over it before it is (`readable`).
    unread: AtomicBool,
}

/// How many copies from before a reset are kept.
const KEPT: usize = 10;
/// Pictures up to this size.
const LARGEST: u32 = 16384;

/// A value as the file is to have it, or what is wrong with it.
pub fn fit(s: &Setting, value: &str) -> Result<String, String> {
    let v = value.trim();
    let word = |l: &[&str]| l.iter().find(|w| w.eq_ignore_ascii_case(v)).map(|w| w.to_string());
    let no = |may: String| Err(format!("{}: {may}, not \"{v}\"", s.key));
    match s.kind {
        Kind::Switch => match v.to_ascii_lowercase().as_str() {
            "on" | "1" | "true" | "yes" => Ok("on".into()),
            "off" | "0" | "false" | "no" => Ok("off".into()),
            _ => no("on or off".into()),
        },
        Kind::Choice(l) => word(l).map_or_else(|| no(may(s.kind)), Ok),
        Kind::Number(l, from, to) => match (word(l), v.parse::<i32>()) {
            (Some(w), _) => Ok(w),
            (_, Ok(n)) if (from..=to).contains(&n) => Ok(n.to_string()),
            _ => no(may(s.kind)),
        },
        Kind::Size(l) => match (word(l), size(v)) {
            (Some(w), _) => Ok(w),
            (_, Some([w, h])) => Ok(format!("{w}x{h}")),
            _ => no(may(s.kind)),
        },
        Kind::Checked(f) => f(v).map_err(|e| format!("{}: {e}", s.key)),
        Kind::Text => Ok(v.lines().next().unwrap_or("").to_string()),
    }
}
/// A width and a height: whole pairs of points, neither tiny nor beyond any card.
fn size(v: &str) -> Option<[u32; 2]> {
    let (w, h) = v.split_once(['x', 'X'])?;
    let one = |t: &str| t.trim().parse::<u32>().ok().filter(|n| (320..=LARGEST).contains(n) && n % 2 == 0);
    Some([one(w)?, one(h).or_else(|| h.trim().parse().ok().filter(|n| (200..320).contains(n) && n % 2 == 0))?])
}
fn first_large(t: &str) -> String {
    let mut c = t.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}
/// What a value may be, in words.
fn may(k: Kind) -> String {
    let either = |l: &[&str], last: &str| if l.is_empty() { last.to_string() } else { format!("{} or {last}", l.join(", ")) };
    match k {
        Kind::Switch => "on or off".into(),
        Kind::Choice([head @ .., last]) => either(head, last),
        Kind::Choice([]) | Kind::Checked(_) | Kind::Text => "any text".into(),
        Kind::Number(l, from, to) => either(l, &format!("a number from {from} to {to}")),
        Kind::Size(l) => either(l, "a width and a height, as 2560x1440"),
    }
}

/// A file's lines: `[section]`, `name = value`; what follows # or ; at a line's beginning is for whoever reads it.
fn lines(text: &str) -> Vec<(String, String)> {
    let mut section = String::new();
    let mut l: Vec<(String, String)> = Vec::new();
    for t in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if t.is_empty() || t.starts_with(['#', ';']) {
            continue;
        }
        if let Some(s) = t.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
            section = s.trim().to_ascii_lowercase();
        } else if let Some((name, value)) = t.split_once('=') {
            let name = name.trim().to_ascii_lowercase();
            let key = if section.is_empty() { name } else { format!("{section}.{name}") };
            // (Said twice: the last counts.)
            l.retain(|x| x.0 != key);
            l.push((key, value.trim().to_string()));
        }
    }
    l
}
/// The file: every setting with what it does and what it may be.
fn written(list: &[Setting], (title, notes): (&str, &[(&str, &str)]), values: &BTreeMap<&'static str, String>, unknown: &[(String, String)]) -> String {
    let mut o = String::new();
    title.lines().for_each(|l| o += &format!("# {l}\n"));
    let parts = |k: &str| -> (String, String) { k.split_once('.').map_or((String::new(), k.to_string()), |(s, n)| (s.to_string(), n.to_string())) };
    let mut section = String::new();
    for s in list {
        let (of, name) = parts(s.key);
        if of != section {
            o += &format!("\n[{of}]\n");
            notes.iter().filter(|n| n.0 == of).flat_map(|n| n.1.lines()).for_each(|l| o += &format!("# {l}\n"));
            section = of;
        }
        let when = if s.next_start { " Takes effect at the next start." } else { "" };
        let comes = if s.default.is_empty() { "empty" } else { s.default };
        if s.help.is_empty() {
            o += &format!("# {}. Default {comes}.\n", s.label);
        } else {
            o += &format!("# {}. {}{when}\n# {}. Default {comes}.\n", s.label, s.help, first_large(&may(s.kind)));
        }
        o += &format!("{name} = {}\n", values.get(s.key).map_or(s.default, String::as_str));
    }
    if !unknown.is_empty() {
        o += "\n# Not known to this version, kept as it was.\n";
        for (key, v) in unknown {
            let (of, name) = parts(key);
            o += &format!("[{of}]\n{name} = {v}\n");
        }
    }
    o
}

/// The time as `20261223-194501` (UTC).
fn stamp(t: SystemTime) -> String {
    let s = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    // (Days to a date: years that begin with March.)
    let days = (s / 86400) as i64 + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let of_year = day - (365 * year + year / 4 - year / 100);
    let m = (5 * of_year + 2) / 153;
    let (d, month) = (of_year - (153 * m + 2) / 5 + 1, if m < 10 { m + 3 } else { m - 9 });
    format!("{:04}{month:02}{d:02}-{:02}{:02}{:02}", year + era * 400 + (month <= 2) as i64, s / 3600 % 24, s / 60 % 60, s % 60)
}

/// What a file holds; none: there is no such file. One that is there and can't be read for a moment (the system is out of memory, a virus scanner has it) is tried
/// again for a third of a second before that is an error: whoever took it for a missing one would write it anew, and all that it holds would be gone.
pub fn read_there(p: &Path) -> std::io::Result<Option<String>> {
    let mut tries = 0;
    loop {
        match std::fs::read_to_string(p) {
            Ok(t) => return Ok(Some(t)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) if tries == 10 || e.kind() == std::io::ErrorKind::InvalidData => return Err(e),
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(30)),
        }
        tries += 1;
    }
}

impl Settings {
    /// Reads the file, if there is one (else everything is as it comes, and the first change makes it). With what was wrong in it.
    pub fn open(list: &'static [Setting], title: &'static str, notes: &'static [(&'static str, &'static str)], file: &Path) -> (Settings, Vec<String>) {
        let mut s = Settings { list, title, notes, file: file.into(), state: Mutex::default(), changes: AtomicU32::new(0), first: false, unread: AtomicBool::new(false) };
        let mut wrong = Vec::new();
        match read_there(file) {
            Ok(Some(t)) => wrong = s.take(t).1,
            Ok(None) => s.first = true,
            Err(e) => {
                s.unread.store(true, Relaxed);
                wrong.push(format!("{} can't be read: {e}", file.display()));
            }
        }
        (s, wrong)
    }
    /// There was no file when it began: the first start here.
    pub fn first(&self) -> bool {
        self.first
    }
    pub fn list(&self) -> &'static [Setting] {
        self.list
    }
    pub fn about(&self, key: &str) -> Option<&'static Setting> {
        self.list.iter().find(|s| s.key == key)
    }
    /// Counts up with every change.
    pub fn changes(&self) -> u32 {
        self.changes.load(Relaxed)
    }

    /// A setting's value now. (A key nobody defined has none.)
    pub fn get(&self, key: &str) -> String {
        let s = self.state.lock().unwrap();
        s.now.get(key).or(s.values.get(key)).cloned().unwrap_or_else(|| self.about(key).map_or(String::new(), |s| s.default.into()))
    }
    pub fn on(&self, key: &str) -> bool {
        self.get(key) == "on"
    }
    /// Its number; None: one of its words.
    pub fn number(&self, key: &str) -> Option<i32> {
        self.get(key).parse().ok()
    }
    /// Its width and height; None: one of its words.
    pub fn size(&self, key: &str) -> Option<[u32; 2]> {
        size(&self.get(key))
    }
    /// Those that aren't as they come, `key=value`, with those wished for this run alone.
    pub fn not_as_they_come(&self) -> Vec<String> {
        self.list.iter().map(|s| (s, self.get(s.key))).filter(|(s, v)| v != s.default).map(|(s, v)| format!("{}={v}", s.key)).collect()
    }

    /// Changes one and writes the file. Whether that changed anything.
    pub fn set(&self, key: &str, value: &str) -> Result<bool, String> {
        let s = self.about(key).ok_or_else(|| format!("there is no setting {key}"))?;
        let v = fit(s, value)?;
        let before = self.get(key);
        self.readable()?;
        let mut l = self.state.lock().unwrap();
        l.now.remove(key);
        if v == s.default { l.values.remove(key) } else { l.values.insert(s.key, v.clone()) };
        self.write(&mut l)?;
        drop(l);
        if v != before {
            self.changes.fetch_add(1, Relaxed);
        }
        Ok(v != before)
    }
    /// The same for this run alone: it counts before the file and is never written into it.
    pub fn only_now(&self, key: &str, value: &str) -> Result<bool, String> {
        let s = self.about(key).ok_or_else(|| format!("there is no setting {key}"))?;
        let v = fit(s, value)?;
        let before = self.get(key);
        self.state.lock().unwrap().now.insert(s.key, v.clone());
        if v != before {
            self.changes.fetch_add(1, Relaxed);
        }
        Ok(v != before)
    }

    /// Looks whether somebody else changed the file (call it now and then): the settings that are other than before, and what was wrong.
    pub fn look(&self) -> (Vec<&'static str>, Vec<String>) {
        let when = std::fs::metadata(&self.file).and_then(|m| m.modified()).ok();
        {
            let mut l = self.state.lock().unwrap();
            if when.is_none() || when == l.stamp {
                return Default::default();
            }
            l.stamp = when;
        }
        match std::fs::read_to_string(&self.file) {
            Ok(t) => self.take(t),
            Err(e) => (Vec::new(), vec![format!("{} can't be read: {e}", self.file.display())]),
        }
    }
    /// Takes a file's text over.
    fn take(&self, text: String) -> (Vec<&'static str>, Vec<String>) {
        let before: Vec<String> = self.list.iter().map(|s| self.get(s.key)).collect();
        let mut wrong = Vec::new();
        {
            let mut l = self.state.lock().unwrap();
            l.stamp = std::fs::metadata(&self.file).and_then(|m| m.modified()).ok();
            if l.text == text {
                return Default::default();
            }
            (l.values, l.unknown) = Default::default();
            for (key, value) in lines(&text) {
                let Some(s) = self.about(&key) else {
                    l.unknown.push((key, value));
                    continue;
                };
                match fit(s, &value) {
                    Ok(v) if v == s.default => {}
                    Ok(v) => {
                        l.values.insert(s.key, v);
                    }
                    Err(e) => wrong.push(e),
                }
            }
            l.text = text;
        }
        let changed: Vec<&'static str> = self.list.iter().zip(before).filter(|(s, was)| self.get(s.key) != *was).map(|(s, _)| s.key).collect();
        if !changed.is_empty() {
            self.changes.fetch_add(1, Relaxed);
        }
        (changed, wrong)
    }
    /// What stands in a file that couldn't be read is never written over: it is read first, or left alone.
    fn readable(&self) -> Result<(), String> {
        if self.unread.load(Relaxed) {
            let t = read_there(&self.file).map_err(|e| format!("{} can't be read ({e}), so nothing is written over it", self.file.display()))?;
            self.unread.store(false, Relaxed);
            self.take(t.unwrap_or_default());
        }
        Ok(())
    }
    /// Writes the file: beside the old one first, then in its place.
    fn write(&self, l: &mut State) -> Result<(), String> {
        let text = written(self.list, (self.title, self.notes), &l.values, &l.unknown);
        if text == l.text && self.file.is_file() {
            return Ok(());
        }
        let say = |e: std::io::Error| format!("{} can't be written: {e}", self.file.display());
        if let Some(d) = self.file.parent() {
            std::fs::create_dir_all(d).map_err(say)?;
        }
        // (A virus scanner that looks at the file just then is waited for.)
        let new = self.file.with_extension("new");
        files::patiently(std::time::Duration::from_millis(300), || std::fs::write(&new, &text).and_then(|()| std::fs::rename(&new, &self.file))).map_err(say)?;
        l.stamp = std::fs::metadata(&self.file).and_then(|m| m.modified()).ok();
        l.text = text;
        Ok(())
    }
    /// Writes the file as it is now, so that the player finds every setting in it.
    pub fn keep(&self) -> Result<(), String> {
        self.readable()?;
        self.write(&mut self.state.lock().unwrap())
    }

    fn copies(&self) -> (PathBuf, Vec<PathBuf>) {
        let name = self.file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let folder = self.file.with_file_name(format!("{name}-before-reset"));
        let mut l: Vec<PathBuf> = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "ini")).collect();
        l.sort();
        (folder, l)
    }
    /// Puts these (none: all) back to what they come with. What the file had is kept beside it.
    pub fn reset(&self, keys: &[&str]) -> Result<Vec<&'static str>, String> {
        self.readable()?;
        let before: Vec<String> = self.list.iter().map(|s| self.get(s.key)).collect();
        let mut l = self.state.lock().unwrap();
        if !l.values.is_empty() {
            let (folder, _) = self.copies();
            let say = |e: std::io::Error| format!("{}: {e}", folder.display());
            std::fs::create_dir_all(&folder).map_err(say)?;
            // (Numbered, for two within a second: by their names they are in order.)
            let name = stamp(SystemTime::now());
            let to = (0..).map(|n| folder.join(format!("{name}-{n:03}.ini"))).find(|p| !p.exists()).unwrap();
            std::fs::write(&to, written(self.list, (self.title, self.notes), &l.values, &l.unknown)).map_err(say)?;
            let (_, all) = self.copies();
            all.iter().take(all.len().saturating_sub(KEPT)).for_each(|p| {
                let _ = std::fs::remove_file(p);
            });
        }
        l.values.retain(|k, _| !keys.is_empty() && !keys.contains(k));
        l.now.retain(|k, _| !keys.is_empty() && !keys.contains(k));
        self.write(&mut l)?;
        drop(l);
        Ok(self.changed_since(before))
    }
    /// Brings back what was there before the last reset that changed anything.
    pub fn back(&self) -> Result<Vec<&'static str>, String> {
        let before: Vec<String> = self.list.iter().map(|s| self.get(s.key)).collect();
        for p in self.copies().1.iter().rev() {
            let Ok(t) = std::fs::read_to_string(p) else { continue };
            self.take(t);
            let changed = self.changed_since(before.clone());
            if !changed.is_empty() {
                // (The file still has what is there now.)
                self.state.lock().unwrap().text.clear();
                self.keep()?;
                return Ok(changed);
            }
        }
        Err("there is nothing to bring back".into())
    }
    fn changed_since(&self, before: Vec<String>) -> Vec<&'static str> {
        let l: Vec<&'static str> = self.list.iter().zip(before).filter(|(s, was)| self.get(s.key) != *was).map(|(s, _)| s.key).collect();
        if !l.is_empty() {
            self.changes.fetch_add(1, Relaxed);
        }
        l
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const fn one(key: &'static str, kind: Kind, default: &'static str) -> Setting {
        Setting { key, label: "One", help: "it does something", kind, default, next_start: false }
    }
    fn shout(v: &str) -> Result<String, String> {
        if v.is_empty() { Err("nothing to shout".into()) } else { Ok(v.to_uppercase()) }
    }
    static LIST: [Setting; 7] = [
        one("display.limit", Kind::Number(&["display", "none"], 20, 1000), "display"),
        one("display.size", Kind::Size(&["display"]), "display"),
        one("display.v_sync", Kind::Switch, "on"),
        one("sound.speakers", Kind::Choice(&["auto", "stereo", "surround"]), "auto"),
        one("sound.device", Kind::Text, ""),
        one("sound.volume", Kind::Number(&[], 0, 100), "100"),
        Setting { help: "", ..one("words.shout", Kind::Checked(shout), "HO") },
    ];
    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("settings-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn values_fit_their_kind() {
        let f = |i: usize, v: &str| fit(&LIST[i], v).ok();
        assert_eq!(f(0, "144").as_deref(), Some("144"));
        assert_eq!(f(0, " None ").as_deref(), Some("none"));
        assert_eq!((f(0, "5"), f(0, "fast")), (None, None));
        assert_eq!(f(1, "2560 x 1440").as_deref(), Some("2560x1440"));
        assert_eq!((f(1, "2560x1441"), f(1, "99999x99999"), f(1, "2560")), (None, None, None));
        assert_eq!(f(2, "Yes").as_deref(), Some("on"));
        assert_eq!(f(3, "STEREO").as_deref(), Some("stereo"));
        assert!(fit(&LIST[3], "loud").unwrap_err().contains("auto, stereo or surround"));
        assert_eq!((f(6, "hey").as_deref(), f(6, " ")), (Some("HEY"), None));
        // Each comes with something it may be.
        assert!(LIST.iter().all(|s| fit(s, s.default).as_deref() == Ok(s.default)));
    }

    #[test]
    fn the_file_keeps_what_it_doesnt_know_and_whats_wrong_doesnt_count() {
        let d = folder("unknown");
        let file = d.join("settings.ini");
        std::fs::write(&file, "; mine\n[display]\nLimit = 30\nlimit=90\nsize = huge\n[later]\nthing = 7 and more\n").unwrap();
        let (s, wrong) = Settings::open(&LIST, "Settings.", &[("sound", "What is heard.")], &file);
        assert!(!s.first());
        assert_eq!((s.number("display.limit"), s.get("display.size").as_str()), (Some(90), "display"));
        assert_eq!(wrong.len(), 1, "{wrong:?}");
        assert_eq!(s.set("sound.speakers", "Stereo"), Ok(true));
        let t = std::fs::read_to_string(&file).unwrap();
        assert!(t.contains("[sound]\n# What is heard.\n") && t.contains("[later]\nthing = 7 and more\n") && t.contains("limit = 90\n") && t.contains("speakers = stereo\n"), "{t}");
        assert_eq!(s.not_as_they_come(), ["display.limit=90", "sound.speakers=stereo"]);
        // Read again it is the same.
        let (s, wrong) = Settings::open(&LIST, "Settings.", &[("sound", "What is heard.")], &file);
        assert_eq!((s.get("sound.speakers").as_str(), wrong.len()), ("stereo", 0));
        assert_eq!(s.set("sound.speakers", "stereo"), Ok(false));
        assert!(s.set("sound.speakers", "loud").is_err() && s.set("sound.louder", "on").is_err());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_file_that_cant_be_read_is_never_written_over() {
        let d = folder("unread");
        let file = d.join("settings.ini");
        // (Here: a folder in its place.)
        std::fs::create_dir(&file).unwrap();
        let (s, wrong) = Settings::open(&LIST, "Settings.", &[("sound", "What is heard.")], &file);
        assert!(!s.first() && wrong.len() == 1, "{wrong:?}");
        assert!(s.set("sound.volume", "40").is_err() && s.keep().is_err() && s.reset(&[]).is_err() && file.is_dir());
        // Once it can be read what it holds goes along with the change.
        std::fs::remove_dir(&file).unwrap();
        std::fs::write(&file, "[display]\nlimit = 90\n").unwrap();
        assert_eq!(s.set("sound.volume", "40"), Ok(true));
        let t = std::fs::read_to_string(&file).unwrap();
        assert!(t.contains("limit = 90\n") && t.contains("volume = 40\n"), "{t}");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_wish_for_one_run_is_not_written() {
        let d = folder("now");
        let file = d.join("settings.ini");
        let (s, _) = Settings::open(&LIST, "Settings.", &[("sound", "What is heard.")], &file);
        assert!(s.first() && !file.exists());
        assert_eq!(s.only_now("display.limit", "60"), Ok(true));
        assert_eq!((s.number("display.limit"), s.changes()), (Some(60), 1));
        s.set("sound.volume", "40").unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("limit = display\n"));
        // Changed by the player it is theirs.
        s.set("display.limit", "120").unwrap();
        assert_eq!(s.number("display.limit"), Some(120));
        assert!(std::fs::read_to_string(&file).unwrap().contains("limit = 120\n"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn changes_from_outside_are_seen() {
        let d = folder("outside");
        let file = d.join("settings.ini");
        let (s, _) = Settings::open(&LIST, "Settings.", &[("sound", "What is heard.")], &file);
        s.keep().unwrap();
        assert_eq!(s.look(), (vec![], vec![]));
        let t = std::fs::read_to_string(&file).unwrap().replace("volume = 100", "volume = 55").replace("v_sync = on", "v_sync = maybe");
        std::fs::write(&file, t).unwrap();
        // (A clock of coarse steps could give both the same time.)
        s.state.lock().unwrap().stamp = None;
        let (changed, wrong) = s.look();
        assert_eq!((changed, wrong.len(), s.number("sound.volume"), s.on("display.v_sync")), (vec!["sound.volume"], 1, Some(55), true));
        assert_eq!(s.look().0.len(), 0);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_reset_can_be_taken_back() {
        let d = folder("reset");
        let file = d.join("settings.ini");
        let (s, _) = Settings::open(&LIST, "Settings.", &[("sound", "What is heard.")], &file);
        assert!(s.back().is_err());
        s.set("sound.volume", "40").unwrap();
        s.set("display.v_sync", "off").unwrap();
        assert_eq!(s.reset(&["sound.volume"]), Ok(vec!["sound.volume"]));
        assert_eq!((s.number("sound.volume"), s.on("display.v_sync")), (Some(100), false));
        assert_eq!(s.reset(&[]), Ok(vec!["display.v_sync"]));
        assert_eq!(s.reset(&[]), Ok(vec![]));
        // (What the last one took, then what the one before it took.)
        assert_eq!(s.back(), Ok(vec!["display.v_sync"]));
        assert_eq!((s.on("display.v_sync"), s.number("sound.volume")), (false, Some(100)));
        assert!(std::fs::read_to_string(&file).unwrap().contains("v_sync = off\n"));
        for n in 0..14 {
            s.set("sound.volume", &n.to_string()).unwrap();
            s.reset(&["sound.volume"]).unwrap();
        }
        assert_eq!(s.copies().1.len(), KEPT);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn times_are_dates() {
        let at = |s: u64| stamp(UNIX_EPOCH + std::time::Duration::from_secs(s));
        assert_eq!((at(0).as_str(), at(951_782_400).as_str()), ("19700101-000000", "20000229-000000"));
        assert_eq!(at(1_798_055_101), "20261223-194501");
    }
}
