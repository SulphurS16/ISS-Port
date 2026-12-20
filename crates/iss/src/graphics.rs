//! Sony's graphics library as the engine calls it. Every function that would write commands for the console's card is answered here
//! (`docs/GNM.md`); those that only work out words (formats, descriptions, sizes) stay the game's own code.
//!
//! For now a call is only noted: what the card would have written back (labels, times) is there at once.

use crate::display;
use host::{Replace, for_game, ours, theirs};
use std::sync::atomic::{AtomicU32, Ordering::*};

/// What a frame asked for.
#[derive(Default)]
pub struct Noted {
    pub draws: AtomicU32,
    pub dispatches: AtomicU32,
    pub lists: AtomicU32,
}
pub static NOTED: Noted = Noted { draws: AtomicU32::new(0), dispatches: AtomicU32::new(0), lists: AtomicU32::new(0) };

/// Sony's command buffer: the game takes memory for labels and constants from it, and takes one that holds nothing for empty.
#[repr(C)]
pub struct CommandBuffer {
    begin: u64,
    end: u64,
    at: u64,
}

/// The engine's compute queue: a context whose memory is used round and round.
mod queue {
    /// Its command buffer.
    pub const COMMANDS: usize = 0x10;
    /// The memory, how much of it there is (in words), where what isn't handed over yet begins (in words).
    pub const MEMORY: usize = 0x1b70;
    pub const SIZE: usize = 0x1b78;
    pub const START: usize = 0x1b7c;
    /// Whether the next work has to wait for what was there before the memory began anew.
    pub const BEGAN_ANEW: usize = 0x1b84;
    /// The number of the last work handed over, and which of the engine's labels says what is done.
    pub const NUMBER: usize = 0x1b88;
    pub const LABEL: usize = 0x1b8c;
}

theirs! {
    memory_in_commands: 0x626150, fn(*mut CommandBuffer, u32, u32) -> u64;
}

/// # Safety
/// `a` is memory of the game's for a `T`.
#[inline]
unsafe fn rd<T: Copy>(a: usize) -> T {
    unsafe { (a as *const T).read_unaligned() }
}
/// # Safety
/// As `rd`.
#[inline]
unsafe fn wr<T>(a: usize, v: T) {
    unsafe { (a as *mut T).write_unaligned(v) }
}

/// The card's clock, in the unit the library names (800 million a second).
fn card_time() -> u64 {
    (clib::time::running().as_nanos() as u64).wrapping_mul(4) / 5
}
/// What the card writes when work is done: a number of 32 or 64 bits, or its time.
fn label(to: u64, kind: u32, value: u64) {
    if to == 0 {
        return;
    }
    // SAFETY: the place the game names for it.
    unsafe {
        match kind {
            1 => wr(to as usize, value as u32),
            2 => wr(to as usize, value),
            _ => wr(to as usize, card_time()),
        }
    }
}
/// A list that holds work isn't empty: the engine looks at its memory for that.
fn not_empty(c: *mut CommandBuffer) {
    // SAFETY: the game's command buffer.
    unsafe {
        if (*c).at == (*c).begin {
            theirs::memory_in_commands()(c, 8, 2);
        }
    }
}
fn draw(c: *mut CommandBuffer) {
    NOTED.draws.fetch_add(1, Relaxed);
    not_empty(c);
}

// SAFETY, for all of these: the game's own objects.
for_game! {
    fn nothing() {}
    fn draws(c: *mut CommandBuffer) {
        draw(c);
    }
    fn dispatch(c: *mut CommandBuffer, _x: u32, _y: u32, _z: u32, _mode: u32) {
        NOTED.dispatches.fetch_add(1, Relaxed);
        not_empty(c);
    }
    fn at_end_of_pipe(c: *mut CommandBuffer, _event: u32, _to: u32, address: u64, kind: u32, value: u64) {
        not_empty(c);
        label(address, kind, value);
    }
    fn at_end_of_shader(c: *mut CommandBuffer, _event: u32, address: u64, value: u32) {
        not_empty(c);
        label(address, 1, value as u64);
    }

    // The compute queue.
    fn queue_dispatch(_c: usize, _x: u32, _y: u32, _z: u32, _mode: u32) {
        NOTED.dispatches.fetch_add(1, Relaxed);
    }
    fn queue_label(_c: usize, _event: u32, _to: u32, address: u64, kind: u32, value: u64) {
        label(address, kind, value);
    }
    /// Hands over what was recorded; its number, by which the engine waits for it.
    fn queue_submit(q: usize) -> u32 {
        unsafe {
            NOTED.lists.fetch_add(1, Relaxed);
            wr(q + queue::BEGAN_ANEW, 0u8);
            let n = rd::<u32>(q + queue::NUMBER) + 1;
            wr(q + queue::NUMBER, n);
            let labels: usize = rd(host::at(0xe17e80));
            label((labels + rd::<i32>(q + queue::LABEL) as usize * 8) as u64, 1, n as u64);
            let c = (q + queue::COMMANDS) as *mut CommandBuffer;
            (*c).at = ((*c).at + 0x3f) & !0x3f;
            wr(q + queue::START, (((*c).at - rd::<u64>(q + queue::MEMORY)) >> 2) as u32);
            n
        }
    }
    /// Its memory is at its end: from the beginning again. (What is there has been read by the card.)
    fn queue_full(c: *mut CommandBuffer, words: u32, q: usize) -> bool {
        unsafe {
            let (memory, size) = (rd::<u64>(q + queue::MEMORY), rd::<u32>(q + queue::SIZE));
            if words > size {
                return false;
            }
            (*c).at = memory;
            (*c).end = memory + size as u64 * 4;
            wr(q + queue::START, 0u32);
            wr(q + queue::BEGAN_ANEW, 1u8);
            true
        }
    }
    fn queue_made(_o: usize, _pipe: u32, _queue: u32, _ring: usize, _words: u32, _read: usize) -> u32 {
        1
    }

    // A frame's lists.
    fn submit(_n: u32, _lists: usize, _sizes: usize) -> i32 {
        NOTED.lists.fetch_add(1, Relaxed);
        0
    }
    fn submit_and_flip(_n: u32, _lists: usize, _sizes: usize, _c: usize, _d: usize, _handle: i32, _buffer: i32, _mode: i32, _number: i64) -> i32 {
        NOTED.lists.fetch_add(1, Relaxed);
        display::shown();
        0
    }
}

ours! {
    draw_index_auto: 0x623a40, fn(*mut CommandBuffer), draws;
    draw_index: 0x623c60, fn(*mut CommandBuffer), draws;
    draw_indirect: 0x623f80, fn(*mut CommandBuffer), draws;
    draw_index_indirect: 0x624340, fn(*mut CommandBuffer), draws;
    dispatch: 0x624a90, fn(*mut CommandBuffer, u32, u32, u32, u32), dispatch;
    write_at_end_of_pipe: 0x627aa0, fn(*mut CommandBuffer, u32, u32, u64, u32, u64), at_end_of_pipe;
    write_at_end_of_shader: 0x628520, fn(*mut CommandBuffer, u32, u64, u32), at_end_of_shader;

    queue_dispatch: 0x63c4f0, fn(usize, u32, u32, u32, u32), queue_dispatch;
    queue_label: 0x63d370, fn(usize, u32, u32, u64, u32, u64), queue_label;
    queue_submit: 0x1691e0, fn(usize) -> u32, queue_submit;
    queue_full: 0x168cc0, fn(*mut CommandBuffer, u32, usize) -> bool, queue_full;
    queue_made: 0x63b830, fn(usize, u32, u32, usize, u32, usize) -> u32, queue_made;

    submit: 0x63b7b0, fn(u32, usize, usize) -> i32, submit;
    submit_and_flip: 0x63b7d0, fn(u32, usize, usize, usize, usize, i32, i32, i32, i64) -> i32, submit_and_flip;
}

/// Functions that only write commands whose effect nobody sees yet, by their addresses.
const NOTHING: &[(u32, &str)] = &[
    (0x6220e0, "DCB::initializeDefaultHardwareState"),
    (0x6221a0, "DCB::setContextRegister"),
    (0x622480, "DCB::setComputeResourceManagement"),
    (0x6227e0, "DCB::setRenderTargetMask"),
    (0x6228a0, "DCB::setBlendControl"),
    (0x622910, "DCB::setBlendColor"),
    (0x6229a0, "DCB::setStencil"),
    (0x622b30, "DCB::setCbControl"),
    (0x622bb0, "DCB::setDepthStencilControl"),
    (0x622c10, "DCB::setStencilOpControl"),
    (0x622c70, "DCB::setDepthEqaaControl"),
    (0x622d30, "DCB::setDepthBoundsRange"),
    (0x622da0, "DCB::setDepthClearValue"),
    (0x622e00, "DCB::setStencilClearValue"),
    (0x622e60, "DCB::setHardwareScreenOffset"),
    (0x622ee0, "DCB::setGuardBands"),
    (0x622ff0, "DCB::setRenderTarget"),
    (0x6230e0, "DCB::setDepthRenderTarget"),
    (0x623540, "DCB::dmaData"),
    (0x623630, "DCB::prefetchIntoL2"),
    (0x623740, "DCB::setPrimitiveType"),
    (0x623b70, "DCB::setBaseIndirectArgs"),
    (0x624c40, "DCB::setInstanceStepRate"),
    (0x624cb0, "DCB::setPsShaderUsage"),
    (0x624e10, "DCB::setWaveGroups"),
    (0x624f80, "DCB::setIndexSize"),
    (0x625000, "DCB::setIndexBuffer"),
    (0x625060, "DCB::setIndexCount"),
    (0x6250b0, "DCB::setNumInstances"),
    (0x625100, "DCB::setPsShader"),
    (0x6251c0, "DCB::updatePsShader"),
    (0x625220, "DCB::setVsShader"),
    (0x625300, "DCB::updateVsShader"),
    (0x625370, "DCB::setEsShader"),
    (0x6253e0, "DCB::setHsShader"),
    (0x625510, "DCB::updateHsShader"),
    (0x625580, "DCB::setGsMode"),
    (0x6256a0, "DCB::setLsShader"),
    (0x625710, "DCB::setCsShader"),
    (0x625a40, "DCB::setGsShader"),
    (0x625aa0, "DCB::updateGsShader"),
    (0x625e10, "DCB::triggerEvent"),
    (0x625e80, "DCB::waitForGraphicsWrites"),
    (0x6260a0, "DCB::setActiveShaderStages"),
    (0x626400, "DCB::setPointerInUserData"),
    (0x626490, "DCB::setUserData"),
    (0x626520, "DCB::setUserDataRegion"),
    (0x626670, "DCB::setVertexQuantization"),
    (0x6266f0, "DCB::setViewport"),
    (0x626890, "DCB::setScreenScissor"),
    (0x626920, "DCB::setWindowScissor"),
    (0x6269d0, "DCB::setGenericScissor"),
    (0x626a80, "DCB::setViewportTransformControl"),
    (0x626c60, "DCB::setDbRenderControl"),
    (0x626cc0, "DCB::setScanModeControl1"),
    (0x626d30, "DCB::setSampleMask"),
    (0x626d90, "DCB::setDbCountControl"),
    (0x626e10, "DCB::setClipControl"),
    (0x626e70, "DCB::setUserClipPlane"),
    (0x626fc0, "DCB::setClipRectangleRule"),
    (0x6270e0, "DCB::setPrimitiveSetup"),
    (0x627140, "DCB::setLineWidth"),
    (0x6272e0, "DCB::setPolygonOffsetZFormat"),
    (0x627350, "DCB::setPolygonOffsetFront"),
    (0x6273c0, "DCB::setPolygonOffsetBack"),
    (0x627430, "DCB::setScanModeControl"),
    (0x6274a0, "DCB::setAaSampleCount"),
    (0x627520, "DCB::setAaSampleLocations"),
    (0x6277a0, "DCB::writeOcclusionCounts"),
    (0x627d00, "DCB::waitOnAddress"),
    (0x628110, "DCB::flushShaderCachesAndWait"),
    (0x628640, "DCB::waitUntilSafeForRendering"),
    (0x6286a0, "DCB::prepareFlip"),
    (0x628a80, "DCB::setProControl"),
    (0x628ae0, "DCB::setProDrawControl"),
    (0x628ba0, "DCB::setProTargets"),
    (0x63bd70, "ACB::initializeDefaultHardwareState"),
    (0x63c2c0, "ACB::dmaData"),
    (0x63c3b0, "ACB::prefetchIntoL2"),
    (0x63cae0, "ACB::setCsShader"),
    (0x63ccd0, "ACB::setBufferInUserData"),
    (0x63cd50, "ACB::setTextureInUserData"),
    (0x63cdd0, "ACB::setSamplerInUserData"),
    (0x63ce50, "ACB::setPointerInUserData"),
    (0x63cec0, "ACB::setUserDataRegion"),
    (0x63cfe0, "ACB::setUserData"),
    (0x63d8c0, "ACB::chainCommandBuffer"),
    (0x63d9c0, "ACB::waitOnAddress"),
    (0x63db30, "ACB::flushShaderCachesAndWait"),
    (0x63dd10, "CCB::waitOnDeCounterDiff"),
    (0x63ded0, "ACB::insertNop"),
    (0x63b8c0, "Gnm::unmapComputeQueue"),
    (0x63b8d0, "Gnm::dingDong"),
    (0x63b970, "Gnm::submitDone"),
];

/// All of the library's functions that ours stand in for.
pub fn all() -> Vec<Replace> {
    let mut l = table();
    l.extend(NOTHING.iter().map(|(at, name)| Replace { at: *at, name, ours: nothing as *const () as usize, own: None }));
    l
}
crate::system! {
    sceGnmSubmitDone = nothing as *const () as usize,
}
