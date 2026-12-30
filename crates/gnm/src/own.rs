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
