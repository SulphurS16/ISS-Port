//! The trophies: which the player has earned, and when.
//!
//! The game has a small layer of its own for them (an object with a flag each, 0x55b1c0 to 0x55b8e0), whose thread asked the console. Here they lie in
//! `trophies.txt` in the player's folder, a line each: `trophy <number> <seconds since 1970>`, as the owner's other ports write them. The first one is the
//! platinum, which the console gave by itself once all others were there; so does the port. A note in the picture says that one was earned.
//!
//! The game goes by them too: what counts towards one (ten sign twirlers, ten wounded) it only counts while they are there, and one way it knows that the
//! story was finished is that the trophy for either ending is there (0x1e3790).
//!
//! What they are called stands among the game's own texts, in the player's language. (The console took the names from `sce_sys/trophy/trophy00.trp`, where they
//! are sealed; its pictures aren't. Which number has which name: from the scripts that give them, `docs/ENGINE.md`, and those pictures.)
//! (After the owner's First Light port, `crates/ifl/src/trophies.rs`.)

use crate::{places, say};
use config::texts::{fill, say as words, upper};
use pages::{Draw, Letters, Rect, Style};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const FILE: &str = "trophies.txt";
/// Where the one object of that layer stands (0xeb1f0 to 0xeb220 hand it on).
const OBJECT: u32 = 0x7f79258;
/// Of it: it can't be used; the console knows of it; the flags, a byte each; the flags were looked at anew.
const FAILED: usize = 0;
const READY: usize = 0x78;
const FLAGS: usize = 0x84;
const KNOWN: usize = 0xb4;

/// The game's texts with their names, in the order of their numbers: `u_trophy_<this>_name`, and what they ask for `_desc`.
const NAMES: [&str; 48] = [
    "platinum",
    "pain_builds_character",
    "it_takes_a_village",
    "your_little_secret",
    "redeem_fetch",
    "corrupt_fetch",
    "redeem_eugene",
    "corrupt_eugene",
    "forgive_but_never_forget",
    "my_brothers_keeper",
    "fate_worse_than_death",
    "the_bitch_is_dead",
    "the_high_road",
    "the_hero_they_deserve",
    "let_me_get_the_door_for_you",
    "spinoff",
    "everyones_a_critic",
    "drugdealers",
    "activists",
    "gang",
    "sbt",
    "heal",
    "wound",
    "avatar_of_good",
    "avatar_of_evil",
    "follow_the_glow",
    "shardcore",
    "poke_your_eye_out",
    "nothing_to_see_here",
    "audio_logs",
    "get_off_my_streets",
    "not_very_hidden",
    "king_of_the_tag",
    "one_showdown",
    "half_showdowns",
    "all_showdowns",
    "one_district",
    "i_like_it_here",
    "this_is_my_house",
    "carnage",
    "drop_everything",
    "frequent_flyer",
    "who_put_this_here",
    "triple_attack",
    "double_smoke_stack_attack",
    "cough_drop",
    "sure_shot",
    "overkill_much",
];
/// (The one for the wounded has its name under another word than what it asks for.)
fn texts(n: usize) -> [String; 2] {
    let t = NAMES[n];
    [format!("u_trophy_{}_name", if t == "wound" { "wounded" } else { t }), format!("u_trophy_{t}_desc")]
}

/// Those earned, with the time.
static EARNED: Mutex<BTreeMap<u32, u64>> = Mutex::new(BTreeMap::new());
/// Notes to be shown, one after the other, and since when the first one is.
static NOTES: Mutex<(VecDeque<String>, Option<Instant>)> = Mutex::new((VecDeque::new(), None));

fn read(text: &str) -> BTreeMap<u32, u64> {
    text.lines()
        .filter_map(|l| {
            let mut w = l.strip_prefix("trophy ")?.split_whitespace();
            Some((w.next()?.parse().ok().filter(|n| *n < NAMES.len() as u32)?, w.next()?.parse().ok()?))
        })
        .collect()
}
fn written(l: &BTreeMap<u32, u64>) -> String {
    let lines: String = l.iter().map(|(n, t)| format!("trophy {n} {t}\n")).collect();
    format!("# Trophies earned: number, and when (seconds since 1970).\n{lines}")
}

/// One of them as a page shows it: its name, what it asks for, and when it was earned.
pub struct Shown {
    pub name: String,
    pub asks: String,
    pub when: Option<String>,
}
pub fn all() -> Vec<Shown> {
    let l = EARNED.lock().unwrap();
    let when = |t: u64| {
        let [y, m, d, h, n] = sys::local_time(t as i64);
        format!("{y}-{m:02}-{d:02}, {h:02}:{n:02}")
    };
    let shown = |n: usize| {
        let [name, asks] = texts(n).map(|t| crate::menus::named(&t));
        Shown { name: name.unwrap_or_else(|| format!("{n}")), asks: asks.unwrap_or_default(), when: l.get(&(n as u32)).copied().map(when) }
    };
    (0..NAMES.len()).map(shown).collect()
}

/// What earning one more brings: that one, and the platinum if it was the last of the others. (Again: nothing.)
fn brings(l: &BTreeMap<u32, u64>, n: u32) -> Vec<u32> {
    let last = NAMES.len() as u32;
    if n >= last || l.contains_key(&n) {
        return vec![];
    }
    let whole = n != 0 && !l.contains_key(&0) && (1..last).all(|k| k == n || l.contains_key(&k));
    [n].into_iter().chain(whole.then_some(0)).collect()
}
fn earn(n: u32) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut l = EARNED.lock().unwrap();
    let new = brings(&l, n);
    if new.is_empty() {
        return;
    }
    for n in new {
        l.insert(n, now);
        let name = crate::menus::named(&texts(n as usize)[0]);
        say!("trophy {n} ({}) is earned, {} of {}", name.as_deref().unwrap_or("without a name"), l.len(), NAMES.len());
        NOTES.lock().unwrap().0.push_back(name.unwrap_or_else(|| fill("{} of {}", &[&l.len().to_string(), &NAMES.len().to_string()])));
    }
    WAITS.fetch_add(1, SeqCst);
    // (Not on the game's own thread: the disk may take a moment, and so may a virus scanner that has the file open.)
    if let Err(e) = std::thread::Builder::new().name("trophies".into()).spawn(keep) {
        WAITS.fetch_sub(1, SeqCst);
        say!("trophies: {FILE} can't be written: {e}");
    }
}
/// How many times the file is still to be written.
static WAITS: AtomicU32 = AtomicU32::new(0);
fn keep() {
    static ONE: Mutex<()> = Mutex::new(());
    let one = ONE.lock().unwrap();
    let file = places::get().own.join(FILE);
    // (What a file holds that couldn't be read at the start goes along, or nothing is written over it.)
    let r = settings::read_there(&file).map_err(|e| format!("can't be read ({e}), so nothing is written over it")).and_then(|t| {
        let mut l = EARNED.lock().unwrap();
        t.iter().flat_map(|t| read(t)).for_each(|(n, t)| _ = l.entry(n).and_modify(|x| *x = t.min(*x)).or_insert(t));
        let t = written(&l);
        drop(l);
        ::files::replace(&file, t.as_bytes()).map_err(|e| format!("can't be written: {e}"))
    });
    if let Err(e) = r {
        say!("trophies: {FILE} {e}");
    }
    drop(one);
    WAITS.fetch_sub(1, SeqCst);
}
/// The game ends: what was earned is written down first.
pub fn at_the_end() {
    let since = Instant::now();
    while WAITS.load(SeqCst) > 0 && since.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The flags in the game's object, as they are.
///
/// # Safety
/// `o` is that object.
unsafe fn flags(o: *mut u8) {
    // SAFETY: the caller's word: 48 bytes from there on, and the one that says they were looked at.
    unsafe {
        EARNED.lock().unwrap().keys().for_each(|n| *o.add(FLAGS + *n as usize) = 1);
        *o.add(KNOWN) = 1;
    }
}
host::for_game! {
    fn start(o: *mut u8) {
        *EARNED.lock().unwrap() = settings::read_there(&places::get().own.join(FILE)).ok().flatten().map(|t| read(&t)).unwrap_or_default();
        // SAFETY: the engine's own object.
        unsafe {
            *o.add(FAILED) = 0;
            o.add(READY).cast::<u32>().write(1);
            flags(o);
        }
    }
    /// What the engine's thread was asked for: 1, a trophy is earned (else only to look at them again, or to end).
    ///
    /// (`_o` isn't the object: the engine's own never looks at it, so who calls leaves whatever is there, for a trophy what our lock left. Until 2026-12-26 the flags were set by it: bytes
    /// somewhere else in the engine's data, and in another build the end of the game at the first trophy, as in the owner's First Light port, f13e480. `tools/re/unread.py` finds such.)
    fn ask(_o: usize, what: u64, which: u64) {
        if what as u32 == 1 {
            earn(which as u32);
            // SAFETY: there is one such object, and this is where it stands.
            unsafe { flags(host::at(OBJECT) as *mut u8) };
        }
    }
    fn end(_o: *mut u8) {}
    /// For a list of steps: as if a script had given it, by the engine's own function.
    fn given(n: u32) {
        theirs::give()(host::at(OBJECT), n);
    }
}
host::ours! {
    start: 0x55b1c0, fn(*mut u8), start;
    ask: 0x55b290, fn(usize, u64, u64), ask;
    end: 0x55b380, fn(*mut u8), end;
}
host::theirs! {
    give: 0x55b540, fn(usize, u32);
}
pub fn as_if(n: u32) {
    given(n);
}

/// A note stands so long, and comes and goes in so much of it.
const STANDS: Duration = Duration::from_secs(6);
const COMES: f32 = 0.35;
/// The note there is just now, in the upper left corner, below the hero's sign.
pub fn draw() -> Vec<Draw> {
    let mut l = NOTES.lock().unwrap();
    let Some(text) = l.0.front().cloned() else { return Vec::new() };
    let t = l.1.get_or_insert_with(Instant::now).elapsed();
    if t > STANDS {
        l.0.pop_front();
        l.1 = None;
        return Vec::new();
    }
    drop(l);
    let strength = (t.as_secs_f32() / COMES).min((STANDS - t).as_secs_f32() / COMES).clamp(0.0, 1.0);
    let (title, body) = (Style { font: 1, size: 44.0 }, Style { font: 0, size: 34.0 });
    let head = upper(words("Trophy Earned"));
    let letters = crate::paper::Theirs;
    let wide = letters.width(title, &head).max(letters.width(body, &text)) + 56.0;
    // (It slides in from the side.)
    let left = crate::menus::wide() as f32 * -0.5 + 60.0 - (1.0 - strength) * 60.0;
    let at = Rect::new(left, 170.0, left + wide.max(300.0), 280.0);
    let all = Rect::new(-4000.0, -540.0, 4000.0, 540.0);
    let x = at.left + 28.0;
    let yellow = [0.96, 0.72, 0.06, strength];
    vec![
        Draw::Box { at, colour: [0.03, 0.03, 0.03, 0.86 * strength], clip: all },
        Draw::Box { at: Rect::new(at.left, at.bottom, at.left + 6.0, at.top), colour: yellow, clip: all },
        Draw::Text { x, y: 250.0, style: title, colour: yellow, text: head, clip: all },
        Draw::Text { x, y: 203.0, style: body, colour: [1.0, 1.0, 1.0, 0.92 * strength], text, clip: all },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_file_is_read_as_it_was_written() {
        let l = BTreeMap::from([(3, 1_798_055_101), (0, 5)]);
        assert_eq!(read(&written(&l)), l);
        assert_eq!(read("trophy 99 1\ntrophy x\n# trophy 1 1\ntrophy 2 7 more\n"), BTreeMap::from([(2, 7)]));
    }
    #[test]
    fn the_last_one_brings_the_platinum() {
        let mut l: BTreeMap<u32, u64> = (1..47).map(|n| (n, 1)).collect();
        assert_eq!(brings(&l, 47), [47, 0]);
        assert_eq!((brings(&l, 5), brings(&l, 48)), (vec![], vec![]));
        l.remove(&9);
        assert_eq!(brings(&l, 47), [47]);
    }
    #[test]
    fn every_one_has_a_name_of_its_own() {
        let mut l = NAMES.to_vec();
        l.sort_unstable();
        l.dedup();
        assert_eq!(l.len(), NAMES.len());
        assert_eq!(texts(22), ["u_trophy_wounded_name", "u_trophy_wound_desc"]);
    }
}
