//! A game's saves, each a folder with its files: copies of all of them at intervals, bringing one of those back, and saves that come from elsewhere.
//!
//! Nothing here knows what a save holds. **Nothing gets lost**: before copies are brought back, the saves of that moment are copied too; what is written or brought back
//! is whole beside the old ones before it takes their place (`place`).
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

/// What lies in a folder of saves: each file by its way from there, in order, and where it is read now. (Half written ones, `.new`, aren't there yet; what is whole and
/// waits beside its place is there already.)
fn files_in(of: &Path) -> BTreeMap<PathBuf, PathBuf> {
    fn into(at: &Path, way: &Path, l: &mut BTreeMap<PathBuf, PathBuf>, deep: u32) {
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
                if deep < 8 {
                    into(&path, &way.join(to), l, deep + 1);
                }
            } else if path.extension().is_none_or(|e| e != "new") && name != WHOLE && name != HALF {
                l.insert(way.join(name), path);
            }
        }
    }
    let mut l = BTreeMap::new();
    into(of, Path::new(""), &mut l, 0);
    l
}
/// The same files with the same bytes.
fn alike(a: &Path, b: &Path) -> bool {
    let (x, y) = (files_in(a), files_in(b));
    x.keys().eq(y.keys()) && x.values().zip(y.values()).all(|f| matches!((std::fs::read(f.0), std::fs::read(f.1)), (Ok(a), Ok(b)) if a == b))
}
fn copied(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir_all(to.parent().unwrap_or(to))?;
    files::patiently(SHORT, || std::fs::copy(from, to)).map(|_| ())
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
/// All copies there are, the newest first.
pub fn copies(kept: &Path) -> Vec<Copies> {
    let mut l: Vec<Copies> = std::fs::read_dir(kept).into_iter().flatten().flatten().map(|e| e.path()).filter_map(|p| {
        let when = stamped(p.file_name()?.to_str()?).filter(|_| !p.join(HALF).exists())?;
        let mut saves: Vec<PathBuf> = std::fs::read_dir(&p).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        saves.sort();
        (!saves.is_empty()).then_some(Copies { folder: p, when, saves })
    }).collect();
    l.sort_by(|a, b| b.folder.cmp(&a.folder));
    l
}
/// Copies all saves as they are now, and lets the oldest copies go beyond `most`. None: there is nothing, or nothing new since the last ones.
///
/// (A mark says that they aren't whole yet, and goes last. Until 2026-12-29 their folder got its name at the end instead, which Windows refuses while a virus scanner looks at what was just written: `local/run/rain4`.)
pub fn copy(saves: &Path, kept: &Path, now: SystemTime, most: usize) -> io::Result<Option<PathBuf>> {
    // (What was left half done, `half-` before its name in earlier versions.)
    for p in std::fs::read_dir(kept).into_iter().flatten().flatten().map(|e| e.path()) {
        if p.join(HALF).exists() || p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("half-")) {
            let _ = std::fs::remove_dir_all(&p);
        }
    }
    let l = files_in(saves);
    if l.is_empty() || copies(kept).first().is_some_and(|c| alike(saves, &c.folder)) {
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
    for old in copies(kept).into_iter().skip(most.max(1)) {
        let _ = half(&old.folder).and_then(|()| std::fs::remove_dir_all(old.folder));
    }
    Ok(Some(to))
}
/// Brings copies back in the place of the saves there are, which are copied first. An error: nothing was changed.
pub fn restore(from: &Path, saves: &Path, kept: &Path, now: SystemTime, most: usize) -> io::Result<()> {
    let first = |way: &Path| match (way.components().next(), way.components().count()) {
        (Some(Component::Normal(n)), 2..) => Some(PathBuf::from(n)),
        _ => None,
    };
    let l: Vec<(PathBuf, PathBuf, PathBuf)> = files_in(from).into_iter().filter_map(|(way, lies)| Some((first(&way)?, way, lies))).collect();
    if l.is_empty() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "there are no saves in it"));
    }
    // Each is whole beside its place before the first goes there.
    let mut new: BTreeMap<PathBuf, PathBuf> = BTreeMap::new();
    let mut all = || {
        std::fs::create_dir_all(saves)?;
        for (save, way, lies) in &l {
            if !new.contains_key(save) {
                new.insert(save.clone(), beside(&saves.join(save))?);
            }
            copied(lies, &new[save].join(way.strip_prefix(save).unwrap_or(way)))?;
        }
        // (Only now may the oldest copies go: what is brought back could be one of them.)
        copy(saves, kept, now, most)?;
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
        if !new.contains_key(Path::new(beside_what(&name).map_or(name.as_str(), |b| b.0))) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    Ok(())
}

/// All saves go along into another folder, those there were stay. What couldn't, and why.
pub fn go_along(from: &Path, to: &Path) -> Vec<(PathBuf, io::Error)> {
    files_in(from).into_iter().filter_map(|(way, lies)| copied(&lies, &to.join(&way)).err().map(|e| (way, e))).collect()
}

/// The folders under `at` with a file of that name: saves somebody put there, in whatever folders they came.
pub fn found(at: &Path, file: &str) -> Vec<PathBuf> {
    let mut l: Vec<PathBuf> = files_in(at).into_keys().filter(|f| f.file_name().is_some_and(|n| n.eq_ignore_ascii_case(file))).filter_map(|f| Some(at.join(f.parent()?))).collect();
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
        assert_eq!(copy(&saves, &kept, at(1000), 3).unwrap(), None);
        write("one", "first");
        let first = copy(&saves, &kept, at(1000), 3).unwrap().unwrap();
        // Nothing new: no more copies. Half written files don't count.
        std::fs::write(saves.join("one").join("data.new"), "half").unwrap();
        assert_eq!(copy(&saves, &kept, at(2000), 3).unwrap(), None);
        std::fs::remove_file(saves.join("one").join("data.new")).unwrap();
        write("one", "second");
        write("two", "another");
        assert!(copy(&saves, &kept, at(2000), 3).unwrap().is_some());
        write("one", "third");
        // Back to the first: what was there last is among the copies then.
        restore(&first, &saves, &kept, at(3000), 3).unwrap();
        assert_eq!((read("one").as_deref(), read("two")), (Some("first"), None));
        let l = copies(&kept);
        assert_eq!((l.len(), l[0].when, l[0].saves.len()), (3, at(3000), 2));
        assert_eq!(std::fs::read_to_string(l[0].folder.join("one").join("data")).unwrap(), "third");
        // The oldest go; one that is brought back just then still comes whole.
        write("one", "fourth");
        restore(&first, &saves, &kept, at(4000), 1).unwrap();
        assert_eq!((read("one").as_deref(), copies(&kept).len()), (Some("first"), 1));
        assert!(restore(&t.join("nowhere"), &saves, &kept, at(5000), 3).is_err() && read("one").is_some());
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
