//! Where the player's things lie.
//!
//! - **Installed**, as a download comes: settings, saves and their backups in the system's place for what belongs to the player (`%APPDATA%\ISS`,
//!   `~/.local/share/iss`, `~/Library/Application Support/ISS`); what can be made again (programs for the graphics card, logs) in its place for that
//!   (`%LOCALAPPDATA%\ISS`, `~/.cache/iss`, `~/Library/Caches/ISS`). Updating is unzipping: nothing of the player's lies among the program's files.
//! - **Portable**, with a file `portable.txt` beside the program (whatever is in it): everything in the folder `user` beside it. (A new version in another folder: `carry`.)
//! - **In one folder**, `--own <folder>` for the game's program or `ISS_HOME` for both: everything there. For tests and development.

use std::path::{Path, PathBuf};

/// The file beside the program that makes it portable.
pub const PORTABLE: &str = "portable.txt";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Installed,
    Portable,
    OneFolder,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Paths {
    pub how: How,
    /// What is the player's: settings, saves, their backups.
    pub user: PathBuf,
    /// What can be made again: programs for the graphics card, logs.
    pub made: PathBuf,
}

/// How many logs are kept.
const LOGS: usize = 10;
/// The file in the player's folder that the game holds locked while it runs. What it says stays there when the PC goes down with it (`RUNNING`), and is taken back at an end. (After the owner's
/// First Light port, `crates/config/src/paths.rs`.)
pub const LOCK: &str = "running.lock";
pub const RUNNING: &str = "running";
/// Whether the game runs just now, and whether it was cut off the last time (told once).
pub fn last_run(user: &Path) -> (bool, bool) {
    let Ok(f) = std::fs::File::options().read(true).write(true).open(user.join(LOCK)) else { return (false, false) };
    if matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock)) {
        return (true, false);
    }
    let mut t = String::new();
    let _ = std::io::Read::read_to_string(&mut &f, &mut t);
    let cut = t.trim() == RUNNING;
    if cut {
        let _ = f.set_len(0);
    }
    (false, cut)
}

impl Paths {
    /// For a program at `exe`, by the rules above.
    pub fn of(exe: &Path) -> Paths {
        let beside = exe.parent().map(Path::to_path_buf).unwrap_or_default();
        if let Some(home) = var("ISS_HOME") {
            return Paths::in_one(&home);
        }
        if beside.join(PORTABLE).is_file() {
            return Paths { how: How::Portable, ..Paths::in_one(&beside.join("user")) };
        }
        let (user, made) = systems();
        // (No such places at all: beside the program then.)
        let or = |p: Option<PathBuf>| p.unwrap_or_else(|| beside.join("user"));
        Paths { how: How::Installed, user: or(user), made: or(made) }
    }
    pub fn here() -> Paths {
        Paths::of(&std::env::current_exe().unwrap_or_default())
    }
    /// Where an installed copy has them, wherever its program lies. None: this system has no such places.
    pub fn installed() -> Option<Paths> {
        let (user, made) = systems();
        Some(Paths { how: How::Installed, user: user?, made: made? })
    }
    pub fn in_one(folder: &Path) -> Paths {
        Paths { how: How::OneFolder, user: folder.into(), made: folder.into() }
    }
    pub fn settings(&self) -> PathBuf {
        self.user.join("settings.ini")
    }
    pub fn logs(&self) -> PathBuf {
        self.made.join("logs")
    }
    /// The file this start's log goes to, with the oldest let go. In one folder it is always the same, with the one before beside it.
    pub fn log(&self, now: std::time::SystemTime) -> PathBuf {
        if self.how == How::OneFolder {
            let _ = std::fs::create_dir_all(&self.user);
            let new = self.user.join("iss.log");
            let _ = std::fs::rename(&new, self.user.join("iss-before.log"));
            return new;
        }
        let _ = std::fs::create_dir_all(self.logs());
        let l = logs(&self.logs());
        l.iter().take((l.len() + 1).saturating_sub(LOGS)).for_each(|p| {
            let _ = std::fs::remove_file(p);
        });
        self.logs().join(format!("{}.log", saves::stamp(now)))
    }
    /// The newest log there is.
    pub fn last_log(&self) -> Option<PathBuf> {
        logs(if self.how == How::OneFolder { &self.user } else { &self.made }.join(if self.how == How::OneFolder { "" } else { "logs" }).as_path()).pop()
    }
    /// What the port has made on the disk and can make again, as far as it is there, each by its name.
    pub fn makes(&self) -> Vec<PathBuf> {
        ["programs", "driver-cache", "ngx", "logs", "prepare.log"].iter().map(|n| self.made.join(n)).filter(|p| p.exists()).collect()
    }
    /// What belongs to the settings, as far as it is there.
    pub fn sets(&self) -> Vec<PathBuf> {
        ["settings.ini", "settings-before-reset", "safe-mode.ini", "safe-mode-before-reset"].iter().map(|n| self.user.join(n)).filter(|p| p.exists()).collect()
    }
}
/// The logs in a folder, the oldest first.
fn logs(at: &Path) -> Vec<PathBuf> {
    let mut l: Vec<PathBuf> = std::fs::read_dir(at).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "log")).collect();
    l.sort_by_key(|p| (p.file_stem().is_some_and(|n| n == "iss"), p.clone()));
    l
}
fn var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}
/// The player's own folder of the system.
fn home() -> Option<PathBuf> {
    var(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
}
/// The system's places for what is the player's and for what can be made again.
fn systems() -> (Option<PathBuf>, Option<PathBuf>) {
    if cfg!(windows) {
        (var("APPDATA").map(|p| p.join("ISS")), var("LOCALAPPDATA").map(|p| p.join("ISS")))
    } else if cfg!(target_os = "macos") {
        (home().map(|h| h.join("Library/Application Support/ISS")), home().map(|h| h.join("Library/Caches/ISS")))
    } else {
        let at = |v: &str, else_in: &str| var(v).or_else(|| home().map(|h| h.join(else_in))).map(|p| p.join("iss"));
        (at("XDG_DATA_HOME", ".local/share"), at("XDG_CACHE_HOME", ".cache"))
    }
}

/// A text for a log, without the name the player has on this PC: their own folder becomes `~`.
pub fn nobodys(text: &str) -> String {
    let Some(h) = home().map(|h| h.to_string_lossy().into_owned()).filter(|h| h.len() > 3) else { return text.into() };
    let mut out = String::new();
    let mut rest = text;
    // (Either kind of slash, whatever the letters' case: as the systems themselves take paths.)
    let same = |c: char| match c { '\\' => '/', c => c.to_ascii_lowercase() };
    let wanted: Vec<char> = h.chars().map(same).collect();
    while let Some(c) = rest.chars().next() {
        let mut k = 0;
        let fits = wanted.iter().all(|w| rest[k..].chars().next().filter(|c| same(*c) == *w).map(|c| k += c.len_utf8()).is_some());
        // (Not a longer name that only begins alike.)
        if fits && !rest[k..].starts_with(|c: char| c.is_alphanumeric()) {
            out.push('~');
            rest = &rest[k..];
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portable_by_a_file_beside_it() {
        let d = std::env::temp_dir().join(format!("iss-paths-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = Paths::of(&d.join("iss.exe"));
        assert_eq!(p.how, How::Installed);
        assert!(!p.user.starts_with(&d) && !p.made.starts_with(&d));
        std::fs::write(d.join(PORTABLE), "").unwrap();
        let p = Paths::of(&d.join("iss.exe"));
        assert_eq!((p.how, p.user.as_path(), p.made.as_path()), (How::Portable, d.join("user").as_path(), d.join("user").as_path()));
        // Ten logs stay, the newest is the last.
        for n in 0..14 {
            let f = p.log(std::time::UNIX_EPOCH + std::time::Duration::from_secs(n * 100));
            std::fs::write(f, "x").unwrap();
        }
        assert_eq!(logs(&p.logs()).len(), LOGS);
        assert!(p.last_log().unwrap().ends_with("19700101-002140.log"));
        assert_eq!(p.makes(), [p.logs()]);
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn nobodys_name_is_in_a_log() {
        let h = home().unwrap().to_string_lossy().into_owned();
        assert_eq!(nobodys(&format!("saves: in {h}\\Saved Games, {}/x", h.to_uppercase().replace('\\', "/"))), "saves: in ~\\Saved Games, ~/x");
        assert_eq!(nobodys(&format!("{h}more")), format!("{h}more"));
        assert_eq!(nobodys("nothing é of it"), "nothing é of it");
    }
    #[test]
    fn a_run_that_was_cut_off_is_told_once() {
        let d = std::env::temp_dir().join(format!("iss-lock-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(last_run(&d), (false, false));
        std::fs::write(d.join(LOCK), RUNNING).unwrap();
        let held = std::fs::File::options().write(true).open(d.join(LOCK)).unwrap();
        held.try_lock().unwrap();
        assert_eq!(last_run(&d), (true, false));
        drop(held);
        assert_eq!((last_run(&d), last_run(&d)), ((false, true), (false, false)));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
