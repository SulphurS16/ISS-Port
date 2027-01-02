//! PS4 shader programs to SPIR-V, one translation per program: the program follows its own pointers through memory, as on the
//! console, and textures are numbers in one large table (docs/native/PLAN.md, section 2).
//!
//! What a program finds on the card (set 0):
//! - binding 0 `IMAGES`: every texture that is read, of whatever shape; its number stands in the last word of its T#, less
//!   the first level the T# names (a texture has an entry for each of its levels: from that level to the last);
//! - binding 1 `STORAGE`: the same numbers for images that are written (an entry is that one level);
//! - binding 2 `SAMPLERS`: the number stands in bits 12 to 29 of the S#'s last word, unused on the console. Each has a twin, `SAMPLER_TWINS`
//!   entries further on, for where the card picks the level: that one may read surfaces finer than the game asks;
//! - binding 3 `GLOBALS`: rows of four words: `WINDOWS` rows that turn addresses of the game into the card's, then
//!   `ROW_ZEROS` and `ROW_IMAGES`;
//! - bindings 4 `IMAGES_ARRAYS` and 5 `STORAGE_ARRAYS`: the same numbers once more, seen as arrays (of flat images or cubes):
//!   the console's programs read one layer of an array without saying that it is one, here the two are different things;
//! - binding 6 `COUNTERS`: the console's small shared memory (64 KB), where programs that append count what they wrote;
//! - push constants: the 16 user registers of the vertex or compute program, then the pixel program's 16.

mod emit;
pub mod package;
pub mod program;
pub use emit::{Class, Shape};
pub use program::{Parameter, Program, Stage};

pub const IMAGES_BINDING: u32 = 0;
pub const STORAGE_BINDING: u32 = 1;
pub const SAMPLERS_BINDING: u32 = 2;
pub const GLOBALS_BINDING: u32 = 3;
pub const IMAGES_ARRAYS_BINDING: u32 = 4;
pub const STORAGE_ARRAYS_BINDING: u32 = 5;
pub const COUNTERS_BINDING: u32 = 6;
/// Words in it.
pub const COUNTERS: u32 = 0x4000;
/// Where a draw's own pointer goes from the vertex to the pixel program (`Variant::record`); no program of the game uses it.
// (The game's programs hand on parameters 0 to 6 and 15 to 21, `examples/semantics.rs`; 31 would go beyond the 128 components
// that cards guarantee for a vertex program's outputs, counted with its position.)
pub const RECORD_LOCATION: u32 = 22;
/// The T#'s word that holds the texture's number.
pub const TEXTURE_WORD: u32 = 7;
/// Where the sampler's number stands in the S#'s last word.
pub const SAMPLER_SHIFT: u32 = 12;
pub const SAMPLER_MASK: u32 = 0x7FF;
pub const SAMPLER_TWINS: u32 = 1024;
/// Entries for 4 GiB of the game's addresses each, found by the low bits of an address's upper half: words 0 and 1 of an
/// entry's row are the card's address of where those 4 GiB begin (64 bits); the address's lower half is added. Words 2 and 3:
/// where what is shown of them ends, 64 bytes early.
pub const WINDOWS: u32 = 64;
/// Words 0 and 1: the card's address of at least 16 bytes of zeros.
pub const ROW_ZEROS: u32 = WINDOWS;
/// Word 0: the last entry of the image tables.
pub const ROW_IMAGES: u32 = WINDOWS + 1;
/// Where programs that move things note their ways (`Moves`): the card's address (two words), then the lower half of the address the second of
/// the two lists of records begins at.
pub const ROW_WAYS: u32 = WINDOWS + 2;
/// Records a list has at most, a power of two; behind the notes of one list lie those of the other. A note is 16 bytes.
pub const WAYS: u32 = 1 << 17;
pub const GLOBALS_ROWS: u32 = WINDOWS + 3;

/// Compute programs that move things (a game's particles), by their slots: the list a thing is read from, the list it is written to (those
/// born in this step are read from there too), and the records for the draws it is appended to. A thing and a record both begin with three
/// floats, their place. Such a program notes beside each record how far its thing went (`emit::moves`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Moves {
    pub before: u8,
    pub now: u8,
    pub into: u8,
}

/// This translator's version: a hash of its own source and the analysis' (`build.rs`). What was made with another is made again.
pub const VERSION: u64 = include!(concat!(env!("OUT_DIR"), "/version.rs"));

/// The game's steps make random numbers so: a square times this, less the whole part of that. (0.8759692; 4,139 of its compute programs, all that let particles be born, and no other program.)
pub const LOTS: u32 = 0x3F60_3F85;
/// As far as this out of a cell of the net of light points something may lie and still counts as in it (-0.01). Who looks for its cell there compares with it: 34 programs for vertices and one step.
pub const EDGE: u32 = 0xBC23_D70A;

/// What a card can do.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Options {
    /// Pixel programs can read a triangle's corners (VK_KHR_fragment_shader_barycentric).
    pub barycentric: bool,
    /// The card blends between a triangle's corners as the console does, to the last bit: AMD's do, whose chip the console has. Then it does all of that itself. (Reading the corners and blending in the
    /// program, as for the others, made up to five times as many instructions of a program on the RX 7000 and 9000, where each corner comes by way of a neighbouring pixel: 2,232 for 453. Found 2027-01-01.)
    pub blends: bool,
    /// Lanes of a subgroup in compute programs.
    pub subgroup_size: u32,
    /// VK_KHR_shader_maximal_reconvergence.
    pub max_reconverge: bool,
    /// Pixel programs can ask the other three pixels of their block of 2x2 (the quad operations of Vulkan 1.1, in that stage).
    pub quads: bool,
    /// Tiny floats can be taken as zero, as the console does.
    pub denorm_flush32: bool,
    /// Programs say that numbers may be infinite or none. Else a driver may take it that they never are; NVIDIA's for the RTX 20 to 40 keeps to it all the same, others don't: the owner's
    /// Demon's Souls port had a black tunnel on RTX 50 cards from that.
    pub keep_nan: bool,
    /// Bytes of group memory a compute program may have.
    pub group_memory: u32,
    /// Addresses outside what the windows show read zeros instead of losing the device.
    pub guard: bool,
    /// The programs that move things.
    pub moves: Option<Moves>,
}

/// As it always was written down, for what was made before `blends` was there (`Programs::keep_made` goes by it): that is only named where it is on.
impl std::fmt::Debug for Options {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let mut s = f.debug_struct("Options");
        s.field("barycentric", &self.barycentric).field("subgroup_size", &self.subgroup_size).field("max_reconverge", &self.max_reconverge).field("quads", &self.quads);
        s.field("denorm_flush32", &self.denorm_flush32).field("keep_nan", &self.keep_nan).field("group_memory", &self.group_memory).field("guard", &self.guard).field("moves", &self.moves);
        if self.blends {
            s.field("blends", &true);
        }
        s.finish()
    }
}

impl Default for Options {
    fn default() -> Self {
        Options { barycentric: true, blends: false, subgroup_size: 32, max_reconverge: true, quads: true, denorm_flush32: true, keep_nan: true, group_memory: 48 << 10, guard: true, moves: None }
    }
}

/// What a program's file doesn't say and its use does; nothing set for nearly all programs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Variant {
    /// Pixel programs: semantics the vertex program drawn with doesn't hand over.
    pub missing_inputs: u32,
    /// Pixel programs: targets whose kind of number is the other one than the export format suggests.
    pub flip_targets: u8,
    /// Pixel programs: what is written for the second target is a second colour for blending the first with.
    pub two_colors: bool,
    /// Samplers are looked at: those with the console's switch for it turn display values into light before they filter. The same
    /// images seen that way stand in the second half of the tables of images.
    pub degamma: bool,
    /// Images that are something else than their use suggests (resource number, shape, kind of number).
    pub images: Vec<(u32, Shape, Class)>,
    /// Vertex programs: what they draw is cut by a plane in the picture's space (PA_CL_UCP_0), four numbers at the card's address in the user registers
    /// `PLANE_REGISTER` and the next. What lies behind it goes.
    pub cut: bool,
    /// Many draws in one go, whose arguments the card wrote: the first of the two user registers that hold a draw's own
    /// pointer. A vertex program finds there the card's address of a list of such pointers instead, takes the one of its draw's
    /// number, and hands it on at location `RECORD_LOCATION`; a pixel program takes what it is handed.
    pub record: Option<u8>,
    /// Vertex programs: made a compute program that leaves only where the corners of a draw's triangles come to lie, three floats each (`emit::corners`).
    pub corners: bool,
    /// For looking for faults: before the instruction at each of these places (bytes) count the lanes at work, and keep a
    /// register (from 256 on a vector register) of one of them. Two words each in the buffer `ROW_IMAGES` names in words 2, 3.
    pub probes: Vec<(u32, Option<u16>)>,
    /// For looking for faults: what these registers hold before the instructions at these places (bytes; from 256 on a vector
    /// register; whether it's a whole number) is written as red, green and blue by every write to an image.
    pub show: Vec<(u32, u16, bool)>,
}

/// Where a vertex program made for that finds the plane that cuts its triangles (`Variant::cut`).
pub const PLANE_REGISTER: u32 = 14;
pub use emit::{ANY, ANY_FORMAT, CORNER_FROM, CORNER_LANES, CORNER_WORDS, DEGAMMA, FORMAT_BITS, Formats, How, ImageUse, MOST_FORMATS, Reach, SamplerSource, Source, Touch};

/// A translated program.
#[derive(Clone, Debug)]
pub struct Shader {
    pub spirv: Vec<u32>,
    pub stage: Stage,
    /// Pixel: the targets written, and which of them take whole numbers.
    pub targets: u8,
    pub whole_targets: u8,
    pub writes_depth: bool,
    /// Writes buffers or images.
    pub writes_memory: bool,
    /// Semantics handed on (vertex) or taken (pixel).
    pub outputs: u32,
    pub inputs: u32,
    /// Compute: its lanes look at each other and run as one group of 64; `wave64`: right only where 64 lanes run together.
    pub wave: bool,
    pub wave64: bool,
    pub subgroups: bool,
    /// Its control flow is selections and loops (else a loop over a switch).
    pub structured: bool,
    pub images: Vec<ImageUse>,
    /// Where each image's description comes from, to see whether it is what the program takes it for.
    pub sources: Vec<Source>,
    /// Where its samplers' descriptions come from, with the images each is used on.
    pub samplers: Vec<SamplerSource>,
    /// It notes how far things went.
    pub notes_ways: bool,
    /// What it touches, to be worked out from a dispatch's registers.
    pub reach: Reach,
    /// Vertex and pixel programs: the buffers' formats their pipelines can be made for, one specialization constant each, numbered from 0.
    pub formats: Formats,
    pub warnings: Vec<String>,
}

impl Program {
    /// For looking at programs: instructions that hand something from lane to lane through a buffer in a loop (`emit::handed`), buffers read behind a
    /// write without one, whether it has a barrier of its own beside a buffer it writes.
    pub fn handed(&self) -> Result<(usize, usize, bool), String> {
        emit::handed_of(self)
    }
    /// The same in every run, and another for the same code with other registers or inputs: that is another program.
    pub fn key(&self) -> u64 {
        let fnv = |h: u64, w: &[u32]| w.iter().fold(h, |h, w| (h ^ *w as u64).wrapping_mul(0x100_0000_01b3).rotate_left(23));
        // (When a pixel program that kills or writes depth is tested makes no difference to it. The engine binds some with "again after it", 2, that its
        // packages hold with "before it, else after", 1: the same program.)
        let tests = |i: usize, w: u32| if self.stage == Stage::Pixel && i == 10 && w & 0x41 != 0 { w & !0x30 | 0x10 } else { w };
        let h = self.registers.iter().enumerate().skip(2).fold(fnv(0xcbf2_9ce4_8422_2325, &self.code), |h, (i, w)| fnv(h, &[tests(i, *w)]));
        self.pixel_inputs.iter().chain(&self.exports).fold(h, |h, p| {
            fnv(h, &[p.semantic as u32 | (p.index as u32) << 8 | (p.flat as u32) << 16 | (p.custom as u32) << 17 | (p.linear as u32) << 18 | (p.default as u32) << 20])
        })
    }
    pub fn translate(&self, o: &Options, v: &Variant) -> Result<Shader, String> {
        emit::translate(self, o, v)
    }
}

/// What each image instruction of a program (by its place in the code) reads or writes, as worked out from its use.
pub fn image_uses(code: &[u32], user_registers: u16) -> Result<Vec<(u32, ImageUse)>, String> {
    emit::image_uses(code, user_registers)
}
