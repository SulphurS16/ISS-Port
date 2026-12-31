//! Steps into other makers' parts that may end the game: the graphics device made with what NVIDIA's driver wants for DLSS. A note lies with the prepared shaders while such a step runs, so the next
//! start knows what the last one ended in and goes around it. The game writes them (`upscaler`); the launcher, which sees how the game ended, takes back those that aren't the driver's fault, says that
//! DLSS didn't start and lets the player try it again. (From the owner's First Light port, `crates/config/src/trials.rs`, of 2026-12-31, there after their ports of Demon's Souls, 0.3.1, and Shadow of the Colossus,
//! 510de63. One end in it is enough here, for the launcher's own look at the graphics card comes before any start the player sees.)

use std::path::{Path, PathBuf};
use std::time::Duration;

/// The name the notes about NVIDIA's have.
pub const DLSS: &str = "dlss";
/// A step that takes longer hangs: whoever ends the program then has a reason to.
const HANGS: Duration = Duration::from_secs(20);
/// So does a shader (the largest take a driver a minute, and a slow processor a few).
const SHADER_HANGS: Duration = Duration::from_secs(600);
/// What the driver compiles just now (`gpu`'s `guard`, in the folder of the prepared shaders): what a program that crashed left there is suspected, and left out after a second time.
const COMPILED_NOW: &str = "pipelines.now";
/// What the notes' names begin with.
const NOTE: &str = "upscaler-";

/// The folder of the prepared shaders.
pub struct Trials(PathBuf);

impl Trials {
    /// `made`: where what can be made again lies (`Paths::made`).
    pub fn at(made: &Path) -> Trials {
        Trials(made.join("programs"))
    }
    fn place(&self, what: &str, who: &str) -> PathBuf {
        self.0.join(format!("{NOTE}{what}-{who}.txt"))
    }

    /// `step` of `who` begins.
    pub fn begin(&self, who: &str, step: &str) {
        let _ = std::fs::create_dir_all(&self.0);
        let _ = std::fs::write(self.place("trial", who), format!("{} {step}\n", std::process::id()));
    }
    /// It is over, one way or the other.
    pub fn over(&self, who: &str) {
        let _ = std::fs::remove_file(self.place("trial", who));
    }

    /// The step of `who` a start ended in, as long as it is `now` as it was then (the driver, the port). `runs`: whether a program with that number does: one that is at it at this moment, as the launcher's look
    /// at the card, hasn't ended in it, unless it hangs.
    pub fn ended(&self, who: &str, now: &str, runs: impl Fn(u32) -> bool) -> Option<String> {
        let (mark, end) = (self.place("trial", who), self.place("ended", who));
        if let Ok(t) = std::fs::read_to_string(&mark) {
            let (pid, step) = t.trim().split_once(' ').unwrap_or(("", ""));
            if hangs(&mark, HANGS) || !pid.parse().is_ok_and(runs) {
                let _ = std::fs::write(&end, format!("{now}\n{step}\n"));
                let _ = std::fs::remove_file(&mark);
            }
        }
        let t = std::fs::read_to_string(end).unwrap_or_default();
        let mut l = t.lines();
        (l.next() == Some(now)).then(|| l.next().unwrap_or_default().to_string())
    }

    /// Why it can't be had since the last start (None: nothing speaks against it), for whoever asks later.
    pub fn lacks(&self, who: &str, why: Option<&str>) {
        let p = self.place("lacks", who);
        let _ = match why {
            Some(w) => std::fs::create_dir_all(&self.0).and_then(|()| std::fs::write(p, format!("{w}\n"))),
            None => std::fs::remove_file(p),
        };
    }
    /// Whether it couldn't be had at the last start.
    pub fn lacked(&self, who: &str) -> bool {
        self.place("lacks", who).is_file()
    }

    /// The player chose it again: the next start tries it as if nothing had been.
    pub fn again(&self, who: &str) {
        for what in ["trial", "ended", "lacks"] {
            let _ = std::fs::remove_file(self.place(what, who));
        }
    }

    /// The program was ended from outside, by the player, the launcher or the system's end: a step under way wasn't what ended it, unless it hung, and neither was a shader.
    pub fn stopped(&self) {
        for e in std::fs::read_dir(&self.0).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let shader = name == COMPILED_NOW;
            if (shader || name.starts_with(&format!("{NOTE}trial-"))) && !hangs(&e.path(), if shader { SHADER_HANGS } else { HANGS }) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// Whether a note was written so long ago.
fn hangs(note: &Path, most: Duration) -> bool {
    std::fs::metadata(note).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|t| t > most)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(name: &str) -> Trials {
        let d = std::env::temp_dir().join(format!("iss-trials-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("programs")).unwrap();
        Trials::at(&d)
    }
    fn gone(t: &Trials) {
        std::fs::remove_dir_all(t.0.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_start_that_ended_in_it_is_known_until_it_is_chosen_again() {
        let t = at("known");
        assert_eq!(t.ended(DLSS, "a", |_| false), None);
        t.begin(DLSS, "the device");
        // (Another program is at it just now.)
        assert_eq!(t.ended(DLSS, "a", |p| p == std::process::id()), None);
        assert_eq!(t.ended(DLSS, "a", |_| false).as_deref(), Some("the device"));
        // (Known at every start after that, but with another driver or port it is tried anew.)
        assert_eq!((t.ended(DLSS, "a", |_| false).as_deref(), t.ended(DLSS, "b", |_| false), t.ended("xess", "a", |_| false)), (Some("the device"), None, None));
        t.lacks(DLSS, Some("the last start ended in it"));
        assert!(t.lacked(DLSS) && !t.lacked("xess"));
        t.again(DLSS);
        assert!(t.ended(DLSS, "a", |_| false).is_none() && !t.lacked(DLSS));
        // (Over is over.)
        t.begin(DLSS, "the device");
        t.over(DLSS);
        assert_eq!(t.ended(DLSS, "a", |_| false), None);
        gone(&t);
    }

    #[test]
    fn a_program_ended_from_outside_is_no_crash_unless_it_hung() {
        let t = at("stopped");
        t.begin(DLSS, "the device");
        std::fs::write(t.0.join(COMPILED_NOW), [1; 8]).unwrap();
        std::fs::write(t.0.join("pipelines.crashed"), "x").unwrap();
        t.stopped();
        assert_eq!(t.ended(DLSS, "a", |_| false), None);
        assert!(!t.0.join(COMPILED_NOW).exists() && t.0.join("pipelines.crashed").exists());
        t.begin(DLSS, "the device");
        std::fs::File::options().write(true).open(t.place("trial", DLSS)).unwrap().set_modified(std::time::SystemTime::now() - 2 * HANGS).unwrap();
        t.stopped();
        // (Nor does one that still runs help it then.)
        assert!(t.ended(DLSS, "a", |_| true).is_some());
        gone(&t);
    }
}
