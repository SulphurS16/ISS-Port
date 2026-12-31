//! Sound output. A game hands over blocks of samples and is held back while enough of them wait: the device sets its pace. Without
//! a device, or when none is wanted, the clock does.
//!
//! Frames are kept as 7.1 in the order systems have them (front left and right, centre, low, back left and right, side left and
//! right), and mixed down to what the device has.
//!
//! **A device that drops out never holds the game up, and the sound comes back by itself** (since 2026-12-31). One thread looks after the device: it opens it, and again when the player wants another one, when it is
//! gone or back, or until one works at all. The game waits for a device that takes nothing any more a quarter of a second, once, and goes on by the clock until that takes something again. On Windows the way to
//! the device is the system's own (`sys::sound`), SDL's elsewhere. (After the owner's ports of Shadow of the Colossus, d873ed6, and First Light. Before, a device that was gone for a moment left the game
//! without sound until its next start.)

use std::collections::VecDeque;
use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const RATE: u32 = 48_000;
/// Frames that wait at most: a block of 1,024 plays while the next is made.
const WAITING: usize = 2048;
/// How long the game waits for the device to take something.
const PATIENCE: Duration = Duration::from_millis(250);
const THREE_DB: f32 = std::f32::consts::FRAC_1_SQRT_2;
type Frame = [f32; 8];

/// How the samples of a block lie.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layout {
    Mono,
    Stereo,
    /// Eight a frame, the last two unused: front, centre, low, side.
    FiveOne,
    /// As above.
    SevenOne,
}
impl Layout {
    pub fn samples(self) -> usize {
        match self {
            Layout::Mono => 1,
            Layout::Stereo => 2,
            _ => 8,
        }
    }
    fn frame(self, s: &[f32]) -> Frame {
        match self {
            Layout::Mono => [s[0], s[0], 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            Layout::Stereo => [s[0], s[1], 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            Layout::FiveOne => [s[0], s[1], s[2], s[3], 0.0, 0.0, s[4], s[5]],
            Layout::SevenOne => s[..8].try_into().expect("eight"),
        }
    }
}
/// For a device with so many channels.
fn mix(f: &Frame, channels: usize, to: &mut Vec<f32>) {
    match channels {
        8 => to.extend(f),
        6 => to.extend([f[0], f[1], f[2], f[3], f[6] + THREE_DB * f[4], f[7] + THREE_DB * f[5]]),
        _ => {
            let side = |a: usize, b: usize, c: usize| f[a] + THREE_DB * (f[2] + f[b] + f[c]);
            to.extend([side(0, 4, 6), side(1, 5, 7)]);
        }
    }
}

struct Port {
    layout: Layout,
    volume: [f32; 8],
    waiting: VecDeque<Frame>,
}
struct Output {
    ports: Vec<Option<Port>>,
    /// A device takes the frames.
    playing: bool,
    /// It takes nothing any more: the clock sets the pace until it asks again.
    stalled: bool,
    channels: usize,
    /// When the clock sets the pace: until when what was handed over lasts.
    until: Option<Instant>,
    /// For checks: all that was handed over, in stereo.
    record: Option<(File, u32)>,
}
static OUTPUT: Mutex<Output> = Mutex::new(Output { ports: Vec::new(), playing: false, stalled: false, channels: 2, until: None, record: None });
static TAKEN: Condvar = Condvar::new();
fn output() -> MutexGuard<'static, Output> {
    OUTPUT.lock().unwrap_or_else(|e| e.into_inner())
}

/// Where what there is to say goes.
static LOG: OnceLock<fn(&str)> = OnceLock::new();
fn told(t: &str) {
    if let Some(f) = LOG.get() {
        f(t);
    }
}
/// Which device the player wants (its name or a part of it; empty: the system's own choice) and how many channels (None: as many as are heard); how often that changed.
static WISH: Mutex<(String, Option<usize>)> = Mutex::new((String::new(), None));
static CHANGES: AtomicU32 = AtomicU32::new(0);
fn wish() -> (String, Option<usize>) {
    WISH.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
/// For tests: a device is opened and played to all the same, but gets silence.
pub static UNHEARD: AtomicBool = AtomicBool::new(false);
/// Whose turn it is to play: a thread that isn't any more ends without touching anything (`keep_playing`). 0: nobody's, the sound is over.
static TURN: AtomicU32 = AtomicU32::new(0);
/// When the thread that plays began to let its device go; None: it plays, or looks for one.
static LEAVING: Mutex<Option<Instant>> = Mutex::new(None);

/// Begins to play. `log`: where it is said on what, and what becomes of it. (Blocks pass by the clock, unheard, as long as there is no device.)
pub fn start(log: fn(&str)) {
    let _ = LOG.set(log);
    static ON: std::sync::Once = std::sync::Once::new();
    ON.call_once(|| {
        TURN.store(1, Relaxed);
        let _ = std::thread::Builder::new().name("sound".into()).spawn(keep_playing);
    });
}
/// The end: nothing is played any more, and nobody waits for a device.
pub fn stop() {
    TURN.store(0, Relaxed);
    output().playing = false;
    TAKEN.notify_all();
    // (The thread that plays lets its device go in the order it should, as long as that takes no time.)
    let from = Instant::now();
    while PLAYS.load(Relaxed) && from.elapsed() < Duration::from_millis(300) {
        std::thread::sleep(Duration::from_millis(5));
    }
}
/// The devices that can play, by name.
pub fn devices() -> Vec<String> {
    device::devices()
}
/// Which device plays: the system's own choice (nothing here), or the first whose name holds this; and on how many channels (None: as many as are heard). At once if something plays.
pub fn choose(device: &str, channels: Option<usize>) {
    let mut w = WISH.lock().unwrap_or_else(|e| e.into_inner());
    if *w != (device.to_string(), channels) {
        *w = (device.to_string(), channels);
        CHANGES.fetch_add(1, Relaxed);
    }
}

/// Sees to it that there is a thread that plays. One that doesn't come back from letting a device go (a driver that hangs) is left alone after a while, and another one takes over.
fn keep_playing() {
    let mut turn = TURN.load(Relaxed);
    while turn != 0 {
        *LEAVING.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let Ok(t) = std::thread::Builder::new().name("sound device".into()).spawn(move || look_after(turn)) else {
            std::thread::sleep(Duration::from_secs(2));
            continue;
        };
        while !t.is_finished() {
            std::thread::sleep(Duration::from_millis(500));
            if LEAVING.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() >= Duration::from_secs(5)) {
                told("a device isn't let go: another thread plays from now on");
                break;
            }
        }
        // (Over, or the next one's turn.)
        turn = TURN.compare_exchange(turn, turn.wrapping_add(1).max(1), Relaxed, Relaxed).map_or(0, |t| t.wrapping_add(1).max(1));
    }
}
/// From now on nobody waits for the device: before it is let go, which can take long where it is gone already.
fn leaves(turn: u32) {
    if TURN.load(Relaxed) == turn {
        output().playing = false;
        TAKEN.notify_all();
        *LEAVING.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }
}
/// A thread has a device open.
static PLAYS: AtomicBool = AtomicBool::new(false);
/// Looks after the device: opens it, again when another one is wanted or it is gone, and until one works.
fn look_after(turn: u32) {
    let mut failures = 0u32;
    while TURN.load(Relaxed) == turn {
        let begun = Instant::now();
        PLAYS.store(true, Relaxed);
        let r = device::play(turn);
        if TURN.load(Relaxed) != turn {
            // (At the end somebody waits for this.)
            if TURN.load(Relaxed) == 0 {
                PLAYS.store(false, Relaxed);
            }
            return;
        }
        leaves(turn);
        *LEAVING.lock().unwrap_or_else(|e| e.into_inner()) = None;
        PLAYS.store(false, Relaxed);
        match r {
            Ok(()) => failures = 0,
            Err(e) => {
                // (One that played and is gone: at once on what is there now.)
                if begun.elapsed() >= Duration::from_secs(5) {
                    failures = 0;
                }
                if failures == 0 {
                    told(&format!("no device: {e}. The game goes on without sound until one works"));
                }
                failures += 1;
                std::thread::sleep(Duration::from_millis(if failures == 1 { 300 } else { 2000 }));
            }
        }
    }
}
/// It plays: what, for the log, and the game's sound goes there from now on.
fn plays(turn: u32, name: &str, channels: usize, about: &str) {
    if TURN.load(Relaxed) != turn {
        return;
    }
    told(&format!("{name}, {channels} channels ({about}){}", if UNHEARD.load(Relaxed) { ", all of it silence" } else { "" }));
    let mut o = output();
    (o.channels, o.playing, o.stalled) = (channels, true, false);
}
/// Whether something else is wanted than what plays, or another thread plays.
fn another(turn: u32, changes: u32) -> bool {
    TURN.load(Relaxed) != turn || CHANGES.load(Relaxed) != changes
}
/// Which devices there are, once a run.
fn listed(names: impl Iterator<Item = String>) {
    static LISTED: AtomicBool = AtomicBool::new(false);
    if !LISTED.swap(true, Relaxed) {
        told(&format!("devices {}", names.map(|d| format!("\"{d}\"")).collect::<Vec<_>>().join(", ")));
    }
}
/// Writes what is played into a WAV file too.
pub fn record(to: &Path) -> std::io::Result<()> {
    let mut f = File::create(to)?;
    f.write_all(&header(0))?;
    output().record = Some((f, 0));
    Ok(())
}
fn header(bytes: u32) -> Vec<u8> {
    let mut h = b"RIFF".to_vec();
    h.extend((36 + bytes).to_le_bytes());
    h.extend(b"WAVEfmt ");
    h.extend(16u32.to_le_bytes());
    for v in [3u16, 2] {
        h.extend(v.to_le_bytes());
    }
    h.extend(RATE.to_le_bytes());
    h.extend((RATE * 8).to_le_bytes());
    for v in [8u16, 32] {
        h.extend(v.to_le_bytes());
    }
    h.extend(b"data");
    h.extend(bytes.to_le_bytes());
    h
}

/// How loud everything is, 1 as the game has it.
static LOUD: AtomicU32 = AtomicU32::new(0x3f80_0000);
pub fn loud(v: f32) {
    LOUD.store(v.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
}
/// Makes a block as loud as that, going over from what the last one was, so that nothing clicks.
fn loudness(b: &mut [f32], channels: usize) {
    static LAST: AtomicU32 = AtomicU32::new(0x3f80_0000);
    let to = f32::from_bits(LOUD.load(Ordering::Relaxed));
    let from = f32::from_bits(LAST.swap(to.to_bits(), Ordering::Relaxed));
    if (from, to) == (1.0, 1.0) {
        return;
    }
    let n = (b.len() / channels.max(1)).max(1) as f32;
    for (i, f) in b.chunks_mut(channels.max(1)).enumerate() {
        let v = from + (to - from) * (i as f32 + 1.0) / n;
        f.iter_mut().for_each(|x| *x *= v);
    }
}

/// How the sound comes and goes where it would else break off, and keeps within what the device can play. (From the owner's First Light port, 34255c2, `crates/ifl/src/audio.rs`, who has it from
/// their Bloodborne port. Until 2026-12-26 a gap broke the sound off from one sample to the next, which clicks, and many sounds at once were cut off at the top, which rattles.)
struct Level {
    /// What was heard last; whether there is something to be heard (1) or not (0), or on the way.
    last: Frame,
    there: f32,
    /// What all is turned down by where it would be louder than the device can play.
    held: f32,
}
static LEVEL: Mutex<Level> = Mutex::new(Level::NEW);
/// Moments over which a sound comes or goes that would else break off: 2.7 ms.
const FADE: f32 = 128.0;
impl Level {
    const NEW: Level = Level { last: [0.0; 8], there: 0.0, held: 1.0 };
    /// The next moment, from what waits (nothing: what was heard last dies away).
    fn next(&mut self, waits: Option<Frame>) -> Frame {
        match waits {
            Some(f) => (self.last, self.there) = (f, (self.there + 1.0 / FADE).min(1.0)),
            None => self.there = (self.there - 1.0 / FADE).max(0.0),
        }
        self.last.map(|v| v * self.there)
    }
    /// Keeps the peaks of many sounds at once below what the device can play: turned down just before one, and back up over a fifth of a second.
    fn keep(&mut self, out: &mut [f32], n: usize) {
        const PART: usize = 32;
        const MOST: f32 = 0.985;
        let need: Vec<f32> = out.chunks(PART * n).map(|p| MOST / p.iter().fold(MOST, |m, v| m.max(v.abs()))).collect();
        for (i, p) in out.chunks_mut(PART * n).enumerate() {
            let next = need[i].min(need.get(i + 1).copied().unwrap_or(1.0));
            let (from, to) = (self.held, next.min(self.held + PART as f32 / 9600.0).min(1.0));
            self.held = to;
            if from == 1.0 && to == 1.0 {
                continue;
            }
            let k = (p.len() / n).max(1);
            for (j, f) in p.chunks_exact_mut(n).enumerate() {
                let g = from + (to - from) * (j + 1) as f32 / k as f32;
                f.iter_mut().for_each(|v| *v *= g);
            }
        }
        out.iter_mut().for_each(|v| *v = v.clamp(-1.0, 1.0));
    }
}

/// A port's number, from 1 on.
pub fn open(layout: Layout) -> usize {
    let mut o = output();
    let p = Some(Port { layout, volume: [1.0; 8], waiting: VecDeque::new() });
    match o.ports.iter().position(Option::is_none) {
        Some(i) => {
            o.ports[i] = p;
            i + 1
        }
        None => {
            o.ports.push(p);
            o.ports.len()
        }
    }
}
pub fn close(port: usize) {
    if let Some(p) = output().ports.get_mut(port.wrapping_sub(1)) {
        *p = None;
    }
    TAKEN.notify_all();
}
/// How loud a channel of a port is (1: as it comes).
pub fn volume(port: usize, channel: usize, v: f32) {
    if let Some(Some(p)) = output().ports.get_mut(port.wrapping_sub(1))
        && let Some(c) = p.volume.get_mut(channel)
    {
        *c = v;
    }
}
pub fn samples_a_frame(port: usize) -> Option<usize> {
    output().ports.get(port.wrapping_sub(1))?.as_ref().map(|p| p.layout.samples())
}

/// Hands blocks over, one for each port, all of the same time, and waits until there is room for the next.
pub fn play(blocks: &[(usize, &[f32])]) {
    let mut o = output();
    let mut frames = 0;
    let mut heard: Vec<f32> = Vec::new();
    for (port, samples) in blocks {
        let Some(Some(p)) = o.ports.get_mut(port.wrapping_sub(1)) else { continue };
        let n = p.layout.samples();
        frames = frames.max(samples.len() / n);
        let mut here = Vec::new();
        for s in samples.chunks_exact(n) {
            let mut v = [0.0; 8];
            v.iter_mut().zip(s).zip(&p.volume).for_each(|((v, s), g)| *v = s * g);
            let f = p.layout.frame(&v[..n]);
            mix(&f, 2, &mut here);
            p.waiting.push_back(f);
        }
        heard.resize(heard.len().max(here.len()), 0.0);
        heard.iter_mut().zip(here).for_each(|(a, b)| *a += b);
    }
    if let Some((f, bytes)) = o.record.as_mut() {
        let b: Vec<u8> = heard.iter().flat_map(|v| v.to_le_bytes()).collect();
        let _ = f.write_all(&b);
        *bytes += b.len() as u32;
        let h = header(*bytes);
        let _ = f.seek(SeekFrom::Start(0)).and_then(|_| f.write_all(&h)).and_then(|_| f.seek(SeekFrom::End(0)));
    }
    let since = Instant::now();
    while o.playing && !o.stalled && o.ports.iter().flatten().any(|p| p.waiting.len() > WAITING) {
        // (A device that stopped asking must not stop the game: the clock goes on without it.)
        let Some(left) = PATIENCE.checked_sub(since.elapsed()) else {
            o.stalled = true;
            told("the device takes nothing any more: the game goes on without sound until it does");
            break;
        };
        o = TAKEN.wait_timeout(o, left).unwrap_or_else(|e| e.into_inner()).0;
    }
    if !o.playing || o.stalled {
        o.ports.iter_mut().flatten().for_each(|p| p.waiting.clear());
        let now = Instant::now();
        let length = Duration::from_secs(1) * frames as u32 / RATE;
        let until = o.until.filter(|u| *u + length * 4 > now).unwrap_or(now) + length;
        o.until = Some(until);
        drop(o);
        // As much lies ahead as a device would hold.
        std::thread::sleep((until - length).saturating_duration_since(now));
    }
}

/// So many frames for the device, as it wants them.
fn take(frames: usize, to: &mut Vec<f32>) {
    let mut o = output();
    if std::mem::take(&mut o.stalled) {
        told("the device takes sound again");
    }
    let channels = o.channels;
    let mut level = LEVEL.lock().unwrap_or_else(|e| e.into_inner());
    for _ in 0..frames {
        let mut f: Option<Frame> = None;
        for g in o.ports.iter_mut().flatten().filter_map(|p| p.waiting.pop_front()) {
            f.get_or_insert([0.0; 8]).iter_mut().zip(g).for_each(|(a, b)| *a += b);
        }
        mix(&level.next(f), channels, to);
    }
    drop(o);
    loudness(to, channels);
    level.keep(to, channels);
    if UNHEARD.load(Relaxed) {
        to.fill(0.0);
    }
    TAKEN.notify_all();
}

/// Windows' own way.
#[cfg(windows)]
mod device {
    use super::*;
    use sys::sound::{self, Opened};

    pub fn devices() -> Vec<String> {
        sound::look().unwrap_or_default().all.into_iter().map(|d| d.0).collect()
    }
    /// Plays on the wanted device until another one is wanted, or the one to play on is another one now (Ok), or it fails (Err).
    pub fn play(turn: u32) -> Result<(), String> {
        let (changes, (name, channels)) = (CHANGES.load(Relaxed), wish());
        listed(devices().into_iter());
        let mut opened = |o: &Opened| {
            if !o.asked {
                told(&format!("there is no device \"{name}\" now: the system's own choice plays"));
            }
            plays(turn, &o.name, o.channels, &format!("the device has {}, at {} Hz, {} samples at a time", o.device.0, o.device.1, o.device.2));
        };
        let mut b = Vec::new();
        let mut mix = |to: &mut [f32], n: usize| {
            b.clear();
            if TURN.load(Relaxed) == turn {
                take(to.len() / n, &mut b);
            }
            // (Were it opened for other channels by another thread meanwhile, this one's turn would be over.)
            b.resize(to.len(), 0.0);
            to.copy_from_slice(&b);
        };
        sound::play(Some(name.as_str()).filter(|n| !n.is_empty()), channels, RATE, &mut mix, &mut opened, &mut || another(turn, changes), &mut || leaves(turn))
    }
}
/// SDL's, where the system has no way of its own here.
#[cfg(not(windows))]
mod device {
    use super::*;
    use sdl3_sys::everything::*;
    use std::ffi::{CStr, c_int, c_void};

    /// The devices that can play, by number and name.
    fn all() -> Vec<(SDL_AudioDeviceID, String)> {
        let mut n = 0;
        // SAFETY: SDL's list, copied and given back; its texts are copied at once.
        unsafe {
            let l = SDL_GetAudioPlaybackDevices(&mut n);
            if l.is_null() {
                return Vec::new();
            }
            let name = |d: SDL_AudioDeviceID| {
                let t = SDL_GetAudioDeviceName(d);
                if t.is_null() { String::new() } else { CStr::from_ptr(t).to_string_lossy().into_owned() }
            };
            let out = (0..n.max(0) as usize).map(|i| *l.add(i)).map(|d| (d, name(d))).collect();
            SDL_free(l.cast());
            out
        }
    }
    pub fn devices() -> Vec<String> {
        all().into_iter().map(|d| d.1).collect()
    }
    fn named(name: &str) -> Option<(SDL_AudioDeviceID, String)> {
        (!name.is_empty()).then(all).and_then(|l| l.into_iter().find(|d| d.1.to_lowercase().contains(&name.to_lowercase())))
    }
    unsafe extern "C" fn wanted(_: *mut c_void, s: *mut SDL_AudioStream, more: c_int, _total: c_int) {
        let channels = output().channels;
        let mut b = Vec::new();
        take((more.max(0) as usize).div_ceil(4 * channels), &mut b);
        // SAFETY: the stream that asks, and our samples.
        unsafe { SDL_PutAudioStreamData(s, b.as_ptr().cast(), (b.len() * 4) as c_int) };
    }
    fn error() -> String {
        // SAFETY: SDL's own text for this thread.
        unsafe { CStr::from_ptr(SDL_GetError()) }.to_string_lossy().into_owned()
    }
    /// The stream that plays, let go with this.
    struct Stream(*mut SDL_AudioStream);
    impl Drop for Stream {
        fn drop(&mut self) {
            // SAFETY: opened below, and nobody else's.
            unsafe {
                SDL_DestroyAudioStream(self.0);
                SDL_QuitSubSystem(SDL_INIT_AUDIO);
            }
        }
    }
    pub fn play(turn: u32) -> Result<(), String> {
        let (changes, (name, most)) = (CHANGES.load(Relaxed), wish());
        // SAFETY: SDL's functions as they are meant; `wanted` keeps nothing.
        let (_stream, found) = unsafe {
            if !SDL_InitSubSystem(SDL_INIT_AUDIO) {
                return Err(error());
            }
            listed(devices().into_iter());
            // (One that isn't there now: the system's own choice.)
            let found = named(&name);
            if found.is_none() && !name.is_empty() {
                told(&format!("there is no device \"{name}\" now: the system's own choice plays"));
            }
            let id = found.as_ref().map_or(SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK, |d| d.0);
            let mut has = SDL_AudioSpec { format: SDL_AUDIO_F32, channels: 2, freq: RATE as c_int };
            SDL_GetAudioDeviceFormat(id, &mut has, std::ptr::null_mut());
            let channels = match most.unwrap_or(has.channels.max(0) as usize) {
                8.. => 8,
                6..=7 => 6,
                _ => 2,
            };
            output().channels = channels;
            let spec = SDL_AudioSpec { format: SDL_AUDIO_F32, channels: channels as c_int, freq: RATE as c_int };
            let s = SDL_OpenAudioDeviceStream(id, &spec, Some(wanted), std::ptr::null_mut());
            if s.is_null() {
                SDL_QuitSubSystem(SDL_INIT_AUDIO);
                return Err(error());
            }
            let s = Stream(s);
            plays(turn, found.as_ref().map_or("the system's own choice of device", |d| &d.1), channels, &format!("the device has {}, at {} Hz", has.channels, has.freq));
            if !SDL_ResumeAudioStreamDevice(s.0) {
                return Err(error());
            }
            (s, found)
        };
        let mut elsewhere = 0;
        loop {
            std::thread::sleep(Duration::from_millis(200));
            // (The system's own choice is followed by SDL; a device that was picked and is gone, or back again, is ours to see. Seen for a second, so that one that flickers settles first.)
            elsewhere = if !name.is_empty() && named(&name) != found { elsewhere + 1 } else { 0 };
            if elsewhere >= 5 || another(turn, changes) {
                leaves(turn);
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_come_where_they_belong() {
        let s = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
        assert_eq!(Layout::SevenOne.frame(&s), s);
        assert_eq!(Layout::FiveOne.frame(&s), [1.0, 2.0, 3.0, 4.0, 0.0, 0.0, 5.0, 6.0]);
        let go = |f: &Frame, n| {
            let mut t = Vec::new();
            mix(f, n, &mut t);
            t
        };
        assert_eq!(go(&Layout::FiveOne.frame(&s), 6), [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        assert_eq!(go(&Layout::Stereo.frame(&s), 2), [1.0, 2.0]);
        assert_eq!(go(&s, 8), s);
        assert_eq!(go(&[0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0], 2), [THREE_DB, THREE_DB]);
    }

    #[test]
    fn a_gap_comes_softly_and_peaks_stay_whole() {
        let mut l = Level::NEW;
        let mut run = |n: usize, there: bool| (0..n).map(|_| l.next(there.then_some([0.8; 8]))[0]).collect::<Vec<f32>>();
        let step = |o: &[f32], from: f32| o.iter().fold((from, 0f32), |(b, m), v| (*v, m.max((v - b).abs()))).1;
        let (begins, breaks) = (run(1000, true), run(1000, false));
        assert!(step(&begins, 0.0) < 0.01 && begins[999] == 0.8 && step(&breaks, 0.8) < 0.01 && breaks[999] == 0.0);
        // A peak twice as loud as can be played keeps its shape: nothing is cut off, and it is turned down before it comes.
        let mut out: Vec<f32> = (0..2048).map(|i| ((i / 2) as f32 * 0.1).sin() * if (800..1200).contains(&i) { 2.0 } else { 0.4 }).collect();
        l.keep(&mut out, 2);
        assert!(out.iter().all(|v| v.abs() <= 0.986) && out.iter().filter(|v| v.abs() > 0.98).count() < 40);
    }

    /// Without a device blocks take as long as they would sound, and are written down.
    #[test]
    fn the_clock_sets_the_pace() {
        let file = std::env::temp_dir().join(format!("audio-{}.wav", std::process::id()));
        record(&file).unwrap();
        let p = open(Layout::Stereo);
        volume(p, 1, 0.5);
        let block: Vec<f32> = (0..1024).flat_map(|i| [i as f32 / 1024.0; 2]).collect();
        let t = Instant::now();
        (0..24).for_each(|_| play(&[(p, &block)]));
        let t = t.elapsed().as_secs_f64();
        // (The last block still plays.)
        assert!((0.40..0.62).contains(&t), "{t}");
        // A device that takes nothing any more holds nobody up for longer than a quarter of a second, once. As it asks again, it sets the pace again.
        (output().playing, output().stalled) = (true, false);
        let t = Instant::now();
        (0..12).for_each(|_| play(&[(p, &block)]));
        let t = t.elapsed().as_secs_f64();
        assert!(output().stalled && (0.40..0.66).contains(&t), "{t}");
        let mut b = Vec::new();
        take(64, &mut b);
        assert!(!output().stalled && b.len() == 64 * output().channels);
        output().playing = false;
        close(p);
        output().record = None;
        let b = std::fs::read(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert_eq!(b.len(), 44 + 36 * 1024 * 8);
        assert_eq!(b[40..44], (36u32 * 1024 * 8).to_le_bytes());
        let v = |i: usize| f32::from_le_bytes(b[44 + i * 4..48 + i * 4].try_into().unwrap());
        assert_eq!((v(1024), v(1025)), (0.5, 0.25));
    }
}
