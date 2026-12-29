//! The port's last step, which draws a finished picture into the window (`crates/iss/programs/show.frag`), checked on the card: a ramp of all 256 numbers through it, sent out as to a television or not, at
//! several strengths of the player's brightness, as large as it is and larger, and in HDR's terms; each against the reckoning by the processor. (`cargo run --release -p gpu --example show`. After the
//! owner's First Light port, `crates/screen/examples/light.rs`, 0d8fccd.)

use gpu::{Access, Commands, Filter, Format, IDENTITY, Image, ImageDesc, ImageKind, Load, Pass, PipelineDesc, Rect, Region, SamplerDesc, Topology, ViewDesc, ViewKind, Viewport, Wrap, usage};

fn sent(v: f64) -> f64 {
    let l = if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    if l < 0.018 { 4.5 * l } else { 1.099 * l.powf(0.45) - 0.099 }
}
const M: [f64; 2] = [0.159_301_757_812_5, 78.84375];
const C: [f64; 3] = [0.835_937_5, 18.851_562_5, 18.6875];
fn to_pq(nits: f64) -> f64 {
    let p = (nits / 1e4).clamp(0.0, 1.0).powf(M[0]);
    ((C[0] + C[1] * p) / (1.0 + C[2] * p)).powf(M[1])
}
fn from_pq(v: f64) -> f64 {
    let p = v.powf(1.0 / M[1]);
    1e4 * ((p - C[0]).max(0.0) / (C[1] - C[2] * p)).powf(1.0 / M[0])
}
fn main() {
    let g = gpu::Gpu::new(&[], false, None).expect("a card");
    let module = |b: &[u8]| g.module(&b.as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w)).collect::<Vec<_>>()).unwrap();
    let (v, f) = (module(include_bytes!("../../iss/programs/over.vert.spv")), module(include_bytes!("../../iss/programs/show.frag.spv")));
    let smooth = g.sampler(&SamplerDesc { min: Filter::Linear, mag: Filter::Linear, mip: Filter::Nearest, wrap: [Wrap::Clamp; 3], anisotropy: 1, compare: None, bias: 0, min_lod: 0, max_lod: 0, border: [0; 4] }).unwrap();
    let image = |format, (width, height): (u32, u32), usage| g.image(&ImageDesc { kind: ImageKind::D2, format, width, height, depth: 1, layers: 1, mips: 1, samples: 1, usage, cube: false }).unwrap();
    let view = |i: &Image, usage| g.view(i, &ViewDesc { kind: ViewKind::D2, format: i.desc.format, mip: 0, mips: 1, layer: 0, layers: 1, stencil: false, swizzle: IDENTITY, usage }).unwrap();
    // (Ten bits a colour in HDR: every fourth of its numbers.)
    for (format, steps) in [(Format::RGBA8, 255u32), (Format(24), 1023)] {
        let number = |i: u32| if steps == 255 { i | i << 8 | i << 16 | 255 << 24 } else { let n = i * 4 + 3; n | n << 10 | n << 20 | 3 << 30 };
        let of = |w: u32| if steps == 255 { [w & 255, w >> 8 & 255, w >> 16 & 255] } else { [w & 1023, w >> 10 & 1023, w >> 20 & 1023] };
        let from = image(format, (256, 1), usage::SAMPLED);
        let up = g.staging_buffer(1024).unwrap();
        let ramp: Vec<u32> = (0..256).map(number).collect();
        // SAFETY: mapped, and as large.
        unsafe { std::ptr::copy_nonoverlapping(ramp.as_ptr(), up.ptr() as *mut u32, 256) };
        let mut d = PipelineDesc { vertex: Some(&v), pixel: Some(&f), topology: Topology::Triangles, samples: 1, ..Default::default() };
        (d.colors[0], d.blend[0].mask) = (format, 15);
        let draws = g.graphics(&d).unwrap();
        let (seen, slot) = (view(&from, usage::SAMPLED), g.slots(1).unwrap());
        g.put(&[(slot.first, &seen, false)]);
        let mut first = true;
        // (Of the window: how large the picture goes there, from which point on.)
        let mut check = |what: &str, large: u32, at: i32, television: bool, power: f64, scale: f64, peak: f64, should: &dyn Fn(f64) -> f64| {
            let size = (256 * large + 2 * at as u32, 3);
            let (to, back) = (image(format, size, usage::COLOR), g.readback_buffer((size.0 * size.1 * 4) as u64).unwrap());
            let target = view(&to, usage::COLOR);
            let mut c: Commands = g.commands().unwrap();
            let whole = Region { mip: 0, layer: 0, layers: 1, offset: [0; 3], size: [256, 1, 1] };
            if std::mem::take(&mut first) {
                c.image(&from, Access::Nothing, Access::CopyTo);
                c.barriers();
                c.copy_to_image(&up, 0, 256, 1, &from, &whole, false);
                c.image(&from, Access::CopyTo, Access::Read);
            }
            c.image(&to, Access::Nothing, Access::Color);
            c.barriers();
            let mut pass = Pass { colors: [const { None }; 8], depth: None, width: size.0, height: size.1, layers: 1 };
            pass.colors[0] = Some((&target, Load::Clear([0.0, 0.0, 0.0, 1.0])));
            c.begin(&pass);
            c.pipeline(&draws);
            c.topology(Topology::Triangles);
            c.plain_state();
            c.viewports(&[Viewport { x: 0.0, y: 0.0, width: size.0 as f32, height: size.1 as f32, min: 0.0, max: 1.0 }], &[Rect { x: at, y: 1, width: 256 * large, height: 1 }]);
            let bits = |x: f64| (x as f32).to_bits();
            c.words(0, &[256, 1, at as u32, 1, 256 * large, 1, slot.first, smooth, television as u32, bits(power), bits(scale), bits(peak)]);
            c.draw(3, 1, 0, 0);
            c.end();
            c.image(&to, Access::Color, Access::CopyFrom);
            c.barriers();
            c.copy_from_image(&to, &Region { size: [size.0, size.1, 1], ..whole }, &back, 0, false);
            c.buffers(Access::CopyTo, Access::Seen);
            c.barriers();
            assert!(g.wait(g.submit(vec![c.finish()], &[], None).unwrap()));
            // SAFETY: mapped, as large, and the card is done.
            let out = unsafe { std::slice::from_raw_parts(back.ptr() as *const u32, (size.0 * size.1) as usize) };
            let line = |y: u32| &out[(y * size.0) as usize..((y + 1) * size.0) as usize];
            assert!(line(0).iter().chain(line(2)).chain(&line(1)[..at as usize]).chain(&line(1)[size.0 as usize - at as usize..]).all(|w| of(*w) == [0; 3]), "{what}: something beside the picture");
            let mut off = 0.0f64;
            for i in 0..256 * large {
                // (Between two points the smooth sampler's way, held at the ends.)
                let x = ((i as f64 + 0.5) / large as f64 - 0.5).clamp(0.0, 255.0);
                let v = if steps == 255 { x / 255.0 } else { (x * 4.0 + 3.0) / 1023.0 };
                let is = of(line(1)[at as usize + i as usize]);
                off = is.iter().fold(off, |o, n| o.max((*n as f64 - should(v).clamp(0.0, 1.0) * steps as f64).abs()));
            }
            let some = [32, 64, 128, 200, 255].map(|i: u32| of(line(1)[(at as u32 + i * large) as usize])[0]);
            println!("{what}: 32, 64, 128, 200, 255 of 255 go out as {some:?} of {steps}; at most {off:.2} steps off");
            assert!(off <= if large > 1 { 1.6 } else { 1.01 }, "{what} is {off} steps off");
        };
        if steps == 255 {
            check("as it is", 1, 0, false, 1.0, 0.0, 0.0, &|v| v);
            check("as to a television", 1, 0, true, 1.0, 0.0, 0.0, &sent);
            check("the same three times as large, bars beside it", 3, 7, true, 1.0, 0.0, 0.0, &sent);
            check("as to a television, brighter", 1, 0, true, 1.0 / 1.15, 0.0, 0.0, &|v| sent(v).powf(1.0 / 1.15));
            check("as to a television, darker", 1, 0, true, 1.0 / 0.85, 0.0, 0.0, &|v| sent(v).powf(1.0 / 0.85));
        } else {
            check("HDR as it is", 1, 0, false, 1.0, 0.0, 1000.0, &|v| v);
            check("HDR with twice the light, 800 nits at most", 1, 5, false, 1.0, 2.0, 800.0, &|v| {
                let n = from_pq(v) * 2.0;
                to_pq(if n > 400.0 { 400.0 + 400.0 * (1.0 - ((400.0 - n) / 400.0).exp()) } else { n })
            });
        }
    }
    println!("all as they should be");
}
