//! The first start: settings that suit the device.
//!
//! What the graphics card, the processor and the memory are is known, not how quick they are; so this is a careful guess by their sizes, written into the
//! settings' file like anything the player chooses, and theirs to change. (After the owner's SOTC port, `crates/config/src/auto.rs`, which goes by the same
//! steps.)

/// What there is to go by.
#[derive(Clone, Debug)]
pub struct Device {
    pub card: String,
    /// A card of its own, not part of the processor.
    pub discrete: bool,
    /// Its memory and the PC's, in MiB (0: not known).
    pub video: u64,
    pub memory: u64,
    pub threads: usize,
    /// The picture's size.
    pub picture: [u32; 2],
    /// Which of the upscalers can run here, the best first.
    pub upscaler: Option<&'static str>,
}

/// 0: graphics in the processor, or a small PC; 1: an old or small card; 2: one in the middle; 3: a large one.
fn size_of(d: &Device) -> usize {
    let card = match d.video {
        _ if !d.discrete => 0,
        0..3500 => 1,
        3500..7500 => 2,
        _ => 3,
    };
    let processor = match d.threads {
        0..6 => 1,
        6..12 => 2,
        _ => 3,
    };
    let memory = if d.memory != 0 && d.memory < 11_000 { 1 } else { 3 };
    card.min(processor).min(memory)
}

/// The settings that aren't to be as they come.
pub fn choose(d: &Device) -> Vec<(&'static str, String)> {
    let n = size_of(d);
    let quality = &crate::list::QUALITY;
    let as_it_comes = &quality[1].1;
    let mut l: Vec<(&str, String)> = quality[[0, 1, 1, 2][n]].1.iter().filter(|x| !as_it_comes.contains(x)).map(|(k, v)| (*k, v.to_string())).collect();
    // (With less than about 5 GB the textures as on the PS4 would push other things out of the card's memory; graphics in the processor share the PC's.)
    if if d.discrete { d.video < 5000 } else { d.memory != 0 && d.memory < 11_000 } {
        l.push(("graphics.texture_detail", "reduced".into()));
    }
    // As many points as the scene may have: a card of 16 GB and more is taken to be quick enough for 4K.
    let most: u64 = [1_100_000, 2_100_000, 3_700_000, if d.video >= 15_000 { 8_300_000 } else { 4_000_000 }][n];
    let points = d.picture[0] as u64 * d.picture[1] as u64;
    if points > most {
        let fits = |quality: &str| points as f64 * crate::list::ratio(quality).powi(2) <= most as f64 * 1.02;
        let quality = ["quality", "balanced", "performance", "ultra_performance"].into_iter().find(|q| fits(q)).unwrap_or("ultra_performance");
        match d.upscaler {
            Some(u) => l.extend([("graphics.upscaling", u.to_string()), ("graphics.upscaling_quality", quality.to_string())]),
            None => l.push(("graphics.render_scale", ((crate::list::ratio(quality) * 10.0).round() as i32 * 10).max(50).to_string())),
        }
    }
    l
}
/// The same in a line for the log.
pub fn said(d: &Device) -> String {
    let kind = ["graphics in the processor, or a small PC", "a small card", "a card in the middle", "a large card"][size_of(d)];
    format!("{} ({}, {} MB), {} threads, {} MB of memory: {kind}", d.card, if d.discrete { "a card of its own" } else { "part of the processor" }, d.video, d.threads, d.memory)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn device(discrete: bool, video: u64, threads: usize, memory: u64, picture: [u32; 2]) -> Device {
        Device { card: "a card".into(), discrete, video, memory, threads, picture, upscaler: Some("fsr") }
    }
    #[test]
    fn what_suits_the_owners_pcs_and_small_ones() {
        let of = |d: &Device, k: &str| choose(d).into_iter().find(|x| x.0 == k).map(|x| x.1);
        // 24 GB, 24 threads, 32 GB: everything at the screen's own size, 4K too.
        for picture in [[2560, 1440], [3840, 2160]] {
            let d = device(true, 24_564, 24, 32_768, picture);
            assert_eq!([of(&d, "graphics.upscaling"), of(&d, "graphics.shadows")], [None, Some("high".into())]);
        }
        // 8 GB: 1440p as it is, 4K from two thirds.
        assert_eq!(of(&device(true, 8192, 12, 16_384, [2560, 1440]), "graphics.upscaling"), None);
        assert_eq!(of(&device(true, 8192, 12, 16_384, [3840, 2160]), "graphics.upscaling_quality"), Some("quality".into()));
        // Graphics in the processor (a Steam Deck's screen fits; a 1080p one from a half or so).
        assert_eq!(of(&device(false, 4096, 8, 16_384, [1280, 800]), "graphics.upscaling"), None);
        let d = device(false, 2048, 8, 16_384, [1920, 1080]);
        assert_eq!([of(&d, "graphics.upscaling"), of(&d, "graphics.upscaling_quality")], [Some("fsr".into()), Some("quality".into())]);
        assert_eq!(of(&Device { upscaler: None, ..d }, "graphics.render_scale"), Some("70".into()));
        // The weakest part decides.
        assert_eq!(size_of(&device(true, 24_564, 4, 32_768, [1920, 1080])), 1);
        assert_eq!(size_of(&device(true, 24_564, 24, 8192, [1920, 1080])), 1);
    }
    #[test]
    fn everything_chosen_can_be() {
        for d in [device(false, 2048, 4, 8192, [3840, 2160]), device(true, 3000, 8, 16_384, [2560, 1440]), device(true, 12_000, 16, 32_768, [3840, 2160])] {
            for (k, v) in choose(&d) {
                let s = crate::list::all().iter().find(|s| s.key == k).unwrap();
                assert_eq!(settings::fit(s, &v), Ok(v.clone()), "{k}");
            }
        }
    }
}
