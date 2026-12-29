//! A new version goes on where the one before it left off.
//!
//! As a download comes, the player's things lie in the system's places for them (`paths`), which every version reads: there is nothing to do. A portable copy has them in its own folder, so
//! a new version unzipped into another folder would begin empty. So at its first start it looks for the copy used last in the folders beside its own, or, where it is portable itself,
//! for what an installed one has, and takes over what is the player's (`here`). Nothing is taken away there. Game files are never copied: the settings say where they are.
//!
//! (From the owner's First Light port, `crates/config/src/carry.rs`, c9f1581, which has it from the SOTC port.)

use crate::paths::{How, PORTABLE, Paths};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The programs whose folder is a copy of the port.
const PROGRAMS: [&str; 2] = ["iss", "iss-launcher"];
/// What isn't taken along: the port makes it anew.
const ITS_OWN: [&str; 6] = ["programs", "driver-cache", "ngx", "logs", "prepare.log", crate::paths::LOCK];
/// But for these, which it learned from play.
const LEARNED: [&str; 5] = ["used.txt", "formats.txt", "images.txt", "fetches.txt", "pipelines.txt"];

/// Another copy's things.
#[derive(Clone, Debug, PartialEq)]
struct Earlier {
    folder: PathBuf,
    paths: Paths,
}

/// Nothing of the player's is there yet.
fn is_new(p: &Paths) -> bool {
    !p.settings().exists() && std::fs::read_dir(p.user.join("saves")).map_or(true, |mut d| d.next().is_none())
}
fn has_the_port(folder: &Path) -> bool {
    PROGRAMS.iter().any(|p| folder.join(format!("{p}{}", std::env::consts::EXE_SUFFIX)).is_file())
}
/// When a copy was last used.
fn last_used(user: &Path) -> SystemTime {
    ["settings.ini", "saves"].iter().filter_map(|n| user.join(n).metadata().and_then(|m| m.modified()).ok()).max().unwrap_or(SystemTime::UNIX_EPOCH)
}
/// The copy used last among those beside this one's folder; `installed`: what an installed copy has, if that isn't this one's too.
fn find(folder: &Path, installed: Option<Paths>) -> Option<Earlier> {
    let same = |p: &Path| p.canonicalize().ok() == folder.canonicalize().ok();
    let beside = folder.parent().and_then(|p| std::fs::read_dir(p).ok()).into_iter().flatten().flatten().map(|e| e.path());
    let mut l: Vec<Earlier> = beside
        .filter(|d| d.join(PORTABLE).is_file() && d.join("user").join("settings.ini").is_file() && has_the_port(d) && !same(d))
        .map(|d| Earlier { paths: Paths { how: How::Portable, ..Paths::in_one(&d.join("user")) }, folder: d })
        .collect();
    l.extend(installed.filter(|p| p.settings().is_file()).map(|p| Earlier { folder: p.user.clone(), paths: p }));
    l.into_iter().max_by_key(|e| last_used(&e.paths.user))
}
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let kind = std::fs::symlink_metadata(from)?.file_type();
    if kind.is_dir() {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            copy(&e.path(), &to.join(e.file_name()))?;
        }
    } else if kind.is_file() && !to.exists() {
        // (Whole or not at all, whatever happens meanwhile.)
        let half = to.with_extension("half");
        std::fs::copy(from, &half)?;
        // (A virus scanner that looks at it just then is waited for.)
        files::patiently(std::time::Duration::from_secs(3), || std::fs::rename(&half, to))?;
    }
    Ok(())
}
/// Takes over what is the player's; what is there already stays. The settings come last: with them a copy isn't new any more.
fn take(from: &Paths, to: &Paths) -> io::Result<()> {
    std::fs::create_dir_all(&to.user)?;
    let mut l: Vec<PathBuf> = std::fs::read_dir(&from.user)?.flatten().map(|e| e.path()).collect();
    l.retain(|p| p.file_name().is_some_and(|n| !ITS_OWN.iter().any(|o| n == *o)) && p.extension().is_none_or(|e| e != "log" && e != "half"));
    l.sort_by_key(|p| p.ends_with("settings.ini"));
    let learned = LEARNED.iter().map(|n| (from.made.join("programs").join(n), to.made.join("programs").join(n))).filter(|x| x.0.is_file());
    for (a, b) in learned {
        std::fs::create_dir_all(to.made.join("programs"))?;
        copy(&a, &b)?;
    }
    l.iter().try_for_each(|p| copy(p, &to.user.join(p.file_name().unwrap_or_default())))
}

/// What became of it: the folder something was taken over from, and what went wrong.
#[derive(Clone, Debug, PartialEq)]
pub struct Taken {
    pub from: PathBuf,
    pub wrong: Option<String>,
}
/// Where the player's things lie for the program at `exe`, with those of an earlier copy taken over where this one has none yet.
pub fn here(exe: &Path) -> (Paths, Option<Taken>) {
    let p = Paths::of(exe);
    let folder = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    // (Not in a folder of programs just built, nor where everything was given a place of its own.)
    if p.how == How::OneFolder || !is_new(&p) || !has_the_port(&folder) {
        return (p, None);
    }
    let installed = (p.how == How::Portable).then(Paths::installed).flatten();
    let Some(e) = find(&folder, installed) else { return (p, None) };
    // (What was portable stays so.)
    let made = if p.how == How::Installed { std::fs::write(folder.join(PORTABLE), "").map(|_| Paths::of(exe)) } else { Ok(p.clone()) };
    let wrong = made.as_ref().map_err(|e| e.to_string()).and_then(|p| take(&e.paths, p).map_err(|e| e.to_string())).err();
    (made.unwrap_or(p), Some(Taken { from: e.folder, wrong }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    fn exe(folder: &Path) -> PathBuf {
        folder.join(format!("iss{}", std::env::consts::EXE_SUFFIX))
    }
    fn read(p: PathBuf) -> Option<String> {
        std::fs::read_to_string(p).ok()
    }

    #[test]
    fn a_portable_copy_goes_on_in_a_new_folder() {
        let t = std::env::temp_dir().join(format!("iss-carry-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let (old, older, new) = (t.join("ISS 1.0"), t.join("ISS 0.9"), t.join("ISS 1.1"));
        for (d, volume) in [(&older, "50"), (&old, "60")] {
            put(&exe(d), "");
            put(&d.join(PORTABLE), "");
            put(&d.join("user/settings.ini"), volume);
            // (The files' times are what tells them apart.)
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        let user = old.join("user");
        for (n, what) in [("saves/infamousssAuto0/dis.dat", "save"), ("trophies.txt", "3"), ("programs/used.txt", "names"), ("programs/x/programs.bin", "large"), ("logs/a.log", "log"), ("iss.log", "log")] {
            put(&user.join(n), what);
        }
        // (Another port's folder, and one of downloads.)
        put(&t.join("other/sotc.exe"), "");
        put(&t.join("other/user/settings.ini"), "0");
        put(&exe(&new), "");
        put(&new.join(PORTABLE), "");
        let p = Paths { how: How::Portable, ..Paths::in_one(&new.join("user")) };
        assert!(is_new(&p));
        let e = find(&new, None).unwrap();
        assert_eq!(e.folder, old);
        take(&e.paths, &p).unwrap();
        let has = |n: &str| read(new.join("user").join(n));
        assert_eq!([has("settings.ini"), has("saves/infamousssAuto0/dis.dat"), has("trophies.txt"), has("programs/used.txt")], ["60", "save", "3", "names"].map(|s| Some(s.to_string())));
        assert_eq!([has("programs/x/programs.bin"), has("logs/a.log"), has("iss.log")], [None, None, None]);
        assert_eq!(read(user.join("saves/infamousssAuto0/dis.dat")).as_deref(), Some("save"));
        // Once: from then on it has its own.
        assert!(!is_new(&p));
        put(&user.join("settings.ini"), "70");
        take(&e.paths, &p).unwrap();
        assert_eq!(has("settings.ini").as_deref(), Some("60"));
        // Nothing beside it, and nothing installed: it begins by itself.
        put(&exe(&t.join("alone/ISS")), "");
        assert_eq!(find(&t.join("alone/ISS"), None), None);
        std::fs::remove_dir_all(&t).unwrap();
    }
}
