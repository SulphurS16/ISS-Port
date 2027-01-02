//! A shader program of the game's files taken apart: the machine code, the registers Sony's compiler set for its stage, where
//! its user registers come from, and what it takes and gives. A file can hold several programs (a material's vertex and pixel
//! program lie in one).
//!
//! A program: `Shdr` (16 bytes: the stage's number at +8, the words of the stage's header at +9); that header (two common
//! words, the stage's registers, counts, then the slots and the semantics); the code; the slots again and `OrbShdr` (28 bytes);
//! the constants embedded in the program. Worked out on the owner's Bloodborne port (its `shaders/program.rs`), checked on and
//! extended by this game's 28,184 programs: several programs in a file, the kind of slot this game uses (one pointer to a table
//! of resources), the bits for inputs that arrive raw per corner.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Stage {
    Vertex,
    Pixel,
    Compute,
}

/// How a slot's descriptor, or a table of them, arrives in the user registers (Sony's numbering).
pub mod usage {
    pub const RESOURCE: u8 = 0x00;
    pub const SAMPLER: u8 = 0x01;
    pub const CONSTANTS: u8 = 0x02;
    pub const RW_RESOURCE: u8 = 0x04;
    /// The few words the caller gives, mostly one pointer to a table of resources ("SRT").
    pub const TABLE_OF_RESOURCES: u8 = 0x0A;
    pub const FETCH_SHADER: u8 = 0x12;
    pub const RESOURCE_TABLE: u8 = 0x13;
    pub const SAMPLER_TABLE: u8 = 0x15;
    pub const CONSTANT_TABLE: u8 = 0x16;
    pub const VERTEX_TABLE: u8 = 0x17;
    pub const RW_TABLE: u8 = 0x19;
    pub const GLOBAL_TABLE: u8 = 0x1A;
    pub const EXTENDED: u8 = 0x1B;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Usage {
    pub kind: u8,
    pub slot: u8,
    /// User register, or 16 + the word of the extended user data.
    pub register: u8,
    /// Bits: register count and others, as in the file.
    pub flags: u8,
}

/// A vertex input: where a fetch leaves it (this game's programs fetch for themselves: none).
#[derive(Clone, Copy, Debug)]
pub struct VertexInput {
    pub semantic: u8,
    pub vgpr: u8,
    pub components: u8,
}

/// A value handed from the vertex to the pixel program. Both name it by its semantic: that is its location.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parameter {
    pub semantic: u8,
    /// Vertex programs: the parameter's number in the code. Pixel programs: the attribute's.
    pub index: u8,
    pub flat: bool,
    pub linear: bool,
    /// Pixel inputs read raw at each of the triangle's corners.
    pub custom: bool,
    /// Pixel inputs nothing feeds: 0 (0,0,0,0), 1 (0,0,0,1), 2 (1,1,1,0), 3 (1,1,1,1).
    pub default: u8,
}

#[derive(Clone, Debug)]
pub struct Program {
    pub stage: Stage,
    pub code: Vec<u32>,
    /// The stage's registers as in the file's header, after the two common words.
    /// Vertex: PGM_LO, PGM_HI, RSRC1, RSRC2, SPI_VS_OUT_CONFIG, SPI_SHADER_POS_FORMAT, PA_CL_VS_OUT_CNTL.
    /// Pixel: PGM_LO, PGM_HI, RSRC1, RSRC2, SPI_SHADER_Z_FORMAT, SPI_SHADER_COL_FORMAT, SPI_PS_INPUT_ENA, SPI_PS_INPUT_ADDR,
    /// SPI_PS_IN_CONTROL, SPI_BARYC_CNTL, DB_SHADER_CONTROL, CB_SHADER_MASK.
    /// Compute: PGM_LO, PGM_HI, RSRC1, RSRC2, COMPUTE_NUM_THREAD_X, Y, Z.
    pub registers: Vec<u32>,
    pub usage: Vec<Usage>,
    /// Constants compiled into the program, behind its code.
    pub embedded: Vec<u32>,
    /// The program as it lies in memory, code and constants: programs find their constants by the distance from their code.
    pub image: Vec<u32>,
    pub vertex_inputs: Vec<VertexInput>,
    pub exports: Vec<Parameter>,
    pub pixel_inputs: Vec<Parameter>,
}

fn u16_at(d: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(o..o + 2)?.try_into().ok()?))
}
fn words(d: &[u8]) -> Vec<u32> {
    d.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

impl Program {
    /// A program from the header it is bound by (Sony's: two common words, the stage's registers, counts, slots, semantics) and
    /// its code, up to the end of `OrbShdr` and the constants behind it.
    pub fn new(stage: Stage, header: &[u8], code: &[u8]) -> Result<Program, String> {
        Self::read(stage, header, code).ok_or_else(|| "cut short".to_string())?
    }
    fn read(stage: Stage, h: &[u8], d: &[u8]) -> Option<Result<Program, String>> {
        // By stage: the bytes of the header with the number of inputs (the number of outputs follows it), and its first slot.
        let (counts, first) = match stage {
            Stage::Vertex | Stage::Compute => (0x24, 0x28),
            Stage::Pixel => (0x38, 0x3C),
        };
        // (With the word of counts: its last byte names the registers of a draw's offsets.)
        let w = words(h.get(..counts + 4)?);
        // (Bit 23: it takes all its resources through one pointer.)
        let (slots, size, embedded_bytes) = ((w[0] >> 24) as usize, (w[0] & 0x7F_FFFF) as usize, (w[1] & 0xFFFF) as usize * 16);
        let end = size.checked_sub(28)?;
        if d.get(end..end + 7)? != b"OrbShdr" {
            return Some(Err("its size is wrong".into()));
        }
        let usage: Vec<Usage> = h.get(first..first + slots * 4)?.as_chunks::<4>().0.iter().map(|b| Usage { kind: b[0], slot: b[1], register: b[2], flags: b[3] }).collect();
        // (The slots are repeated behind the code, with a few bytes for each of their kinds.)
        let mut code = words(d.get(..end.checked_sub(d[end + 12] as usize * 4 + slots * 4)?)?);
        put_numbers(&mut code);
        let mut o = first + slots * 4;
        let (mut vertex_inputs, mut exports, mut pixel_inputs) = (vec![], vec![], vec![]);
        match stage {
            Stage::Vertex => {
                for _ in 0..*h.get(counts)? {
                    let b = h.get(o..o + 4)?;
                    vertex_inputs.push(VertexInput { semantic: b[0], vgpr: b[1], components: b[2] });
                    o += 4;
                }
                for _ in 0..*h.get(counts + 1)? {
                    let v = u16_at(h, o)?;
                    exports.push(Parameter { semantic: v as u8, index: (v >> 8) as u8 & 31, flat: false, linear: false, custom: false, default: 0 });
                    o += 2;
                }
            }
            Stage::Pixel => {
                for i in 0..*h.get(counts)? {
                    let v = u16_at(h, o)?;
                    pixel_inputs.push(Parameter { semantic: v as u8, index: i, default: (v >> 8) as u8 & 3, flat: v & 0x400 != 0, linear: v & 0x800 != 0, custom: v & 0x1000 != 0 });
                    o += 2;
                }
            }
            Stage::Compute => {}
        }
        let (embedded, image) = (words(d.get(size..size + embedded_bytes)?), words(d.get(..size + embedded_bytes)?));
        Some(Ok(Program { stage, code, registers: w[2..].to_vec(), usage, embedded, image, vertex_inputs, exports, pixel_inputs }))
    }

    /// Made for the PS4 Pro's chip, which has instructions of its own: the console's other programs keep tiny numbers of 64 and
    /// 16 bits (bits 12 to 19 of RSRC1), and the game's four that use such instructions, and only those, don't.
    pub fn for_pro(&self) -> bool {
        self.registers.get(2).is_some_and(|r| r >> 12 & 0xFF == 0)
    }

    /// Whether 0.1.4 made another translation of it than the versions before: what makes random numbers, and what looks for its cell in the net of light points.
    pub fn changed(&self) -> bool {
        let has = |x| self.code.contains(&x);
        self.stage == Stage::Compute && has(crate::LOTS) || self.stage != Stage::Pixel && has(crate::EDGE)
    }

    /// The program with its vertices fetched in place: on the console it calls a small program that loads each input from a
    /// table of buffers, made when the engine knew what they look like. `from`: for each vertex input its place in the table and
    /// the register that counts through it (0: vertices, 3: instances). Those it doesn't name are taken in their order, as the
    /// library lays them out where nothing else is said.
    pub fn with_fetch(&self, from: &[(u8, u8)]) -> Result<Program, String> {
        const CALL: u32 = 0xBE80_2100; // s_swappc_b64 s[0:1], s[0:1]
        // (Beyond what Sony's compiler uses this early, and free again at once.)
        const SHARP: u32 = 96;
        let Some(at) = self.code.iter().position(|w| *w == CALL) else { return Ok(self.clone()) };
        let Some(table) = self.usage.iter().find(|u| u.kind == usage::VERTEX_TABLE) else { return Err("it fetches vertices, and has no table of them".into()) };
        let mut l = Vec::new();
        for (i, v) in self.vertex_inputs.iter().enumerate() {
            let (place, by) = from.get(i).copied().unwrap_or((i as u8, 0));
            // s_load_dwordx4 s[96:99], s[table], place * 4; buffer_load_format_x.. v[vgpr], v[by], s[96:99], 0 idxen
            l.push(0xC080_0100 | SHARP << 15 | (table.register as u32 & 0x7E) << 8 | (place as u32 & 63) << 2);
            l.push(0xE000_2000 | (v.components.clamp(1, 4) as u32 - 1) << 18);
            l.push(0x8000_0000 | (SHARP >> 2) << 16 | (v.vgpr as u32) << 8 | by as u32);
        }
        // (Code and constants move together: what finds its constants by their distance still does.)
        let mut p = self.clone();
        p.code.splice(at..=at, l.iter().copied());
        p.image.splice(at..=at, l);
        Ok(p)
    }

    pub fn rsrc2(&self) -> u32 {
        self.registers.get(3).copied().unwrap_or(0)
    }
    /// Scalar registers the caller fills.
    pub fn user_registers(&self) -> u16 {
        (self.rsrc2() >> 1 & 0x1F) as u16
    }
    /// A pixel program that leaves some of what it is drawn over open (by its own word for the depth tests: KILL_ENABLE).
    pub fn leaves_out(&self) -> bool {
        self.stage == Stage::Pixel && self.registers.get(10).is_some_and(|r| r >> 6 & 1 != 0)
    }
    /// Vertex programs: the user register a draw's first instance arrives in.
    pub fn instance_register(&self) -> Option<u8> {
        let r = self.registers.get(7).map_or(0, |r| r >> 28);
        (self.stage == Stage::Vertex && r != 0).then_some(r as u8)
    }
    /// The lanes of a compute group by dimension.
    pub fn threads(&self) -> [u32; 3] {
        std::array::from_fn(|i| self.registers.get(4 + i).map_or(1, |r| (r & 0xFFFF).max(1)))
    }
}

/// A program's name for the tools and the logs (`examples/look`): a hash of its code.
/// A number in a program that is to be another one, where the port has made a table larger than the console's: the program by its code's `hash`, which word it is.
/// (It counts as another program from then on.)
#[derive(Clone, Copy, Debug)]
pub struct Number {
    pub program: u64,
    pub word: usize,
    pub was: u32,
    pub is: u32,
}
static NUMBERS: std::sync::OnceLock<&'static [Number]> = std::sync::OnceLock::new();
/// Said once, before the first program is read.
pub fn numbers(l: &'static [Number]) {
    let _ = NUMBERS.set(l);
}
fn put_numbers(code: &mut [u32]) {
    for n in NUMBERS.get().into_iter().copied().flatten() {
        if code.get(n.word) == Some(&n.was) && hash(code) == n.program {
            code[n.word] = n.is;
        }
    }
}
pub fn hash(words: &[u32]) -> u64 {
    words.iter().fold(0xcbf2_9ce4_8422_2325, |h, w| w.to_le_bytes().iter().fold(h, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3)))
}
