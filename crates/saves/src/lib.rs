//! A game's saves, each a folder with its files: copies of all of them at intervals, bringing one of those back, and saves that come from elsewhere.
//!
//! Nothing here knows what a save holds. **Nothing gets lost**: before copies are brought back, the saves of that moment are copied too; what is written or brought back
//! is whole beside the old ones before it takes their place (`place`). **Nothing else is touched**: the player may keep the saves among other things, and which are the game's its own rule says (`Ours`).
//!
//! (The rules after the owner's SOTC port, `crates/config/src/saves.rs`.)

mod place;
pub use place::*;

use std::collections::BTreeMap;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A time as `20261224-021503` (UTC), the name of the copies made then.
pub fn stamp(t: SystemTime) -> String {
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
/// The time such a name says (what follows it doesn't matter).
pub fn stamped(name: &str) -> Option<SystemTime> {
    let n = |from: usize, to: usize| name.get(from..to)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(4, 6)?, n(6, 8)?);
    let (h, min, s) = (n(9, 11)?, n(11, 13)?, n(13, 15)?);
    if name.as_bytes().get(8) != Some(&b'-') || !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 || min > 59 || s > 60 {
        return None;
    }
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + d - 1 - 719_468;
    u64::try_from(days * 86400 + h * 3600 + min * 60 + s).ok().map(|s| UNIX_EPOCH + Duration::from_secs(s))
}

/// Whether a save of this name, whose files lie there, is the game's. The player may have chosen a folder with other things in it: those are nobody's business, neither copied nor taken along, and never
/// removed or written over.
///
/// (Until 2026-12-29 everything in it counted as saves. With a folder like Documents all of it was copied at the start, and bringing a backup back removed every folder that wasn't in that. Found in the owner's
/// First Light port, d77b826, where it goes by the names alone.)
pub type Ours = fn(&str, &Path) -> bool;

/// What lies in a folder of saves: each file by its way from there, in order, and where it is read now. (Half written ones, `.new`, aren't there yet; what is whole and
/// waits beside its place is there already.) `ours`: only the game's saves right in it; none: everything, however deep.
fn files_in(of: &Path, ours: Option<Ours>) -> BTreeMap<PathBuf, PathBuf> {
    fn into(at: &Path, way: &Path, l: &mut BTreeMap<PathBuf, PathBuf>, deep: u32, ours: Option<Ours>) {
        let mut all: Vec<(PathBuf, String)> = std::fs::read_dir(at).into_iter().flatten().flatten().map(|e| (e.path(), e.file_name().to_string_lossy().into_owned())).collect();
        // (What waits comes behind what it takes the place of, the newest last.)
        all.sort_by_key(|(_, name)| beside_what(name).map(|b| b.1));
        for (path, name) in all {
            if path.is_dir() {
                let to = match beside_what(&name) {
                    None => &name,
                    Some((save, _)) if path.join(WHOLE).is_file() => save,
                    Some(_) => continue,
                };
                if deep < 8 && ours.is_none_or(|o| o(to, &path)) {
                    into(&path, &way.join(to), l, deep + 1, None);
                }
            } else if ours.is_none() && path.extension().is_none_or(|e| e != "new") && name != WHOLE && name != HALF {
                l.insert(way.join(name), path);
            }
        }
    }
    let mut l = BTreeMap::new();
    into(of, Path::new(""), &mut l, 0, ours);
    l
}
/// The same files with the same bytes.
fn alike(a: &Path, b: &Path, ours: Ours) -> bool {
    let (x, y) = (files_in(a, Some(ours)), files_in(b, Some(ours)));
    x.keys().eq(y.keys()) && x.values().zip(y.values()).all(|f| matches!((std::fs::read(f.0), std::fs::read(f.1)), (Ok(a), Ok(b)) if a == b))
}
fn copied(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir_all(to.parent().unwrap_or(to))?;
    files::patiently(SHORT, || std::fs::copy(from, to)).map(|_| ())
}
/// Which save a file belongs to, by its way from the folder of saves. (None: it lies right in that.)
fn save_of(way: &Path) -> Option<&str> {
    match (way.components().next(), way.components().count()) {
        (Some(Component::Normal(n)), 2..) => n.to_str(),
        _ => None,
    }
}
/// The place of a save is free for the game's: nothing is there, or the game's own.
pub fn is_free(saves: &Path, name: &str, ours: Ours) -> io::Result<()> {
    let at = saves.join(name);
    if !at.exists() || ours(name, &at) { Ok(()) } else { Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{name} is another game's"))) }
}

/// In a folder of copies that isn't whole yet, or isn't any more.
const HALF: &str = ".half";
/// Saves as they were at some time.
#[derive(Clone, Debug, PartialEq)]
pub struct Copies {
    pub folder: PathBuf,
    pub when: SystemTime,
    /// The saves' folders in it.
    pub saves: Vec<PathBuf>,
}
/// All copies there are that have saves of the game's, the newest first.
pub fn copies(kept: &Path, ours: Ours) -> Vec<Copies> {
    whole(kept).into_iter().filter_map(|(folder, when)| {
        let mut saves: Vec<PathBuf> = std::fs::read_dir(&folder).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir() && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| ours(n, p))).collect();
        saves.sort();
        (!saves.is_empty()).then_some(Copies { folder, when, saves })
    }).collect()
}
/// The folders of whole copies, the newest first, whatever is in them.
fn whole(kept: &Path) -> Vec<(PathBuf, SystemTime)> {
    let mut l: Vec<_> = std::fs::read_dir(kept).into_iter().flatten().flatten().map(|e| e.path()).filter_map(|p| {
        let when = stamped(p.file_name()?.to_str()?).filter(|_| p.is_dir() && !p.join(HALF).exists())?;
        Some((p, when))
    }).collect();
    l.sort_by(|a, b| b.0.cmp(&a.0));
    l
}
/// Copies all saves as they are now, and lets the oldest copies go beyond `most`. None: there is nothing, or nothing new since the last ones.
///
/// (A mark says that they aren't whole yet, and goes last. Until 2026-12-29 their folder got its name at the end instead, which Windows refuses while a virus scanner looks at what was just written: `local/run/rain4`.)
pub fn copy(saves: &Path, kept: &Path, now: SystemTime, most: usize, ours: Ours) -> io::Result<Option<PathBuf>> {
    // (What was left half done, `half-` before its name in earlier versions.)
    for p in std::fs::read_dir(kept).into_iter().flatten().flatten().map(|e| e.path()) {
        if p.join(HALF).exists() || p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("half-")) {
            let _ = std::fs::remove_dir_all(&p);
        }
    }
    let l = files_in(saves, Some(ours));
    if l.is_empty() || copies(kept, ours).first().is_some_and(|c| alike(saves, &c.folder, ours)) {
        return Ok(None);
    }
    let name = stamp(now);
    // (Several in one second have an order all the same.)
    let to = (1..).map(|n| kept.join(if n == 1 { name.clone() } else { format!("{name}-{n}") })).find(|p| !p.exists()).unwrap();
    std::fs::create_dir_all(&to)?;
    let half = |p: &Path| files::patiently(SHORT, || std::fs::write(p.join(HALF), ""));
    let all = half(&to).and_then(|()| l.iter().try_for_each(|(way, lies)| copied(lies, &to.join(way)))).and_then(|()| files::patiently(PATIENCE, || std::fs::remove_file(to.join(HALF))));
    if let Err(e) = all {
        let _ = std::fs::remove_dir_all(&to);
        return Err(e);
    }
    // (One that can't go just now goes the next time.)
    for (old, _) in whole(kept).into_iter().skip(most.max(1)) {
        let _ = half(&old).and_then(|()| std::fs::remove_dir_all(old));
    }
    Ok(Some(to))
}
/// Brings copies back in the place of the saves there are, which are copied first. What else lies among them stays. An error: nothing was changed.
pub fn restore(from: &Path, saves: &Path, kept: &Path, now: SystemTime, most: usize, ours: Ours) -> io::Result<()> {
    let l: Vec<(String, PathBuf, PathBuf)> = files_in(from, Some(ours)).into_iter().filter_map(|(way, lies)| Some((save_of(&way)?.to_string(), way, lies))).collect();
    if l.is_empty() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "there are no saves in it"));
    }
    // Each is whole beside its place before the first goes there.
    let mut new: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut all = || {
        l.iter().try_for_each(|(save, ..)| is_free(saves, save, ours))?;
        std::fs::create_dir_all(saves)?;
        for (save, way, lies) in &l {
            if !new.contains_key(save) {
                new.insert(save.clone(), beside(&saves.join(save))?);
            }
            copied(lies, &new[save].join(way.strip_prefix(save).unwrap_or(way)))?;
        }
        // (Only now may the oldest copies go: what is brought back could be one of them.)
        copy(saves, kept, now, most, ours)?;
        new.values().try_for_each(|p| mark(p, true))
    };
    if let Err(e) = all() {
        new.values().for_each(|p| drop(gone(p, SHORT)));
        return Err(e);
    }
    // (From here on they are the saves. One that somebody holds is read where it lies until it can go to its place, and one that wasn't among them stays if it can't be taken away.)
    for save in new.keys() {
        let _ = settle(&saves.join(save));
    }
    for e in std::fs::read_dir(saves)?.flatten().filter(|e| e.path().is_dir()) {
        let name = e.file_name().to_string_lossy().into_owned();
        let save = beside_what(&name).map_or(name.as_str(), |b| b.0);
        if ours(save, &e.path()) && !new.contains_key(save) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    Ok(())
}

/// All saves go along into another folder, those there were stay. What couldn't, and why.
pub fn go_along(from: &Path, to: &Path, ours: Ours) -> Vec<(PathBuf, io::Error)> {
    let l = files_in(from, Some(ours));
    // (Asked before the first goes: what has come there is the game's from then on.)
    let taken: BTreeMap<&str, io::Error> = l.keys().filter_map(|w| save_of(w)).filter_map(|n| Some((n, is_free(to, n, ours).err()?))).collect();
    l.iter().filter_map(|(way, lies)| match save_of(way).and_then(|n| taken.get(n)) {
        Some(e) => Some((way.clone(), io::Error::new(e.kind(), e.to_string()))),
        None => copied(lies, &to.join(way)).err().map(|e| (way.clone(), e)),
    }).collect()
}

/// The folders under `at` with a file of that name: saves somebody put there, in whatever folders they came.
pub fn found(at: &Path, file: &str) -> Vec<PathBuf> {
    let mut l: Vec<PathBuf> = files_in(at, None).into_keys().filter(|f| f.file_name().is_some_and(|n| n.eq_ignore_ascii_case(file))).filter_map(|f| Some(at.join(f.parent()?))).collect();
    l.dedup();
    l
}

/// The texts of a `param.sfo`, the console's own record about a save: names and what they say. (0x00, "PSF", a version, where the names begin, where the
/// values do, how many; then 16 bytes each: the name's place, the kind (0x0204: a text), how long, the room for it, the value's place.)
pub fn about(sfo: &[u8]) -> Vec<(String, String)> {
    let word = |at: usize| Some(u32::from_le_bytes(sfo.get(at..at + 4)?.try_into().ok()?) as usize);
    let text = |at: usize, most: usize| {
        let b = sfo.get(at..(at + most).min(sfo.len()))?;
        Some(String::from_utf8_lossy(b.split(|c| *c == 0).next()?).into_owned())
    };
    let read = || {
        if sfo.get(..4)? != b"\0PSF" {
            return None;
        }
        let (names, values, n) = (word(8)?, word(12)?, word(16)?.min(256));
        Some((0..n).filter_map(|i| {
            let at = 20 + i * 16;
            let kind = word(at)?;
            (kind >> 16 == 0x0204).then_some(())?;
            Some((text(names + (kind & 0xffff), 64)?, text(values + word(at + 12)?, word(at + 4)?)?))
        }).collect())
    };
    read().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }
    #[test]
    fn times_and_their_names() {
        for (s, name) in [(1_798_078_503, "20261224-021503"), (951_782_400, "20000229-000000"), (0, "19700101-000000")] {
            assert_eq!((stamp(at(s)), stamped(name)), (name.to_string(), Some(at(s))));
        }
        assert_eq!(stamped("20261224-021503-2"), Some(at(1_798_078_503)));
        assert_eq!([stamped("half-20261224-021503"), stamped("20261324-021503"), stamped("notes")], [None; 3]);
    }
    #[test]
    fn copies_come_back_and_nothing_gets_lost() {
        let t = std::env::temp_dir().join(format!("saves-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let (saves, kept) = (t.join("saves"), t.join("kept"));
        let write = |name: &str, what: &str| {
            std::fs::create_dir_all(saves.join(name)).unwrap();
            std::fs::write(saves.join(name).join("data"), what).unwrap();
        };
        let read = |name: &str| std::fs::read_to_string(saves.join(name).join("data")).ok();
        // Other things in the folder the player chose, and another game's save of the same name: never copied, never taken away.
        let ours: Ours = |n, at| ["one", "two", "three"].contains(&n) && std::fs::read_to_string(at.join("data")).is_ok_and(|t| t != "another game's");
        write("holidays", "pictures");
        write("letters.new3", "half a letter");
        write("three", "another game's");
        std::fs::write(saves.join("note.txt"), "mine").unwrap();
        let others = || read("holidays").as_deref() == Some("pictures") && read("letters.new3").is_some() && read("three").as_deref() == Some("another game's") && saves.join("note.txt").is_file();
        assert_eq!(copy(&saves, &kept, at(1000), 3, ours).unwrap(), None);
        write("one", "first");
        let first = copy(&saves, &kept, at(1000), 3, ours).unwrap().unwrap();
        assert_eq!(std::fs::read_dir(&first).unwrap().count(), 1);
        // Nothing new: no more copies. Half written files don't count.
        std::fs::write(saves.join("one").join("data.new"), "half").unwrap();
        assert_eq!(copy(&saves, &kept, at(2000), 3, ours).unwrap(), None);
        std::fs::remove_file(saves.join("one").join("data.new")).unwrap();
        write("one", "second");
        write("two", "another");
        assert!(copy(&saves, &kept, at(2000), 3, ours).unwrap().is_some());
        write("one", "third");
        // Back to the first: what was there last is among the copies then.
        restore(&first, &saves, &kept, at(3000), 3, ours).unwrap();
        assert_eq!((read("one").as_deref(), read("two"), others()), (Some("first"), None, true));
        let l = copies(&kept, ours);
        assert_eq!((l.len(), l[0].when, l[0].saves.len()), (3, at(3000), 2));
        assert_eq!(std::fs::read_to_string(l[0].folder.join("one").join("data")).unwrap(), "third");
        // The oldest go; one that is brought back just then still comes whole.
        write("one", "fourth");
        restore(&first, &saves, &kept, at(4000), 1, ours).unwrap();
        assert_eq!((read("one").as_deref(), copies(&kept, ours).len()), (Some("first"), 1));
        assert!(restore(&t.join("nowhere"), &saves, &kept, at(5000), 3, ours).is_err() && read("one").is_some());
        // An earlier version copied everything: of such a backup only the saves come back, and it goes in its turn.
        for (n, what) in [("one", "old"), ("holidays", "last year's")] {
            std::fs::create_dir_all(kept.join("19700101-020000").join(n)).unwrap();
            std::fs::write(kept.join("19700101-020000").join(n).join("data"), what).unwrap();
        }
        std::fs::create_dir_all(kept.join("19700101-030000/holidays")).unwrap();
        assert_eq!(copies(&kept, ours).iter().map(|c| c.saves.len()).collect::<Vec<_>>(), [1, 1]);
        restore(&kept.join("19700101-020000"), &saves, &kept, at(20_000), 1, ours).unwrap();
        assert_eq!((read("one").as_deref(), others(), std::fs::read_dir(&kept).unwrap().count()), (Some("old"), true, 1));
        // One of the same name that another game's lies in the place of: nothing is changed.
        std::fs::create_dir_all(kept.join("19700101-040000/three")).unwrap();
        std::fs::write(kept.join("19700101-040000/three/data"), "ours").unwrap();
        assert!(restore(&kept.join("19700101-040000"), &saves, &kept, at(21_000), 5, ours).is_err() && others() && read("one").as_deref() == Some("old"));
        assert!(settle_all(&saves, true, ours).is_empty() && others());
        assert_eq!(names(&saves, "data", ours), ["one"]);
        // Into another folder: the game's alone, and not where another game's lies.
        assert!(go_along(&saves, &t.join("new"), ours).is_empty() && t.join("new/one/data").is_file() && std::fs::read_dir(t.join("new")).unwrap().count() == 1);
        write("three", "ours");
        std::fs::create_dir_all(t.join("full/three")).unwrap();
        std::fs::write(t.join("full/three/data"), "another game's").unwrap();
        assert_eq!(go_along(&saves, &t.join("full"), ours).len(), 1);
        assert_eq!((std::fs::read_to_string(t.join("full/three/data")).unwrap().as_str(), t.join("full/one/data").is_file()), ("another game's", true));
        // Saves put somewhere, folders deep.
        std::fs::create_dir_all(t.join("import/CUSA00000/slot/sce_sys")).unwrap();
        std::fs::write(t.join("import/CUSA00000/slot/DATA"), "x").unwrap();
        assert_eq!(found(&t.join("import"), "data"), [t.join("import/CUSA00000/slot")]);
        std::fs::remove_dir_all(&t).unwrap();
    }
    #[test]
    fn what_the_console_says_of_a_save() {
        let entries = [("DETAIL", "Second line"), ("SUBTITLE", "The first task - 13%")];
        let (mut names, mut values, mut table) = (Vec::new(), Vec::new(), Vec::new());
        for (k, v) in entries {
            table.extend(((names.len() as u32) | 0x0204 << 16).to_le_bytes());
            table.extend((v.len() as u32 + 1).to_le_bytes());
            table.extend(128u32.to_le_bytes());
            table.extend((values.len() as u32).to_le_bytes());
            names.extend(k.bytes().chain([0]));
            values.extend(v.bytes().chain(std::iter::repeat_n(0, 128 - v.len())));
        }
        let mut f = b"\0PSF\x01\x01\0\0".to_vec();
        let from = 20 + table.len() as u32;
        [from, from + names.len() as u32, entries.len() as u32].iter().for_each(|n| f.extend(n.to_le_bytes()));
        f.extend(table.into_iter().chain(names).chain(values));
        assert_eq!(about(&f), entries.map(|(k, v)| (k.to_string(), v.to_string())));
        assert!(about(b"nothing of the kind").is_empty() && about(&f[..30]).is_empty());
    }
}
