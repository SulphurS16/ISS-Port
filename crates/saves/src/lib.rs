//! A game's saves, each a folder with its files: copies of all of them at intervals, bringing one of those back, and saves that come from elsewhere.
//!
//! Nothing here knows what a save holds. **Nothing gets lost**: before copies are brought back, the saves of that moment are copied too; what is brought back
//! is whole beside the old ones before it takes their place.
//!
//! (The rules after the owner's SOTC port, `crates/config/src/saves.rs`.)

use std::io;
use std::path::{Path, PathBuf};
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

/// What lies in a folder of saves: each file by its way from there, in order. (Half written ones, `.new`, aren't there yet.)
fn files(of: &Path) -> Vec<PathBuf> {
    fn into(at: &Path, way: &Path, l: &mut Vec<PathBuf>, deep: u32) {
        for e in std::fs::read_dir(at).into_iter().flatten().flatten() {
            let (path, way) = (e.path(), way.join(e.file_name()));
            if path.is_dir() {
                if deep < 8 {
                    into(&path, &way, l, deep + 1);
                }
            } else if path.extension().is_none_or(|e| e != "new") {
                l.push(way);
            }
        }
    }
    let mut l = Vec::new();
    into(of, Path::new(""), &mut l, 0);
    l.sort();
    l
}
/// The same files with the same bytes.
fn alike(a: &Path, b: &Path) -> bool {
    let (x, y) = (files(a), files(b));
    x == y && x.iter().all(|f| matches!((std::fs::read(a.join(f)), std::fs::read(b.join(f))), (Ok(a), Ok(b)) if a == b))
}
fn copied(from: &Path, to: &Path) -> io::Result<()> {
    for f in files(from) {
        let to = to.join(&f);
        std::fs::create_dir_all(to.parent().unwrap_or(&to))?;
        std::fs::copy(from.join(&f), to)?;
    }
    Ok(())
}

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
        let when = stamped(p.file_name()?.to_str()?)?;
        let mut saves: Vec<PathBuf> = std::fs::read_dir(&p).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        saves.sort();
        (!saves.is_empty()).then_some(Copies { folder: p, when, saves })
    }).collect();
    l.sort_by(|a, b| b.folder.cmp(&a.folder));
    l
}
/// Copies all saves as they are now, and lets the oldest copies go beyond `most`. None: there is nothing, or nothing new since the last ones.
pub fn copy(saves: &Path, kept: &Path, now: SystemTime, most: usize) -> io::Result<Option<PathBuf>> {
    if files(saves).is_empty() || copies(kept).first().is_some_and(|c| alike(saves, &c.folder)) {
        return Ok(None);
    }
    let name = stamp(now);
    // (Several in one second have an order all the same.)
    let to = (1..).map(|n| kept.join(if n == 1 { name.clone() } else { format!("{name}-{n}") })).find(|p| !p.exists()).unwrap();
    // (Whole before it has its name.)
    let half = kept.join(format!("half-{name}"));
    let _ = std::fs::remove_dir_all(&half);
    copied(saves, &half)?;
    std::fs::rename(&half, &to)?;
    for old in copies(kept).into_iter().skip(most.max(1)) {
        std::fs::remove_dir_all(old.folder)?;
    }
    Ok(Some(to))
}
/// Brings copies back in the place of the saves there are, which are copied first.
pub fn restore(from: &Path, saves: &Path, kept: &Path, now: SystemTime, most: usize) -> io::Result<()> {
    if files(from).is_empty() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "there are no saves in it"));
    }
    let beside = |end: &str| {
        let mut n = saves.file_name().unwrap_or_default().to_owned();
        n.push(end);
        saves.with_file_name(n)
    };
    let (new, old) = (beside(".new"), beside(".old"));
    let _ = (std::fs::remove_dir_all(&new), std::fs::remove_dir_all(&old));
    copied(from, &new)?;
    // (Only now may the oldest copies go: what is brought back could be one of them.)
    copy(saves, kept, now, most)?;
    if saves.exists() {
        std::fs::rename(saves, &old)?;
    }
    if let Err(e) = std::fs::rename(&new, saves) {
        let _ = std::fs::rename(&old, saves);
        return Err(e);
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}

/// The folders under `at` with a file of that name: saves somebody put there, in whatever folders they came.
pub fn found(at: &Path, file: &str) -> Vec<PathBuf> {
    let mut l: Vec<PathBuf> = files(at).into_iter().filter(|f| f.file_name().is_some_and(|n| n.eq_ignore_ascii_case(file))).filter_map(|f| Some(at.join(f.parent()?))).collect();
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
