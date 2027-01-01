//! Our own programs for the card (`programs/*.comp`, compiled by tools/programs.sh).

use gpu::{Gpu, Pipeline};
use std::sync::OnceLock;

pub struct Own {
    name: &'static str,
    spirv: &'static [u8],
    made: OnceLock<Option<Pipeline>>,
}

impl Own {
    pub const fn new(name: &'static str, spirv: &'static [u8]) -> Own {
        Own { name, spirv, made: OnceLock::new() }
    }
    /// Made when first asked for; at the start, so that no frame waits for it.
    pub fn pipeline(&self, g: &'static Gpu) -> Option<&Pipeline> {
        self.made
            .get_or_init(|| {
                let words: Vec<u32> = self.spirv.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
                g.module(&words).and_then(|m| g.compute(&m, 0)).inspect(|p| g.call_pipeline(p, || format!("our program {}", self.name))).map_err(|e| gpu::say(2, &format!("our program {}: {e}", self.name))).ok()
            })
            .as_ref()
    }
}

/// For lists of what the card did: which of these a step runs, by where its pipeline lies.
pub fn name_of(p: &Pipeline) -> Option<&'static str> {
    ALL.iter().find(|o| matches!(o.made.get(), Some(Some(q)) if std::ptr::eq(q, p))).map(|o| o.name)
}
/// Those of this crate, for whoever has all made at the start (`iss::graphics`).
pub static ALL: [&Own; 5] = [&QUADS, &WAYS, &GATHER, &LAMPS, &STRANDS];
/// The arguments of an indirect draw of quads -> those of an indexed one of triangles.
pub static QUADS: Own = Own::new("quads", include_bytes!("../programs/quads.spv"));
/// Records taken a part further of the way their things went (`shaders::Moves`).
pub static WAYS: Own = Own::new("ways", include_bytes!("../programs/ways.spv"));
/// Things that several programs wrote, each into arrays of its own, brought together one behind the other.
pub static GATHER: Own = Own::new("gather", include_bytes!("../programs/gather.spv"));
/// A frame's lamps, made anew for another camera.
pub static LAMPS: Own = Own::new("lamps", include_bytes!("../programs/lamps.spv"));
/// Particles that hang together as strands, put in order: in the place of one of the game's programs (`Context::strands`).
pub static STRANDS: Own = Own::new("strands", include_bytes!("../programs/strands.spv"));

/// A program of the game's that one of ours stands in for: it takes and gives the same, and what a translation says of it (its pictures, what it touches) holds.
pub struct ByHand {
    /// The game's, by its code's number.
    code: u64,
    /// Another one with each change of ours: finished work is kept by it, beside that of the translated programs, which stays good (`programs::made_key`).
    version: u64,
    made: Made,
}
enum Made {
    /// Written by hand.
    Whole(&'static [u8]),
    /// The translated one, changed: for cards that shade by blocks, and for the others.
    From([fn(&[u32]) -> Option<Vec<u32>>; 2]),
}
/// Whether smoke's large squares are worked out by blocks of points: the card can (`gpu::Caps::coarse`; `blocks off` in a script or `ISS_BLOCKS=0`: point by point, to compare).
pub static CAN_BLOCKS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub static BLOCKS: std::sync::LazyLock<std::sync::atomic::AtomicBool> = std::sync::LazyLock::new(|| std::sync::atomic::AtomicBool::new(std::env::var("ISS_BLOCKS").map_or(true, |v| v != "0")));
fn by_blocks() -> bool {
    CAN_BLOCKS.load(std::sync::atomic::Ordering::Relaxed)
}
/// (`by_hand off` in a script, `ISS_BY_HAND=0`: the translated ones, to compare.)
pub static BY_HAND: std::sync::LazyLock<std::sync::atomic::AtomicBool> = std::sync::LazyLock::new(|| std::sync::atomic::AtomicBool::new(std::env::var("ISS_BY_HAND").map_or(true, |v| v != "0")));
/// Flat particles, a frame's largest draw where there is smoke: the pixel program written by hand, the vertex program with a depth that lets the card throw away what is hidden.
pub const FLAT: [u64; 2] = [0xefde_3226_603e_ea0e, 0x225e_9618_ca1f_6f11];
static INSTEAD: [ByHand; 2] = [
    ByHand { code: FLAT[0], version: 5, made: Made::From([crate::nearer::nearer_by_blocks, crate::nearer::nearer]) },
    ByHand { code: FLAT[1], version: 5, made: Made::Whole(include_bytes!("../programs/flat.frag.spv")) },
];
pub fn instead(code: u64) -> Option<&'static ByHand> {
    INSTEAD.iter().find(|x| x.code == code)
}
/// (`ISS_BY_HAND=<file>`: another version of the pixel program, while one is being worked on.)
static TRIED: std::sync::LazyLock<Option<Vec<u8>>> = std::sync::LazyLock::new(|| std::env::var("ISS_BY_HAND").ok().and_then(|f| std::fs::read(f).ok()));
impl ByHand {
    /// The program; `theirs`: the translated one, where ours is made of it.
    pub fn words(&self, theirs: impl FnOnce() -> Result<Vec<u32>, String>) -> Result<Vec<u32>, String> {
        let words = |b: &[u8]| b.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
        match &self.made {
            Made::Whole(b) => Ok(words(TRIED.as_deref().unwrap_or(b))),
            Made::From([blocks, points]) => (if by_blocks() { blocks } else { points })(&theirs()?).ok_or_else(|| "it isn't built as it was".to_string()),
        }
    }
    /// The number its forms go by, from the translated one's.
    pub fn key(&self, theirs: u64) -> u64 {
        let tried = TRIED.as_ref().filter(|_| matches!(self.made, Made::Whole(_))).map_or(0, |t| t.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3)));
        (theirs ^ 0x6279_5f68_616e_6400 ^ self.version ^ (by_blocks() as u64) << 7 ^ tried).wrapping_mul(0x100_0000_01b3).rotate_left(23)
    }
}
