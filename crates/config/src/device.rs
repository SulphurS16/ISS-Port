//! What the graphics card of this device can do, as the game's program finds it: written down for the launcher, which doesn't open the card itself.
//!
//! (From the owner's First Light port, `crates/config/src/device.rs`.)

/// The file's name, in the port's folder for what it made (`paths::Paths::made`).
pub const FILE: &str = "this-pc.txt";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Can {
    pub dlss: bool,
    /// It could do DLSS, but NVIDIA's own file for that isn't there.
    pub dlss_file: bool,
    pub fsr: bool,
    pub xess: bool,
    /// Rays for shadows and corners.
    pub rays: bool,
    /// Its driver says when a frame is to begin: NVIDIA's Reflex, AMD's Anti-Lag 2.
    pub reflex: bool,
    pub anti_lag: bool,
}
impl Can {
    /// By a setting's value (`dlss`, `fsr`, `xess`, `reflex`, `boost`, `antilag`), or `rays`.
    pub fn can(&self, what: &str) -> bool {
        match what {
            "dlss" => self.dlss,
            "fsr" => self.fsr,
            "xess" => self.xess,
            "rays" => self.rays,
            "reflex" | "boost" => self.reflex,
            "antilag" => self.anti_lag,
            _ => true,
        }
    }
    pub fn text(&self) -> String {
        let on = |b: bool| if b { "on" } else { "off" };
        let l = [("dlss", if self.dlss_file { "file" } else { on(self.dlss) }), ("fsr", on(self.fsr)), ("xess", on(self.xess)), ("rays", on(self.rays)), ("reflex", on(self.reflex)), ("antilag", on(self.anti_lag))];
        std::iter::once("# What the game found on this PC, for the launcher.\n".to_string()).chain(l.iter().map(|(k, v)| format!("{k} = {v}\n"))).collect()
    }
    pub fn read(text: &str) -> Can {
        let of = |k: &str| text.lines().filter_map(|l| l.split_once('=')).find(|x| x.0.trim() == k).map_or("", |x| x.1.trim());
        let on = |k: &str| of(k) == "on";
        Can { dlss: on("dlss"), dlss_file: of("dlss") == "file", fsr: on("fsr"), xess: on("xess"), rays: on("rays"), reflex: on("reflex"), anti_lag: on("antilag") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn it_is_read_as_it_was_written() {
        for c in [Can::default(), Can { dlss: true, fsr: true, rays: true, reflex: true, ..Can::default() }, Can { dlss_file: true, xess: true, anti_lag: true, ..Can::default() }] {
            assert_eq!(Can::read(&c.text()), c);
        }
        assert!(!Can::read("").can("dlss") && Can::default().can("anything else"));
    }
}
