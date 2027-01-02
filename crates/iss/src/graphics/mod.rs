//! The game's drawing, done natively: its calls to Sony's library recorded by `gnm` (`calls`), its textures and targets as pictures
//! of the card's (`pictures`), the rest of its data where the card has it near (`placement`, `both`), its frames handed over (`frame`) and shown
//! (`screen`).

pub mod ahead;
pub mod behind;
pub mod bend;
pub mod between;
pub mod both;
pub mod calls;
pub mod camera;
pub mod casts;
pub mod contexts;
pub mod crisp;
pub mod eye;
pub mod frame;
pub mod hdr;
pub mod line;
pub mod looks;
pub mod marks;
mod moments;
pub mod outside;
pub mod particles;
pub mod pictures;
pub mod placement;
pub mod poses;
pub mod quality;
pub mod rays;
pub mod resolve;
pub mod screen;
pub mod shadows;
pub mod shutter;
pub mod sight;
pub mod size;
pub mod tiles;
pub mod watching;

use crate::say;
use gnm::Core;
use gnm::gpu::Gpu;
use config::trials::{DLSS, Trials};
use gnm::space::Twin;
use upscale::Method;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static CORE: OnceLock<&'static Core> = OnceLock::new();
static CACHE: OnceLock<PathBuf> = OnceLock::new();
pub use calls::name_of_compute;
pub fn core() -> &'static Core {
    CORE.get().expect("the card is opened before the game starts")
}

/// The blocks of memory the game takes (`memory`) lie in windows of 4 GiB from here to there.
const FIRST: u64 = 0x20_0000_0000;
const LAST: u64 = 0x5f_ffff_ffff;

/// The game's programs that move particles (some 2,500 of its compute programs are built this way): read slot 1 has them as the frame before left
/// them, written slot 1 takes those that live on, written slot 2 their records for the draws.
const PARTICLES: gnm::shaders::Moves = gnm::shaders::Moves { before: 1, now: 1, into: 2 };

/// The upscalers' libraries lie in a folder of their own beside the program or among the port's things. (`ISS_UPSCALERS`: another, for tests.) And what the card is to be opened with for them.
///
/// **One that can't be had never keeps the game from starting** (since 2026-12-31, after the owner's First Light port, `crates/ifl/src/upscaler.rs`, there after Demon's Souls, 0.3.1, and Shadow of the Colossus,
/// 510de63). NVIDIA's driver says no now and then to a device with what DLSS asks for, and yes a moment later: it is asked up to three times. A device that can't be made with what they ask for is made with less,
/// on the same card: without DLSS first, then without XeSS; AMD's asks for nothing and always stays. Where the driver ended the program in that call, the next start goes without DLSS (`config::trials`). Another one
/// works in the place of the one that can't be had (`resolve::fails`), the player is told, and chosen again it is tried again at the next start.
fn upscalers(own: &Path) -> &'static dyn gnm::gpu::Extras {
    let beside = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("upscalers")));
    upscale::set_folders(std::env::var_os("ISS_UPSCALERS").map(PathBuf::from).into_iter().chain(beside).chain([own.join("upscalers")]).collect(), own.join("ngx"));
    let kept = &*Box::leak(Box::new(Kept(Trials::at(own))));
    kept.0.lacks(DLSS, None);
    if let Some(driver) = upscale::dlss::driver()
        && let Some(step) = kept.0.ended(DLSS, &format!("{driver} {}", config::VERSION), sys::runs)
    {
        let why = format!("the last start with it ended in NVIDIA's driver ({step})");
        upscale::refuse(Method::Dlss, &why);
        upscale::Notes::left_out(kept, Method::Dlss, &why);
    }
    Box::leak(Box::new(upscale::Wishes(kept)))
}
/// The notes about them, on the disk.
struct Kept(Trials);
impl upscale::Notes for Kept {
    fn begins(&self) {
        self.0.begin(DLSS, "the graphics device made with what DLSS asks for");
    }
    fn over(&self) {
        self.0.over(DLSS);
    }
    fn left_out(&self, m: Method, why: &str) {
        if m == Method::Dlss {
            self.0.lacks(DLSS, Some(why));
        }
    }
}
/// The card alone, to ask what it is (`--probe-hardware`).
pub fn card(own: &Path) -> Result<&'static Gpu, String> {
    let g = Gpu::new(&[], false, Some(upscalers(own)))?;
    upscale::attach(g);
    Ok(g)
}
/// Opens the card. `made`: the port's folder for what is made for it, `notes`: for what it notes of it meanwhile. `safe`: without the upscalers' libraries.
pub fn start(made: &Path, notes: &Path, safe: bool) -> Result<(), String> {
    gnm::gpu::set_log(|level, text| say!("{}{text}", ["", "warning: ", "error: "][level.min(2) as usize]));
    let _ = std::fs::create_dir_all(notes);
    ahead::remember(notes.join("fetches.txt"));
    let cache = notes.join("pipelines.bin");
    let extras = upscalers(made);
    // (Where it can't be read now it isn't written over at the end either.)
    let ready = if crate::prepare::driver_keeps() { Ok(None) } else { gnm::gpu::read_there(&cache) };
    let (ready, cache) = match ready {
        Ok(b) => (b.unwrap_or_default(), Some(cache)),
        Err(e) => {
            say!("warning: what was made for the card by earlier runs can't be read now ({e}); the file stays");
            (vec![], None)
        }
    };
    let (kept, first) = crate::prepare::store();
    *gnm::gpu::BINARIES.lock() = Some((kept.join("pipelines.kept"), *first));
    gnm::shaders::program::numbers(&tiles::PROGRAMS);
    let g = Gpu::new(&ready, std::env::var("ISS_VALIDATE").is_ok_and(|v| v == "1"), if safe { None } else { Some(extras) })?;
    if !safe {
        upscale::attach(g);
    }
    // (Else every thread that waits for the card would wait for ever, and the picture stand still.)
    g.when_lost(|| {
        // (Before anything else: what is being compiled right now had no part in it, and would be left out for good after a second time. After the owner's port of Shadow of the Colossus, d873ed6.)
        CORE.get().into_iter().for_each(|c| c.g.ended());
        crate::stop(config::exit::CARD_LOST, Err("the graphics card has stopped answering"))
    });
    g.when_none_left(|| crate::stop(config::exit::NO_MEMORY, Err("the PC has no memory left for the graphics driver")));
    say!("the card: {} ({})", g.caps.name, g.caps.driver);
    if g.caps.import == 0 {
        return Err(format!("{} can't read the game's memory where it lies.", g.caps.name));
    }
    // (Told of no others: nobody here has a card that does it. Once the log of one says so, what 0.1.4 mends is certain.)
    if g.caps.merges {
        match g.apart() {
            Ok([free, kept]) => say!("  of {} random numbers {free} fell below nought where its compiler may take a product and a sum in one, {kept} where it mayn't", gnm::gpu::NUMBERS_TRIED),
            Err(e) => say!("  whether its compiler takes products and sums in one isn't known: {e}"),
        }
    }
    // (Cards of 6 GB and less leave little memory lying empty between pictures. Larger ones take it in large pieces, which the driver is asked for less often. `ISS_SPARING=0|1`. Those of 8 GB were
    // among the first until 2026-12-28: each of those calls can hold a frame up.)
    let sparing = std::env::var("ISS_SPARING").map_or(g.memory_of_the_card() <= 7 << 30, |v| v != "0");
    gnm::gpu::SPARING.store(sparing, std::sync::atomic::Ordering::Relaxed);
    if sparing {
        say!("  sparing with its memory");
    }
    // (Programs somebody has seen used are ready before they are, where there is memory for them: a gigabyte of the PC's, some of the card's.)
    if sys::memory::installed() >= 23 << 30 && g.memory_of_the_card() >= 11 << 30 && std::env::var("PORT_LEAVE").is_err() {
        gnm::programs::LEAVE.store(0, std::sync::atomic::Ordering::Relaxed);
    }
    let window = |a: u64| (a >> 32) as usize % gnm::shaders::WINDOWS as usize;
    let c = Core::new(g, window(FIRST)..=window(LAST), Some(PARTICLES))?;
    // (`ISS_TEXTURES`: another choice, for tests.)
    let detail = std::env::var("ISS_TEXTURES").unwrap_or_else(|_| crate::settings::get().get("graphics.texture_detail"));
    c.textures.reduced.store(detail == "reduced", std::sync::atomic::Ordering::Relaxed);
    CORE.set(c).map_err(|_| "the card is opened twice")?;
    c.programs.keep_made(&kept.join("programs.kept"), *first);
    // (What the port's own test runs learned of them comes with it: which are used, in which ways.)
    let [images, uses, formats, _, pipelines] = lists();
    c.programs.remember(notes.join("images.txt"), images);
    c.programs.uses.keep(&notes.join("used.txt"), uses);
    c.programs.keep_formats(&notes.join("formats.txt"), formats);
    c.programs.keep_pipelines(notes.join("pipelines.txt"), pipelines);
    let _ = gnm::programs::BEHIND.set(|yes| sys::thread::set_rank(if yes { sys::thread::Rank::Behind } else { sys::thread::Rank::Same }));
    if let Some(f) = cache {
        let _ = CACHE.set(f);
    }
    size::start();
    watching::start();
    between::start();
    resolve::start();
    Ok(())
}
/// Memory for play lies ready before it is needed: the driver takes its time for it, and a scene stood still meanwhile. (So much of the PC's as it can spare, after the owner's Demon's Souls port.)
pub fn keep_ready() {
    core().g.keep_ready(match sys::memory::installed() >> 30 {
        15.. => 12,
        11.. => 6,
        _ => 3,
    });
}
/// The file of finished programs is read once from its beginning to its end, so that the system has it at hand: what a place draws first lies all over it, in thousands of pieces, for each of which
/// a hard disk needs a moment of its own. What the game itself reads meanwhile comes first. (After the owner's SOTC port, 0194ca1, 2026-12-27.)
pub fn read_through() {
    let file = crate::prepare::store().0.join("pipelines.kept");
    let _ = std::thread::Builder::new().name("finished programs".into()).spawn(move || {
        use std::io::Read;
        sys::thread::stand_back();
        let (t, mut b, mut n) = (std::time::Instant::now(), vec![0u8; 4 << 20], 0);
        let Ok(mut f) = std::fs::File::open(&file) else { return };
        while let Ok(k @ 1..) = f.read(&mut b) {
            n += k;
        }
        say!("the finished programs were read through: {} MiB in {} ms", n >> 20, t.elapsed().as_millis());
    });
}
/// What the port's own test runs learned of the game's programs: which of them turned out to have other pictures than they say, which are used and in what ways, with what formats, and how their corners
/// are fetched. All of it decides what is made before the game starts (`prepare`).
const LISTS: [&str; 5] = [
    include_str!("../../../../data/images-put-right.txt"),
    include_str!("../../../../data/programs-in-use.txt"),
    include_str!("../../../../data/formats-in-use.txt"),
    include_str!("../../../../data/fetches.txt"),
    include_str!("../../../../data/pipelines-in-use.txt"),
];
/// (`ISS_LISTS=0`, for tests: without them, to see what is prepared by rule alone and what that leaves for play.)
pub fn lists() -> [&'static str; 5] {
    if std::env::var("ISS_LISTS").is_ok_and(|v| v == "0") { [""; 5] } else { LISTS }
}
/// The port's own small programs for the card, all of them made at once, whatever the settings are: with nothing kept by the driver yet each takes it up to some hundredths of a second, and the
/// first picture between two frames, or the first moment an effect is switched on, would wait for that.
pub fn own_ahead() {
    let g = core().g;
    // (The step into the window first: the first picture there is needs it.)
    bend::draws_ahead();
    let l = [&crisp::CRISP, &shutter::SHUTTER, &size::SCALE];
    l.into_iter().chain(resolve::OWN).chain(gnm::own::ALL).for_each(|p| _ = p.pipeline(g));
    resolve::drawn_ahead();
    let _ = core().room.set(placement::room_for_processor);
    if g.caps.coarse > 0 {
        core().blocks.prepare(core());
    }
}
/// The card finishes what it is at and gets nothing more. For the very end. `answers`: it still does.
pub fn rest(answers: bool) {
    if answers {
        crate::display::deaf();
    }
    if let Some(c) = CORE.get()
        && answers
        && !c.g.last(std::time::Duration::from_secs(2))
    {
        say!("the card didn't come to rest before the end");
    }
    // (What is being compiled at this moment is no sign of a driver that crashes.)
    CORE.get().into_iter().for_each(|c| c.g.ended());
}
/// Before the end: the card comes to rest, and what was made for it is kept for the next start, where the driver doesn't.
pub fn stop() {
    watching::finish();
    keep();
    rest(true);
}
fn keep() {
    let (Some(c), Some(f)) = (CORE.get(), CACHE.get()) else { return };
    if let Some([taken, compiled, unkept]) = c.g.binaries() {
        let [read, unpacked, given, made] = c.g.binaries_times();
        say!("pipelines: {taken} out of the store ({read} ms reading, {unpacked} unpacking, {given} handing over, {made} the driver's; all threads together), {compiled} compiled and kept there, {unkept} compiled and not kept; {} programs translated", c.programs.translated.load(std::sync::atomic::Ordering::Relaxed));
        return;
    }
    if !crate::prepare::driver_keeps() && !c.programs.end(std::time::Duration::from_secs(3)) {
        return say!("something is still being compiled: what was made for the card isn't kept");
    }
    if crate::prepare::driver_keeps() {
        let _ = std::fs::remove_file(f);
    } else if let Err(e) = std::fs::write(f, c.g.cache_data()) {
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
