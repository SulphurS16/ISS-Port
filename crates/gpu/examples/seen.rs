//! Whether what a program wrote into the PC's memory is there when the card says so: by a word it writes behind it (the engine's labels), or by its own count of what is done (what `Gpu::wait` and
//! `finished` go by). Vulkan promises the processor neither unless a barrier names it.
//!
//! The card writes a block into memory of the process, then a barrier, then the word, then goes on with other work; the processor looks at the block the moment it is told. How often was a part of it still
//! the last round's?
//!
//!   cargo run --release -p gpu --example seen [rounds] [dwords]
//!
//! (After the owner's Demon's Souls port, `crates/gpu/examples/label.rs` there, 7101b38f, which found it: on the card's second queue a word came up to 0.9 ms early in 3 of 100 rounds.)

use gpu::{Access, Gpu};
use std::sync::atomic::{Ordering, fence};

/// glslang 16.7.0 `-V --target-env vulkan1.3`, spirv-opt `-O` (from that example):
/// ```glsl
/// #version 460
/// #extension GL_EXT_buffer_reference : require
/// layout(local_size_x = 32) in;
/// layout(buffer_reference, std430) buffer Words { uint v[]; };
/// layout(push_constant) uniform P { Words to; Words from; uint n; };
/// void main() {
///     if (gl_LocalInvocationID.x == 0u) {
///         uint i = gl_WorkGroupID.x;
///         to.v[i] = from.v[i % n] + 1u;
///     }
/// }
/// ```
#[rustfmt::skip]
const TOUCH: [u32; 268] = [
    0x07230203, 0x00010600, 0x0008000b, 0x00000032, 0, 0x00020011, 1, 0x00020011, 0x000014e3, 0x0006000b, 1, 0x4c534c47,
    0x6474732e, 0x3035342e, 0, 0x0003000e, 0x000014e4, 1, 0x0008000f, 5, 4, 0x6e69616d, 0, 9,
    0x00000014, 0x0000001c, 0x00060010, 4, 0x00000011, 0x00000020, 1, 1, 0x00040047, 9, 11, 0x0000001b,
    0x00040047, 0x00000014, 11, 0x0000001a, 0x00030047, 0x00000018, 2, 0x00050048, 0x00000018, 0, 0x00000023, 0,
    0x00050048, 0x00000018, 1, 0x00000023, 8, 0x00050048, 0x00000018, 2, 0x00000023, 0x00000010, 0x00040047, 0x00000019,
    6, 4, 0x00030047, 0x0000001a, 2, 0x00050048, 0x0000001a, 0, 0x00000023, 0, 0x00020013, 2,
    0x00030021, 3, 2, 0x00040015, 6, 0x00000020, 0, 0x00040017, 7, 6, 3, 0x00040020,
    8, 1, 7, 0x0004003b, 8, 9, 1, 0x0004002b, 6, 10, 0, 0x00040020,
    11, 1, 6, 0x00020014, 14, 0x0004003b, 8, 0x00000014, 1, 0x00030027, 0x00000017, 0x000014e5,
    0x0005001e, 0x00000018, 0x00000017, 0x00000017, 6, 0x0003001d, 0x00000019, 6, 0x0003001e, 0x0000001a, 0x00000019, 0x00040020,
    0x00000017, 0x000014e5, 0x0000001a, 0x00040020, 0x0000001b, 9, 0x00000018, 0x0004003b, 0x0000001b, 0x0000001c, 9, 0x00040015,
    0x0000001d, 0x00000020, 1, 0x0004002b, 0x0000001d, 0x0000001e, 0, 0x00040020, 0x0000001f, 9, 0x00000017, 0x0004002b,
    0x0000001d, 0x00000023, 1, 0x0004002b, 0x0000001d, 0x00000027, 2, 0x00040020, 0x00000028, 9, 6, 0x00040020,
    0x0000002c, 0x000014e5, 6, 0x0004002b, 6, 0x0000002f, 1, 0x00050036, 2, 4, 0, 3,
    0x000200f8, 5, 0x00050041, 11, 12, 9, 10, 0x0004003d, 6, 13, 12, 0x000500aa,
    14, 15, 13, 10, 0x000300f7, 0x00000011, 0, 0x000400fa, 15, 0x00000010, 0x00000011, 0x000200f8,
    0x00000010, 0x00050041, 11, 0x00000015, 0x00000014, 10, 0x0004003d, 6, 0x00000016, 0x00000015, 0x00050041, 0x0000001f,
    0x00000020, 0x0000001c, 0x0000001e, 0x0004003d, 0x00000017, 0x00000021, 0x00000020, 0x00050041, 0x0000001f, 0x00000024, 0x0000001c, 0x00000023,
    0x0004003d, 0x00000017, 0x00000025, 0x00000024, 0x00050041, 0x00000028, 0x00000029, 0x0000001c, 0x00000027, 0x0004003d, 6, 0x0000002a,
    0x00000029, 0x00050089, 6, 0x0000002b, 0x00000016, 0x0000002a, 0x00060041, 0x0000002c, 0x0000002d, 0x00000025, 0x0000001e, 0x0000002b,
    0x0006003d, 6, 0x0000002e, 0x0000002d, 2, 4, 0x00050080, 6, 0x00000030, 0x0000002e, 0x0000002f, 0x00060041,
    0x0000002c, 0x00000031, 0x00000021, 0x0000001e, 0x00000016, 0x0005003e, 0x00000031, 0x00000030, 2, 4, 0x000200f9, 0x00000011,
    0x000200f8, 0x00000011, 0x000100fd, 0x00010038,
];

fn main() {
    gpu::set_log(|level, text| {
        if level > 1 {
            println!("{text}");
        }
    });
    let a: Vec<u32> = std::env::args().skip(1).filter_map(|v| v.parse().ok()).collect();
    let (rounds, words) = (a.first().copied().unwrap_or(20000), a.get(1).copied().unwrap_or(4096));
    let g = Gpu::new(&[], std::env::var("VALIDATE").is_ok(), None).expect("a device");
    println!("{} ({}), {rounds} rounds of {words} dwords", g.caps.name, g.caps.driver);
    let p = g.compute(&g.module(&TOUCH).unwrap(), 0).unwrap();
    // (So many rounds in one submission, as a frame has: each has a block and a word of its own.)
    const MANY: u64 = 64;
    let each = (words as u64 * 4).next_multiple_of(4096);
    let size = (each * MANY + 65536).next_multiple_of(65536);
    let (from, away) = (g.buffer(1 << 20).unwrap(), g.buffer(1 << 20).unwrap());
    // (Memory of the process as the game's: given to the card where it lies.)
    let layout = std::alloc::Layout::from_size_align(size as usize, 1 << 16).unwrap();
    // SAFETY: a size above 0, never freed.
    let mine = unsafe { std::alloc::alloc_zeroed(layout) };
    // SAFETY: as above; the card writes it, the processor reads it.
    let game = unsafe { g.import(mine, size) }.expect("the process's memory");
    let word_of = |j: u64| each * MANY + 256 * j;
    // SAFETY: inside it, aligned.
    let read = |at: u64| unsafe { (mine.add(at as usize) as *const u32).read_volatile() };
    // What such a barrier costs the card: a hundred steps with one between each two, the shortest time of many (other programs may be at the card too).
    for beside in [false, true] {
        let mut best = [f64::MAX; 3];
        for _ in 0..300 {
            for (t, to) in [Access::Compute, Access::All, Access::Seen].into_iter().enumerate() {
                let mut c = if beside { g.commands_beside() } else { g.commands() }.unwrap();
                c.pipeline(&p);
                c.words(0, &[away.address as u32, (away.address >> 32) as u32, from.address as u32, (from.address >> 32) as u32, 1024]);
                for _ in 0..1000 {
                    c.dispatch(1, 1, 1);
                    c.buffers(if to == Access::Compute { to } else { Access::All }, to);
                    c.barriers();
                }
                let l = vec![c.finish()];
                let began = std::time::Instant::now();
                let n = if beside { g.submit_beside(l) } else { g.submit(l, &[], None) }.unwrap();
                while !g.is_done(n) {
                    std::hint::spin_loop();
                }
                best[t] = best[t].min(began.elapsed().as_secs_f64() * 1e3);
            }
        }
        println!("  {:8} a step and a barrier: {:.2} us for Compute, {:.2} for All, {:.2} for Seen", if beside { "beside," } else { "drawing," }, best[0], best[1], best[2]);
    }
    let mut k = 0u32;
    for beside in [false, true] {
        // (How the port keeps compute steps apart among themselves; everything on the card; the processor too.)
        for to in [Access::Compute, Access::All, Access::Seen] {
            for by_word in [true, false] {
                let (mut bad_rounds, mut bad_words, mut late, mut looks) = (0u32, 0u64, 0u128, 0u32);
                // (By the card's own count each submission is one look, so there are more of them, each with less in it.)
                let many = if by_word { MANY } else { 4 };
                for _ in 0..rounds / many as u32 {
                    k += 1;
                    let mut c = if beside { g.commands_beside() } else { g.commands() }.unwrap();
                    c.buffers(Access::All, Access::All);
                    c.barriers();
                    c.fill_buffer(&from, 0, 4096, k);
                    c.buffers(Access::All, Access::All);
                    c.barriers();
                    c.pipeline(&p);
                    let dispatch = |c: &mut gpu::Commands, to: u64, n: u32| {
                        c.words(0, &[to as u32, (to >> 32) as u32, from.address as u32, (from.address >> 32) as u32, 1024]);
                        c.dispatch(n, 1, 1);
                    };
                    for j in 0..many {
                        dispatch(&mut c, game.address + each * j, words);
                        c.buffers(if to == Access::Compute { to } else { Access::All }, to);
                        c.barriers();
                        if by_word {
                            c.write_buffer(&game, word_of(j), &[k + 1]);
                            c.buffers(Access::All, Access::All);
                            c.barriers();
                            // (The frame goes on.)
                            dispatch(&mut c, away.address, 512);
                        }
                    }
                    let l = vec![c.finish()];
                    let n = if beside { g.submit_beside(l) } else { g.submit(l, &[], None) }.unwrap();
                    let began = std::time::Instant::now();
                    for j in 0..many {
                        let there = || if by_word { read(word_of(j)) == k + 1 } else { g.is_done(n) };
                        while !there() {
                            std::hint::spin_loop();
                            assert!(began.elapsed().as_secs() < 10, "the card stopped");
                        }
                        fence(Ordering::Acquire);
                        looks += 1;
                        let old = |i: u32| read(each * j + 4 * i as u64) != k + 1;
                        let bad = (0..words).rev().filter(|i| old(*i)).count() as u64;
                        if bad > 0 {
                            let since = std::time::Instant::now();
                            while (0..words).any(old) && since.elapsed().as_millis() < 1000 {}
                            late = late.max(since.elapsed().as_micros());
                            bad_rounds += 1;
                            bad_words += bad;
                        }
                    }
                    assert!(g.wait(n), "the card stopped");
                }
                println!(
                    "  {:8} told by {:14} behind a barrier for {:8} {bad_rounds:6} of {looks} too early ({bad_words} words; there {late} us later at most)",
                    if beside { "beside," } else { "drawing," },
                    if by_word { "a word" } else { "its own count" },
                    format!("{to:?}")
                );
            }
        }
    }
}
