//! What takes its time, on threads of its own: the game's files read, the PC measured, the game played. The answers come back as `Told`.
//!
//! (After the owner's SOTC port, `crates/launcher/src/work.rs`.)

use config::exit;
use config::game::{self, Part};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};

pub enum Told {
    /// The game's folder was looked at, or read whole. (No parts: that was ended before it was through.)
    Checked { dir: PathBuf, parts: Option<Vec<Part>>, whole: bool },
    SoFar(f32),
    /// What suits this PC: settings, and a line about it. Else why there is no answer.
    Measured(Result<(Vec<(String, String)>, String), String>),
    /// The game's program ended, with this code.
    Ended(u32),
    /// The player chose a folder, or none.
    Folder(Option<PathBuf>),
    /// So much of what the graphics driver has to make is there (0 to 1).
    Preparing(f32),
    /// All of it, or as much as there will be: it ended with this code.
    Prepared(u32),
}

pub struct Work {
    pub to: Sender<Told>,
    from: Receiver<Told>,
    stop: Arc<AtomicBool>,
    /// The game's program while it prepares.
    prepares: Arc<Mutex<Option<Child>>>,
    /// Wakes whoever waits for the answers.
    pub wake: Arc<dyn Fn() + Send + Sync>,
    /// Nobody sits in front of it: the game is only started where it is told to stay out of the way (`ISS_LAUNCHER_ARGS` with `--test`).
    pub test: bool,
}

/// The game's program, without a console window where the system would open one.
fn program(path: &Path) -> Command {
    let mut c = Command::new(path);
    if let Some(d) = path.parent() {
        c.current_dir(d);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c
}

impl Work {
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Work {
        let (to, from) = channel();
        Work { to, from, stop: Arc::default(), prepares: Arc::default(), wake, test: false }
    }
    pub fn next(&self) -> Option<Told> {
        self.from.try_recv().ok()
    }
    /// Waits for an answer (a test without a window).
    pub fn wait(&self, ms: u64) -> Option<Told> {
        self.from.recv_timeout(std::time::Duration::from_millis(ms)).ok()
    }
    fn run(&self, f: impl FnOnce(&(dyn Fn(Told) + Sync)) + Send + 'static) {
        let (to, wake) = (std::sync::Mutex::new(self.to.clone()), self.wake.clone());
        std::thread::spawn(move || {
            f(&|t| {
                let _ = to.lock().unwrap().send(t);
                wake();
            })
        });
    }
    pub fn stop(&self) {
        self.stop.store(true, Relaxed);
    }
    /// Looks at the game's folder; `whole`: reads all of it.
    pub fn check(&self, dir: PathBuf, whole: bool) {
        self.stop.store(false, Relaxed);
        let stop = self.stop.clone();
        self.run(move |tell| {
            let last = std::sync::Mutex::new(-1.0f32);
            let told = |n: u64, of: u64| {
                let part = n as f32 / of.max(1) as f32;
                let mut l = last.lock().unwrap();
                if part - *l >= 0.002 {
                    *l = part;
                    tell(Told::SoFar(part));
                }
                !stop.load(Relaxed)
            };
            let parts = game::check(&dir, whole.then_some(&told as game::Told));
            tell(Told::Checked { dir, parts, whole });
        });
    }
    /// Asks the game's program what suits this PC (it knows the graphics card; the launcher doesn't).
    pub fn measure(&self, iss: PathBuf, screen: Option<[u32; 2]>) {
        self.run(move |tell| {
            let mut c = program(&iss);
            c.arg("--probe-hardware");
            if let Some([w, h]) = screen {
                c.arg(format!("{w}x{h}"));
            }
            let r = c.stdin(Stdio::null()).stderr(Stdio::null()).output();
            tell(Told::Measured(match r {
                Err(e) => Err(format!("{}: {e}", iss.file_name().unwrap_or_default().to_string_lossy())),
                Ok(o) => {
                    let text = String::from_utf8_lossy(&o.stdout).into_owned();
                    let mut l = text.lines().map(str::trim).filter(|l| !l.is_empty());
                    let about = l.next().unwrap_or_default().to_string();
                    let set = l.filter_map(|l| l.split_once(" = ")).map(|(k, v)| (k.into(), v.into())).collect();
                    if o.status.success() { Ok((set, about)) } else { Err(about) }
                }
            }));
        });
    }
    /// Has the game's program get everything ready for this graphics card (`iss --prepare`), unless it is at it already. With everything there that is over in a moment.
    pub fn prepare(&self, iss: PathBuf) {
        let mut l = self.prepares.lock().unwrap();
        if l.is_some() {
            return;
        }
        let Ok(mut c) = program(&iss).arg("--prepare").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return };
        let out = c.stdout.take();
        *l = Some(c);
        drop(l);
        let held = self.prepares.clone();
        self.run(move |tell| {
            use std::io::BufRead;
            for l in out.into_iter().flat_map(|o| std::io::BufReader::new(o).lines()).map_while(Result::ok) {
                if let Some((n, of)) = l.split_once(' ').and_then(|(n, of)| Some((n.parse::<f32>().ok()?, of.trim().parse::<f32>().ok()?))) {
                    tell(Told::Preparing(n / of.max(1.0)));
                }
            }
            // (Nobody there any more: it was ended for the game to begin, and nothing is told.)
            if let Some(mut c) = held.lock().unwrap().take() {
                tell(Told::Prepared(c.wait().ok().and_then(|s| s.code()).map_or(exit::CRASH as u32, |c| c as u32)));
            }
        });
    }
    /// Ends that, if it goes on: what it has made by then is kept.
    pub fn leave_it(&self) {
        if let Some(mut c) = self.prepares.lock().unwrap().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
    /// Plays; `Ended` when it is over.
    pub fn play(&self, iss: PathBuf, safe: bool) {
        self.leave_it();
        // (For tests: to keep its window behind the others, silent, and for how long.)
        let more: Vec<String> = std::env::var("ISS_LAUNCHER_ARGS").unwrap_or_default().split_whitespace().map(str::to_string).collect();
        if self.test && !more.iter().any(|a| a == "--test") {
            let _ = self.to.send(Told::Ended(exit::FINE as u32));
            return (self.wake)();
        }
        self.run(move |tell| {
            let mut c = program(&iss);
            c.arg("--launcher").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
            if safe {
                c.arg("--safe-mode");
            }
            c.args(&more);
            tell(Told::Ended(match c.status() {
                Ok(s) => s.code().map_or(exit::CRASH as u32, |c| c as u32),
                Err(_) => NOT_THERE,
            }));
        });
    }
}

/// The game's program isn't where it belongs.
pub const NOT_THERE: u32 = 0xFFFF;

impl Drop for Work {
    fn drop(&mut self) {
        self.leave_it();
    }
}
