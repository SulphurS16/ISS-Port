//! What the driver takes of the process' promised memory for the things the port makes many of:
//!   memory recordings <n> [<commands>]          n recordings, each with so many commands (300)
//!   memory device <n>                            n buffers of 256 MB on the card
//!   memory pipelines <folder> <n>               the pipelines of every nth compute program (the folder as `tools/re/orbs.py` leaves it), kept
use gpu::Gpu;
use shaders::{Moves, Options, Stage, Variant};
#[path = "../../shaders/examples/pack.rs"]
mod pack;

#[cfg(windows)]
fn promised() -> f64 {
    #[repr(C)]
    #[derive(Default)]
    struct Counters([u32; 2], [usize; 9]);
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(p: isize, c: *mut Counters, n: u32) -> i32;
    }
    let mut c = Counters::default();
    // SAFETY: a structure of the size told.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, size_of::<Counters>() as u32) };
    // (The last of them: what is the process' own.)
    c.1[8] as f64 / 1048576.0
}
#[cfg(not(windows))]
fn promised() -> f64 {
    0.0
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    println!("before the device: {:.0} MB", promised());
    let g: &'static Gpu = Gpu::new(&[], false, None).expect("a device");
    let begin = promised();
    println!("with the device: {begin:.0} MB");
    let told = |i: usize, last: bool, what: &str| {
        if i.is_power_of_two() || last {
            let more = promised() - begin;
            println!("{i:5} {what}: {more:.0} MB more, {:.0} KB each", more * 1024.0 / i as f64);
        }
    };
    if a[0] == "recordings" {
        let (n, commands) = (a[1].parse().unwrap(), a.get(2).map_or(300, |x| x.parse().unwrap()));
        let b = g.buffer(1 << 16).expect("a buffer");
        let mut l = vec![];
        for i in 0..n {
            let mut c = g.commands().expect("a recording");
            for _ in 0..commands {
                c.write_buffer(&b, 0, &[1; 16]);
                c.buffers(gpu::Access::All, gpu::Access::All);
                c.barriers();
            }
            l.push(c.finish());
            told(i + 1, i + 1 == n, "recordings");
        }
        return;
    }
    if a[0] == "device" {
        let n = a[1].parse().unwrap();
        let l: Vec<_> = (0..n).map_while(|i| {
            let b = g.buffer(256 << 20).ok()?;
            told(i + 1, i + 1 == n, "buffers of 256 MB on the card");
            Some(b)
        }).collect();
        return drop(l);
    }
    let c = &g.caps;
    let options = Options {
        barycentric: c.barycentric,
        blends: c.blends,
        subgroup_size: if (c.lanes.0..=c.lanes.1).contains(&32) { 32 } else { c.usual_lanes },
        max_reconverge: c.reconverge,
        denorm_flush32: c.flush_denormals,
        quads: c.quads,
        keep_nan: c.keeps_nan,
        group_memory: c.group_memory,
        guard: true,
        moves: Some(Moves { before: 1, now: 1, into: 2 }),
    };
    let every: usize = a[2].parse().unwrap();
    let programs: Vec<_> = pack::programs(&a[1], None).into_iter().filter(|x| x.2.stage == Stage::Compute && !x.2.for_pro()).step_by(every).collect();
    let (mut l, mut words) = (vec![], 0);
    let begin = promised();
    println!("with the programs read: {begin:.0} MB");
    for (i, (_, _, p)) in programs.iter().enumerate() {
        let Ok(x) = p.translate(&options, &Variant::default()) else { continue };
        words += x.spirv.len();
        let m = g.module(&x.spirv).expect("a module");
        l.push(g.compute(&m, if x.wave64 { 64 } else { options.subgroup_size }));
        if (i + 1).is_power_of_two() || i + 1 == programs.len() {
            let more = promised() - begin;
            println!("{:5} pipelines: {more:.0} MB more, {:.0} KB each (their words, let go again: {} KB each)", i + 1, more * 1024.0 / (i + 1) as f64, words / 256 / (i + 1));
        }
    }
}
