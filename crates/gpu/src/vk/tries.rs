//! Small things tried on a real card, or on another maker's driver (`GPU_DRIVER=<file>`, `docs/TESTING.md`): `cargo test -p gpu --release -- --ignored --nocapture <name>`.
use super::*;
use crate::{Access, Format, ImageDesc, ImageKind, PipelineDesc, Topology, ViewDesc, ViewKind, usage};

/// A triangle over the whole target, a colour made in so many rounds, a step that adds numbers up (`crates/gpu/programs`).
const WHOLE: &[u8] = include_bytes!("../../programs/whole.vert.spv");
const PLAIN: &[u8] = include_bytes!("../../programs/plain.frag.spv");
const ADDS: &[u8] = include_bytes!("../../programs/adds.spv");
fn words(b: &[u8]) -> Vec<u32> {
    b.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect()
}

/// Something drawn over a target whose depth is 0.2 on its left half and 0.7 on its right: where it is kept to a stretch of depth, only the half that lies in it takes it.
#[test]
#[ignore = "needs a card"]
fn a_draw_stays_in_its_stretch_of_depth() {
    crate::set_log(|l, t| if l > 1 { println!("{t}") });
    let g = Gpu::new(&[], false, None).expect("a device");
    println!("{} ({}): {}", g.caps.name, g.caps.driver, if g.caps.depth_bounds { "keeps draws to a stretch of depth" } else { "can't, draws everywhere" });
    let (v, f) = (g.module(&words(WHOLE)).unwrap(), g.module(&words(PLAIN)).unwrap());
    const N: u32 = 64;
    let mut d = PipelineDesc { vertex: Some(&v), pixel: Some(&f), topology: Topology::Triangles, samples: 1, depth: Format::D32F, ..Default::default() };
    d.colors[0] = Format::RGBA8;
    d.blend[0].mask = 15;
    let draws = g.graphics(&d).unwrap();
    let image = |format, usage, view| {
        let i = g.image(&ImageDesc { kind: ImageKind::D2, format, width: N, height: N, depth: 1, layers: 1, mips: 1, samples: 1, usage, cube: false }).unwrap();
        let v = g.view(&i, &ViewDesc { kind: ViewKind::D2, format, mip: 0, mips: 1, layer: 0, layers: 1, stencil: false, swizzle: crate::IDENTITY, usage: view }).unwrap();
        (i, v)
    };
    let (color, depth) = (image(Format::RGBA8, usage::COLOR | usage::SAMPLED, usage::COLOR), image(Format::D32F, usage::DEPTH | usage::SAMPLED, usage::DEPTH));
    let back = g.readback_buffer((N * N * 4) as u64).unwrap();
    for (bounds, left, right) in [(None, true, true), (Some([0.5, 0.9]), false, true), (Some([0.0, 0.5]), true, false), (Some([0.8, 0.9]), false, false), (Some([0.1, 0.8]), true, true)] {
        let mut c = g.commands().unwrap();
        c.image(&color.0, Access::Nothing, Access::Color);
        c.image(&depth.0, Access::Nothing, Access::Depth);
        let whole = crate::Rect { x: 0, y: 0, width: N, height: N };
        c.begin(&Pass { colors: std::array::from_fn(|k| (k == 0).then_some((&color.1, crate::Load::Clear([0.0; 4])))), depth: Some((&depth.1, crate::Load::Clear([0.2, 0.0, 0.0, 0.0]), crate::Load::Clear([0.0; 4]), false)), width: N, height: N, layers: 1 });
        c.clear_targets(&[], Some(0.7), None, crate::Rect { x: N as i32 / 2, y: 0, width: N / 2, height: N }, 1);
        c.pipeline(&draws);
        c.plain_state();
        let face = crate::StencilFace { ops: [0; 3], compare: 7 };
        // (As the game has it for the sun's rounds: no test of depth but this one.)
        c.raster(&crate::RasterState { cull_front: false, cull_back: false, front_ccw: false, clamp: false, bias: [0.0; 3], depth_test: false, depth_write: false, depth_compare: crate::Compare::Always, stencil: false, stencil_read: 255, stencil_write: 255, front: face, back: face, stencil_ref: 0, own: 0, bounds }, None);
        c.topology(Topology::Triangles);
        c.viewports(&[crate::Viewport { x: 0.0, y: 0.0, width: N as f32, height: N as f32, min: 0.0, max: 1.0 }], &[whole]);
        c.words(0, &[3, 1, 0, 0]);
        c.draw(3, 1, 0, 0);
        c.end();
        c.buffers(Access::Color, Access::CopyFrom);
        c.image(&color.0, Access::Color, Access::CopyFrom);
        c.barriers();
        c.copy_from_image(&color.0, &crate::Region { mip: 0, layer: 0, layers: 1, offset: [0; 3], size: [N, N, 1] }, &back, 0, false);
        c.buffers(Access::CopyTo, Access::Seen);
        let n = g.submit(vec![c.finish()], &[], None).unwrap();
        assert!(g.wait(n));
        // SAFETY: the card is done with it.
        let l = unsafe { std::slice::from_raw_parts(back.ptr() as *const u32, (N * N) as usize) };
        let drawn = |from: u32| (0..N * N).filter(|i| i % N >= from && i % N < from + N / 2 && l[*i as usize] != 0).count();
        let all = (N * N / 2) as usize;
        let want = if g.caps.depth_bounds { [left, right] } else { [true, true] };
        assert_eq!([drawn(0), drawn(N / 2)], want.map(|w| if w { all } else { 0 }), "{bounds:?}");
    }
}

/// What waits cost the card, by their kind.
#[test]
#[ignore = "measures the card"]
fn stops() {
    use vk::{AccessFlags2 as A, PipelineStageFlags2 as S};
    crate::set_log(|l, t| if l > 1 { println!("{t}") });
    let g = Gpu::new(&[], false, None).expect("a device");
    println!("{} ({})", g.caps.name, g.caps.driver);
    let (v, f, c) = (g.module(&words(WHOLE)).unwrap(), g.module(&words(PLAIN)).unwrap(), g.module(&words(ADDS)).unwrap());
    let format = Format::RGBA8;
    let mut d = PipelineDesc { vertex: Some(&v), pixel: Some(&f), topology: Topology::Triangles, samples: 1, ..Default::default() };
    d.colors[0] = format;
    d.blend[0].mask = 15;
    let draws = g.graphics(&d).unwrap();
    let steps = g.compute(&c, 0).unwrap();
    let buffer = g.buffer(1 << 16).unwrap();
    let image = |usage| {
        let i = g.image(&ImageDesc { kind: ImageKind::D2, format, width: 2560, height: 1440, depth: 1, layers: 1, mips: 1, samples: 1, usage, cube: false }).unwrap();
        let v = g.view(&i, &ViewDesc { kind: ViewKind::D2, format, mip: 0, mips: 1, layer: 0, layers: 1, stencil: false, swizzle: crate::IDENTITY, usage: usage::COLOR }).unwrap();
        (i, v)
    };
    let l = [image(usage::COLOR | usage::SAMPLED), image(usage::COLOR | usage::SAMPLED)];
    let all = (S::ALL_COMMANDS, A::MEMORY_WRITE, S::ALL_COMMANDS, A::MEMORY_READ | A::MEMORY_WRITE);
    let shaders = S::PRE_RASTERIZATION_SHADERS | S::FRAGMENT_SHADER | S::COMPUTE_SHADER;
    let graphics = S::ALL_GRAPHICS;
    let _ = graphics;
    let (cw, dw) = ((S::COLOR_ATTACHMENT_OUTPUT, A::COLOR_ATTACHMENT_WRITE), (S::EARLY_FRAGMENT_TESTS | S::LATE_FRAGMENT_TESTS, A::DEPTH_STENCIL_ATTACHMENT_WRITE));
    let both = (cw.0 | dw.0, cw.1 | dw.1);
    let draws_shaders = S::PRE_RASTERIZATION_SHADERS | S::FRAGMENT_SHADER;
    let reads = A::SHADER_SAMPLED_READ | A::SHADER_STORAGE_READ | A::UNIFORM_READ;
    let targets = (cw.0 | dw.0, A::COLOR_ATTACHMENT_READ | A::COLOR_ATTACHMENT_WRITE | A::DEPTH_STENCIL_ATTACHMENT_READ | A::DEPTH_STENCIL_ATTACHMENT_WRITE);
    let stored = A::SHADER_STORAGE_WRITE;
    let input = (S::INDEX_INPUT | S::DRAW_INDIRECT | S::VERTEX_ATTRIBUTE_INPUT, A::INDEX_READ | A::INDIRECT_COMMAND_READ | A::VERTEX_ATTRIBUTE_READ);
    let copies = (S::ALL_TRANSFER, A::TRANSFER_READ | A::TRANSFER_WRITE);
    let _ = (&input, draws_shaders);
    let (from, to) = ((both.0 | shaders | copies.0, both.1 | stored | A::TRANSFER_WRITE), (shaders | targets.0 | S::INDEX_INPUT | copies.0, reads | stored | targets.1 | A::INDEX_READ | copies.1));
    let most = (from.0, from.1, to.0, to.1);
    let counted = (from.0, from.1, to.0 | S::DRAW_INDIRECT, to.1 | A::INDIRECT_COMMAND_READ);
    let kinds: Vec<(&str, u32, (S, A, S, A))> = vec![
        ("draws, no wait", 0, (S::NONE, A::NONE, S::NONE, A::NONE)),
        ("draws, all -> all", 0, all),
        ("draws, all but counts", 0, most),
        ("draws, all but counts, for an image", 16, most),
        ("draws, all but counts, and counts", 0, counted),
        ("draws, no copies in front", 0, (both.0 | shaders, both.1 | stored, to.0, to.1)),
        ("draws, only the counts", 0, (S::COMPUTE_SHADER, stored, S::DRAW_INDIRECT, A::INDIRECT_COMMAND_READ)),
        ("draws, only the counts, from draws", 0, (S::FRAGMENT_SHADER, stored, S::DRAW_INDIRECT, A::INDIRECT_COMMAND_READ)),
        ("steps, no wait", 1, (S::NONE, A::NONE, S::NONE, A::NONE)),
        ("steps, all -> all", 1, all),
        ("steps, all but counts", 1, most),
        ("steps, all but counts, and counts", 1, counted),
        ("steps, compute, copies -> the same", 1, (S::COMPUTE_SHADER | copies.0, stored | A::TRANSFER_WRITE, S::COMPUTE_SHADER | copies.0, reads | stored | copies.1)),
        ("a draw and a step, no wait", 2, (S::NONE, A::NONE, S::NONE, A::NONE)),
        ("a draw and a step, all -> all", 2, all),
        ("a draw and a step, all but counts", 2, most),
        ("a draw and a step, all but counts, and counts", 2, counted),
    ];
    const N: usize = 400;
    for (size, loops) in [(64u32, 1u32)] {
        println!("draws of {size} x {size}, {loops} rounds a point");
        let mut best = vec![f64::MAX; kinds.len()];
        for _ in 0..25 {
            for (k, (_, what, (s0, a0, s1, a1))) in kinds.iter().enumerate() {
                let mut c = g.commands().unwrap();
                let (began, over) = (g.query(crate::Query::Time).unwrap(), g.query(crate::Query::Time).unwrap());
                l.iter().for_each(|(i, _)| c.image(i, Access::Nothing, Access::Color));
                c.barriers();
                c.note_time(began);
                let rect = crate::Rect { x: 0, y: 0, width: size, height: size };
                let state = |c: &mut Commands| {
                    c.pipeline(&draws);
                    c.plain_state();
                    c.topology(Topology::Triangles);
                    c.viewports(&[crate::Viewport { x: 0.0, y: 0.0, width: size as f32, height: size as f32, min: 0.0, max: 1.0 }], &[rect]);
                    c.words(0, &[3, loops, buffer.address as u32, (buffer.address >> 32) as u32]);
                };
                let pass = |i: usize| crate::vk::Pass { colors: std::array::from_fn(|k| (k == 0).then_some((&l[i].1, crate::Load::Keep))), depth: None, width: 2560, height: 1440, layers: 1 };
                if *what == 3 {
                    c.begin(&pass(0));
                    state(&mut c);
                    (0..N).for_each(|_| c.draw(3, 1, 0, 0));
                    c.end();
                } else {
                    for i in 0..N {
                        if what & 15 == 1 || what & 15 == 2 && i % 2 == 1 {
                            c.pipeline(&steps);
                            c.words(0, &[3, loops, buffer.address as u32, (buffer.address >> 32) as u32]);
                            c.dispatch(4, 1, 1);
                        } else {
                            c.begin(&pass(i / (1 + (what & 15) as usize / 2) % 2));
                            state(&mut c);
                            c.draw(3, 1, 0, 0);
                            c.end();
                        }
                        if s0.is_empty() {
                            continue;
                        }
                        let m = [vk::MemoryBarrier2::default().src_stage_mask(*s0).src_access_mask(*a0).dst_stage_mask(*s1).dst_access_mask(*a1)];
                        let range = vk::ImageSubresourceRange { aspect_mask: vk::ImageAspectFlags::COLOR, base_mip_level: 0, level_count: 1, base_array_layer: 0, layer_count: 1 };
                        let im = [vk::ImageMemoryBarrier2::default().src_stage_mask(*s0).src_access_mask(*a0).dst_stage_mask(*s1).dst_access_mask(*a1).old_layout(vk::ImageLayout::GENERAL).new_layout(vk::ImageLayout::GENERAL).image(l[i % 2].0.raw).subresource_range(range)];
                        let d = if what & 16 != 0 { vk::DependencyInfo::default().image_memory_barriers(&im) } else { vk::DependencyInfo::default().memory_barriers(&m) };
                        // SAFETY: recording, outside a pass.
                        unsafe { g.dev.cmd_pipeline_barrier2(c.raw(), &d) };
                    }
                }
                c.note_time(over);
                let n = g.submit(vec![c.finish()], &[], None).unwrap();
                assert!(g.wait(n));
                let t = g.answer(crate::Query::Time, over).unwrap() - g.answer(crate::Query::Time, began).unwrap();
                best[k] = best[k].min(t as f64 * g.caps.timestamps_ns / 1e3 / N as f64);
            }
        }
        for (k, (name, ..)) in kinds.iter().enumerate() {
            println!("  {:7.2} us  {name}", best[k]);
        }
    }
}

/// Many pieces out of the processor's memory, one by one and all at once (`Commands::copy_all`; `GPU_HANDS_OUT=1`: by the step that hands them out): each comes to its place, nothing else is touched, and what it costs.
#[test]
#[ignore = "needs a card"]
fn copies() {
    use crate::Piece;
    crate::set_log(|l, t| if l > 1 { println!("{t}") });
    let g: &'static Gpu = Gpu::new(&[], false, None).expect("a device");
    println!("{} ({}), {}", g.caps.name, g.caps.driver, if g.caps.hands_out { "handed out by a step" } else { "by copies" });
    const SIZE: usize = 8 << 20;
    // SAFETY: memory of this test's, kept for good.
    let ours = unsafe { std::alloc::alloc_zeroed(std::alloc::Layout::from_size_align(SIZE, 1 << 16).unwrap()) };
    // SAFETY: as above.
    let from = unsafe { g.import(ours, SIZE as u64).unwrap() };
    // SAFETY: as above.
    let had = unsafe { std::slice::from_raw_parts_mut(ours, SIZE) };
    had.iter_mut().enumerate().for_each(|(i, b)| *b = (i as u32).wrapping_mul(2_654_435_761).to_le_bytes()[3] | 1);
    let (to, back) = (g.buffer(SIZE as u64).unwrap(), g.readback_buffer(SIZE as u64).unwrap());
    // (Of one size each, and one of all kinds: long ones, ones that don't go up in words.)
    let even = |many: u64, n: u64| (0..many).map(|i| (i * (n + 256), i * (n + 256), n)).collect::<Vec<_>>();
    let all_kinds = vec![(4, 100, 4), (16, 1024, 6), (4096, 8192, 300 << 10), (400_000, 400_001, 600), (500_000, 400_700, 256), (500_256, 400_956, 260), (1_000_000, 1_000_000, 200_000), (2_000_000, 1_200_000, 64)];
    for l in [even(450, 4), even(200, 600), even(1500, 600), even(1500, 64), even(400, 4000), all_kinds] {
        let pieces: Vec<Piece> = l.iter().map(|&(at, offset, size)| Piece { from: &from, at, to: &to, offset, size }).collect();
        for beside in [true, false] {
            let mut best = [f64::MAX; 2];
            for turn in 0..40 {
                let each = turn % 2 == 1;
                let mut c = if beside { g.commands_beside().unwrap() } else { g.commands().unwrap() };
                let (began, over) = (g.query(crate::Query::Time).unwrap(), g.query(crate::Query::Time).unwrap());
                c.fill_buffer(&to, 0, SIZE as u64, 0);
                c.buffers(Access::CopyTo, Access::All);
                c.barriers();
                c.note_time(began);
                if each {
                    // (As it was until 2027-01-01: the card stops before and behind each.)
                    for p in &pieces {
                        c.buffers(Access::All, Access::CopyFrom);
                        c.buffers(Access::All, Access::CopyTo);
                        c.barriers();
                        c.copy_buffer(p.from, p.at, p.to, p.offset, p.size);
                        c.buffers(Access::CopyTo, Access::All);
                    }
                } else {
                    c.before_copies();
                    c.copy_all(&pieces);
                    c.behind_copies(Access::All);
                }
                c.barriers();
                c.note_time(over);
                c.buffers(Access::All, Access::CopyFrom);
                c.barriers();
                c.copy_buffer(&to, 0, &back, 0, SIZE as u64);
                c.buffers(Access::CopyTo, Access::Seen);
                let n = if beside { g.submit_beside(vec![c.finish()]).unwrap() } else { g.submit(vec![c.finish()], &[], None).unwrap() };
                assert!(g.wait(n));
                // SAFETY: the card is done with it.
                let r = unsafe { std::slice::from_raw_parts(back.ptr(), SIZE) };
                let mut want = vec![0u8; SIZE];
                l.iter().for_each(|&(a, b, n)| want[b as usize..(b + n) as usize].copy_from_slice(&had[a as usize..(a + n) as usize]));
                assert!(r == want, "{:?}", r.iter().zip(&want).position(|(a, b)| a != b));
                let t = g.answer(crate::Query::Time, over).unwrap() - g.answer(crate::Query::Time, began).unwrap();
                best[each as usize] = best[each as usize].min(t as f64 * g.caps.timestamps_ns / 1e3);
            }
            println!("  {:4} pieces of {:6} bytes, {}: all at once {:6.1} us, each by itself {:6.1}", l.len(), l[0].2, if beside { "beside drawing" } else { "where it draws " }, best[0], best[1]);
        }
    }
}
