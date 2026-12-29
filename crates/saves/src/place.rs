//! What is new takes the place of what was, and none of it gets lost on the way, whoever is in the way.
//!
//! A save is written into a folder of its own beside its place (`beside`). Once all of it is there and on the disk, a mark in that folder says so, and from then on it counts (`put`): its files go over into their
//! place one by one, and until the last has, each is read where it lies (`lies`). One that another program holds just then goes over the next time (`settle`), when the save is needed or at the next start, and so does
//! what was left when the PC went down in between.
//!
//! No folder ever changes its name. Windows refuses that while anybody has any file in it open, and a virus scanner has each new one open for some milliseconds: until 2026-12-29 a save that was refused so was thrown
//! away when the next one began, and nobody was told (`local/run/cut6`).
//!
//! (After the owner's Demon's Souls port, `crates/runtime/src/hle/libs/savedata.rs`, 6eb1d26e, where four of a tester's 125 saves were refused. There the files are copied into their place, here they move.)

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

/// In a folder beside a save's place: all of it is there. In it the files the save consists of, one a line, if what else lies in its place goes.
pub(crate) const WHOLE: &str = ".whole";
/// So long another program may be in the way of one file as a save is written, and when an earlier one is only looked for again.
pub const PATIENCE: Duration = Duration::from_secs(3);
pub const SHORT: Duration = Duration::from_millis(300);

/// One at a time: a folder beside a save's place is never taken away while another thread begins one of the same name.
static ONE: Mutex<()> = Mutex::new(());

/// The save's name, if this is one of the folders beside its place: `slot.new3` is the third beside `slot`. (`slot.new`: an earlier version's, never marked.)
pub(crate) fn beside_what(name: &str) -> Option<(&str, u32)> {
    let (save, n) = name.rsplit_once(".new")?;
    let n = if n.is_empty() { 0 } else { n.parse().ok()? };
    (!save.is_empty()).then_some((save, n))
}
/// Whether a folder has such a name.
pub fn is_beside(name: &str) -> bool {
    beside_what(name).is_some()
}
/// The place such a folder lies beside.
pub fn place_of(new: &Path) -> PathBuf {
    let name = new.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    new.with_file_name(beside_what(name).map_or(name, |b| b.0))
}
/// The folders beside a save's place, the newest first; whether all of it is there.
fn all_beside(save: &Path) -> Vec<(u32, PathBuf, bool)> {
    let name = save.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let mut l: Vec<_> = std::fs::read_dir(save.parent().unwrap_or(save)).into_iter().flatten().flatten().filter_map(|e| {
        let n = e.file_name();
        let (of, n) = beside_what(n.to_str()?)?;
        (of == name).then(|| (n, e.path(), e.path().join(WHOLE).is_file()))
    }).collect();
    l.sort_by(|a, b| b.0.cmp(&a.0));
    l
}
/// Every file under a folder by its way from there, without the mark.
fn under(at: &Path) -> io::Result<Vec<PathBuf>> {
    fn into(at: &Path, way: &Path, l: &mut Vec<PathBuf>) -> io::Result<()> {
        for e in std::fs::read_dir(at)? {
            let e = e?;
            let way = way.join(e.file_name());
            if e.file_type()?.is_dir() {
                into(&e.path(), &way, l)?;
            } else if way != Path::new(WHOLE) {
                l.push(way);
            }
        }
        Ok(())
    }
    let mut l = Vec::new();
    into(at, Path::new(""), &mut l)?;
    l.sort();
    Ok(l)
}

/// A new folder beside a save's place, to write the next one into. What was begun there and never finished goes; one that is whole and still waits stays until this one is.
pub fn beside(save: &Path) -> io::Result<PathBuf> {
    let _one = ONE.lock().unwrap();
    let l = all_beside(save);
    for (_, p, _) in l.iter().filter(|x| !x.2) {
        let _ = std::fs::remove_dir_all(p);
    }
    let mut name = save.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_os_string();
    name.push(format!(".new{}", l.first().map_or(1, |x| x.0 + 1)));
    let new = save.with_file_name(name);
    files::patiently(SHORT, || std::fs::create_dir_all(&new))?;
    Ok(new)
}
/// What was written into a folder of `beside` is the save from now on. `alone`: what else lies in its place and isn't part of it goes. An error: it isn't, and the one before stays. Otherwise what is still in the way of
/// its place, if anything is.
pub fn put(new: &Path, save: &Path, alone: bool) -> io::Result<Option<io::Error>> {
    mark(new, alone)?;
    let _one = ONE.lock().unwrap();
    Ok(over(save, PATIENCE).err())
}
/// All of it is there and on the disk: from here on it counts.
pub(crate) fn mark(new: &Path, alone: bool) -> io::Result<()> {
    let l = under(new)?;
    for f in &l {
        // (Whoever wrote them well has seen to that already. One that can't be opened just now is on its way to the disk all the same, and the mark mustn't wait for it.)
        match files::patiently(Duration::from_millis(50), || std::fs::OpenOptions::new().write(true).open(new.join(f))?.sync_all()) {
            Err(e) if !files::in_the_way(&e) => return Err(e),
            _ => {}
        }
    }
    let names: String = l.iter().filter(|_| alone).map(|f| format!("{}\n", f.display())).collect();
    files::patiently(PATIENCE, || {
        use std::io::Write;
        let mut m = std::fs::File::create(new.join(WHOLE))?;
        m.write_all(names.as_bytes())?;
        m.sync_all()
    }).inspect_err(|_| {
        // (Half a mark is none.)
        let _ = std::fs::remove_file(new.join(WHOLE));
    })
}
/// What waits beside a save's place goes there now. An error: something is still in the way, and it stays readable where it lies.
pub fn settle(save: &Path) -> io::Result<()> {
    let _one = ONE.lock().unwrap();
    over(save, SHORT)
}
fn over(save: &Path, patience: Duration) -> io::Result<()> {
    let mut whole = all_beside(save).into_iter().filter(|x| x.2);
    let Some((_, new, _)) = whole.next() else { return Ok(()) };
    // An older one that still waited is nothing any more, and never comes after this one.
    for (_, p, _) in whole {
        gone(&p, patience)?;
    }
    let names = std::fs::read_to_string(new.join(WHOLE))?;
    for f in under(&new)? {
        let to = save.join(&f);
        files::patiently(patience, || std::fs::create_dir_all(to.parent().unwrap_or(save)))?;
        unlock(&to);
        files::patiently(patience, || std::fs::rename(new.join(&f), &to))?;
    }
    if !names.is_empty() {
        for f in under(save)?.iter().filter(|f| !names.lines().any(|n| Path::new(n) == *f)) {
            files::patiently(patience, || std::fs::remove_file(save.join(f)))?;
        }
    }
    gone(&new, patience)
}
/// Windows replaces no file that is write-protected, and one a player copied from somewhere may be.
fn unlock(p: &Path) {
    #[cfg(windows)]
    if let Ok(m) = std::fs::metadata(p) {
        let mut may = m.permissions();
        if may.readonly() {
            may.set_readonly(false);
            let _ = std::fs::set_permissions(p, may);
        }
    }
    let _ = p;
}
/// A folder beside a save's place goes, its mark first: without that it is nothing.
pub(crate) fn gone(p: &Path, patience: Duration) -> io::Result<()> {
    match files::patiently(patience, || std::fs::remove_file(p.join(WHOLE))) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let _ = std::fs::remove_dir_all(p);
    Ok(())
}

/// Where a file of a save's is to be read now.
pub fn lies(save: &Path, file: &str) -> PathBuf {
    let waits = all_beside(save).into_iter().find(|x| x.2).map(|x| x.1.join(file));
    waits.filter(|p| p.is_file()).unwrap_or_else(|| save.join(file))
}
/// The names of all saves of the game's in a folder that have such a file, in order.
pub fn names(saves: &Path, file: &str, ours: crate::Ours) -> Vec<String> {
    let mut l: Vec<String> = std::fs::read_dir(saves).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).map(|n| beside_what(&n).map_or(n.clone(), |x| x.0.to_string())).collect();
    l.sort();
    l.dedup();
    l.retain(|n| ours(n, &saves.join(n)) && is_there(&saves.join(n), file));
    l
}
/// Whether there is such a save.
pub fn is_there(save: &Path, file: &str) -> bool {
    save.join(file).is_file() || lies(save, file).is_file()
}
/// Every save of the game's that waits in a folder goes to its place; what stays, and why. `fresh`: nobody is writing one, so what was begun and never finished goes.
pub fn settle_all(saves: &Path, fresh: bool, ours: crate::Ours) -> Vec<(PathBuf, io::Error)> {
    let mut l: Vec<(String, PathBuf)> = std::fs::read_dir(saves).into_iter().flatten().flatten().filter_map(|e| Some((beside_what(e.file_name().to_str()?)?.0.to_string(), e.path()))).filter(|(n, p)| ours(n, p)).collect();
    l.sort();
    if fresh {
        for (_, p) in l.iter().filter(|x| !x.1.join(WHOLE).is_file()) {
            let _ = std::fs::remove_dir_all(p);
        }
    }
    l.dedup_by(|a, b| a.0 == b.0);
    l.into_iter().map(|(n, _)| saves.join(n)).filter_map(|s| settle(&s).err().map(|e| (s, e))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    const ALL: crate::Ours = |_, _| true;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("place-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn written(save: &Path, data: &str) -> PathBuf {
        let new = beside(save).unwrap();
        std::fs::write(new.join("data"), data).unwrap();
        std::fs::write(new.join("about"), format!("about {data}")).unwrap();
        new
    }
    fn read(save: &Path) -> (String, String) {
        let r = |f| std::fs::read_to_string(lies(save, f)).unwrap_or_default();
        (r("data"), r("about"))
    }
    fn is(data: &str) -> (String, String) {
        (data.into(), format!("about {data}"))
    }
    fn alone(d: &Path) -> bool {
        std::fs::read_dir(d).unwrap().flatten().all(|e| beside_what(e.file_name().to_str().unwrap()).is_none())
    }

    #[test]
    fn a_save_takes_the_place_of_the_one_before() {
        let d = folder("plain");
        let save = d.join("slot");
        assert!(put(&written(&save, "one"), &save, false).unwrap().is_none());
        std::fs::write(save.join("note"), "the player's").unwrap();
        assert!(put(&written(&save, "two"), &save, false).unwrap().is_none());
        assert_eq!((read(&save), alone(&d), names(&d, "data", ALL)), (is("two"), true, vec!["slot".to_string()]));
        // What isn't part of it stays, or goes if it is to be alone there.
        assert!(save.join("note").is_file());
        assert!(put(&written(&save, "three"), &save, true).unwrap().is_none());
        assert_eq!((read(&save), save.join("note").exists()), (is("three"), false));
        // Begun and never finished: nothing.
        written(&save, "half");
        assert_eq!((read(&save), names(&d, "data", ALL)), (is("three"), vec!["slot".to_string()]));
        assert!(settle(&save).is_ok() && !alone(&d));
        assert!(settle_all(&d, true, ALL).is_empty() && alone(&d));
        assert_eq!(read(&save), is("three"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn what_a_stop_in_the_middle_left_goes_over() {
        let d = folder("stop");
        let save = d.join("slot");
        assert!(put(&written(&save, "one"), &save, false).unwrap().is_none());
        // One file has gone over, then the PC went down.
        let new = written(&save, "two");
        std::fs::write(new.join(WHOLE), "").unwrap();
        std::fs::rename(new.join("data"), save.join("data")).unwrap();
        assert_eq!(read(&save), is("two"));
        assert!(settle_all(&d, true, ALL).is_empty() && alone(&d));
        assert_eq!(read(&save), is("two"));
        // Everything had, but for the mark.
        std::fs::create_dir_all(d.join("slot.new7")).unwrap();
        std::fs::write(d.join("slot.new7").join(WHOLE), "").unwrap();
        assert_eq!(read(&save), is("two"));
        assert!(settle_all(&d, true, ALL).is_empty() && alone(&d));
        // Of two that wait the newer is the save, and the older never comes after it.
        for (n, data) in [(1, "older"), (2, "newer")] {
            let p = d.join(format!("slot.new{n}"));
            std::fs::create_dir_all(&p).unwrap();
            for (f, t) in [("data", data.to_string()), ("about", format!("about {data}")), (WHOLE, String::new())] {
                std::fs::write(p.join(f), t).unwrap();
            }
        }
        assert_eq!(read(&save), is("newer"));
        assert!(settle(&save).is_ok() && alone(&d));
        assert_eq!(read(&save), is("newer"));
        // One that never was in its place is a save too.
        let p = d.join("other.new1");
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join("data"), "first").unwrap();
        assert_eq!(names(&d, "data", ALL), ["slot"]);
        std::fs::write(p.join(WHOLE), "").unwrap();
        assert_eq!(names(&d, "data", ALL), ["other", "slot"]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// A player's own copy may be write-protected, and so what is brought back of it.
    #[test]
    fn a_protected_save_is_replaced_all_the_same() {
        let d = folder("protected");
        let save = d.join("slot");
        assert!(put(&written(&save, "one"), &save, false).unwrap().is_none());
        let protect = |p: &Path| {
            let mut may = std::fs::metadata(p).unwrap().permissions();
            may.set_readonly(true);
            std::fs::set_permissions(p, may).unwrap();
        };
        protect(&save.join("data"));
        let (new, since) = (written(&save, "two"), std::time::Instant::now());
        protect(&new.join("data"));
        assert!(put(&new, &save, true).unwrap().is_none());
        assert_eq!((read(&save), alone(&d)), (is("two"), true));
        assert!(put(&written(&save, "three"), &save, false).unwrap().is_none());
        assert_eq!((read(&save), alone(&d)), (is("three"), true));
        assert!(since.elapsed() < Duration::from_secs(1));
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Another program has a file open, as a virus scanner does: for a moment, or for long.
    #[test]
    #[cfg(windows)]
    fn a_save_is_kept_whoever_holds_its_files() {
        use std::os::windows::fs::OpenOptionsExt;
        // (1: others may read it, but neither write, move nor replace it. 7: what a scanner allows, which is still enough to refuse its folder a new name.)
        let hold = |p: &Path, share: u32| std::fs::OpenOptions::new().read(true).share_mode(share).open(p).unwrap();
        let d = folder("held");
        let save = d.join("slot");
        assert!(put(&written(&save, "one"), &save, false).unwrap().is_none());

        // As a scanner holds them: at once in their place. A folder's new name is refused meanwhile, which is how saves were lost.
        let new = written(&save, "scanned");
        let held = [hold(&new.join("data"), 7), hold(&save.join("data"), 7)];
        assert!(std::fs::rename(&save, d.join("elsewhere")).is_err() && std::fs::rename(&new, d.join("elsewhere")).is_err());
        assert!(put(&new, &save, false).unwrap().is_none());
        assert_eq!((read(&save), alone(&d)), (is("scanned"), true));
        drop(held);

        // For a moment and closed to all: waited for.
        let new = written(&save, "soon");
        let held = [hold(&new.join("data"), 1), hold(&save.join("data"), 1)];
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            drop(held);
        });
        assert!(put(&new, &save, false).unwrap().is_none());
        t.join().unwrap();
        assert_eq!((read(&save), alone(&d)), (is("soon"), true));

        // For long: saved all the same, read where it lies, and so is the next one.
        let held = hold(&save.join("data"), 1);
        assert!(put(&written(&save, "held"), &save, false).unwrap().is_some());
        assert_eq!((read(&save), std::fs::read_to_string(save.join("data")).unwrap()), (is("held"), "soon".into()));
        assert!(put(&written(&save, "next"), &save, false).unwrap().is_some());
        assert_eq!((read(&save), names(&d, "data", ALL)), (is("next"), vec!["slot".to_string()]));
        assert_eq!(settle_all(&d, true, ALL).len(), 1);
        drop(held);
        assert!(settle_all(&d, true, ALL).is_empty() && alone(&d));
        assert_eq!((read(&save), std::fs::read_to_string(save.join("data")).unwrap()), (is("next"), "next".into()));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
