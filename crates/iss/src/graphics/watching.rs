//! A test run's watch over its own pictures (the owner, 2026-12-23): every picture that is shown, the game's and those between, is put against
//! those around it on the card (the crate `watch`), and what flashes, flickers, changes its shade, stays behind, tears or pops is kept with the
//! place, the script's step and the settings. Of all other pictures nothing is left.
//!
//! On with `ISS_WATCH=1` (`tools/try.sh` sets it), off otherwise: a player's game has none of it. It takes the card about a millisecond a picture
//! at 2560x1440, so not where speed is measured.
//!
//! Into the run's folder under `watch`: `found.txt`, a line for each event, and for each of the `MOST` strongest a picture: before, itself and
//! after, whole with the place framed, and below that close up. `tools/watched.py` sums it up.

use super::frame::png;
use super::{core, resolve, size};
use crate::say;
use gnm::gpu::{Access, Format, Image};
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};
use watch::judge::{Event, Found, Judge, Kind, Seen};

static ON: AtomicBool = AtomicBool::new(false);
pub fn start() {
    ON.store(std::env::var("ISS_WATCH").is_ok_and(|v| v == "1"), Relaxed);
}

/// Events of each kind whose pictures are kept, the strongest; what only one picture has, its neighbours not, counts for more. (By kinds: a flame that
/// dances, a `Flicker`, is in many places and would leave no room for the rest.)
const MOST: usize = 10;

/// Pictures of an event that are wanted: the one it was found in, and those it was put between.
struct Want {
    found: Found,
    file: PathBuf,
}
struct Eye {
    watch: watch::Watch,
    /// The next picture's number; how the last ones came to be (None: drawn by the game), and how far the camera went to them (metres, degrees).
    next: u64,
    made: VecDeque<(u64, Option<String>, [f32; 2])>,
    /// The card's words on their way, and pictures for files, with the submissions they come with.
    looks: VecDeque<(u64, watch::Look)>,
    copies: VecDeque<(u64, Want, Vec<watch::Copy>)>,
    wants: Vec<Want>,
}
static EYE: Mutex<Option<Eye>> = Mutex::new(None);

/// How much stronger something has to be to count while the camera goes so far between the picture before and the one after: things right before it pass within
/// one. (Metres, degrees; from the owner's Bloodborne port, where railings and pillars were 100 of 123 finds.)
fn ease([metres, degrees]: [f32; 2]) -> f32 {
    1.0 + ((metres - 0.03).max(0.0) / 0.03).powi(2) + ((degrees - 1.5).max(0.0) / 1.5).powi(2)
}

enum Job {
    /// Pictures of another size from now on.
    Anew((u32, u32), (u32, u32)),
    /// What the card says of a picture; whether it lies between two of the game's; how much stronger than usual something has to be in it (`ease`).
    Look(watch::Look, bool, f32),
    End(mpsc::Sender<()>),
}
static TO: Mutex<Option<mpsc::Sender<Job>>> = Mutex::new(None);
/// Pictures taken, not to be watched, looked at; events, pictures of them written.
static COUNTS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
const TAKEN: usize = 0;
const LEFT: usize = 1;
const LOOKED: usize = 2;
const FOUND: usize = 3;
const WRITTEN: usize = 4;
/// Files being written.
static WRITING: AtomicU64 = AtomicU64::new(0);

fn send(j: Job) {
    let mut g = TO.lock().unwrap();
    let to = g.get_or_insert_with(|| {
        let (to, from) = mpsc::channel();
        let _ = std::thread::Builder::new().name("watch".into()).spawn(move || judging(from));
        to
    });
    let _ = to.send(j);
}

/// The bits as they are, without the curve a view of them would take off: the watch looks at colours as a display gets them.
fn plain(f: Format) -> Format {
    match f.0 {
        27 | 29 => Format(28),
        90 | 91 => Format(87),
        23 => Format(24),
        _ => f,
    }
}

/// A picture that is shown, drawn by what was handed over before. `between`: how far it is on the way from one of the game's to the next.
pub fn take(image: &Image, between: Option<f64>) {
    if !ON.load(Relaxed) {
        return;
    }
    let mut g = EYE.lock().unwrap();
    if let Err(e) = taken(&mut g, image, between) {
        let n = COUNTS[LEFT].fetch_add(1, Relaxed) + 1;
        if n.is_power_of_two() {
            say!("watch: {n} pictures not watched: {e}");
        }
    }
}
fn taken(g: &mut Option<Eye>, image: &Image, between: Option<f64>) -> Result<(), String> {
    let gpu = core().g;
    let (is, format) = ((image.desc.width, image.desc.height), plain(image.desc.format));
    if g.as_ref().is_none_or(|e| !e.watch.fits(is, format, false)) {
        // (The numbers go on, so that what is told of a run names each picture once.)
        let next = g.take().map_or(1, |e| {
            gpu.wait(gpu.next_submission() - 1);
            e.next + 16
        });
        let w = watch::Watch::new(gpu, is, format, false)?;
        say!("watch: pictures of {}x{} ({:?}) from number {next} on, {} MB of the card's memory", is.0, is.1, image.desc.format, w.bytes() >> 20);
        send(Job::Anew(is, w.grid()));
        *g = Some(Eye { watch: w, next, made: VecDeque::new(), looks: VecDeque::new(), copies: VecDeque::new(), wants: vec![] });
    }
    let e = g.as_mut().unwrap();
    e.read(gpu.finished());
    let number = e.next;
    LATEST.store(number, Relaxed);
    e.next += 1;
    e.made.push_back((number, between.map(|b| format!("{b:.2} of the way")), super::between::step_of_a_picture()));
    if e.made.len() > 64 {
        e.made.pop_front();
    }
    let mut c = gpu.commands()?;
    c.buffers(Access::All, Access::CopyFrom);
    c.barriers();
    // (Those wanted first: this picture takes the place of the oldest.)
    let mut copies = vec![];
    for w in std::mem::take(&mut e.wants) {
        let (m, s) = (w.found.number, w.found.span);
        let l: Vec<_> = [m.saturating_sub(s), m, m + s].iter().filter_map(|&n| e.watch.keep(&mut c, n).ok().flatten()).collect();
        if l.len() == 3 {
            copies.push((w, l));
        }
    }
    let looks = e.watch.take(&mut c, image, number)?;
    c.buffers(Access::All, Access::All);
    c.barriers();
    // (By itself, right behind what drew it: so they come one after another as they are numbered.)
    let n = core().submit_apart(vec![c.finish()]);
    e.looks.extend(looks.into_iter().map(|l| (n, l)));
    e.copies.extend(copies.into_iter().map(|(w, l)| (n, w, l)));
    COUNTS[TAKEN].fetch_add(1, Relaxed);
    Ok(())
}
impl Eye {
    /// What the card is done with goes on.
    fn read(&mut self, done: u64) {
        while self.looks.front().is_some_and(|l| l.0 <= done) {
            let (_, l) = self.looks.pop_front().unwrap();
            let between = self.made.iter().any(|m| m.0 == l.number && m.1.is_some());
            let from = (l.number + 1).saturating_sub(l.span)..=l.number + l.span;
            let went = self.made.iter().filter(|m| from.contains(&m.0)).fold([0.0; 2], |w, m| [w[0] + m.2[0], w[1] + m.2[1]]);
            send(Job::Look(l, between, ease(went)));
        }
        while self.copies.front().is_some_and(|l| l.0 <= done) {
            let (_, w, l) = self.copies.pop_front().unwrap();
            WRITING.fetch_add(1, Relaxed);
            let write = move || {
                match sheet(&w.found, &l) {
                    Some((px, pw, ph)) => {
                        if let Err(e) = std::fs::write(&w.file, png(pw, ph, &px)) {
                            say!("watch: a picture can't be written: {e}");
                        }
                        COUNTS[WRITTEN].fetch_add(1, Relaxed);
                    }
                    None => say!("watch: no picture of what was found in number {}", w.found.number),
                }
                WRITING.fetch_sub(1, Relaxed);
            };
            if std::thread::Builder::new().name("watch file".into()).spawn(write).is_err() {
                WRITING.fetch_sub(1, Relaxed);
            }
        }
    }
    /// How a picture came to be, and those next to it.
    fn told(&self, number: u64) -> String {
        // (How far the camera went to it: a picture unlike those around it may be the camera's doing.)
        let of = |n: u64| {
            let m = self.made.iter().find(|m| m.0 == n);
            let went = m.map_or([0.0; 2], |m| m.2);
            let went = if went[0] > 0.02 || went[1] > 0.5 { format!(" ({:.2} m and {:.1} degrees on)", went[0], went[1]) } else { String::new() };
            format!("{}{went}", m.and_then(|m| m.1.as_deref()).unwrap_or("the game's"))
        };
        format!("picture {number}: {}; before it {}, after it {}", of(number), of(number - 1), of(number + 1))
    }
}

/// The number of the picture that came last (for a test's list, so that what the check finds can be looked up in it).
static LATEST: AtomicU64 = AtomicU64::new(0);
pub fn latest() -> u64 {
    LATEST.load(Relaxed)
}

/// Four bytes a point as they lie in the card's formats, as red, green, blue.
fn rgb(f: Format, p: &[u8]) -> Option<[u8; 3]> {
    Some(match f.0 {
        28 => [p[0], p[1], p[2]],
        87 => [p[2], p[1], p[0]],
        24 => {
            let v = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
            [0, 10, 20].map(|s| (v >> (s + 2)) as u8)
        }
        _ => return None,
    })
}
/// Before, itself, after: whole, 640 wide, with what was found framed; below, the place close up.
fn sheet(f: &Found, l: &[watch::Copy]) -> Option<(Vec<u8>, u32, u32)> {
    const W: u32 = 640;
    let (w, h) = l.first()?.size;
    let low = (h * W / w).max(1);
    // Close up: as large as the picture is, or all that was found and some around it, in 16:9.
    let (cx, cy) = ((f.at[0] + f.at[2]) / 2, (f.at[1] + f.at[3]) / 2);
    let wide = W.max((f.at[2] - f.at[0]) * 5 / 4).max((f.at[3] - f.at[1]) * 5 / 4 * 16 / 9).min(w).min(h * 16 / 9);
    let high = (wide * 9 / 16).min(h);
    let (x, y) = (cx.saturating_sub(wide / 2).min(w - wide), cy.saturating_sub(high / 2).min(h - high));
    let near = W * 9 / 16;
    let (tw, th) = (3 * W, low + near);
    let mut out = vec![255u8; (tw * th * 4) as usize];
    for (k, c) in l.iter().enumerate() {
        // SAFETY: mapped, four bytes a point, the card done with it.
        let raw = unsafe { std::slice::from_raw_parts(c.buffer.ptr(), (w * h * 4) as usize) };
        rgb(c.format, raw)?;
        // (Each point of what is shown smaller: the mean of up to sixteen of those it stands for.)
        let mut lay = |from: [u32; 4], top: u32, size: (u32, u32)| {
            for v in 0..size.1 {
                for u in 0..size.0 {
                    let (x0, x1) = (from[0] + u * from[2] / size.0, from[0] + ((u + 1) * from[2]).div_ceil(size.0));
                    let (y0, y1) = (from[1] + v * from[3] / size.1, from[1] + ((v + 1) * from[3]).div_ceil(size.1));
                    let (sx, sy) = ((x1 - x0).div_ceil(4).max(1), (y1 - y0).div_ceil(4).max(1));
                    let (mut sum, mut n) = ([0u32; 3], 0);
                    for b in (y0..y1.min(h)).step_by(sy as usize) {
                        for a in (x0..x1.min(w)).step_by(sx as usize) {
                            let i = ((b * w + a) * 4) as usize;
                            let p = rgb(c.format, &raw[i..i + 4]).unwrap();
                            (0..3).for_each(|k| sum[k] += p[k] as u32);
                            n += 1;
                        }
                    }
                    let to = (((top + v) * tw + k as u32 * W + u) * 4) as usize;
                    (0..3).for_each(|k| out[to + k] = (sum[k] / n.max(1)) as u8);
                }
            }
        };
        lay([0, 0, w, h], 0, (W, low));
        lay([x, y, wide, high], low, (W, near));
        let s = |v: u32, of: u32, to: u32| (v * to / of).min(to - 1);
        let (x0, y0, x1, y1) = (s(f.at[0], w, W), s(f.at[1], h, low), s(f.at[2], w, W), s(f.at[3], h, low));
        let mut dot = |x: u32, y: u32| {
            let i = ((y * tw + k as u32 * W + x) * 4) as usize;
            out[i..i + 3].copy_from_slice(&[255, 40, 40]);
        };
        (x0..=x1).for_each(|x| (dot(x, y0), dot(x, y1)).1);
        (y0..=y1).for_each(|y| (dot(x0, y), dot(x1, y)).1);
    }
    Some((out, tw, th))
}

/// What makes the pictures now.
fn settings() -> String {
    let (shown, scene) = size::wished();
    let by = if resolve::on() { resolve::method().name_for(scene, if size::smaller() { shown } else { scene }) } else { "the game's own smoothing".into() };
    let rate = crate::steps::pretended().map_or(String::new(), |r| format!(", {r} frames a second pretended"));
    format!("{}x{} shown, the scene {}x{}, {by}, {} between{rate}", shown.0, shown.1, scene.0, scene.1, super::between::chosen())
}
/// Where all this is.
fn place() -> String {
    let at = super::between::stands().map_or("no camera".into(), |p| format!("camera at {:.0} {:.0} {:.0}", p[0], p[1], p[2]));
    format!("{:.1} s, {at}, {}", crate::log::seconds(), crate::drive::now())
}

/// How much more than its least an event's strength is.
fn worth(f: &Found) -> f32 {
    f.by / match f.kind {
        Kind::Flash => 30.0,
        Kind::Shade => 60.0,
        Kind::Behind => 6.0,
        Kind::Uneven => 20.0,
        Kind::Back | Kind::Twice => 2.0,
        Kind::Pop => 45.0,
        // (Ghosting is a fault however little of the picture it takes.)
        Kind::Double => 10.0,
        Kind::Flicker => 2.0,
        Kind::Unlike => 3.0,
    }
}
fn line(e: &Event, told: &str) -> String {
    let f = &e.worst;
    let far = if f.kind == Kind::Flicker {
        format!(", restless in {:.0} % of them", 100.0 * f.often)
    } else if f.kind == Kind::Unlike {
        format!(", those between two of the game's always {} by {:.1} of 255 there", if f.often < 0.0 { "darker" } else { "brighter" }, f.often.abs())
    } else if f.span > 1 {
        ", against those four before and after".into()
    } else {
        String::new()
    };
    format!(
        "#{} {} of {:.0} ({:.1} times what counts) in {} of the pictures {} to {}, the worst {}, at {} {} to {} {}{far}; {told}",
        e.id,
        f.kind.name(),
        f.by,
        worth(f),
        e.times,
        e.first,
        e.last,
        f.number,
        e.at[0],
        e.at[1],
        e.at[2],
        e.at[3]
    )
}
/// What a stretch of pictures under the same settings was like.
fn stretch(s: &Seen, set: &str) -> String {
    let (still, moving) = (s.still.max(1) as f64, s.moving.max(1) as f64);
    let between = if s.between > 0 { format!("; {} between while moving, on average {:.3} of the way", s.between, s.on_the_way / s.between as f64) } else { String::new() };
    // (How many of the parts that move show the picture before as well: of the game's own pictures, of those between.)
    let part = |k: usize| 100.0 * s.double[k] as f64 / s.parts[k].max(1) as f64;
    let double = if s.parts[0] + s.parts[1] > 0 {
        format!("; double {:.2} % of the {} parts that move in the game's pictures, {:.2} % of {} in those between", part(1), s.parts[1], part(0), s.parts[0])
    } else {
        String::new()
    };
    format!("{} pictures: {} standing (detail {:.2}, {:.3} from one to the next), {} moving (detail {:.2}){between}{double}; {set}", s.pictures, s.still, s.detail[0] / still, s.restless / still, s.moving, s.detail[1] / moving)
}

/// What the thread that reads the card's words keeps of the run.
struct Notes {
    folder: PathBuf,
    file: Option<std::fs::File>,
    judge: Option<Judge>,
    /// What is told of each event that is still open, by its number.
    told: HashMap<u32, String>,
    /// The files kept, by their events: how much each is worth.
    kept: Vec<(u32, f32, PathBuf, Kind)>,
    /// Events counted before the pictures' size last changed.
    before: u32,
    set: String,
    looked: u64,
}
impl Notes {
    fn say(&mut self, text: &str) {
        if self.file.is_none() {
            let _ = std::fs::create_dir_all(&self.folder);
            self.file = std::fs::File::create(self.folder.join("found.txt")).ok();
        }
        if let Some(f) = &mut self.file {
            let _ = writeln!(f, "{text}");
        }
    }
    /// Writes the events that are over by this picture.
    fn over(&mut self, number: u64) {
        let Some(l) = self.judge.as_mut().map(|j| j.over(number)) else { return };
        for mut e in l {
            let t = self.told.remove(&e.id).unwrap_or_default();
            e.id += self.before;
            self.say(&line(&e, &t));
        }
    }
    /// Writes what the pictures under these settings were like, and counts anew.
    fn settled(&mut self) {
        let Some(s) = self.judge.as_mut().map(|j| std::mem::take(&mut j.seen)) else { return };
        if s.pictures > 0 {
            let t = stretch(&s, &self.set);
            self.say(&t);
        }
    }
    fn look(&mut self, l: watch::Look, between: bool, ease: f32) {
        let Some(j) = &mut self.judge else { return };
        let (number, span) = (l.number, l.span);
        let found = j.look(number, span, &l.cells(), between, ease);
        if let Some(e) = EYE.lock().unwrap().as_mut() {
            e.watch.read(l);
        }
        COUNTS[LOOKED].fetch_add(1, Relaxed);
        self.looked += 1;
        if self.looked % 64 == 0 {
            let now = settings();
            if now != self.set {
                self.settled();
                self.set = now;
            }
        }
        for f in found {
            self.found(f);
        }
        self.over(number);
    }
    fn found(&mut self, f: Found) {
        super::casts::flashed(f.kind.name(), f.by as f32, f.number);
        let (e, keep) = self.judge.as_mut().unwrap().put(f);
        let made = |n| EYE.lock().unwrap().as_ref().map_or(String::new(), |e| e.told(n));
        if e.times == 1 && !self.told.contains_key(&e.id) {
            self.told.insert(e.id, format!("{}; {}; {}", place(), settings(), made(f.number)));
            if COUNTS[FOUND].fetch_add(1, Relaxed) < 100 {
                say!("watch: #{} {} of {:.0} in picture {} at {:?}", self.before + e.id, f.kind.name(), f.by, f.number, f.at);
            }
        }
        if !keep {
            return;
        }
        if e.times > 1
            && let Some(t) = self.told.get_mut(&e.id)
        {
            *t += &format!("; worse in {}", made(f.number));
        }
        let (id, w) = (self.before + e.id, worth(&f) * if f.span == 1 { 10.0 } else { 1.0 });
        // (The first of an event, and in another file its worst: what it looks like as a rule may be another thing.)
        let file = self.folder.join(format!("{id:03}-{}{}.png", f.kind.name(), if e.times > 1 { "-worst" } else { "" }));
        if let Some(k) = self.kept.iter_mut().find(|k| k.2 == file) {
            k.1 = w;
        } else if self.kept.iter().filter(|k| k.3 == f.kind).count() < MOST {
            self.kept.push((id, w, file.clone(), f.kind));
        } else {
            let i = (0..self.kept.len()).filter(|&k| self.kept[k].3 == f.kind).min_by(|&a, &b| self.kept[a].1.total_cmp(&self.kept[b].1)).unwrap();
            if self.kept[i].1 >= w {
                return;
            }
            let _ = std::fs::remove_file(&self.kept[i].2);
            self.kept[i] = (id, w, file.clone(), f.kind);
        }
        let _ = std::fs::create_dir_all(&self.folder);
        if let Some(e) = EYE.lock().unwrap().as_mut() {
            e.wants.push(Want { found: f, file });
        }
    }
}
/// The thread that reads the card's words.
fn judging(from: mpsc::Receiver<Job>) {
    sys::cores::mine(sys::cores::Side::Away);
    let folder = crate::places::get().own.join("watch");
    let mut n = Notes { folder, file: None, judge: None, told: HashMap::new(), kept: vec![], before: 0, set: String::new(), looked: 0 };
    for job in from {
        match job {
            Job::Anew(size, grid) => {
                n.over(u64::MAX);
                n.settled();
                n.before += n.judge.as_ref().map_or(0, |j| j.ids());
                n.judge = Some(Judge::new(size, grid));
                n.set = settings();
            }
            Job::Look(l, between, ease) => n.look(l, between, ease),
            Job::End(done) => {
                n.over(u64::MAX);
                n.settled();
                // (Weaker than what came later, and written after it was let go.)
                for f in std::fs::read_dir(&n.folder).into_iter().flatten().flatten().map(|f| f.path()) {
                    if f.extension().is_some_and(|e| e == "png") && !n.kept.iter().any(|k| k.2 == f) {
                        let _ = std::fs::remove_file(f);
                    }
                }
                let _ = done.send(());
            }
        }
    }
}

/// The run ends: what is still on its way or open is written.
pub fn finish() {
    if !ON.swap(false, Relaxed) {
        return;
    }
    let (t, long) = (Instant::now(), Duration::from_secs(5));
    if let Some(e) = EYE.lock().unwrap().as_mut() {
        let g = core().g;
        g.wait(g.next_submission() - 1);
        e.read(g.finished());
    }
    while WRITING.load(Relaxed) > 0 && t.elapsed() < long {
        std::thread::sleep(Duration::from_millis(20));
    }
    if TO.lock().unwrap().is_some() {
        let (done, wait) = mpsc::channel();
        send(Job::End(done));
        let _ = wait.recv_timeout(long);
    }
    let n = |k: usize| COUNTS[k].load(Relaxed);
    say!("watch: {} pictures watched, {} not, {} looks at them; {} found, {} times pictures of them kept", n(TAKEN), n(LEFT), n(LOOKED), n(FOUND), n(WRITTEN));
}
