//! The sound library's way out: it mixes in the game's own code, 1,024 frames at a time, and hands them over here.

use crate::say;
use audio::Layout;
use host::{for_game, ours};

/// What the library hands over: a port and its block.
#[repr(C)]
struct Block {
    port: i32,
    samples: *const f32,
}

// SAFETY, for all of these: the game's own places.
for_game! {
    fn fine() -> i32 {
        0
    }
    /// The kinds by number: 3 one channel, 4 two, 5 and 7 eight, the last two of 5 unused; all 32-bit floats.
    fn open(_user: i32, _kind: i32, _index: i32, frames: u32, rate: u32, how: u32) -> i32 {
        let layout = match how & 0xff {
            3 => Layout::Mono,
            4 => Layout::Stereo,
            5 => Layout::FiveOne,
            7 => Layout::SevenOne,
            n => {
                say!("sound of a kind nobody knows ({n})");
                return -1;
            }
        };
        if rate != audio::RATE {
            say!("sound at {rate} Hz, which isn't expected");
        }
        say!("the game opens its sound: {layout:?}, {frames} frames a block");
        FRAMES.store(frames, std::sync::atomic::Ordering::Relaxed);
        audio::open(layout) as i32
    }
    fn close(port: i32) -> i32 {
        audio::close(port as usize);
        0
    }
    /// For the channels named by bits; 0x8000 is as loud as it comes.
    fn volume(port: i32, which: u32, v: *const [i32; 8]) -> i32 {
        for c in 0..8 {
            if which & 1 << c != 0 {
                audio::volume(port as usize, c, unsafe { (*v)[c] } as f32 / 32768.0);
            }
        }
        0
    }
    fn play(blocks: *const Block, n: u32) -> i32 {
        crate::settings::wait_in_front();
        let frames = FRAMES.load(std::sync::atomic::Ordering::Relaxed) as usize;
        let l: Vec<(usize, &[f32])> = unsafe { std::slice::from_raw_parts(blocks, n as usize) }
            .iter()
            .filter(|b| !b.samples.is_null())
            .filter_map(|b| audio::samples_a_frame(b.port as usize).map(|s| (b.port as usize, unsafe { std::slice::from_raw_parts(b.samples, frames * s) })))
            .collect();
        audio::play(&l);
        0
    }
    fn play_one(_port: i32, _samples: *const f32) -> i32 {
        // (Only with nothing, before it is closed: what waits is played out.)
        0
    }
    /// The console's own decoder chip for ATRAC9: no sound of the game's is in that form.
    fn no_decoder() {}
}
static FRAMES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1024);
ours! {
    start_decoder: 0x872b60, fn(), no_decoder;
    end_decoder: 0x872b90, fn(), no_decoder;
}
crate::system! {
    sceAudioOutInit = fine as *const () as usize,
    sceAudioOutOpen = open as *const () as usize,
    sceAudioOutClose = close as *const () as usize,
    sceAudioOutSetVolume = volume as *const () as usize,
    sceAudioOutOutputs = play as *const () as usize,
    sceAudioOutOutput = play_one as *const () as usize,
}
