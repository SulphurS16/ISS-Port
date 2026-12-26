//! The movies' decoder as the engine's movie thread uses it: coded pictures in, pictures out in the order they are shown. The
//! engine reads the files, keeps ten pictures and shows them by itself. And which of them is on show (below).

use crate::graphics::calls::rd;
use crate::say;
use host::for_game;
use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::{LazyLock, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use video::{Decoder, Took};

const FAILED: i32 = 0x80c1_0001u32 as i32;
const NO_ROOM: i32 = 0x80c1_0004u32 as i32;

struct Movie {
    decoder: Decoder,
    /// Pictures handed out since when, for the log: whether movies keep their speed.
    counted: (std::time::Instant, u32, u32, u32),
    /// The two times of each coded picture that is inside, and a word of the engine's.
    times: VecDeque<(i64, [u64; 3])>,
    number: i64,
    /// How many pictures came out, in the order they are shown.
    given: i64,
    said: bool,
}

/// What a decoder needs, as the engine asks for it: memory of its own (none here) and the size of a picture.
#[repr(C)]
struct Needs {
    _size: u64,
    memory: u64,
    _memory_at: u64,
    card_memory: u64,
    _card_memory_at: u64,
    picture: u64,
    aligned: u32,
}
#[repr(C)]
struct Wanted {
    _size: u64,
    kind: u32,
    profile: u32,
    level: u32,
    width: u32,
    height: u32,
}
#[repr(C)]
struct Handle {
    _size: u64,
    movie: *mut Movie,
    _version: u64,
}
/// A coded picture: where, how long, when it is shown, when decoded, a word of the engine's.
#[repr(C)]
struct Coded {
    _size: u64,
    at: *const u8,
    length: u32,
    times: [u64; 3],
}
#[repr(C)]
struct Room {
    _size: u64,
    at: *mut u8,
    length: u64,
}
#[repr(C)]
struct About {
    _size: u64,
    there: u32,
    kind: u32,
    width: u32,
    pitch: u32,
    height: u32,
    times: [u64; 3],
}

/// Where movies' pictures lie: whose, from where to where, which of its pictures lies there now. (Ten for each movie.)
static ROOMS: Mutex<Vec<(usize, std::ops::Range<u64>, i64)>> = Mutex::new(Vec::new());
/// Which of a movie's pictures each texture of the card got from a place: the place, the texture, whose picture, its number.
static GOT: Mutex<Vec<(u64, u32, usize, i64)>> = Mutex::new(Vec::new());
/// Whether a texture has the very picture already that lies there. (The engine names the picture on show anew in every frame: at 230 frames a second each of a TV's thirty pictures a second went to
/// the card seven or eight times, 80 MB a second for one screen, until 2026-12-25.)
pub fn has_got(at: u64, id: u32) -> bool {
    let r = ROOMS.lock().unwrap();
    let Some(now) = r.iter().find(|r| r.1.start == at).map(|r| (r.0, r.2)) else { return false };
    GOT.lock().unwrap().iter().any(|g| (g.0, g.1) == (at, id) && (g.2, g.3) == now)
}
/// The film over the whole picture that was put forward last, and which of its pictures. None: none for a while. (For the log, how evenly films come to the screen.)
static FORWARDED: Mutex<Option<(usize, i64, std::time::Instant)>> = Mutex::new(None);
pub fn on_the_screen() -> Option<(usize, i64)> {
    FORWARDED.lock().unwrap().filter(|f| f.2.elapsed() < std::time::Duration::from_millis(200)).map(|f| (f.0, f.1))
}
/// A movie's pixels are taken there for a texture of the card. Says so when an earlier picture comes after a later one.
pub fn taken(at: u64, id: u32) {
    static LAST: Mutex<Vec<(usize, i64)>> = Mutex::new(Vec::new());
    static BACK: AtomicU32 = AtomicU32::new(0);
    let Some((movie, number, long)) = ROOMS.lock().unwrap().iter().find(|r| r.1.start == at).map(|r| (r.0, r.2, r.1.end - at)) else { return };
    // (The cutscenes and logos: 1920x1080. The TVs of the city have a third of that.)
    if long > 2_000_000 {
        *FORWARDED.lock().unwrap() = Some((movie, number, std::time::Instant::now()));
    }
    {
        let mut g = GOT.lock().unwrap();
        g.retain(|g| (g.0, g.1) != (at, id));
        if g.len() >= 256 {
            g.remove(0);
        }
        g.push((at, id, movie, number));
    }
    // (Black is 16 there: nothing but zeroes is no picture, and is shown green.)
    // SAFETY: the engine's room for it, whole.
    if (0..64).all(|i| unsafe { *((at + long / 65 * i) as *const u8) } == 0) {
        static EMPTY: AtomicU32 = AtomicU32::new(0);
        if EMPTY.fetch_add(1, Relaxed) < 20 {
            say!("a movie's picture {number} is empty when it is shown ({at:#x})");
        }
    }
    let mut l = LAST.lock().unwrap();
    match l.iter_mut().find(|x| x.0 == movie) {
        Some(x) => {
            if number < x.1 && BACK.fetch_add(1, Relaxed) < 20 {
                say!("a movie's pictures out of order: {number} after {}", x.1);
            }
            x.1 = number;
        }
        None => l.push((movie, number)),
    }
}
/// Whether a movie's picture lies there.
///
/// The engine puts one forward (its texture is given that address) and at once asks for the next by the clock. A place in the ring may be filled again when
/// its picture lies three behind the one asked for: after a frame that came late that can be the very one on show, and the picture ten later was seen in
/// its place for a frame. (Found in the owner's First Light port, 78f209a.) So the pixels are taken as soon as it is put forward (`calls::placed`):
/// until then it is safe.
pub fn has(at: u64) -> bool {
    // (`ISS_MOVIES=later`: as it was, to see the fault.)
    static LATER: LazyLock<bool> = LazyLock::new(|| std::env::var("ISS_MOVIES").is_ok_and(|v| v == "later"));
    !*LATER && ROOMS.lock().unwrap().iter().any(|r| r.1.contains(&at))
}

// ---------------------------------------------------------------------------
// Which picture is on show

/// A picture's two descriptions, its brightness and its colour.
type Pair = [[u32; 8]; 2];
/// What was put forward, for whoever draws.
///
/// The engine has two pairs of descriptions for a movie and takes turns: its thread waits until a frame has gone out, puts one pair forward, and at once wipes the
/// other for the next picture. Whoever draws asks which pair it is, and reads it after that. At the PS4's pace the thread was long done by then. Here a frame can
/// follow the last in two milliseconds, and when the thread wakes late, the pair is wiped between the asking and the reading: that frame was green (seen twice in
/// one of 71 test runs). So whoever asks gets a copy, made when the pair was put forward and left alone while a frame may still read it.
struct Forward {
    /// Where the engine's pairs lie, and which copy belongs to each.
    of: Vec<([usize; 2], usize)>,
    next: usize,
}
static FORWARD: Mutex<Forward> = Mutex::new(Forward { of: Vec::new(), next: 0 });
/// So many are put forward before a copy is written again.
const COPIES: usize = 256;
static COPY: LazyLock<usize> = LazyLock::new(|| Box::leak(vec![[[0u32; 8]; 2]; COPIES].into_boxed_slice()).as_mut_ptr() as usize);
fn copy(n: usize) -> *mut Pair {
    (*COPY + n * size_of::<Pair>()) as *mut Pair
}
/// A movie's description is complete: its place is written and the picture is on the card.
///
/// # Safety
/// `t` is the engine's.
pub unsafe fn put_forward(t: *const [u32; 8], at: u64) {
    // (Brightness first, by the same thread.)
    thread_local!(static FIRST: Cell<Option<(usize, [u32; 8])>> = const { Cell::new(None) });
    // SAFETY: the caller's word.
    let its = unsafe { t.read_unaligned() };
    if ROOMS.lock().unwrap().iter().any(|r| r.1.start == at) {
        FIRST.set(Some((t as usize, its)));
        return;
    }
    let Some((first, brightness)) = FIRST.take() else { return };
    let mut f = FORWARD.lock().unwrap();
    let n = f.next;
    f.next = (n + 1) % COPIES;
    // SAFETY: ours; whoever got this one last has drawn long ago.
    unsafe { copy(n).write([brightness, its]) };
    let pair = [first, t as usize];
    match f.of.iter_mut().find(|x| x.0 == pair) {
        Some(x) => x.1 = n,
        None => f.of.push((pair, n)),
    }
}
/// The copy of a pair of the engine's; the pair itself if it never came by (nothing is shown then, or `ISS_MOVIES=theirs`: as it was).
fn instead(pair: [usize; 2]) -> [usize; 2] {
    static THEIRS: LazyLock<bool> = LazyLock::new(|| std::env::var("ISS_MOVIES").is_ok_and(|v| v == "theirs" || v == "later"));
    if *THEIRS {
        return pair;
    }
    let f = FORWARD.lock().unwrap();
    f.of.iter().find(|x| x.0 == pair).map_or(pair, |x| [copy(x.1) as usize, copy(x.1) as usize + size_of::<[u32; 8]>()])
}
/// This frame shows a film over the whole picture. (Asked once for each frame.)
static COVERS: AtomicBool = AtomicBool::new(false);
pub fn covers() -> bool {
    COVERS.swap(false, Relaxed)
}
/// To bring the fault about (`ISS_MOVIE_LATE=<ms>`): the movies' thread hears so much later that a frame has gone out, as it does on a busy PC, and a frame takes so
/// much longer between asking and drawing.
static LATE: LazyLock<u64> = LazyLock::new(|| std::env::var("ISS_MOVIE_LATE").ok().and_then(|v| v.parse().ok()).unwrap_or(0));
/// How often the engine's own pair was wiped between the asking and the end of drawing, of so many frames of films.
static WIPED: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

/// What the engine says of the movie on show: its kind (3 a film, 4 a menu's, below 3 the TVs'), how many pictures are beside and below each other in it, its pair.
#[repr(C)]
#[derive(Default)]
struct OnShow {
    kind: i32,
    _one: i32,
    _beside: [i32; 2],
    pair: [usize; 2],
}
const FILM: i32 = 3;
/// The program that draws a film over the whole picture, the main thread's list, and how dark the picture is.
const FILMS: u32 = 0x7d4_bf30;
const LIST: u32 = 0xf3_9970;
const DARK: u32 = 0x7d4_4d60;
for_game! {
    fn on_show(player: usize, to: *mut OnShow) {
        own::on_show()(player, to);
        // SAFETY: the caller's room for it.
        let to = unsafe { &mut *to };
        to.pair = instead(to.pair);
    }
    /// A film's frame, whole. (The engine's own, 0x28fb80, but for the copy.)
    fn film(player: usize) -> bool {
        let mut on = OnShow::default();
        own::on_show()(player, &mut on);
        if on.kind != FILM {
            return false;
        }
        // SAFETY: the engine's descriptions, which it never gives back while a film runs.
        let now = || unsafe { on.pair.map(|t| (t as *const [u32; 8]).read_unaligned()) };
        let (asked, pair) = (now(), instead(on.pair));
        if *LATE > 0 {
            std::thread::sleep(std::time::Duration::from_millis(*LATE));
        }
        COVERS.store(true, Relaxed);
        // SAFETY: the engine's own objects, on its main thread.
        unsafe { theirs::draw()(rd(host::at(FILMS)), rd(host::at(LIST)), pair[0], pair[1]) };
        theirs::dark()(0.0, host::at(DARK));
        WIPED[0].fetch_add((now() != asked) as u32, Relaxed);
        WIPED[1].fetch_add(1, Relaxed);
        true
    }
    /// A film is made. It keeps its name as long as it lives, and lets go of it at its end. The name of a mission's own film is a text inside the mission's package, which nobody
    /// counts (it says 0, as the program's own texts do), and a script can hold the film for seconds after the package is gone: what the film counts down then is somebody
    /// else's. Mostly that changes a number nobody can trace, and where it says 1 the film gives back memory that was never taken: so ended `msn_ctn` left while its film stood ready
    /// (2026-12-25). So a film whose name stands in a package gets one of its own.
    fn make(film: usize, name: *const usize, kind: u32, again: i32) {
        // SAFETY: the engine's texts: how often it is held (16 bits), then its letters.
        unsafe {
            let text = *name;
            if *(text as *const u16) != 0 || (host::base()..host::base() + host::program().size).contains(&text) {
                own::make()(film, name, kind, again);
            } else {
                let mut mine = 0usize;
                theirs::text()(&mut mine, text + 2, usize::MAX);
                own::make()(film, &mine, kind, again);
                // (The film holds it now, this hand no more. An empty one is the program's own.)
                let held = &mut *(mine as *mut u16);
                if *held > 1 {
                    *held -= 1;
                }
            }
        }
        crate::pieces::film(film, kind);
    }
    /// A frame has gone out: the movies' thread is woken.
    fn gone_out(player: usize) {
        if *LATE == 0 {
            return own::gone_out()(player);
        }
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(*LATE));
            own::gone_out()(player);
        });
    }
    /// For the TVs in the world, and for the menus.
    fn tv(player: usize, brightness: *mut usize, colour: *mut usize) -> bool {
        let there = own::tv()(player, brightness, colour);
        renamed(there, brightness, colour);
        there
    }
    fn menu(player: usize, brightness: *mut usize, colour: *mut usize) -> bool {
        let there = own::menu()(player, brightness, colour);
        renamed(there, brightness, colour);
        there
    }
}
fn renamed(there: bool, brightness: *mut usize, colour: *mut usize) {
    if there {
        // SAFETY: the caller's room for both.
        unsafe { [*brightness, *colour] = instead([*brightness, *colour]) };
    }
}
host::ours! {
    on_show(also): 0x28fa30, fn(usize, *mut OnShow), on_show;
    film(also): 0x28fb80, fn(usize) -> bool, film;
    make(also): 0x2898f0, fn(usize, *const usize, u32, i32), make;
    gone_out(also): 0x28eb20, fn(usize), gone_out;
    tv(also): 0x28ec40, fn(usize, *mut usize, *mut usize) -> bool, tv;
    menu(also): 0x28fc40, fn(usize, *mut usize, *mut usize) -> bool, menu;
}
host::theirs! {
    draw: 0x4575b0, fn(usize, usize, usize, usize);
    dark: 0x431200, fn(f32, usize);
    // A text of its own, held once: to where, its letters, how many at most.
    text: 0x60d650, fn(*mut usize, usize, usize);
}

// SAFETY, for all of these: the engine's own objects.
for_game! {
    fn needs(w: *const Wanted, to: *mut Needs) -> i32 {
        let (w, to) = unsafe { (&*w, &mut *to) };
        (to.memory, to.card_memory, to.picture, to.aligned) = (0, 256, pitch(w.width) as u64 * w.height as u64 * 3 / 2, 256);
        0
    }
    fn create(w: *const Wanted, _needs: *const Needs, to: *mut Handle) -> i32 {
        let w = unsafe { &*w };
        // (Enough for 1920x1080 several times over.)
        let Some(decoder) = Decoder::new(4) else {
            say!("a movie can't be shown: there is no decoder");
            return FAILED;
        };
        say!("a movie of at most {}x{} (profile {}, level {}, kind {})", w.width, w.height, w.profile, w.level, w.kind);
        unsafe { (*to).movie = Box::into_raw(Box::new(Movie { decoder, counted: (std::time::Instant::now(), 0, w.width, w.height), times: VecDeque::new(), number: 0, given: 0, said: false })) };
        0
    }
    fn delete(h: *mut Handle) -> i32 {
        let m = unsafe { std::mem::replace(&mut (*h).movie, std::ptr::null_mut()) };
        ROOMS.lock().unwrap().retain(|r| r.0 != m as usize);
        if !m.is_null() {
            drop(unsafe { Box::from_raw(m) });
        }
        0
    }
    fn reset(h: *mut Handle) -> i32 {
        let m = unsafe { &mut *(*h).movie };
        m.decoder.reset();
        m.times.clear();
        0
    }
    fn decode(h: *mut Handle, coded: *const Coded, room: *const Room, about: *mut About) -> i32 {
        let (m, c) = unsafe { (&mut *(*h).movie, &*coded) };
        let data = unsafe { std::slice::from_raw_parts(c.at, c.length as usize) };
        m.number += 1;
        let number = m.number;
        m.times.push_back((number, c.times));
        match m.decoder.feed(data, number) {
            Ok(true) => {}
            // (One goes out for each that comes in, so it is never full.)
            Ok(false) => return FAILED,
            Err(e) => {
                if !std::mem::replace(&mut m.said, true) {
                    say!("a movie's picture is damaged ({e})");
                }
            }
        }
        picture(m, room, about)
    }
    /// The stream is at its end: one of those still inside each time.
    fn flush(h: *mut Handle, room: *const Room, about: *mut About) -> i32 {
        let m = unsafe { &mut *(*h).movie };
        m.decoder.end();
        picture(m, room, about)
    }
}
/// Lines of a picture as the card reads them: the engine shows the pictures as linear textures, whose lines are whole 64 bytes
/// (the menus' clips of the powers are 544 wide, which isn't).
fn pitch(width: u32) -> u32 {
    width.next_multiple_of(64)
}
fn picture(m: &mut Movie, room: *const Room, about: *mut About) -> i32 {
    // SAFETY: as above.
    let (room, a) = unsafe { (&*room, &mut *about) };
    (a.there, a.kind) = (0, 0);
    let whose = m as *const Movie as usize;
    match m.decoder.take() {
        Took::Picture(p) => {
            // SAFETY: the engine's room for a picture, as long as it says.
            let to = unsafe { std::slice::from_raw_parts_mut(room.at, room.length as usize) };
            let place = room.at as u64..room.at as u64 + room.length;
            m.given += 1;
            {
                let mut l = ROOMS.lock().unwrap();
                match l.iter_mut().find(|r| r.0 == whose && r.1 == place) {
                    Some(r) => r.2 = m.given,
                    None => l.push((whose, place, m.given)),
                }
            }
            // (Coded pictures are whole blocks of sixteen lines: 1088 for 1080. The decoder leaves the rest away.)
            let pitch = pitch(p.width as u32);
            if !p.write(to, pitch as usize, p.height) {
                return NO_ROOM;
            }
            (a.there, a.width, a.pitch, a.height) = (1, p.width as u32, pitch, p.height as u32);
            let c = &mut m.counted;
            c.1 += 1;
            if c.0.elapsed().as_secs() >= 10 {
                let [wiped, frames] = [0, 1].map(|i| WIPED[i].swap(0, Relaxed));
                say!("a movie of {}x{}: {} pictures in {:.1} s; {frames} frames of films, {wiped} of them while their pair was wiped", c.2, c.3, c.1, c.0.elapsed().as_secs_f64());
                (c.0, c.1) = (std::time::Instant::now(), 0);
            }
            let i = m.times.iter().position(|t| t.0 == p.time);
            a.times = i.and_then(|i| m.times.remove(i)).map_or([0; 3], |t| t.1);
            0
        }
        Took::Nothing | Took::End => 0,
        Took::Damaged(_) => 0,
    }
}
crate::system! {
    sceVideodecQueryResourceInfo = needs as *const () as usize,
    sceVideodecCreateDecoder = create as *const () as usize,
    sceVideodecDeleteDecoder = delete as *const () as usize,
    sceVideodecReset = reset as *const () as usize,
    sceVideodecDecode = decode as *const () as usize,
    sceVideodecFlush = flush as *const () as usize,
}
const _: () = assert!(std::mem::offset_of!(Needs, picture) == 0x28 && std::mem::offset_of!(Needs, aligned) == 0x30 && std::mem::offset_of!(About, times) == 0x20 && std::mem::offset_of!(Coded, times) == 0x18 && size_of::<OnShow>() == 0x20);

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever asked keeps a whole pair, whatever the engine's thread does with its own meanwhile.
    #[test]
    fn a_pair_that_was_asked_for_stays() {
        let place = 0x7_0000_0000u64;
        ROOMS.lock().unwrap().push((1, place..place + 0x1000, 1));
        let mut theirs = [[[0u32; 8]; 2]; 2];
        let forward = |p: &mut Pair, n: u32| {
            *p = [[n; 8], [n + 100; 8]];
            // SAFETY: this test's own.
            unsafe {
                put_forward(&p[0], place);
                put_forward(&p[1], place + 0x800);
            }
        };
        let of = |p: &Pair| [&raw const p[0] as usize, &raw const p[1] as usize];
        // SAFETY: as above, or a copy.
        let read = |p: [usize; 2]| p.map(|a| unsafe { *(a as *const [u32; 8]) }[0]);
        // (Nobody put it forward yet.)
        assert_eq!(instead(of(&theirs[0])), of(&theirs[0]));
        forward(&mut theirs[0], 1);
        let first = instead(of(&theirs[0]));
        forward(&mut theirs[1], 2);
        theirs[0] = [[0; 8]; 2];
        assert_eq!((read(first), read(instead(of(&theirs[1])))), ([1, 101], [2, 102]));
        forward(&mut theirs[0], 3);
        assert_eq!((read(first), read(instead(of(&theirs[0])))), ([1, 101], [3, 103]));
    }
}
