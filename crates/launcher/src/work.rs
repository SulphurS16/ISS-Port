//! What takes its time, on threads of its own: the game's files read, the PC looked at, the game prepared and played, updates. What comes of it goes to the window's thread,
//! which is woken for it.
//!
//! (After the owner's Bloodborne, SOTC and First Light ports, `crates/launcher/src/work.rs`.)

use crate::update::{self, Offer};
use config::exit;
use config::game::{self, Part};
use config::paths::Paths;
use config::trials::Trials;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

/// What a folder was picked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum For {
    Game,
    Saves,
    Import,
}

#[derive(Debug)]
pub enum Told {
    Picked(For, Option<PathBuf>),
    /// The game's folder was looked at, or read whole. (None: that was ended before it was through.)
    Checked { dir: PathBuf, parts: Option<Vec<Part>>, whole: bool },
    /// How far that is, 0 to 1.
    Checking(f32),
    /// The game's program looked at this PC: settings that suit it, and what the card is called. (What the card can do it wrote down: `config::device`.)
    Measured(Result<(Vec<(String, String)>, String), String>),
    /// Whether the graphics card is prepared, or with which code the game's program ended instead of saying so.
    There(Result<bool, u32>),
    /// So much of what the graphics driver has to make for play is there (0 to 1); all of that; and: it has ended, with this code.
    Preparing(f32),
    Ready,
    Prepared(u32),
    /// The game has ended, with this code.
    Ended(u32),
    Release(Result<Option<Offer>, String>),
    /// The owner's launcher for all of their ports is out.
    Reshelve,
    /// How far the download is.
    Far(f32),
    Fetched(Offer, Result<Vec<String>, String>),
    Installed(Result<(), String>),
    /// NVIDIA's file for DLSS: how far it is, then how it went.
    DlssFar(f32),
    Dlss(Result<(), String>),
}

#[derive(Clone)]
pub struct Tell {
    to: Sender<Told>,
    wake: Arc<dyn Fn() + Send + Sync>,
}
impl Tell {
    pub fn tell(&self, t: Told) {
        let _ = self.to.send(t);
        (self.wake)();
    }
}

pub struct Work {
    pub tell: Tell,
    from: Receiver<Told>,
    /// The files needn't be read any further.
    stop: Arc<AtomicBool>,
    /// The game's program while it prepares, and whether it ends by itself once its standard input is closed.
    prepares: Arc<Mutex<Option<Child>>>,
    /// Where what can be made again lies, and with it the notes about steps that may end the game (`config::trials`).
    pub made: PathBuf,
    listens: Arc<AtomicBool>,
    /// Nobody sits in front of it: the game is only started where it is told to stay out of the way (`ISS_LAUNCHER_ARGS` with `--test`).
    pub test: bool,
}

/// The game's program, in its own folder and without a console window.
fn start(program: &Path) -> Command {
    let mut c = Command::new(program);
    c.current_dir(program.parent().unwrap_or(Path::new("."))).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    sys::quiet(&mut c);
    c
}

/// What the game's program answers to a question. Where the graphics driver ended it, as it may when the card is opened for DLSS, it is asked once more: it goes around that then (`config::trials`).
fn asked(c: &mut Command) -> std::io::Result<Output> {
    let o = c.output()?;
    let known = o.status.code().is_some_and(|c| (0..=exit::OTHER_PROGRAM as i32).contains(&c));
    if known { Ok(o) } else { c.output() }
}

impl Work {
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Work {
        let (to, from) = channel();
        Work { tell: Tell { to, wake }, from, stop: Arc::default(), prepares: Arc::default(), listens: Arc::default(), made: PathBuf::new(), test: false }
    }
    pub fn next(&self) -> Option<Told> {
        self.from.try_recv().ok()
    }
    /// For tests: waits for it.
    pub fn wait(&self, ms: u64) -> Option<Told> {
        self.from.recv_timeout(Duration::from_millis(ms)).ok()
    }
    fn on(&self, f: impl FnOnce(&Tell) + Send + 'static) {
        let tell = self.tell.clone();
        std::thread::spawn(move || f(&tell));
    }

    /// Looks at the game's folder; `whole`: reads all of it.
    pub fn check(&self, dir: PathBuf, whole: bool) {
        self.stop.store(false, Relaxed);
        let stop = self.stop.clone();
        self.on(move |t| {
            let last = Mutex::new((t.clone(), -1.0f32));
            let told = |n: u64, of: u64| {
                let part = n as f32 / of.max(1) as f32;
                let mut l = last.lock().unwrap();
                if part - l.1 >= 0.005 {
                    l.1 = part;
                    l.0.tell(Told::Checking(part));
                }
                !stop.load(Relaxed)
            };
            let parts = game::check(&dir, whole.then_some(&told as game::Told));
            t.tell(Told::Checked { dir, parts, whole });
        });
    }
    pub fn stop_checking(&self) {
        self.stop.store(true, Relaxed);
    }
    /// Asks the game's program what this PC is and what suits it (it knows the graphics card; the launcher doesn't). `picture`: how large the picture is to be.
    pub fn measure(&self, program: &Path, picture: Option<[u32; 2]>) {
        let mut c = start(program);
        c.arg("--probe-hardware").args(picture.map(|[w, h]| format!("{w}x{h}"))).stdout(Stdio::piped());
        self.on(move |t| {
            t.tell(Told::Measured(match asked(&mut c) {
                Err(e) => Err(e.to_string()),
                Ok(o) => {
                    let text = String::from_utf8_lossy(&o.stdout).into_owned();
                    let mut l = text.lines().map(str::trim).filter(|l| !l.is_empty());
                    let about = l.next().unwrap_or_default().to_string();
                    let set = l.filter_map(|l| l.split_once(" = ")).map(|(k, v)| (k.into(), v.into())).collect();
                    if o.status.success() { Ok((set, about.split(" (").next().unwrap_or_default().to_string())) } else { Err(about) }
                }
            }))
        });
    }
    /// Asks the game's program whether everything is ready for this graphics card (`iss --prepared`). It makes nothing.
    pub fn is_prepared(&self, program: &Path) {
        let mut c = start(program);
        c.arg("--prepared").stdout(Stdio::piped());
        self.on(move |t| {
            t.tell(Told::There(match asked(&mut c) {
                Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).lines().any(|l| l.trim() == "ready")),
                r => Err(r.ok().and_then(|o| o.status.code()).map_or(exit::CRASH as u32, |c| c as u32)),
            }))
        });
    }
    /// Has the game's program get everything ready for this graphics card (`iss --prepare`), unless it is at it already. With everything there that is over in a moment.
    pub fn prepare(&self, program: &Path) {
        let mut l = self.prepares.lock().unwrap();
        if l.is_some() {
            return;
        }
        let Ok(mut c) = start(program).arg("--prepare").env("ISS_UNTIL_CLOSED", "1").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn() else { return };
        self.listens.store(false, Relaxed);
        let listens = self.listens.clone();
        let out = c.stdout.take();
        *l = Some(c);
        drop(l);
        let held = self.prepares.clone();
        self.on(move |t| {
            use std::io::BufRead;
            for l in out.into_iter().flat_map(|o| std::io::BufReader::new(o).lines()).map_while(Result::ok) {
                if l.trim() == "listens" {
                    listens.store(true, Relaxed);
                } else if l.trim() == "ready" {
                    t.tell(Told::Ready);
                } else if let Some((n, of)) = l.split_once(' ').and_then(|(n, of)| Some((n.parse::<f32>().ok()?, of.trim().parse::<f32>().ok()?))) {
                    t.tell(Told::Preparing(n / of.max(1.0)));
                }
            }
            // (Nobody there any more: it was ended for the game to begin, and nothing is told.)
            if let Some(mut c) = held.lock().unwrap().take() {
                t.tell(Told::Prepared(c.wait().ok().and_then(|s| s.code()).map_or(exit::CRASH as u32, |c| c as u32)));
            }
        });
    }
    /// Ends that, if it goes on: what it has made by then is kept. (In order, by closing its standard input, where it says that it listens: what the graphics driver is at just then would count as
    /// something it crashed in. After the owner's First Light port. Without a launcher it ends the same way.)
    pub fn leave_it(&self) {
        if let Some(mut c) = self.prepares.lock().unwrap().take() {
            drop(c.stdin.take());
            for _ in 0..if self.listens.load(Relaxed) { 500 } else { 0 } {
                if !matches!(c.try_wait(), Ok(None)) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            let _ = c.kill();
            let _ = c.wait();
            // (What it was at just then isn't what ended it.)
            Trials::at(&self.made).stopped();
        }
    }
    /// Starts the game; `Ended` comes when it has. How it ended goes into its log.
    pub fn play(&self, program: &Path, safe: bool, paths: &Paths) -> Result<(), String> {
        self.leave_it();
        // (For tests: to keep its window behind the others, silent, and for how long.)
        let more: Vec<String> = std::env::var("ISS_LAUNCHER_ARGS").unwrap_or_default().split_whitespace().map(str::to_string).collect();
        if self.test && !more.iter().any(|a| a == "--test") {
            self.tell.tell(Told::Ended(exit::FINE as u32));
            return Ok(());
        }
        let (from, paths) = (SystemTime::now(), paths.clone());
        let mut c = start(program).arg("--launcher").args(safe.then_some("--safe-mode")).args(more).spawn().map_err(|e| e.to_string())?;
        sys::let_in_front(c.id());
        self.on(move |t| {
            let code = c.wait().ok().and_then(|s| s.code()).map_or(exit::CRASH as u32, |c| c as u32);
            t.tell(Told::Ended(code));
            let since = |p: &PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|m| m >= from);
            if let Some(log) = paths.last_log().filter(since) {
                crate::ended::note(&log, c.id(), code);
            }
        });
        Ok(())
    }

    /// The game runs already: `Ended` comes when it has.
    pub fn watch(&self, user: PathBuf) {
        self.on(move |t| {
            while config::paths::last_run(&user).0 {
                std::thread::sleep(Duration::from_millis(500));
            }
            t.tell(Told::Ended(exit::FINE as u32));
        });
    }

    pub fn release(&self) {
        self.on(|t| t.tell(Told::Release(update::check())));
    }
    /// Asks whether the owner's launcher for all of their ports is out. Nothing is told as long as it isn't.
    pub fn reshelve(&self) {
        self.on(|t| {
            if update::reshelve() {
                t.tell(Told::Reshelve);
            }
        });
    }
    pub fn fetch(&self, root: &Path, o: &Offer) {
        let (root, o) = (root.to_path_buf(), o.clone());
        self.on(move |t| {
            let r = update::fetch(&root, &o, |f| t.tell(Told::Far(f)));
            t.tell(Told::Fetched(o, r));
        });
    }
    pub fn dlss(&self, folder: PathBuf) {
        self.on(move |t| {
            let r = crate::dlss::fetch(&folder, |f| t.tell(Told::DlssFar(f)));
            t.tell(Told::Dlss(r));
        });
    }
    pub fn install(&self, root: &Path, names: Vec<String>, o: &Offer) {
        let (root, o) = (root.to_path_buf(), o.clone());
        self.on(move |t| t.tell(Told::Installed(update::install(&root, &names, &o))));
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        self.leave_it();
    }
}
