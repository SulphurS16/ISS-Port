//! The player's copy of the game: where it lies, whether it is all there, decrypted, the version the port is for, and undamaged. Said in plain words, a line for
//! each part. The port changes nothing in it and copies nothing from it.
//!
//! (After the owner's SOTC port, `crates/config/src/game.rs`.)

use crate::exit;
use crate::texts::{fill, say};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};

/// The European version, with its update.
pub const TITLE_ID: &str = "CUSA00004";
pub const VERSION: &str = "1.07";
/// Its program by what it loads (`sce_elf::Module::identity`).
pub const PROGRAM: &str = "183a1fced1a55a305590f66193a390ba2ad6fe3982ebea4e72ead49ef90a4f3e";

/// Every file the game plays from, the update's over the game's: how long, the first half of its SHA-256, its path. (`tools/files.py`)
const FILES: &str = include_str!("files.txt");
struct File {
    bytes: u64,
    sum: &'static str,
    path: &'static str,
}
fn files() -> impl Iterator<Item = File> {
    FILES.lines().filter_map(|l| {
        let mut w = l.splitn(3, ' ');
        Some(File { bytes: w.next()?.parse().ok()?, sum: w.next()?, path: w.next()? })
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    Right,
    /// It can be played, but something isn't as it should be.
    Odd,
    /// It can't be played like this.
    Wrong,
}
/// One part of the game: what it is, how it stands, and what that means to the player.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub id: &'static str,
    pub name: String,
    pub state: State,
    /// In a word or two, for a list.
    pub word: String,
    pub says: String,
}
/// How the whole stands: the worst of its parts.
pub fn state(l: &[Part]) -> State {
    l.iter().map(|p| p.state).max().unwrap_or(State::Wrong)
}
/// The exit code that says the same.
pub fn code(l: &[Part]) -> u8 {
    let bad = |id: &str| l.iter().any(|p| p.id == id && p.state == State::Wrong);
    match state(l) {
        State::Right | State::Odd => exit::FINE,
        State::Wrong if l.len() <= 1 => exit::NO_GAME,
        State::Wrong if bad("game") => exit::GAME_VERSION,
        State::Wrong => exit::GAME_UNUSABLE,
    }
}
/// The whole in one plain line: the first thing that is wrong, or that nothing is.
pub fn line(l: &[Part]) -> String {
    match l.iter().find(|p| p.state == State::Wrong) {
        Some(p) => format!("{}: {}. {}", p.name, p.word, p.says.replace('\n', " ")),
        None => l.first().map_or(String::new(), |p| p.says.clone()),
    }
}

/// What a folder says it is: the game's number, its name, its version, and whether it is an update ("gp" with the console's makers, the game itself is "gd").
#[derive(Clone, Debug, Default, PartialEq)]
struct Title {
    id: String,
    name: String,
    version: String,
    kind: String,
}
fn title(dir: &Path) -> Title {
    let l = std::fs::read(dir.join("sce_sys").join("param.sfo")).map(|b| saves::about(&b)).unwrap_or_default();
    let of = |k: &str| l.iter().find(|x| x.0 == k).map_or(String::new(), |x| x.1.trim().to_string());
    // (Without that record: by the folder's name, "CUSA00004-patch" and the like.)
    let named = || dir.file_name().and_then(|n| n.to_str()).and_then(|n| n.get(..9)).filter(|n| n.starts_with("CUSA") && n[4..].bytes().all(|b| b.is_ascii_digit())).unwrap_or_default().to_string();
    // ("01.04" is 1.04 to everybody.)
    Title { id: Some(of("TITLE_ID")).filter(|t| !t.is_empty()).unwrap_or_else(named), name: of("TITLE").replace(['\u{2122}', '\u{ae}', '\u{fffd}'], ""), version: of("APP_VER").trim_start_matches('0').to_string(), kind: of("CATEGORY") }
}
fn is_update(dir: &Path, t: &Title) -> bool {
    match t.kind.as_str() {
        "gp" => true,
        "gd" => false,
        // ("CUSA00004-patch", "CUSA00004-UPDATE" and the like; a name by itself is the game.)
        _ => dir.file_name().and_then(|n| n.to_str()).map(str::to_lowercase).is_some_and(|n| n.contains("patch") || n.contains("update") || n.contains('-') && !n.contains("app")),
    }
}

/// The folders the game lies in, for a folder the player chose, the update's first: that folder itself, folders in it (two deep), or for one of the two the other
/// beside it. A game and update put together in one folder are that one alone. Nothing: there is no game.
pub fn find(dir: &Path) -> Vec<PathBuf> {
    let has = |d: &Path| d.join("eboot.bin").is_file();
    let below = |d: &Path| -> Vec<PathBuf> {
        let mut l: Vec<PathBuf> = std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).take(400).collect();
        l.sort();
        l
    };
    // (A file in it was meant.)
    let dir = if dir.is_file() { dir.parent().unwrap_or(dir) } else { dir };
    let mut l: Vec<PathBuf> = Vec::new();
    if has(dir) {
        l.push(dir.into());
        let own = title(dir).id;
        if let Some(p) = dir.parent() {
            l.extend(below(p).into_iter().filter(|d| d != dir && has(d) && !own.is_empty() && title(d).id == own));
        }
    }
    let first = below(dir);
    l.extend(first.iter().filter(|d| has(d)).cloned());
    l.extend(first.iter().filter(|d| !has(d)).flat_map(|d| below(d)).filter(|d| has(d)));
    let mut l: Vec<(PathBuf, Title)> = l.into_iter().map(|d| (d.clone(), title(&d))).collect();
    // (Of several games this one.)
    if l.iter().any(|x| x.1.id == TITLE_ID) {
        l.retain(|x| x.1.id == TITLE_ID);
    }
    let game = l.iter().find(|x| !is_update(&x.0, &x.1)).cloned();
    let id = game.as_ref().or(l.first()).map(|x| x.1.id.clone()).unwrap_or_default();
    // (The newest update; of two alike the one nearest.)
    let update = l.iter().filter(|x| is_update(&x.0, &x.1) && x.1.id == id).rev().max_by(|a, b| a.1.version.cmp(&b.1.version)).cloned();
    update.into_iter().chain(game).map(|x| x.0).collect()
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} {}", say("bytes")),
        1024..1_048_576 => format!("{} KB", bytes >> 10),
        1_048_576..1_073_741_824 => format!("{} {}", bytes >> 20, say("MB")),
        _ => format!("{:.1} {}", bytes as f64 / 1_073_741_824.0, say("GB")),
    }
}
/// How the game's program stands: its identity, or why it can't be used.
fn program(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| fill("It can't be read ({}).", &[&e.to_string()]))?;
    let magic = bytes.get(..4).unwrap_or_default().to_vec();
    if magic != sce_elf::SELF_MAGIC.to_le_bytes() && magic != sce_elf::ELF_MAGIC {
        return Err(say("This isn't a PS4 program.").into());
    }
    // (Told apart by the words of the reader: a sealed one, or one that isn't whole.)
    let m = sce_elf::Module::parse(bytes).map_err(|e| if e.0.contains("encrypted") { say("It is still encrypted. Decrypt your dump with your own tools first.") } else { say("It isn't whole. Copy it again.") }.to_string())?;
    m.identity().ok_or_else(|| say("It isn't whole. Copy it again.").into())
}

/// Every file under a folder's `art`, by its path in small letters: where it is and how long.
fn there(folders: &[PathBuf]) -> HashMap<String, (PathBuf, u64)> {
    fn into(at: &Path, way: &str, l: &mut HashMap<String, (PathBuf, u64)>, deep: u32) {
        for e in std::fs::read_dir(at).into_iter().flatten().flatten() {
            let way = format!("{way}/{}", e.file_name().to_string_lossy().to_lowercase());
            match e.metadata() {
                Ok(m) if m.is_dir() && deep < 6 => into(&e.path(), &way, l, deep + 1),
                Ok(m) if m.is_file() => {
                    // (The update's come first and count.)
                    l.entry(way).or_insert((e.path(), m.len()));
                }
                _ => {}
            }
        }
    }
    let mut l = HashMap::new();
    for f in folders {
        for d in std::fs::read_dir(f).into_iter().flatten().flatten().filter(|d| d.file_name().eq_ignore_ascii_case("art")) {
            into(&d.path(), "art", &mut l, 0);
        }
    }
    l
}

/// How far `check` is: bytes read of so many; false ends it.
pub type Told<'a> = &'a (dyn Fn(u64, u64) -> bool + Sync);

/// What the files are to the game, by how their names end.
const KINDS: [(&str, &str, &str); 3] = [("world", "City, people and sound", "xpps"), ("movies", "Movies", "bsf"), ("rest", "Voices, texts and the rest", "psarc")];

/// Looks at the game in the folder the player chose. Quick: which it is, whether its program is the right one, whether every file is there and as long as it
/// should be. With `whole` every file is read and compared; None then: that was ended before it was through.
pub fn check(dir: &Path, whole: Option<Told>) -> Option<Vec<Part>> {
    let folders = find(dir);
    let part = |id, name: &str, state, word: &str, says: String| Part { id, name: say(name).into(), state, word: say(word).into(), says };
    let Some(first) = folders.first() else {
        let says = if dir.as_os_str().is_empty() { say("No folder is chosen yet.").to_string() } else { say("There is no game in this folder: neither in it nor in a folder in it is an eboot.bin.").into() };
        return Some(vec![part("game", "The game", State::Wrong, "not found", says)]);
    };
    let t = title(first);
    let program = program(&first.join("eboot.bin"));
    let mut l = Vec::new();
    // (Its program tells for sure which it is; what the folder says of itself may be missing.)
    l.push(match &program {
        Ok(p) if p == PROGRAM => part("game", "The game", State::Right, "right", fill("inFAMOUS Second Son, {}, version {}: the one this port is for.", &[TITLE_ID, VERSION])),
        _ if !t.id.is_empty() && t.id != TITLE_ID => part("game", "The game", State::Wrong, "another game", fill("This is {} ({}). The port needs the European version of inFAMOUS Second Son, {}.", &[&t.name, &t.id, TITLE_ID])),
        _ if !t.version.is_empty() && t.version != VERSION => part("game", "The game", State::Wrong, "other version", fill("This is version {}. The port needs the game with its update {}.", &[&t.version, VERSION])),
        _ => part("game", "The game", State::Odd, "not known", say("What this is can't be told by its folder; the program below tells.").into()),
    });
    l.push(match program {
        Ok(p) if p == PROGRAM => part("program", "Its program", State::Right, "right", say("Decrypted, and the version this port is for.").into()),
        Ok(_) => part("program", "Its program", State::Wrong, "other version", fill("It is decrypted, but not the program of version {}, or it was changed (a cheat or a patch).", &[VERSION])),
        Err(e) => part("program", "Its program", State::Wrong, "can't be used", e),
    });
    let there = there(&folders);
    let all: Vec<(File, Option<(PathBuf, u64)>)> = files().map(|f| { let t = there.get(f.path).or_else(|| there.get(&f.path.to_lowercase())).cloned(); (f, t) }).collect();
    let damaged = match whole {
        Some(told) => read(&all, told)?,
        None => Vec::new(),
    };
    for (id, name, end) in KINDS {
        let mine = || all.iter().filter(|x| x.0.path.ends_with(end));
        let names = |l: Vec<&(File, Option<(PathBuf, u64)>)>| {
            const SHOWN: usize = 6;
            let mut t: Vec<String> = l.iter().take(SHOWN).map(|x| x.0.path.trim_start_matches("art/").to_string()).collect();
            if l.len() > SHOWN {
                t.push(fill("and {} more", &[&(l.len() - SHOWN).to_string()]));
            }
            t.join("\n")
        };
        let missing: Vec<_> = mine().filter(|x| x.1.is_none()).collect();
        let long: Vec<_> = mine().filter(|x| x.1.as_ref().is_some_and(|t| t.1 != x.0.bytes)).collect();
        let bad: Vec<_> = mine().filter(|x| damaged.contains(&x.0.path)).collect();
        let bytes = size(mine().map(|x| x.0.bytes).sum());
        let count = mine().count().to_string();
        l.push(if !missing.is_empty() {
            let says = fill("Your dump isn't complete. {} of {} files are missing:", &[&missing.len().to_string(), &count]);
            part(id, name, State::Wrong, "incomplete", format!("{says}\n{}", names(missing)))
        } else if !long.is_empty() {
            part(id, name, State::Wrong, "damaged", format!("{}\n{}", say("These aren't as long as they should be. Copy them again:"), names(long)))
        } else if !bad.is_empty() {
            part(id, name, State::Wrong, "damaged", format!("{}\n{}", say("These are as long as they should be, but not the same. Copy them again:"), names(bad)))
        } else if whole.is_some() {
            part(id, name, State::Right, "undamaged", fill("{} files, {}, read whole: every byte is right.", &[&count, &bytes]))
        } else {
            part(id, name, State::Right, "all there", fill("{} files, {}, each as long as it should be.", &[&count, &bytes]))
        });
    }
    Some(l)
}
/// Reads every file whole: those that aren't what they should be. None: it was ended.
fn read(all: &[(File, Option<(PathBuf, u64)>)], told: Told) -> Option<Vec<&'static str>> {
    let of: u64 = all.iter().filter(|x| x.1.is_some()).map(|x| x.0.bytes).sum();
    let (next, done, stop, bad) = (AtomicUsize::new(0), AtomicU64::new(0), AtomicBool::new(false), Mutex::new(Vec::new()));
    // (Two at a time: a quick disk has more to give than one, a slow one isn't sent to and fro much.)
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| {
                let mut b = vec![0u8; 4 << 20];
                while let Some((f, t)) = all.get(next.fetch_add(1, Relaxed)) {
                    let Some((path, _)) = t else { continue };
                    let mut h = Sha256::new();
                    let r = std::fs::File::open(path).and_then(|mut file| {
                        loop {
                            let n = file.read(&mut b)?;
                            if n == 0 || stop.load(Relaxed) {
                                return Ok(());
                            }
                            h.update(&b[..n]);
                            if !told((done.fetch_add(n as u64, Relaxed) + n as u64).min(of), of) {
                                stop.store(true, Relaxed);
                            }
                        }
                    });
                    if stop.load(Relaxed) {
                        return;
                    }
                    let sum: String = h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect();
                    if r.is_err() || sum != f.sum {
                        bad.lock().unwrap().push(f.path);
                    }
                }
            });
        }
    });
    (!stop.load(Relaxed)).then(|| bad.into_inner().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sfo(entries: &[(&str, &str)]) -> Vec<u8> {
        let (mut names, mut values, mut table) = (Vec::new(), Vec::new(), Vec::new());
        for (k, v) in entries {
            table.extend((names.len() as u16).to_le_bytes());
            table.extend(0x0204u16.to_le_bytes());
            [v.len() as u32 + 1, 64, values.len() as u32].iter().for_each(|n| table.extend(n.to_le_bytes()));
            names.extend(k.bytes().chain([0]));
            values.extend(v.bytes().chain(std::iter::repeat_n(0, 64 - v.len())));
        }
        let from = 20 + table.len() as u32;
        let mut f = b"\0PSF\x01\x01\0\0".to_vec();
        [from, from + names.len() as u32, entries.len() as u32].iter().for_each(|n| f.extend(n.to_le_bytes()));
        f.extend(table.into_iter().chain(names).chain(values));
        f
    }
    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("iss-game-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn dump(at: &Path, id: &str, version: &str, kind: &str) {
        std::fs::create_dir_all(at.join("sce_sys")).unwrap();
        std::fs::write(at.join("eboot.bin"), "nothing").unwrap();
        std::fs::write(at.join("sce_sys/param.sfo"), sfo(&[("APP_VER", version), ("CATEGORY", kind), ("TITLE", "A Game"), ("TITLE_ID", id)])).unwrap();
    }

    #[test]
    fn the_list_is_whole() {
        let l: Vec<File> = files().collect();
        assert_eq!(l.len(), FILES.lines().count());
        assert!(l.len() > 1800 && l.iter().all(|f| f.bytes > 0 && f.sum.len() == 32 && f.path.starts_with("art/") && KINDS.iter().any(|k| f.path.ends_with(k.2))));
    }
    #[test]
    fn the_game_is_found_from_every_side_the_update_first() {
        let d = folder("find");
        // (Names that say nothing or the wrong thing: what the folders say of themselves counts.)
        let (game, update) = (d.join("dumps/CUSA00004-app0"), d.join("dumps/CUSA00004-patch0"));
        dump(&game, TITLE_ID, "01.00", "gd");
        dump(&update, TITLE_ID, "01.07", "gp");
        dump(&d.join("dumps/CUSA00001"), "CUSA00001", "01.00", "gd");
        let both = vec![update.clone(), game.clone()];
        for from in [d.clone(), d.join("dumps"), game.clone(), update.clone(), game.join("eboot.bin")] {
            assert_eq!(find(&from), both, "{}", from.display());
        }
        // Another game alone, and none at all.
        assert_eq!(find(&d.join("dumps/CUSA00001")), [d.join("dumps/CUSA00001")]);
        assert_eq!(find(&d.join("nothing")), Vec::<PathBuf>::new());
        // By their names alone.
        for p in [&game, &update] {
            std::fs::remove_file(p.join("sce_sys/param.sfo")).unwrap();
        }
        assert_eq!(find(&d.join("dumps"))[0], update);
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn what_is_wrong_is_said() {
        let d = folder("says");
        let of = |l: &[Part]| (code(l), l.iter().map(|p| p.word.clone()).collect::<Vec<_>>().join(", "));
        assert_eq!(of(&check(&d, None).unwrap()), (exit::NO_GAME, "not found".into()));
        dump(&d.join("a"), "CUSA00001", "01.00", "gd");
        let l = check(&d, None).unwrap();
        assert_eq!(of(&l), (exit::GAME_VERSION, "another game, can't be used, incomplete, incomplete, incomplete".into()));
        assert!(line(&l).contains("A Game (CUSA00001)"), "{}", line(&l));
        std::fs::remove_dir_all(d.join("a")).unwrap();
        // This one, without its update; a file too short, one missing.
        dump(&d.join("b"), TITLE_ID, "01.00", "gd");
        let f = files().next().unwrap();
        let p = d.join("b").join(f.path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "short").unwrap();
        let l = check(&d, None).unwrap();
        assert_eq!((code(&l), l[0].word.as_str()), (exit::GAME_VERSION, "other version"));
        assert!(l[2].says.contains("and ") && l[2].says.contains("missing") && !l[2].says.contains(f.path.trim_start_matches("art/")), "{}", l[2].says);
        std::fs::remove_dir_all(&d).unwrap();
    }
    /// (`cargo test -p config -- --ignored owners`, with ISS_GAME: the whole check of a real copy.)
    #[test]
    #[ignore]
    fn owners_copy() {
        let d = PathBuf::from(std::env::var("ISS_GAME").unwrap());
        for whole in [false, true] {
            let t = std::time::Instant::now();
            let l = check(&d, whole.then_some(&|_, _| true)).unwrap();
            l.iter().for_each(|p| println!("{:?} {}: {} - {}", p.state, p.name, p.word, p.says));
            println!("{} in {:.0} ms", code(&l), t.elapsed().as_secs_f64() * 1e3);
            assert_eq!(state(&l), State::Right);
        }
    }
}
