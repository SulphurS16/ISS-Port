//! The game's drawing, done natively: its calls to Sony's library recorded by `gnm` (`calls`), its textures and targets as pictures
//! of the card's (`pictures`), the rest of its data where the card has it near (`placement`), its frames handed over (`frame`) and shown
//! (`screen`).

pub mod ahead;
pub mod calls;
pub mod frame;
pub mod pictures;
pub mod placement;
pub mod screen;

use crate::say;
use gnm::Core;
use gnm::gpu::Gpu;
use gnm::space::Twin;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static CORE: OnceLock<&'static Core> = OnceLock::new();
static CACHE: OnceLock<PathBuf> = OnceLock::new();
pub fn core() -> &'static Core {
    CORE.get().expect("the card is opened before the game starts")
}

/// The blocks of memory the game takes (`memory`) lie in windows of 4 GiB from here to there.
const FIRST: u64 = 0x20_0000_0000;
const LAST: u64 = 0x5f_ffff_ffff;

/// Opens the card. `own`: the port's folder, where what was made for it is kept.
pub fn start(own: &Path) -> Result<(), String> {
    gnm::crew::RANK.get_or_init(|| |behind| sys::thread::set_rank(if behind { sys::thread::Rank::Behind } else { sys::thread::Rank::Same }));
    gnm::gpu::set_log(|level, text| say!("{}{text}", ["", "warning: ", "error: "][level.min(2) as usize]));
    ahead::remember(own.join("fetches.txt"));
    let cache = own.join("pipelines.bin");
    let g = Gpu::new(&std::fs::read(&cache).unwrap_or_default(), std::env::var("ISS_VALIDATE").is_ok_and(|v| v == "1"), None)?;
    say!("the card: {} ({})", g.caps.name, g.caps.driver);
    if g.caps.import == 0 {
        return Err(format!("{} can't read the game's memory where it lies.", g.caps.name));
    }
    let window = |a: u64| (a >> 32) as usize % gnm::shaders::WINDOWS as usize;
    let c = Core::new(g, window(FIRST)..=window(LAST))?;
    CORE.set(c).map_err(|_| "the card is opened twice")?;
    c.programs.remember(own.join("images.txt"));
    c.programs.keep_pipelines(own.join("pipelines.txt"));
    let _ = CACHE.set(cache);
    Ok(())
}
/// Keeps what was made for the card for the next start.
pub fn stop() {
    if let (Some(c), Some(f)) = (CORE.get(), CACHE.get())
        && let Err(e) = std::fs::write(f, c.g.cache_data())
    {
        say!("what was made for the card isn't kept: {e}");
    }
}

/// Lets the card see a block of the game's memory, where it lies.
///
/// # Safety
/// The memory is there for good.
pub unsafe fn show_memory(at: u64, size: u64) -> Result<(), String> {
    // SAFETY: the caller's word.
    let b = unsafe { core().g.import(at as *mut u8, size) }?;
    core().space.add(at, b, Twin::Shared);
    Ok(())
}
