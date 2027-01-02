//! The player's copy of the game: where it lies, whether it is all there, decrypted, the version the port is for, and undamaged. Said in plain words, a line for
//! each part. The port changes nothing in it and copies nothing from it.
//!
//! **Two things tell what a copy lacks**: a list of the files of the release that was tried (how long each is, its sum, its path), and the copy itself, for the others: each package says in its head
//! how long it is, each archive where its last piece ends; packages, archives and languages come in pairs, and a scene's packages are numbered.
//!
//! (After the owner's SOTC port, `crates/config/src/game.rs`.)

use crate::exit;
use crate::texts::{fill, say};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};

/// The game's releases by the numbers the console knows them by: two in Europe, America's, Japan's, Asia's. All of them are played on the same update, and as far as the first tells they are one
/// program: it names America's itself, and has all four regions in it (`docs/PLAN.md`, "Versions"). **Only the first could be tried here.**
pub const RELEASES: [&str; 5] = ["CUSA00004", "CUSA00263", "CUSA00223", "CUSA00305", "CUSA00309"];
/// Players run these (their reports and logs, issues 1 and 2): with the program that is known nothing has to be said of them.
const PLAYED: [&str; 1] = ["CUSA00223"];
/// The one that was tried.
pub const TITLE_ID: &str = RELEASES[0];
pub const VERSION: &str = "1.07";
/// The program by what it loads (`sce_elf::Module::identity`).
pub const PROGRAM: &str = "183a1fced1a55a305590f66193a390ba2ad6fe3982ebea4e72ead49ef90a4f3e";

/// Every file the release that was tried plays from, the update's over the game's: how long, the first half of its SHA-256, its path. (`tools/files.py`)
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

/// Whom a file is for: every release, those who speak a language, a region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum For<'a> {
    All,
    Language(&'a str),
    Region,
}
/// (`lang_german_text.xpps`, `german_a.psarc`, `splash_europe.bsf`, each but the last with one from the update beside it: `_p`.)
fn whom(path: &str) -> For<'_> {
    let Some(name) = path.rsplit('/').next() else { return For::All };
    if name.starts_with("splash_") && name.ends_with(".bsf") {
        return For::Region;
    }
    let plain = |end: &str| name.strip_suffix(end).map(|n| n.strip_suffix("_p").unwrap_or(n));
    let text = || plain(".xpps").and_then(|n| n.strip_prefix("lang_")).and_then(|n| n.strip_suffix("_text").or_else(|| n.strip_suffix("_audio")));
    let voices = || plain(".psarc").and_then(|n| n.strip_suffix("_a").or_else(|| n.strip_suffix("_b"))).filter(|n| *n != "music");
    text().or_else(voices).map_or(For::All, For::Language)
}

/// Whether a file is as long as it says itself: packages and sound archives do. None: this one doesn't say.
fn whole(path: &Path, bytes: u64) -> Option<bool> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut read = |n: usize| {
        let mut b = vec![0; n];
        f.read_exact(&mut b).ok().map(|_| b)
    };
    match path.extension()?.to_str()?.to_lowercase().as_str() {
        "xpps" => {
            let Some(h) = read(0x40) else { return Some(false) };
            let word = |at: usize| u32::from_le_bytes([h[at], h[at + 1], h[at + 2], h[at + 3]]) as u64;
            // (Where what it holds begins and how much that is; in one that holds nothing its list is the last.)
            Some(&h[..4] == b"KCAP" && bytes == (word(0x18) + word(0x1c)).max(word(0x28) + word(0x2c)))
        }
        "psarc" => {
            let number = |b: &[u8]| b.iter().fold(0, |v, b| v << 8 | *b as u64);
            let Some(h) = read(32).filter(|h| &h[..4] == b"PSAR") else { return Some(false) };
            let [table, each, count, block] = [12, 16, 20, 24].map(|at| number(&h[at..at + 4]) as usize);
            if each != 30 || block == 0 || table > 1 << 28 || 32 + count * each > table {
                return Some(false);
            }
            let Some(t) = read(table - 32) else { return Some(false) };
            let (files, blocks) = t.split_at(count * each);
            let wide = if block <= 1 << 16 { 2 } else if block <= 1 << 24 { 3 } else { 4 };
            // (Each file in it: its first block, how large it is, where; each block's size in the archive, 0 for a whole one.)
            let end = files.chunks_exact(each).filter_map(|e| {
                let (first, size, at) = (number(&e[16..20]) as usize, number(&e[20..25]), number(&e[25..30]));
                let mut left = size;
                let mut to = at;
                for k in 0..size.div_ceil(block as u64) as usize {
                    let packed = number(blocks.get((first + k) * wide..(first + k + 1) * wide)?);
                    let open = left.min(block as u64);
                    (to, left) = (to + if packed == 0 { open } else { packed }, left - open);
                }
                Some(to)
            });
            Some(end.max() == Some(bytes))
        }
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    #[default]
    Right,
    /// It can be played, but something isn't as it should be.
    Odd,
    /// It can't be played like this.
    Wrong,
}
/// One part of the game: what it is, how it stands, and what is wrong with it: a short sentence each, and its files that are missing or damaged.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub id: &'static str,
    pub state: State,
    pub says: Vec<String>,
    pub gone: Vec<String>,
    pub bad: Vec<String>,
}
/// Something that is wrong with the player's copy, in a short line, and which files it is about, if there are several. (As the owner's First Light port says it.)
#[derive(Clone, Debug, PartialEq)]
pub struct Wrong {
    pub says: String,
    pub files: Vec<String>,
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
/// What there is to say of the parts that stand so, the first thing first: files of all of them together, by how many they are.
fn told(l: &[&Part]) -> Vec<Wrong> {
    let mut out: Vec<Wrong> = l.iter().flat_map(|p| &p.says).map(|s| Wrong { says: s.clone(), files: Vec::new() }).collect();
    let all = |of: fn(&Part) -> &Vec<String>| l.iter().flat_map(|p| of(p)).cloned().collect::<Vec<String>>();
    for (files, one, more) in [(all(|p| &p.gone), "{} is missing.", "{} files are missing."), (all(|p| &p.bad), "{} is damaged.", "{} files are damaged.")] {
        match &files[..] {
            [] => {}
            [f] => out.push(Wrong { says: fill(one, &[f]), files: Vec::new() }),
            _ => out.push(Wrong { says: fill(more, &[&files.len().to_string()]), files }),
        }
    }
    out
}
/// What is wrong, for the player. Nothing: the game can be played. (Of another game or version nothing more is said: the rest follows from that.)
pub fn wrong(l: &[Part]) -> Vec<Wrong> {
    let bad: Vec<&Part> = l.iter().filter(|p| p.state == State::Wrong).collect();
    told(&bad[..if bad.first().is_some_and(|p| p.id == "game") { 1 } else { bad.len() }])
}
/// What is odd about it, though it can be played.
pub fn odd(l: &[Part]) -> Vec<Wrong> {
    told(&l.iter().filter(|p| p.state == State::Odd).collect::<Vec<_>>())
}
/// The same as lines alone.
pub fn problems(l: &[Part]) -> Vec<String> {
    wrong(l).into_iter().map(|w| w.says).collect()
}
pub fn notes(l: &[Part]) -> Vec<String> {
    odd(l).into_iter().map(|w| w.says).collect()
}
/// The whole in one line.
pub fn line(l: &[Part]) -> String {
    problems(l).into_iter().chain(notes(l)).next().unwrap_or_else(|| fill("Game found, version {}", &[VERSION]))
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
/// beside it, also where games and updates lie in folders of their own (`app/CUSA00004`, `patch/CUSA00004`). A game and update put together in one folder are that one alone. Nothing: there is no game.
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
    let own = if has(dir) { title(dir).id } else { String::new() };
    if has(dir) {
        l.push(dir.into());
        let beside = dir.parent().map(below).unwrap_or_default();
        let named = dir.file_name().unwrap_or_default();
        let apart = dir.parent().and_then(Path::parent).map(below).unwrap_or_default().into_iter().map(|d| d.join(named));
        l.extend(beside.into_iter().chain(apart).filter(|d| d != dir && !own.is_empty() && has(d) && title(d).id == own));
    }
    let first = below(dir);
    l.extend(first.iter().filter(|d| has(d)).cloned());
    l.extend(first.iter().filter(|d| !has(d)).flat_map(|d| below(d)).filter(|d| has(d)));
    let mut l: Vec<(PathBuf, Title)> = l.into_iter().map(|d| (d.clone(), title(&d))).collect();
    // (Of several games this one, and of several releases the one that was meant, else the one that was tried.)
    if let Some(id) = RELEASES.iter().filter(|r| **r == own).chain(&RELEASES).find(|r| l.iter().any(|x| x.1.id == **r)) {
        l.retain(|x| x.1.id == *id);
    }
    let game = l.iter().find(|x| !is_update(&x.0, &x.1)).cloned();
    let id = game.as_ref().or(l.first()).map(|x| x.1.id.clone()).unwrap_or_default();
    // (The newest update; of two alike the one nearest.)
    let update = l.iter().filter(|x| is_update(&x.0, &x.1) && x.1.id == id).rev().max_by(|a, b| a.1.version.cmp(&b.1.version)).cloned();
    update.into_iter().chain(game).map(|x| x.0).collect()
}

/// The add-ons a player owns, by the names the game asks for (`UNLOCKVESTJOS000`), for the folder they chose: beside the game and its update, wherever those two are found, in folders of any names.
/// They hold no data of their own (all of it is in the game), so one that is there is owned, whichever release it was sold for. One is told by what it says of itself (its kind, the end of
/// the number it was sold by), else by its folder's name.
pub fn add_ons(dir: &Path) -> Vec<String> {
    /// So long is such a name.
    const NAME: usize = 16;
    let is_name = |n: &str| n.len() == NAME && n.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    let one = |p: &Path| -> Option<String> {
        let l = saves::about(&std::fs::read(p.join("sce_sys").join("param.sfo")).ok()?);
        let of = |k: &str| l.iter().find(|x| x.0 == k).map(|x| x.1.trim().to_string());
        let sold = of("CONTENT_ID").filter(|_| of("CATEGORY").is_none_or(|c| c == "ac")).and_then(|c| Some(c.rsplit_once('-')?.1.to_string()));
        sold.or_else(|| Some(p.file_name()?.to_str()?.to_string())).filter(|n| is_name(n))
    };
    fn look(folder: &Path, deeper: u32, one: &dyn Fn(&Path) -> Option<String>, found: &mut Vec<String>) {
        for p in std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).take(400) {
            if p.join("eboot.bin").is_file() {
                continue;
            }
            match one(&p) {
                Some(n) => found.push(n),
                None if deeper > 0 => look(&p, deeper - 1, one, found),
                None => {}
            }
        }
    }
    let dir = if dir.is_file() { dir.parent().unwrap_or(dir) } else { dir };
    let mut l = Vec::new();
    if dir.join("eboot.bin").is_file() {
        // (Chosen was the game itself: they lie beside it, or beside the folder of all games.)
        if let Some(p) = dir.parent() {
            look(p, 2, &one, &mut l);
            let apart = |n: &str| ["addcont", "dlc", "addon", "add-on"].iter().any(|w| n.to_lowercase().contains(w));
            let beside = p.parent().and_then(|g| std::fs::read_dir(g).ok()).into_iter().flatten().flatten().filter(|e| e.file_name().to_str().is_some_and(apart));
            beside.for_each(|e| look(&e.path(), 2, &one, &mut l));
        }
    } else {
        look(dir, 3, &one, &mut l);
    }
    l.sort();
    l.dedup();
    l
}

/// The languages whose texts a copy has, by the engine's names for them (`art/cache/lang_german_text.xpps`). (In the place of one that isn't in it a few bytes may stand.)
pub fn languages(dir: &Path) -> Vec<String> {
    let inside = |d: PathBuf, name: &str| std::fs::read_dir(d).into_iter().flatten().flatten().find(|e| e.file_name().eq_ignore_ascii_case(name)).map(|e| e.path());
    let mut l: Vec<String> = Vec::new();
    for d in find(dir).into_iter().filter_map(|f| inside(inside(f, "art")?, "cache")) {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten().filter(|e| e.metadata().is_ok_and(|m| m.len() > 1000)) {
            let name = e.file_name().to_string_lossy().to_lowercase();
            l.extend(name.strip_prefix("lang_").and_then(|n| n.strip_suffix("_text.xpps")).map(String::from));
        }
    }
    l.sort();
    l.dedup();
    l
}

/// Whether the copy in these folders is the release that was tried.
pub fn tried(folders: &[PathBuf]) -> bool {
    folders.first().map(|f| title(f).id).is_none_or(|id| id == TITLE_ID || id.is_empty())
}

/// How the game's program stands: whether it is the known one, or what is wrong with it. (Whether the port can play another one it finds out as it starts: `host::load`.)
fn program(path: &Path) -> Result<bool, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let damaged = || fill("{} is damaged.", &[&name]);
    let bytes = std::fs::read(path).map_err(|_| fill("{} is missing.", &[&name]))?;
    let magic = bytes.get(..4).unwrap_or_default().to_vec();
    if magic != sce_elf::SELF_MAGIC.to_le_bytes() && magic != sce_elf::ELF_MAGIC {
        return Err(damaged());
    }
    // (Told apart by the words of the reader: a sealed one, or one that isn't whole.)
    let m = sce_elf::Module::parse(bytes).map_err(|e| if e.0.contains("encrypted") { fill("{} is still encrypted. The port needs decrypted files.", &[&name]) } else { damaged() })?;
    Ok(m.identity().ok_or_else(damaged)? == PROGRAM)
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
/// What the files are to the game, by how their names end: city, people and sound; movies; voices, texts and the rest.
const KINDS: [(&str, &str); 3] = [("world", "xpps"), ("movies", "bsf"), ("rest", "psarc")];

/// A whole copy has more packages than this, whichever release it is; with fewer, many are missing.
const PACKAGES: usize = 1200;
/// So many of the listed files may be missing in a release that nobody could look at: perhaps it never had them.
const MISSED: usize = 12;

/// What a copy must have to be whole, as far as the copy itself tells: what the game begins with, and what belongs to something that is there.
fn lacks(there: &HashMap<String, (PathBuf, u64)>) -> Vec<String> {
    const FIRST: [&str; 6] = ["all_shaders.xpps", "core_common.sprig.xpps", "hero.xpps", "world_village.xpps", "world_seaport.xpps", "psarc/music_a.psarc"];
    let mut l: Vec<String> = FIRST.map(|f| format!("art/cache/{f}")).into();
    // (Each scene's packages are numbered from 0: how many are there, and the highest number.)
    let mut scenes: HashMap<&str, (usize, usize)> = HashMap::new();
    for p in there.keys() {
        if let Some((scene, n)) = p.strip_suffix(".xpps").and_then(|n| n.split_once("#tandem#"))
            && let Ok(n) = n.parse::<usize>()
        {
            let e = scenes.entry(scene).or_default();
            *e = (e.0 + 1, e.1.max(n));
        }
        // (A package's finest pictures lie in a file beside it. What the update adds to one stands beside it too. Archives of voices come in two halves, a language's voices with its texts.)
        l.extend(p.strip_suffix(".hires.xpps").map(|n| format!("{n}.xpps")));
        l.extend([("_a.psarc", "_b.psarc"), ("_b.psarc", "_a.psarc"), ("_a_p.psarc", "_a.psarc"), ("_b_p.psarc", "_b.psarc"), ("_text_p.xpps", "_text.xpps"), ("_audio_p.xpps", "_audio.xpps"), ("_audio.xpps", "_text.xpps")].iter().filter_map(|(a, b)| Some(format!("{}{b}", p.strip_suffix(a)?))));
        if let Some(n) = p.strip_prefix("art/cache/lang_").and_then(|n| n.strip_suffix("_audio.xpps")) {
            l.extend(["a", "b"].map(|h| format!("art/cache/psarc/{n}_{h}.psarc")));
        }
    }
    for (scene, (n, last)) in scenes {
        if n <= last {
            l.extend((0..=last).map(|i| format!("{scene}#tandem#{i}.xpps")));
        }
    }
    if !there.keys().any(|p| p.starts_with("art/cache/lang_") && p.ends_with("_text.xpps")) {
        l.push("art/cache/lang_english_text.xpps".into());
    }
    if !there.keys().any(|p| p.ends_with(".bsf")) {
        l.push("art/movies".into());
    }
    l.retain(|p| !there.contains_key(p));
    l.sort();
    l.dedup();
    l
}

/// Looks at the game in the folder the player chose. Quick: which it is, whether its program is the right one, whether every file is there and as long as it should be. With `every` each file is read
/// to its end and compared too; None then: that was ended before it was through.
///
/// A copy may have any languages, one at least; what it has of one has to be all of it. Of a release that couldn't be tried nobody knows how long its files are: those that differ from the listed ones,
/// or aren't among them, are held against what they say of themselves.
pub fn check(dir: &Path, every: Option<Told>) -> Option<Vec<Part>> {
    let folders = find(dir);
    let part = |id, state, says: Option<String>| Part { id, state, says: says.into_iter().collect(), ..Part::default() };
    let Some(first) = folders.first() else {
        let says = if dir.as_os_str().is_empty() { "Choose the folder that holds the game and its update." } else { "The game isn't in this folder." };
        return Some(vec![part("game", State::Wrong, Some(say(says).into()))]);
    };
    let t = title(first);
    let program = program(&first.join("eboot.bin"));
    let known = program == Ok(true);
    let tried = tried(&folders);
    // (In the place of a language that isn't in a copy a few bytes may stand.)
    let mut there = there(&folders);
    there.retain(|p, (_, n)| *n > 1000 || !p.starts_with("art/cache/lang_"));
    // (An update merged into the game's folder brings its own files, but the folder may still say what it said before. The program tells then: here, or as it starts.)
    let merged = there.keys().any(|p| p.ends_with("_p.xpps") || p.ends_with("_p.psarc"));
    let updates = folders.iter().any(|f| is_update(f, &title(f)));
    let old = !t.version.is_empty() && t.version != VERSION;
    let mut l = Vec::new();
    // (Its program tells for sure which it is; what the folder says of itself may be missing.)
    l.push(match () {
        _ if known && (tried || PLAYED.contains(&t.id.as_str())) => part("game", State::Right, None),
        _ if known => part("game", State::Odd, Some(fill("{} is untested but should work.", &[&t.id]))),
        _ if !t.id.is_empty() && !RELEASES.contains(&t.id.as_str()) => {
            part("game", State::Wrong, Some(fill("This is {}. The port needs inFAMOUS Second Son.", &[format!("{} {}", t.name, t.id).trim()])))
        }
        _ if old && !updates && !merged => {
            part("game", State::Wrong, Some(fill("Update {} is missing. Put it in a folder named {}.", &[VERSION, &format!("{}-patch", if t.id.is_empty() { TITLE_ID } else { &t.id })])))
        }
        _ if old && updates => part("game", State::Wrong, Some(fill("The update is version {}. The port needs {}.", &[&t.version, VERSION]))),
        _ if !tried => part("game", State::Odd, Some(fill("{} is untested but should work.", &[&t.id]))),
        _ => part("game", State::Right, None),
    });
    l.push(match program {
        Ok(true) => part("program", State::Right, None),
        // (Another release's, or one that was changed a little.)
        Ok(false) => part("program", State::Odd, if tried { Some(fill("{} is untested but should work.", &["eboot.bin"])) } else { None }),
        Err(e) => part("program", State::Wrong, Some(e)),
    });
    let listed: HashMap<&str, File> = files().map(|f| (f.path, f)).collect();
    // What is missing: all of it where next to nothing is there, else what the copy itself speaks of, and what the list has for every release and for the languages in this copy.
    let mut sure: HashSet<String> = HashSet::new();
    let mut missing: Vec<String> = Vec::new();
    if there.keys().filter(|p| p.ends_with(".xpps") && !p.ends_with(".hires.xpps")).count() < PACKAGES {
        sure.insert("art/cache".into());
    } else {
        sure.extend(lacks(&there));
        let languages: HashSet<&str> = there.keys().filter_map(|p| if let For::Language(l) = whom(p) { Some(l) } else { None }).collect();
        let wanted = |p: &str| match whom(p) {
            For::All => true,
            For::Language(l) => languages.contains(l),
            For::Region => tried,
        };
        missing.extend(files().map(|f| f.path).filter(|p| !there.contains_key(*p) && wanted(p)).map(String::from));
    }
    missing.extend(sure.iter().cloned());
    missing.sort();
    missing.dedup();
    // What is damaged: of another length than the list says, or for what nobody could look at, than it says itself.
    let (mut damaged, mut ask) = (Vec::new(), Vec::new());
    for (name, (path, bytes)) in &there {
        match listed.get(name.as_str()) {
            _ if *bytes == 0 => damaged.push(name.clone()),
            Some(f) if f.bytes == *bytes => {}
            Some(_) if tried => damaged.push(name.clone()),
            // (Something of the player's own that no release has does no harm.)
            None if tried && whom(name) == For::All => {}
            _ => ask.push((name, path, *bytes)),
        }
    }
    damaged.extend(short(&ask));
    if let Some(told) = every {
        damaged.extend(read(&there, &listed, tried, told)?);
    }
    damaged.sort();
    damaged.dedup();
    for (i, (id, _)) in KINDS.iter().enumerate() {
        let mine = |p: &&String| KINDS.iter().position(|k| p.ends_with(k.1)).unwrap_or(if p.starts_with("art/movies") { 1 } else { 0 }) == i;
        let (gone, bad): (Vec<_>, Vec<_>) = (missing.iter().filter(mine).collect(), damaged.iter().filter(mine).collect());
        let state = match () {
            _ if gone.is_empty() && bad.is_empty() => State::Right,
            _ if !tried && bad.is_empty() && gone.len() <= MISSED && !gone.iter().any(|p| sure.contains(*p)) => State::Odd,
            _ => State::Wrong,
        };
        let names = |l: Vec<&String>| l.into_iter().cloned().collect();
        l.push(Part { id, state, says: Vec::new(), gone: names(gone), bad: names(bad) });
    }
    Some(l)
}
/// Those that aren't as long as they say themselves. (Eight at a time: a cold disk takes a few milliseconds for each.)
fn short(all: &[(&String, &PathBuf, u64)]) -> Vec<String> {
    let (next, bad) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..all.len().min(8) {
            s.spawn(|| {
                while let Some((name, path, n)) = all.get(next.fetch_add(1, Relaxed)) {
                    if whole(path, *n) == Some(false) {
                        bad.lock().unwrap().push(name.to_string());
                    }
                }
            });
        }
    });
    bad.into_inner().unwrap()
}
/// Reads every file to its end: those that can't be read, and in the release that was tried those that aren't what they should be. None: it was ended.
fn read(there: &HashMap<String, (PathBuf, u64)>, listed: &HashMap<&str, File>, tried: bool, told: Told) -> Option<Vec<String>> {
    let all: Vec<(&String, &(PathBuf, u64))> = there.iter().collect();
    let of: u64 = all.iter().map(|x| x.1.1).sum();
    let (next, done, stop, bad) = (AtomicUsize::new(0), AtomicU64::new(0), AtomicBool::new(false), Mutex::new(Vec::new()));
    // (Two at a time: a quick disk has more to give than one, a slow one isn't sent to and fro much.)
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| {
                let mut b = vec![0u8; 4 << 20];
                while let Some((name, (path, long))) = all.get(next.fetch_add(1, Relaxed)) {
                    let known = listed.get(name.as_str()).filter(|f| tried && f.bytes == *long);
                    let (mut got, mut h) = (0, Sha256::new());
                    let r = std::fs::File::open(path).and_then(|mut file| {
                        loop {
                            let n = file.read(&mut b)?;
                            if n == 0 || stop.load(Relaxed) {
                                return Ok(());
                            }
                            got += n as u64;
                            if known.is_some() {
                                h.update(&b[..n]);
                            }
                            if !told((done.fetch_add(n as u64, Relaxed) + n as u64).min(of), of) {
                                stop.store(true, Relaxed);
                            }
                        }
                    });
                    if stop.load(Relaxed) {
                        return;
                    }
                    let other = |f: &File| h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect::<String>() != f.sum;
                    if r.is_err() || got != *long || known.is_some_and(other) {
                        bad.lock().unwrap().push(name.to_string());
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
        let of = |l: &[Part]| (code(l), problems(l).join(" "));
        assert_eq!(of(&check(&d, None).unwrap()), (exit::NO_GAME, "The game isn't in this folder.".into()));
        assert_eq!(line(&check(Path::new(""), None).unwrap()), "Choose the folder that holds the game and its update.");
        dump(&d.join("a"), "CUSA00001", "01.00", "gd");
        assert_eq!(of(&check(&d, None).unwrap()), (exit::GAME_VERSION, "This is A Game CUSA00001. The port needs inFAMOUS Second Son.".into()));
        std::fs::remove_dir_all(d.join("a")).unwrap();
        // This one, without its update, then with an older one.
        dump(&d.join("b"), TITLE_ID, "01.00", "gd");
        assert_eq!(of(&check(&d, None).unwrap()), (exit::GAME_VERSION, "Update 1.07 is missing. Put it in a folder named CUSA00004-patch.".into()));
        dump(&d.join("b-patch"), TITLE_ID, "01.04", "gp");
        assert_eq!(line(&check(&d, None).unwrap()), "The update is version 1.04. The port needs 1.07.");
        // Merged into the game's folder, which still says the old version: the update's own files tell that it is there.
        let game = d.join("m");
        dump(&game, "CUSA00223", "01.00", "gd");
        let said = |d: &Path| check(d, None).unwrap()[0].clone();
        assert_eq!((said(&game).state, said(&game).says), (State::Wrong, vec!["Update 1.07 is missing. Put it in a folder named CUSA00223-patch.".into()]));
        std::fs::create_dir_all(game.join("art/cache")).unwrap();
        std::fs::write(game.join("art/cache/lang_english_text_p.xpps"), vec![0; 2000]).unwrap();
        assert_eq!((said(&game).state, said(&game).says), (State::Odd, vec!["CUSA00223 is untested but should work.".into()]));
        std::fs::remove_dir_all(game).unwrap();
        // America's: the update beside it is looked for by its own number.
        dump(&d.join("c"), "CUSA00223", "01.00", "gd");
        assert_eq!(line(&check(&d.join("c"), None).unwrap()), "Update 1.07 is missing. Put it in a folder named CUSA00223-patch.");
        std::fs::remove_dir_all(d.join("c")).unwrap();
        // The right one by its word, with a program that is none and next to none of its files.
        dump(&d.join("b-patch"), TITLE_ID, "01.07", "gp");
        let art = d.join("b/art/cache");
        std::fs::create_dir_all(&art).unwrap();
        std::fs::write(art.join("all_shaders.xpps"), "short").unwrap();
        let l = check(&d, None).unwrap();
        assert_eq!((code(&l), line(&l)), (exit::GAME_UNUSABLE, "eboot.bin is damaged.".into()));
        assert_eq!(problems(&l)[1..], ["art/cache is missing.", "art/cache/all_shaders.xpps is damaged."]);
        // Several of a kind are counted, and named beside it, whatever part they belong to.
        let part = |id, gone: &[&str], bad: &[&str]| Part { id, state: State::Wrong, gone: gone.iter().map(|s| s.to_string()).collect(), bad: bad.iter().map(|s| s.to_string()).collect(), ..Part::default() };
        let w = wrong(&[part("world", &["a.xpps", "b.xpps"], &[]), part("rest", &["c.psarc"], &["d.psarc"])]);
        assert_eq!(w, [Wrong { says: "3 files are missing.".into(), files: ["a.xpps", "b.xpps", "c.psarc"].map(String::from).into() }, Wrong { says: "d.psarc is damaged.".into(), files: vec![] }]);
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn the_list_is_whole() {
        let n = files().count();
        assert!(n == FILES.lines().count() && n > 1700 && files().all(|f| f.bytes > 0 && f.sum.len() == 32 && f.path.starts_with("art/") && f.path == f.path.to_lowercase()));
        let of = |f: &str| match whom(f) {
            For::Language(l) => l.to_string(),
            w => format!("{w:?}"),
        };
        let l = ["art/cache/lang_german_text.xpps", "art/cache/lang_korean_text_p.xpps", "art/cache/lang_english_audio.xpps", "art/cache/psarc/japanese_b_p.psarc", "art/cache/psarc/music_a.psarc"];
        assert_eq!(l.map(of), ["german", "korean", "english", "japanese", "All"]);
        assert_eq!(["art/movies/cutscene/splash_asia.bsf", "art/movies/cutscene/cs_x.bsf"].map(of), ["Region", "All"]);
        assert_eq!(files().filter(|f| whom(f.path) == For::Region).count(), 1);
    }
    #[test]
    fn what_belongs_together_is_missed() {
        let copy = |l: &[&str]| l.iter().map(|p| (format!("art/cache/{p}"), (PathBuf::new(), 1))).collect::<HashMap<String, (PathBuf, u64)>>();
        let whole = ["all_shaders.xpps", "core_common.sprig.xpps", "hero.xpps", "world_village.xpps", "world_seaport.xpps", "psarc/music_a.psarc", "psarc/music_b.psarc", "psarc/music_c.psarc",
            "lang_german_text.xpps", "lang_german_text_p.xpps", "lang_german_audio.xpps", "psarc/german_a.psarc", "psarc/german_b.psarc", "psarc/german_a_p.psarc", "lang_danish_text.xpps", "b1.xpps", "b1.hires.xpps",
            "x_a10#tandem#0.xpps", "x_a10#tandem#1.xpps", "x_a10#tandem#2.xpps", "../movies/a.bsf"];
        assert_eq!(lacks(&copy(&whole)), Vec::<String>::new());
        let without = |n: &str| lacks(&copy(&whole.iter().copied().filter(|x| *x != n).collect::<Vec<_>>()));
        for n in ["hero.xpps", "psarc/german_b.psarc", "psarc/german_a.psarc", "lang_german_text.xpps", "b1.xpps", "x_a10#tandem#1.xpps"] {
            assert_eq!(without(n), [format!("art/cache/{n}")]);
        }
        assert_eq!(without("../movies/a.bsf"), ["art/movies"]);
        // (One that nothing else speaks of can't be missed.)
        assert!(without("lang_danish_text.xpps").is_empty() && without("b1.hires.xpps").is_empty());
    }
    #[test]
    fn games_and_updates_in_folders_of_their_own() {
        // As consoles' and other programs' folders have them.
        let d = folder("apart");
        let (game, update) = (d.join("app/CUSA00309"), d.join("patch/CUSA00309"));
        dump(&game, "CUSA00309", "01.00", "gd");
        dump(&update, "CUSA00309", "01.07", "gp");
        dump(&d.join("app/CUSA00004"), TITLE_ID, "01.00", "gd");
        for from in [game.clone(), update.clone()] {
            assert_eq!(find(&from), [update.clone(), game.clone()], "{}", from.display());
        }
        // (Asked for all of them the one that was tried comes first.)
        assert_eq!(find(&d), [d.join("app/CUSA00004")]);
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn add_ons_are_known_by_what_they_say() {
        let d = folder("addons");
        let dlc = |at: &Path, id: &str| {
            std::fs::create_dir_all(at.join("sce_sys")).unwrap();
            std::fs::write(at.join("sce_sys/param.sfo"), if id.is_empty() { vec![] } else { sfo(&[("CATEGORY", "ac"), ("CONTENT_ID", id), ("TITLE_ID", "CUSA00223")]) }).unwrap();
        };
        let game = d.join("app/CUSA00223");
        dump(&game, "CUSA00223", "01.07", "gp");
        // By its folder's name alone; under another name; a package's number; one without anything; in the game itself, where none belongs.
        dlc(&d.join("app/DLC/UNLOCKVESTJOS000"), "");
        dlc(&d.join("app/DLC/Cole's Legacy"), "UP9000-CUSA00223_00-UNLOCKCOLEMISSIO");
        dlc(&d.join("addcont/CUSA00223/UNLOCKVESTPENNYA"), "EP9000-CUSA00004_00-UNLOCKVESTPENNYA");
        std::fs::create_dir_all(d.join("addcont/CUSA00223/UNLOCKVESTEXIST0")).unwrap();
        dlc(&game.join("UNLOCKCOLEJACKET"), "");
        let all = ["UNLOCKCOLEMISSIO", "UNLOCKVESTJOS000", "UNLOCKVESTPENNYA"];
        assert_eq!((add_ons(&d), add_ons(&game), add_ons(&d.join("app"))), (all.map(String::from).to_vec(), all.map(String::from).to_vec(), all[..2].iter().map(|n| n.to_string()).collect()));
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn languages_are_those_with_texts() {
        let d = folder("languages");
        for (at, n) in [("app/Art/cache/lang_japanese_text.xpps", 5000), ("app/Art/cache/lang_korean_text.xpps", 32), ("patch/art/Cache/Lang_Japanese_text_p.xpps", 5000), ("patch/art/Cache/lang_english_audio.xpps", 5000), ("app/Art/cache/lang_english_text.xpps", 5000)] {
            let f = d.join(at);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, vec![0; n]).unwrap();
        }
        for x in ["app", "patch"] {
            std::fs::write(d.join(x).join("eboot.bin"), b"").unwrap();
        }
        assert_eq!(languages(&d), ["english", "japanese"]);
        assert!(languages(&d.join("nowhere")).is_empty());
        std::fs::remove_dir_all(&d).unwrap();
    }
    /// Every language a release may have can be chosen, and has a name of its own.
    #[test]
    fn every_language_can_be_chosen() {
        struct Any;
        impl crate::shown::Here for Any {}
        let s = *crate::list::all().iter().find(|s| s.key == "game.language").unwrap();
        let l = crate::shown::offered(&s, "auto", &Any);
        assert!(crate::texts::LANGUAGES.iter().all(|x| l.iter().any(|v| v == x.0)) && l.len() == 23);
        let mut names: Vec<String> = l.iter().map(|v| crate::shown::called(&s, v, &Any)).collect();
        assert!(names.iter().zip(&l).skip(1).all(|(n, v)| n != v), "{names:?}");
        names.sort();
        names.dedup();
        assert_eq!(names.len(), l.len());
    }
    #[test]
    fn files_know_how_long_they_are() {
        let d = folder("whole");
        let mut x = b"KCAP".to_vec();
        x.resize(0x18, 0);
        [0x98u32, 0x30, 0, 0, 0x100, 0x40].iter().for_each(|n| x.extend(n.to_le_bytes()));
        x.resize(0x140, 7);
        // An archive of two files, one of three blocks (whole, 5 bytes, 0 for the open rest of 3), one of nothing.
        let mut a = b"PSAR\0\x01\0\x04zlib".to_vec();
        [32 + 60 + 6, 30, 2, 0x8000, 0u32].iter().for_each(|n| a.extend(n.to_be_bytes()));
        for (first, size, at) in [(0u32, 2 * 0x8000 + 3u64, 98u64), (3, 0, 0)] {
            a.extend([0; 16]);
            a.extend(first.to_be_bytes());
            a.extend(&size.to_be_bytes()[3..]);
            a.extend(&at.to_be_bytes()[3..]);
        }
        [0u16, 5, 0].iter().for_each(|n| a.extend(n.to_be_bytes()));
        a.resize(98 + 0x8000 + 5 + 3, 1);
        for (name, all) in [("x.xpps", x), ("a.psarc", a)] {
            let (p, n) = (d.join(name), all.len() as u64);
            std::fs::write(&p, &all).unwrap();
            assert_eq!((whole(&p, n), whole(&p, n - 1)), (Some(true), Some(false)), "{name}");
            std::fs::write(&p, "short").unwrap();
            assert_eq!(whole(&p, 5), Some(false));
        }
        std::fs::write(d.join("f.bsf"), "film").unwrap();
        assert_eq!(whole(&d.join("f.bsf"), 4), None);
        std::fs::remove_dir_all(&d).unwrap();
    }
    /// (`cargo test -p config -- --ignored owners`, with ISS_GAME: the whole check of a real copy.)
    #[test]
    #[ignore]
    fn owners_copy() {
        let d = PathBuf::from(std::env::var("ISS_GAME").unwrap());
        let told: Told = &|_, _| true;
        for every in [None, Some(told)] {
            let t = std::time::Instant::now();
            let l = check(&d, every).unwrap();
            l.iter().for_each(|p| println!("{:?} {} {:?}", p.state, p.id, p.says));
            println!("{} in {:.0} ms", code(&l), t.elapsed().as_secs_f64() * 1e3);
            assert_eq!(state(&l), State::Right);
        }
    }
}
