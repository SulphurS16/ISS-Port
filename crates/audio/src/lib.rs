//! Sound output. A game hands over blocks of samples and is held back while enough of them wait: the device sets its pace. Without
//! a device, or when none is wanted, the clock does.
//!
//! Frames are kept as 7.1 in the order systems have them (front left and right, centre, low, back left and right, side left and
//! right), and mixed down to what the device has.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const RATE: u32 = 48_000;
/// Frames that wait at most: a block of 1,024 plays while the next is made.
const WAITING: usize = 2048;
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
    channels: usize,
    /// When the clock sets the pace: until when what was handed over lasts.
    until: Option<Instant>,
    /// For checks: all that was handed over, in stereo.
    record: Option<(File, u32)>,
}
static OUTPUT: Mutex<Output> = Mutex::new(Output { ports: Vec::new(), playing: false, channels: 2, until: None, record: None });
static TAKEN: Condvar = Condvar::new();
fn output() -> MutexGuard<'static, Output> {
    OUTPUT.lock().unwrap_or_else(|e| e.into_inner())
}

/// Opens the system's own device. Err: why there is none (blocks then pass by the clock, unheard).
pub fn start() -> Result<String, String> {
    device::open()
}
pub fn stop() {
    device::close();
    output().playing = false;
    TAKEN.notify_all();
}
/// The devices that can play, by name.
pub fn devices() -> Vec<String> {
    device::devices()
}
/// Which device plays: the system's own choice (nothing here), or the first whose name holds this; and on how many channels (None: as many as it has).
/// Some: it plays on another one now, which.
pub fn choose(device: &str, channels: Option<usize>) -> Result<Option<String>, String> {
    device::choose(device, channels)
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
    while o.playing && o.ports.iter().flatten().any(|p| p.waiting.len() > WAITING) {
        // (A device that stopped asking must not stop the game: after a while the clock goes on.)
        let (g, t) = TAKEN.wait_timeout(o, Duration::from_millis(500)).unwrap_or_else(|e| e.into_inner());
        o = g;
        if t.timed_out() {
            o.playing = false;
        }
    }
    if !o.playing {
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
    TAKEN.notify_all();
}

mod device {
    use super::{RATE, output, take};
    use sdl3_sys::everything::*;
    use std::ffi::{CStr, c_int, c_void};
    use std::sync::Mutex;

    struct Stream(*mut SDL_AudioStream);
    // SAFETY: SDL's streams may be used from any thread.
    unsafe impl Send for Stream {}
    static STREAM: Mutex<Option<Stream>> = Mutex::new(None);

    /// Which device the player wants (a part of its name; empty: the system's own choice) and how many channels (None: as many as it has).
    static WISH: Mutex<(String, Option<usize>)> = Mutex::new((String::new(), None));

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
    /// Another device or number of channels, at once if something plays.
    pub fn choose(device: &str, channels: Option<usize>) -> Result<Option<String>, String> {
        {
            let mut w = WISH.lock().unwrap_or_else(|e| e.into_inner());
            if *w == (device.to_string(), channels) {
                return Ok(None);
            }
            *w = (device.to_string(), channels);
        }
        if STREAM.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
            return Ok(None);
        }
        close();
        let r = open();
        if r.is_err() {
            // (Blocks pass by the clock then, unheard.)
            output().playing = false;
            crate::TAKEN.notify_all();
        }
        r.map(Some)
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
    pub fn open() -> Result<String, String> {
        let mut own = STREAM.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: SDL's functions as they are meant; `wanted` keeps nothing.
        unsafe {
            if !SDL_InitSubSystem(SDL_INIT_AUDIO) {
                return Err(error());
            }
            let (name, most) = WISH.lock().unwrap_or_else(|e| e.into_inner()).clone();
            // (One that isn't there now: the system's own choice.)
            let found = (!name.is_empty()).then(all).and_then(|l| l.into_iter().find(|d| d.1.to_lowercase().contains(&name.to_lowercase())));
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
                return Err(error());
            }
            *own = Some(Stream(s));
            output().playing = true;
            if !SDL_ResumeAudioStreamDevice(s) {
                output().playing = false;
                return Err(error());
            }
            let which = found.map_or("the system's own choice of device".into(), |d| d.1);
            Ok(format!("{which}, {channels} channels (the device has {}, at {} Hz)", has.channels, has.freq))
        }
    }
    pub fn close() {
        if let Some(s) = STREAM.lock().unwrap_or_else(|e| e.into_inner()).take() {
            // SAFETY: opened above, and gone from its place.
            unsafe {
                SDL_DestroyAudioStream(s.0);
                SDL_QuitSubSystem(SDL_INIT_AUDIO);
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
        close(p);
        output().record = None;
        let b = std::fs::read(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert_eq!(b.len(), 44 + 24 * 1024 * 8);
        assert_eq!(b[40..44], (24u32 * 1024 * 8).to_le_bytes());
        let v = |i: usize| f32::from_le_bytes(b[44 + i * 4..48 + i * 4].try_into().unwrap());
        assert_eq!((v(1024), v(1025)), (0.5, 0.25));
    }
}
