//! Whether the card's compiler takes a product and what is added to it in one (`Caps::merges`), by a small step that makes random numbers as the game does where particles are born (`programs/apart.comp`).

use super::Gpu;
use crate::Access;

/// So many numbers it makes.
pub const TRIED: u32 = 1 << 16;

impl Gpu {
    /// How many of them fell below nought, which none does on the console: where the compiler is free to, and where the program forbids it. Waits for the card.
    pub fn apart(&'static self) -> Result<[u32; 2], String> {
        let words: Vec<u32> = include_bytes!("../../programs/apart.spv").as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
        let step = self.compute(&self.module(&words)?, 0)?;
        let (to, back) = (self.buffer(8)?, self.readback_buffer(8)?);
        let mut c = self.commands()?;
        c.fill_buffer(&to, 0, 8, 0);
        c.buffers(Access::CopyTo, Access::All);
        c.barriers();
        c.compute(&step, &[to.address as u32, (to.address >> 32) as u32], TRIED / 64, 1, 1);
        c.buffers(Access::All, Access::CopyFrom);
        c.barriers();
        c.copy_buffer(&to, 0, &back, 0, 8);
        c.buffers(Access::CopyTo, Access::Seen);
        if !self.wait(self.submit(vec![c.finish()], &[], None)?) {
            return Err("the card doesn't answer".into());
        }
        // SAFETY: the card is done with these eight bytes.
        Ok(unsafe { back.ptr().cast::<[u32; 2]>().read_unaligned() })
    }
}

/// On this PC's card: `cargo test -p gpu --release -- --ignored --nocapture apart`.
#[test]
#[ignore = "needs a card"]
fn apart() {
    crate::set_log(|l, t| if l > 1 { println!("{t}") });
    let g: &'static Gpu = Gpu::new(&[], false, None).expect("a device");
    let [free, kept] = g.apart().unwrap();
    println!("{} ({}): {free} of {TRIED} random numbers below nought where the compiler is free, {kept} where it isn't", g.caps.name, g.caps.driver);
    assert_eq!(kept, 0);
}
