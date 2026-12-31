//! The first start: what suits the device (`config::first`) goes by what is asked for here. (From the owner's First Light port, `crates/ifl/src/first.rs`.)

use config::device::Can;
pub use config::first::{Device, choose, said};
use gnm::gpu::Caps;
use upscale::{Lack, Method, available, lack};

/// A device, by what its graphics card says of itself, for a picture of this size.
pub fn of(c: &Caps, picture: [u32; 2]) -> Device {
    let upscaler = ["dlss", "fsr", "xess"].into_iter().find(|m| able(c).can(m));
    Device { card: c.name.clone(), discrete: c.discrete, video: c.video_memory >> 20, memory: sys::memory::installed() >> 20, threads: std::thread::available_parallelism().map_or(4, |n| n.get()), picture, upscaler }
}
/// What the card of this device can do, asked for once.
fn able(c: &Caps) -> &'static Can {
    static CAN: std::sync::OnceLock<Can> = std::sync::OnceLock::new();
    CAN.get_or_init(|| {
        // (One the device couldn't be made with this time stands in the lists all the same: `resolve::left_out`.)
        let left = |m| lack(m) == Some(Lack::Start);
        let is = |m| available(m).is_ok() || left(m);
        // (NVIDIA's own file for DLSS isn't part of the download.)
        let dlss = is(Method::Dlss) && upscale::has_dlss_file();
        Can { dlss, dlss_file: !dlss && (lack(Method::Dlss) == Some(Lack::File) || left(Method::Dlss)), fsr: is(Method::Fsr), xess: is(Method::Xess), rays: c.rays, reflex: c.reflex, anti_lag: c.anti_lag }
    })
}
/// The launcher doesn't open the card: what it can do is written down for it.
pub fn write_down(c: &Caps, made: &std::path::Path) {
    let (f, t) = (made.join(config::device::FILE), able(c).text());
    if std::fs::read_to_string(&f).is_ok_and(|was| was == t) {
        // (As young as this program at least: where another version could say more the launcher asks again.)
        let _ = std::fs::File::options().write(true).open(&f).and_then(|f| f.set_modified(std::time::SystemTime::now()));
        return;
    }
    if let Err(e) = std::fs::create_dir_all(made).and_then(|()| std::fs::write(&f, t)) {
        crate::say!("what this PC can do isn't written down for the launcher: {e}");
    }
}
