//! The movies' decoder as the engine's movie thread uses it: coded pictures in, pictures out in the order they are shown. The
//! engine reads the files, keeps ten pictures and shows them by itself.

use crate::say;
use host::for_game;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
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
/// A movie's pixels are taken there for the card. Says so when an earlier picture comes after a later one.
pub fn taken(at: u64) {
    static LAST: Mutex<Vec<(usize, i64)>> = Mutex::new(Vec::new());
    static BACK: AtomicU32 = AtomicU32::new(0);
    let Some((movie, number)) = ROOMS.lock().unwrap().iter().find(|r| r.1.start == at).map(|r| (r.0, r.2)) else { return };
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
    static LATER: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("ISS_MOVIES").is_ok_and(|v| v == "later"));
    !*LATER && ROOMS.lock().unwrap().iter().any(|r| r.1.contains(&at))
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
                say!("a movie of {}x{}: {} pictures in {:.1} s", c.2, c.3, c.1, c.0.elapsed().as_secs_f64());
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
const _: () = assert!(std::mem::offset_of!(Needs, picture) == 0x28 && std::mem::offset_of!(Needs, aligned) == 0x30 && std::mem::offset_of!(About, times) == 0x20 && std::mem::offset_of!(Coded, times) == 0x18);
