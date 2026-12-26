//! A test player that fights, and what the game writes on the screen meanwhile. (For lists of steps: nothing of this runs for a player.)
//!
//! `fight <seconds> [alive] [still|close] [hold] [<height>]`: for so long by the game's clock the hero aims at an enemy (L2; the camera is turned as the mouse turns it, as quickly as a hand), fires
//! (R2) while it is in front of him, steps to one side and the other, walks up to those far away, and goes on to the next one. Whether a shot hits and all that
//! follows is the game's. `alive`: hit points and the smoke's reserve are filled up each frame, so that a fight can go on for all its waves.
//! `still`: he stays where he stands (a boss over lava). `close`: he runs up to them and strikes instead of firing. `hold`: he holds the trigger for the strong shot of overcharged
//! smoke, from close by. Whoever is down gets the triangle ("Subdue", "Punish"), and what a prompt on the screen asks for is pressed. A height: so many centimetres above where they are he aims (25 as it is; who floats, more).
//! `shoot <x>,<y>,<z> [<seconds>]`: the same at a place, a camera on a wall or a drone, from where he stands; `shoot thing:<class>:<name's number> [<seconds>]` at the nearest thing
//! of that class with that name, wherever it goes (`tools/re/live.py of` finds them).
//! Where the game stands still for a word of the player's (a help text) it gets one.
//! `weaken <points>`: nobody who is after him has more hit points than that, so that showdowns and bosses come to their ends sooner (`off`: as they are).
//! `alive on` does that at any time, `people [<metres>]` lists who is about, `face <x>,<y>,<z>` looks at a place.
//! `words on`: every text of the menus and the HUD goes into the log as it changes, with the game's clock.
//!
//! (After the owner's First Light port, `crates/ifl/src/fighter.rs` there, 143a4ae.)

use crate::graphics::between;
use crate::pads::{Held, button};
use crate::{menus, mouse, pads, probe, say, scripts};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};
use std::time::Instant;

fn get<T: Copy>(at: usize) -> T {
    // SAFETY: a field of an object of the engine's, or a word of its data, on its main thread between two frames.
    unsafe { (at as *const T).read_unaligned() }
}
fn put<T>(at: usize, v: T) {
    // SAFETY: as above.
    unsafe { (at as *mut T).write_unaligned(v) }
}
/// The game's clock, in 1/1440 s.
fn clock() -> i32 {
    get(host::at(0xe16294))
}
/// The people: the engine's list of a class (STEP, 7), the next one at +0x88.
pub const PEOPLE: usize = 7;
const NEXT: usize = 0x88;
mod at {
    /// In the world; hit points, the most and now (`CURRENT_HIT_POINTS`, 0x2e3ef0); hostile to the hero (`IS_HOSTILE_TO_HERO`, 0x2e3f60); what it is at (`IS_DEAD`,
    /// 0x2e41b0: 5).
    pub const THERE: usize = 0xe5;
    pub const MOST: usize = 0xc00;
    pub const POINTS: usize = 0xc04;
    pub const HOSTILE: usize = 0x1720;
    pub const DOES: usize = 0x1ad0;
    /// Whether he can die (`CAN_DIE`; 0x4f47a0 asks).
    pub const MORTAL: usize = 0x1af8;
    pub const DEAD: i32 = 5;
    pub const DOWN: i32 = 2;
}
/// The hero's object of powers, and in it the smoke's reserve: what is there, what it holds.
const STATES: u32 = 0x1d0cfe0;
const SMOKE: [usize; 2] = [0x1a1e8, 0x1a1f0];

/// Those who are after him, alive, with where they are.
fn enemies() -> Vec<(usize, [f32; 3])> {
    let mut l = Vec::new();
    let mut o = menus::first_of(PEOPLE);
    for _ in 0..5000 {
        if o == 0 {
            break;
        }
        if get::<u8>(o + at::THERE) != 0 && get::<u32>(o + at::HOSTILE) & 1 != 0 && get::<i32>(o + at::DOES) != at::DEAD && get::<f32>(o + at::POINTS) > 0.0
            && let Ok(p) = probe::in_world(o)
        {
            l.push((o, p));
        }
        o = get(o + NEXT);
    }
    l
}

/// Those who are down and may be dealt with (`DOWN`).
fn downed() -> Option<(usize, [f32; 3])> {
    let mut o = menus::first_of(PEOPLE);
    for _ in 0..5000 {
        if o == 0 {
            break;
        }
        if get::<u8>(o + at::THERE) != 0 && get::<u32>(o + at::HOSTILE) & 1 != 0 && get::<i32>(o + at::DOES) == at::DOWN
            && let Ok(p) = probe::in_world(o)
        {
            return Some((o, p));
        }
        o = get(o + NEXT);
    }
    None
}

struct Fight {
    /// Seconds left, by the game's clock, and where that stood.
    left: f32,
    clock: i32,
    alive: bool,
    /// Who is aimed at, for how long, and what they had left.
    at: usize,
    on: f32,
    points: f32,
    /// Seconds since the last shot began; of the step to the side.
    shot: f32,
    side: f32,
    downs: u32,
    hits: u32,
    /// When the game's clock last went on.
    went: Instant,
    /// Nobody is aimed at, but this place.
    place: Option<Mark>,
    way: Way,
    /// So much above their place he aims; so long the trigger stays in for a shot.
    high: f64,
    holds: f32,
    /// Time in the second in which a prompt is answered.
    asks: f32,
}
/// How he goes about it: as said above.
#[derive(Clone, Copy, PartialEq)]
pub enum Way {
    Fires,
    Still,
    Close,
}
/// What is aimed at when it is nobody: a place, or a thing of the engine's (an object), wherever that goes.
#[derive(Clone, Copy)]
pub enum Mark {
    Place([f32; 3]),
    Thing(usize),
}
static FIGHT: Mutex<Option<Fight>> = Mutex::new(None);
static OVER: Condvar = Condvar::new();

/// How somebody is, for a list.
pub fn how(o: usize) -> String {
    let (there, hostile, does) = (get::<u8>(o + at::THERE) != 0, get::<u32>(o + at::HOSTILE) & 1 != 0, get::<i32>(o + at::DOES));
    format!("{} of {} hit points{}{}, at {does}", get::<f32>(o + at::POINTS), get::<f32>(o + at::MOST), if hostile { ", hostile" } else { "" }, if there { "" } else { ", not in the world" })
}
/// `alive on|off`: whether he keeps his hit points and his smoke whatever happens, in a fight or not.
pub static ALIVE: AtomicBool = AtomicBool::new(false);
/// Who can't die for the time being.
static IMMORTAL: AtomicUsize = AtomicUsize::new(0);
/// Nothing kills him: he can't die, by the engine's own word for it, and no blow takes hit points from him (`points`). (Filling them up again wasn't enough, 2026-12-26: a blow that took
/// them all left him "dying" (4) for good, and while he is that no rule of a mission works and enemies stand about: Augustine's fight couldn't end.)
fn stay_alive(hero: usize) {
    put(hero + at::POINTS, get::<f32>(hero + at::MOST));
    put(hero + at::MORTAL, 0u8);
    IMMORTAL.store(hero, Relaxed);
    let states: usize = get(host::at(STATES));
    if states != 0 {
        put(states + SMOKE[0], get::<f32>(states + SMOKE[1]));
    }
}
host::ours! {
    points(also): 0x4f38b0, fn(f32, usize, usize), points_;
}
host::for_game! {
    /// Somebody's hit points are set (`CURRENT_HIT_POINTS`; every blow comes here too): at none he goes down or dies. In a test the hero keeps them all. (One left wasn't
    /// enough: near death his streak is lost, and the picture stays grey.)
    fn points_(now: f32, who: usize, blow: usize) {
        let kept = who != 0 && who == IMMORTAL.load(Relaxed);
        own::points()(if kept { now.max(get(who + at::MOST)) } else { now }, who, blow)
    }
}
/// `face <x>,<y>,<z> [<degrees>]`: turns the view at a place with the mouse, so many degrees below it (the middle of the phone's viewfinder is some 5.5 above the picture's).
pub fn face(place: [f32; 3], below: f32) -> Result<(), String> {
    for _ in 0..8 {
        let (eye, [round, up]) = between::stands().zip(between::faces()).ok_or("the camera isn't known")?;
        let to: [f64; 3] = std::array::from_fn(|i| place[i] as f64 - eye[i]);
        let across = turned(round.to_radians(), to[1].atan2(to[0]));
        let up = to[2].atan2(to[0].hypot(to[1])) - (up + below as f64).to_radians();
        if across.hypot(up) < 0.004 {
            break;
        }
        mouse::moved(-across / 0.0012, -up / 0.0012);
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    say!("the camera faces {:?}", between::faces());
    Ok(())
}

/// Fights for so many seconds of the game's.
pub fn fight(seconds: f32, alive: bool, way: Way, high: f64, hold: bool) {
    begin(seconds, alive, None, way, high, if hold { 1.6 } else { 0.1 });
}
/// Fires at a place or a thing for so long.
pub fn shoot(at: Mark, seconds: f32) {
    begin(seconds, true, Some(at), Way::Still, 0.0, 0.1);
}
fn begin(seconds: f32, alive: bool, place: Option<Mark>, way: Way, high: f64, holds: f32) {
    let mut f = FIGHT.lock().unwrap();
    *f = Some(Fight { left: seconds, clock: clock(), alive, at: 0, on: 0.0, points: 0.0, shot: 0.0, side: 0.0, downs: 0, hits: 0, went: Instant::now(), place, way, high, holds, asks: 0.0 });
    let since = Instant::now();
    while f.is_some() && since.elapsed().as_secs_f32() < 60.0 + seconds * 30.0 {
        f = OVER.wait_timeout(f, std::time::Duration::from_secs(1)).unwrap().0;
    }
    if let Some(x) = f.take() {
        say!("fight: {} hits, {} down, not over after {:.0} s: {:.1} s left", x.hits, x.downs, since.elapsed().as_secs_f32(), x.left);
    }
    pads::hold(Held::NOTHING);
}
/// What is added to an angle to get to another one, the short way.
fn turned(from: f64, to: f64) -> f64 {
    use std::f64::consts::{PI, TAU};
    (to - from + PI).rem_euclid(TAU) - PI
}
/// Further than this (metres) he walks up to whom he aims at.
const FAR: f32 = 18.0;
/// From here (metres) the strong shot of overcharged smoke hits.
const REACH: f32 = 7.0;
/// The end of a frame.
/// The most hit points an enemy has, in a test (the bits of a float; 0: as they are).
static MOST: AtomicU32 = AtomicU32::new(0);
pub fn weaken(points: f32) {
    MOST.store(points.to_bits(), Relaxed);
}
pub fn frame() {
    words();
    let most = f32::from_bits(MOST.load(Relaxed));
    if most > 0.0 && scripts::hero() != 0 {
        enemies().iter().filter(|e| get::<f32>(e.0 + at::POINTS) > most).for_each(|e| put(e.0 + at::POINTS, most));
    }
    let mut g = FIGHT.lock().unwrap();
    let me = scripts::hero() as usize;
    if me != 0 && (ALIVE.load(Relaxed) || g.as_ref().is_some_and(|f| f.alive)) {
        stay_alive(me);
    } else if IMMORTAL.swap(0, Relaxed) == me && me != 0 {
        put(me + at::MORTAL, 1u8);
    }
    let Some(f) = g.as_mut() else { return };
    let now = clock();
    let step = ((now - f.clock) as f32 / 1440.0).clamp(0.0, 0.1);
    f.clock = now;
    f.left -= step;
    if f.left <= 0.0 {
        say!("fight: over, {} hits, {} down", f.hits, f.downs);
        *g = None;
        OVER.notify_all();
        return;
    }
    if step == 0.0 {
        // (The game waits: for a word of the player's, most likely, "Continue" under a help text. Half a second later it gets one, a tenth of a second long.)
        let waited = f.went.elapsed().as_millis();
        pads::hold(if waited > 500 && waited % 500 < 100 { Held { buttons: button::CROSS, ..Held::NOTHING } } else { Held::NOTHING });
        return;
    }
    f.went = Instant::now();
    let hero = scripts::hero() as usize;
    if hero == 0 {
        return;
    }
    // (A place stands for somebody who takes no harm.)
    let all = match f.place {
        None => enemies(),
        Some(Mark::Place(p)) => vec![(1, p)],
        Some(Mark::Thing(o)) => probe::in_world(o).map(|p| vec![(1, p)]).unwrap_or_default(),
    };
    let Ok(me) = probe::in_world(hero) else { return };
    let far = |p: &[f32; 3]| p.iter().zip(me).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt() / 100.0;
    // The one that is aimed at: hit, or down, or for too long without either.
    if f.at != 0 && f.place.is_none() {
        match all.iter().find(|e| e.0 == f.at) {
            None => {
                f.downs += 1;
                say!("fight: {:x} is down after {:.2} s, {} so far, {} left", f.at, f.on, f.downs, all.len());
                f.at = 0;
            }
            Some(_) => {
                let p: f32 = get(f.at + at::POINTS);
                if p != f.points {
                    f.hits += 1;
                    say!("fight: {:x} hit after {:.2} s, {} to {p}", f.at, f.on, f.points);
                    f.points = p;
                    f.on = 0.0;
                }
                f.on += step;
            }
        }
    }
    if (f.at == 0 || f.on > 5.0)
        && let Some((o, p)) = all.iter().filter(|e| e.0 != f.at).min_by(|a, b| far(&a.1).total_cmp(&far(&b.1))).or(all.first())
    {
        if f.place.is_some() {
            f.on = 0.0;
            f.at = *o;
        } else if f.at != *o {
            say!("fight: at {o:x}, {:.1} m away, {} hit points, of {}", far(p), get::<f32>(o + at::POINTS), all.len());
        }
        (f.at, f.on, f.points) = (*o, 0.0, if f.place.is_some() { 0.0 } else { get(o + at::POINTS) });
    }
    let mut hands = Held::NOTHING;
    // What the game asks for on the screen, for a third of a second in every one.
    let asked = menus::ASKED.swap(0, Relaxed) & !(button::L2 | button::R2);
    if asked != 0 && f.place.is_none() {
        f.asks = (f.asks + step) % 1.0;
        if f.asks < 0.35 {
            pads::hold(Held { buttons: asked, ..Held::NOTHING });
            return;
        }
    }
    if f.place.is_none() && f.way != Way::Still && let (Some((_, p)), Some(eye), Some([round, _])) = (downed(), between::stands(), between::faces()) {
        let across = turned(round.to_radians(), (p[1] as f64 - eye[1]).atan2(p[0] as f64 - eye[0]));
        mouse::moved(-(across * 0.2).clamp(-0.2, 0.2) / 0.0012, 0.0);
        f.shot = (f.shot + step) % 0.8;
        if far(&p) > 1.6 {
            hands.sticks = [across.sin().mul_add(-1.0, 0.0) as f32, -across.cos() as f32, 0.0, 0.0];
        } else if f.shot < 0.12 {
            hands.buttons |= button::TRIANGLE;
        }
        pads::hold(hands);
        return;
    }
    if let (Some((_, p)), Some(eye), Some([round, up])) = (all.iter().find(|e| e.0 == f.at), between::stands(), between::faces()) {
        // (A person's place is at the hips: the chest is a little higher.)
        let to: [f64; 3] = std::array::from_fn(|i| p[i] as f64 + if i == 2 { f.high } else { 0.0 } - eye[i]);
        let across = turned(round.to_radians(), to[1].atan2(to[0]));
        let up = to[2].atan2(to[0].hypot(to[1])) - up.to_radians();
        // (As a hand goes: quick while far off, slower as it gets there; and never faster than half a turn in a quarter of a second.)
        let share = 1.0 - (-step as f64 / 0.06).exp();
        let most = 12.0 * step as f64;
        mouse::moved(-(across * share).clamp(-most, most) / 0.0012, -(up * share).clamp(-most, most) / 0.0012);
        f.side = (f.side + step) % 3.0;
        if f.way == Way::Close {
            // (A blow is a third of a second; a jump now and then where something is in the way.)
            f.shot = (f.shot + step) % 0.35;
            if far(p) > 2.0 {
                hands.sticks = [0.0, -1.0, 0.0, 0.0];
                if f.on > 2.5 && f.side < 0.25 {
                    hands.buttons |= button::CROSS;
                }
            }
            if far(p) < 4.0 && f.shot < 0.12 {
                hands.buttons |= button::SQUARE;
            }
            pads::hold(hands);
            return;
        }
        // (Far away, or long without a hit, something between them most likely: up to them, with a jump now and then. Not aimed meanwhile, he runs so.)
        if f.way == Way::Still {
            // (He stands where he was put.)
        } else if f.holds > 0.5 {
            // (The strong shot reaches a few metres.)
            if far(p) > REACH {
                hands.sticks = [0.0, -1.0, 0.0, 0.0];
                if f.on > 2.5 && f.side < 0.25 {
                    hands.buttons |= button::CROSS;
                }
            }
        } else if far(p) > FAR || f.on > 2.5 {
            hands.sticks = [0.0, -1.0, 0.0, 0.0];
            if f.side < 0.25 {
                hands.buttons |= button::CROSS;
            }
        } else {
            hands.sticks[0] = if f.side < 1.5 { 0.6 } else { -0.6 };
        }
        if f.way == Way::Still || f.holds > 0.5 && far(p) <= REACH || f.holds < 0.5 && (far(p) <= 1.5 * FAR && f.on <= 2.5 || f.on > 4.0) {
            hands.buttons |= button::L2;
            hands.triggers[0] = 1.0;
            f.shot += step;
            if across.hypot(up) < 0.05 || f.shot < f.holds {
                // (A tenth of a second in, a tenth out.)
                if f.shot > f.holds + 0.1 {
                    f.shot = 0.0;
                }
                if f.shot < f.holds {
                    hands.buttons |= button::R2;
                    hands.triggers[1] = 1.0;
                }
            }
        }
    }
    pads::hold(hands);
}

/// What each text said when last looked at; none: nobody wants to know.
static WORDS: Mutex<Option<HashMap<usize, String>>> = Mutex::new(None);
pub fn tell_words(on: bool) {
    *WORDS.lock().unwrap() = on.then(HashMap::new);
}
fn words() {
    let mut g = WORDS.lock().unwrap();
    let Some(last) = g.as_mut() else { return };
    let (mut now, mut said) = (HashMap::new(), Vec::new());
    menus::each_text(|o, t| {
        if menus::strength(o) > 0.3 {
            let w = menus::words(t);
            // (The same on many screens is said once.)
            let k = (menus::name_of(o), w.clone());
            if last.get(&t) != Some(&w) && !w.trim().is_empty() && !said.contains(&k) {
                say!("words {:016x}: {w:?} (clock {})", k.0, clock());
                said.push(k);
            }
            now.insert(t, w);
        }
    });
    *last = now;
}

#[cfg(test)]
mod tests {
    use super::turned;
    #[test]
    fn the_short_way_round() {
        assert!((turned(3.0, -3.0) - 0.283_185).abs() < 1e-4);
        assert!((turned(-3.0, 3.0) + 0.283_185).abs() < 1e-4);
        assert!((turned(0.5, 1.0) - 0.5).abs() < 1e-12);
    }
}
