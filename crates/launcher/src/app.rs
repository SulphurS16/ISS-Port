//! What the launcher knows and does, and its pages: tabs, the page's controls, a line that says what there is to say, and the buttons every page has. Everything it changes
//! is in the files the game reads itself; what the game changes while it runs is read again.
//!
//! (Laid out as the owner's Bloodborne port's `crates/launcher/src/app.rs`, by way of their First Light port's, with this port's settings; what this port does besides, such
//! as preparing the game for the graphics card, is said in the same line.)

use crate::shortcuts::{self, Where};
use crate::ui::{BAD, DIM, Key, TEXT, Ui, id};
use crate::update::{self, Offer};
use crate::work::{For, Told, Work};
use config::device::{self, Can};
use config::game::{self, Part};
use config::list::{self, PAGES};
use config::paths::Paths;
use config::shown;
use config::texts::{fill, say};
use config::{controls, exit, keeping};
use settings::{Kind, Settings};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Where the launcher leads. (The owner's shared launcher, Reshelve, gets a place here once it is out.)
const LINKS: [(&str, &str); 1] = [("Join the Discord", "https://discord.gg/rSr5JhxxtZ")];

const TABS: [&str; 9] = ["Game", "Display", "Graphics", "Image", "Effects", "Controls", "Keys and Buttons", "General", "Saves"];

/// Where a page's controls begin, and how wide they can be.
const LEFT: f32 = 16.0;
const WIDE: f32 = 748.0;
/// The lists beside their names.
const LIST: (f32, f32) = (220.0, 340.0);
const FIRST: f32 = 62.0;

/// The setting beside which a number of the player's own can be written, and how many digits it has.
const LIMIT: &str = "display.frame_limit";
/// The switch for the check for a new version: this file in the player's folder.
pub const NO_CHECK: &str = "no-update-check.txt";

/// What the window has to do for the launcher.
#[derive(Debug, PartialEq)]
pub enum Act {
    Close,
    Hide,
    Show,
    Open(String),
    Pick(For, Option<PathBuf>),
}

/// Why the launcher was opened.
#[derive(Clone, Copy, PartialEq)]
pub enum Opened {
    ByThePlayer,
    /// The game was started past it and wants to be prepared first.
    ToPlay,
    /// The game ended with this code.
    Ended(u32),
}

/// A question over the page.
struct Ask {
    text: String,
    buttons: Vec<&'static str>,
    /// Something to tick beside it.
    tick: Option<(&'static str, bool)>,
    then: Then,
}
#[derive(Clone, Copy, PartialEq)]
enum Then {
    Reset,
    Remove,
    PlayNow,
    Nothing,
    Close,
    Logs,
    Dlss,
}
fn asks(text: String, buttons: &[&'static str], then: Then) -> Option<Ask> {
    Some(Ask { text, buttons: buttons.to_vec(), tick: None, then })
}

enum Release {
    None,
    Offered(Offer),
    Fetching(String, f32),
    Installing,
}

/// What is known of this PC.
#[derive(Default)]
pub struct Here {
    /// The screens' names, what they can be set to, and how the first one is.
    pub names: Vec<String>,
    pub sizes: Vec<[u32; 2]>,
    pub rates: Vec<u32>,
    pub size: Option<[u32; 2]>,
    /// In thousandths of a picture a second.
    pub rate: u32,
    pub sounds: Vec<String>,
    /// What the game found that the card can do.
    pub can: Can,
    /// The languages of the player's copy, once it was looked at.
    pub languages: Vec<String>,
}
impl shown::Here for Here {
    fn sizes(&self) -> Vec<[u32; 2]> {
        self.sizes.clone()
    }
    fn rates(&self) -> Vec<u32> {
        self.rates.clone()
    }
    fn screens(&self) -> Vec<String> {
        self.names.clone()
    }
    fn sounds(&self) -> Vec<String> {
        self.sounds.clone()
    }
    fn own_size(&self) -> Option<[u32; 2]> {
        self.size
    }
    fn can(&self, key: &str, value: &str) -> bool {
        match key {
            "game.language" => value == "auto" || self.languages.is_empty() || self.languages.iter().any(|l| l == value),
            _ => self.can.can(value),
        }
    }
    fn rate(&self) -> u32 {
        self.rate
    }
}

pub struct App {
    /// The programs' folder, this program, and the game's beside it.
    root: PathBuf,
    own: PathBuf,
    program: PathBuf,
    paths: Paths,
    settings: Settings,
    here: Here,
    tab: usize,
    /// Another page is shown: nothing stays open of the last one.
    pub turned: bool,
    /// How the game's files stand. None: they are being looked at.
    parts: Option<Vec<Part>>,
    /// How far reading all of them is, and that they were found whole.
    checking: Option<f32>,
    whole: bool,
    /// The game's program looks at this PC; and what it finds to suit it is to be set.
    measuring: bool,
    suit: bool,
    /// How far the graphics driver's work is that the game needs, since when, and that the game is to start once it is done.
    preparing: Option<f32>,
    since: Instant,
    waits: bool,
    running: bool,
    safe: bool,
    custom_rate: bool,
    status: (String, bool),
    ask: Option<Ask>,
    backups: Vec<saves::Copies>,
    /// Where the last save was imported from.
    imported: String,
    release: Release,
    /// How far NVIDIA's file for DLSS is, while it is fetched.
    dlss: Option<f32>,
    /// The control whose new key or button is waited for (`keys.jump`).
    catching: Option<String>,
    pub work: Work,
    pub acts: Vec<Act>,
}

/// A time as the player's own clock had it.
fn when(t: SystemTime) -> String {
    sys::time::on_the_wall(t).map_or(String::new(), |[y, m, d, h, min]| format!("{y}-{m:02}-{d:02} {h:02}:{min:02}"))
}
/// A button that asks first.
fn dots(name: &str) -> String {
    format!("{}...", say(name))
}
fn percent(part: f32) -> String {
    ((part * 100.0) as u32).to_string()
}

impl App {
    pub fn new(paths: Paths, own: PathBuf, here: Here, opened: Opened, work: Work) -> App {
        let root = own.parent().map(Path::to_path_buf).unwrap_or_default();
        let (settings, wrong) = list::open(&paths.settings());
        crate::words::choose(&settings.get("game.language"));
        let first = settings.first();
        let mut a = App {
            program: update::program(&root, update::GAME),
            root,
            own,
            paths,
            settings,
            here,
            tab: 0,
            turned: false,
            parts: None,
            checking: None,
            whole: false,
            measuring: false,
            suit: first,
            preparing: None,
            since: Instant::now(),
            waits: false,
            running: false,
            safe: false,
            custom_rate: false,
            status: Default::default(),
            ask: None,
            backups: Vec::new(),
            imported: String::new(),
            release: Release::None,
            dlss: None,
            catching: None,
            work,
            acts: Vec::new(),
        };
        if wrong.iter().any(|w| w.contains("can't be read")) {
            a.fail(say("The settings can't be read now."));
        }
        a.look_at_saves();
        a.look_at_game(false);
        a.this_pc();
        match opened {
            Opened::Ended(code) => a.ended(code),
            Opened::ToPlay => a.wait_for_it(),
            Opened::ByThePlayer => {}
        }
        if a.updates() && update::possible(&a.root) {
            a.work.release();
        }
        a
    }

    fn say(&mut self, t: impl Into<String>) {
        self.status = (t.into(), false);
    }
    fn fail(&mut self, t: impl Into<String>) {
        self.status = (t.into(), true);
    }

    // ---- What is on the disk ---------------------------------------------------------------------------------------------------------------------------------

    /// The screens and the devices that play sound, as they are now.
    pub fn devices(&mut self, h: Here) {
        self.here = Here { can: self.here.can, languages: std::mem::take(&mut self.here.languages), ..h };
    }
    /// What the game found on this PC; asked for where it isn't known, or another version of the game would say more, or settings are to be chosen by it.
    fn this_pc(&mut self) {
        let f = self.paths.made.join(device::FILE);
        let when = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        if let Ok(Some(t)) = files::read(&f) {
            self.here.can = Can::read(&t);
        }
        if (self.suit || when(&f) < when(&self.program)) && self.program.is_file() && !self.running && !self.measuring {
            self.measuring = true;
            // (The size chosen for the picture counts, else the screen's.)
            self.work.measure(&self.program, self.settings.size("display.resolution").or(self.here.size));
        }
    }
    /// The settings and saves as their files have them.
    pub fn read_again(&mut self) {
        let (changed, wrong) = self.settings.look();
        if changed.contains(&"game.language") {
            crate::words::choose(&self.settings.get("game.language"));
        }
        if !wrong.is_empty() && self.status.0.is_empty() && wrong.iter().any(|w| w.contains("can't be read")) {
            self.fail(say("The settings can't be read now."));
        }
        self.look_at_saves();
    }
    fn look_at_saves(&mut self) {
        self.backups = saves::copies(&self.paths.user.join(keeping::BACKUPS));
    }
    fn game(&self) -> PathBuf {
        PathBuf::from(self.settings.get("game.folder"))
    }
    fn saves(&self) -> PathBuf {
        keeping::folder(&self.paths.user, &self.settings.get("saves.folder"))
    }
    fn look_at_game(&mut self, whole: bool) {
        self.whole = false;
        self.checking = whole.then_some(0.0);
        if !whole {
            self.parts = None;
        }
        self.work.check(self.game(), whole);
    }
    fn ready(&self) -> bool {
        self.parts.as_ref().is_some_and(|l| game::state(l) != game::State::Wrong)
    }
    /// The game's files are right, and nobody else needs the graphics card: its driver gets to work while the player looks round.
    fn prepare(&mut self) {
        if self.preparing.is_none() && self.ready() && !self.measuring && !self.running && self.program.is_file() {
            (self.preparing, self.since) = (Some(0.0), Instant::now());
            self.work.prepare(&self.program);
        }
    }
    /// How far that is, if it takes its time. (With everything there it is over at once.)
    fn prepared(&self) -> Option<f32> {
        self.preparing.filter(|p| *p < 1.0 && (self.waits || self.since.elapsed() > Duration::from_millis(2500)))
    }
    /// Sets a setting and writes the file.
    fn set(&mut self, key: &str, value: &str) {
        match self.settings.set(key, value) {
            Ok(_) if key == "game.language" => {
                crate::words::choose(&self.settings.get(key));
                // (What was said of the game's files was said in the language before.)
                self.look_at_game(false);
            }
            Ok(_) => {}
            Err(e) if e.contains("couldn't be read") => self.fail(say("The settings can't be read now.")),
            Err(e) => self.fail(fill("The settings can't be written. {}", &[&e])),
        }
    }
    /// The launcher's own switch: the check for a new version.
    fn updates(&self) -> bool {
        !self.paths.user.join(NO_CHECK).is_file()
    }
    /// A build in its project: nothing of it is replaced or removed.
    fn package(&self) -> bool {
        self.root.join(update::LIST).is_file()
    }

    // ---- What comes from outside -----------------------------------------------------------------------------------------------------------------------------

    /// An earlier copy's things were taken over.
    pub fn taken(&mut self, t: &config::carry::Taken) {
        match &t.wrong {
            None => self.say(fill("Settings and saves came along from {}.", &[&t.from.display().to_string()])),
            Some(e) => self.fail(fill("Not all settings and saves came along. {}", &[e])),
        }
    }
    pub fn told(&mut self, t: Told) {
        match t {
            Told::Picked(_, None) => {}
            Told::Picked(For::Game, Some(p)) => {
                self.set("game.folder", &p.to_string_lossy());
                self.work.stop_checking();
                self.look_at_game(false);
            }
            Told::Picked(For::Saves, Some(p)) => self.set("saves.folder", &p.to_string_lossy()),
            Told::Picked(For::Import, Some(p)) => self.import(&p),
            // (Of a folder that isn't the chosen one any more.)
            Told::Checked { dir, .. } if dir != self.game() => {}
            Told::Checked { parts: None, .. } => self.checking = None,
            Told::Checked { parts: Some(l), whole, .. } => {
                self.checking = None;
                self.whole = whole && game::state(&l) != game::State::Wrong;
                self.here.languages = game::languages(&self.game());
                self.parts = Some(l);
                self.prepare();
            }
            Told::Checking(f) => self.checking = self.checking.map(|_| f),
            Told::Measured(r) => {
                self.measuring = false;
                self.this_pc_is_known(r);
                self.prepare();
            }
            Told::Preparing(f) => {
                self.preparing = self.preparing.map(|_| f);
                // (All that play is known to use is there. The rest goes on for as long as the launcher is open and nobody plays.)
                if f >= 1.0 && std::mem::take(&mut self.waits) {
                    self.play();
                }
            }
            Told::Prepared(code) => {
                // (However it went: what is missing is made while playing. But a card that can't do it is better known now than at Play.)
                self.preparing = Some(1.0);
                let waits = std::mem::take(&mut self.waits);
                match exit::said(code) {
                    Some(t) if code == exit::GRAPHICS as u32 => self.fail(say(t)),
                    _ if waits => self.play(),
                    _ => {}
                }
            }
            Told::Ended(code) => self.ended(code),
            Told::Release(Ok(Some(o))) => {
                if !matches!(self.release, Release::Fetching(..) | Release::Installing) {
                    self.release = Release::Offered(o);
                }
            }
            Told::Release(_) => {}
            Told::Far(f) => {
                if let Release::Fetching(_, far) = &mut self.release {
                    *far = f;
                }
            }
            Told::Fetched(o, Ok(names)) if !self.running => {
                self.release = Release::Installing;
                self.work.install(&self.root, names, &o);
            }
            Told::Fetched(o, r) => {
                self.release = Release::Offered(o);
                self.fail(r.err().unwrap_or_else(|| say("Close the game first.").into()));
            }
            Told::DlssFar(f) => self.dlss = Some(f),
            Told::Dlss(r) => {
                self.dlss = None;
                match r {
                    Ok(()) => {
                        (self.here.can.dlss, self.here.can.dlss_file) = (true, false);
                        let _ = files::replace(&self.paths.made.join(device::FILE), self.here.can.text().as_bytes());
                        self.say(say("DLSS is ready."));
                    }
                    Err(e) => self.fail(e),
                }
            }
            Told::Installed(Ok(())) => self.acts.push(Act::Close),
            Told::Installed(Err(e)) => {
                self.release = Release::None;
                self.fail(e);
                self.acts.push(Act::Show);
            }
        }
    }
    fn this_pc_is_known(&mut self, r: Result<(Vec<(String, String)>, String), String>) {
        if let Ok(Some(t)) = files::read(&self.paths.made.join(device::FILE)) {
            self.here.can = Can::read(&t);
        }
        let suit = std::mem::take(&mut self.suit);
        match r {
            Ok((l, _)) if suit => {
                l.iter().for_each(|(k, v)| self.set(k, v));
                if self.status.0.is_empty() {
                    self.say(say("The settings suit this PC."));
                }
            }
            // (What is wrong with the card or its driver, the game would say too.)
            Err(_) if suit => self.fail(exit::said(exit::GRAPHICS as u32).map_or("", say)),
            _ => {}
        }
    }
    /// Saves that lie in this folder, however deep: each gets a place of its own among the player's.
    fn import(&mut self, from: &Path) {
        let (l, to) = (saves::found(from, keeping::FILE), self.saves());
        if l.is_empty() {
            return self.fail(say("There is no PS4 save in that folder."));
        }
        let r: Vec<Result<(), String>> = l.iter().map(|s| keeping::taken(s, &to)).collect();
        match r.iter().find_map(|r| r.as_ref().err()) {
            Some(e) => self.fail(say(e)),
            None => {
                self.imported = from.display().to_string();
                self.say(if let [one] = &l[..] { fill("{} is imported.", &[&keeping::describe(one).label]) } else { fill("{} saves are imported.", &[&l.len().to_string()]) });
            }
        }
    }

    fn ended(&mut self, code: u32) {
        let played = std::mem::take(&mut self.running);
        self.safe = false;
        self.acts.push(Act::Show);
        self.read_again();
        self.status = Default::default();
        if code == exit::FINE as u32 {
            if played {
                update::played(&self.root);
            }
            // (What wasn't prepared yet goes on.)
            self.preparing = None;
            return self.prepare();
        }
        let text = exit::said(code).map_or("", say);
        if matches!(u8::try_from(code), Ok(exit::NO_GAME | exit::GAME_UNUSABLE | exit::GAME_VERSION)) {
            (self.tab, self.turned) = (0, true);
            self.look_at_game(false);
            return self.fail(text);
        }
        self.ask = if exit::in_the_logs(code) {
            asks(format!("{text}\n\n{}", say("The logs show what happened.")), &["Open Logs", "Close"], Then::Logs)
        } else {
            asks(text.into(), &["Close"], Then::Nothing)
        };
    }

    /// Play was pressed.
    pub fn play(&mut self) {
        if !self.can_play() {
            return;
        }
        // (Close to its end it isn't worth a question.)
        if self.prepared().is_some_and(|p| p < 0.98) {
            self.ask = asks(say("The game isn't prepared yet and may stutter. Play now?").into(), &["Wait", "Play", "Cancel"], Then::PlayNow);
            return;
        }
        self.start();
    }
    fn wait_for_it(&mut self) {
        self.waits = true;
        self.say(say("The game starts when it is prepared."));
    }
    fn start(&mut self) {
        (self.waits, self.preparing) = (false, None);
        self.work.stop_checking();
        match self.work.play(&self.program, self.safe) {
            Ok(()) => {
                self.running = true;
                self.say(say("The game is running."));
                self.acts.push(Act::Hide);
            }
            Err(e) => self.fail(fill("The game can't be started. {}", &[&e])),
        }
    }
    fn can_play(&self) -> bool {
        !self.running && self.ready() && self.program.is_file() && !matches!(self.release, Release::Installing)
    }
    pub fn closing(&self) -> bool {
        // (Not while files are being replaced.)
        !matches!(self.release, Release::Installing)
    }
    /// This launcher is the new one after an update.
    pub fn updated(&mut self) {
        let changes = update::came_up(&self.root);
        let text = format!("{}\n\n{changes}", fill("Version {} is installed.", &[config::VERSION]));
        self.ask = asks(text.trim().to_string(), &["OK"], Then::Nothing);
    }
    pub fn recovered(&mut self) {
        self.say(say("The update was interrupted. The old version is back."));
    }
    /// Something moves by itself: another picture is wanted soon.
    pub fn busy(&self) -> bool {
        self.preparing.is_some_and(|p| p < 1.0) && self.since.elapsed() < Duration::from_secs(3)
    }

    // ---- A new key or button ---------------------------------------------------------------------------------------------------------------------------------

    /// The kind of input waited for now: keys and the mouse (false), or a controller's (true).
    pub fn catching(&self) -> Option<bool> {
        self.catching.as_ref().map(|k| k.starts_with("controller."))
    }
    /// The input the player gave (None: left as it was).
    pub fn caught(&mut self, input: Option<String>) {
        let Some(key) = self.catching.take() else { return };
        self.status = Default::default();
        if let Some(i) = input {
            for (k, v) in controls::only_there(&self.settings, &key, &i) {
                self.set(k, &v);
            }
        }
    }

    // ---- The pages -------------------------------------------------------------------------------------------------------------------------------------------

    /// Draws the window's picture and does what the player did in it. Whether another picture has to follow at once.
    pub fn draw(&mut self, mut ui: Ui) -> bool {
        ui.deaf = self.ask.is_some() || self.catching.is_some();
        let names: Vec<String> = TABS.iter().map(|n| say(n).to_string()).collect();
        if let Some(n) = ui.tabs((12.0, 10.0, 756.0, 30.0), &names, self.tab) {
            (self.tab, self.custom_rate, self.turned) = (n, false, true);
            if !self.running && !self.waits {
                self.status = Default::default();
            }
        }
        match TABS[self.tab] {
            "Game" => self.game_page(&mut ui),
            "Keys and Buttons" => self.keys_page(&mut ui),
            "Saves" => self.saves_page(&mut ui),
            t => self.settings_page(&mut ui, t),
        }
        self.bottom(&mut ui);
        if self.ask.is_some() {
            ui.deaf = false;
            self.question(&mut ui);
        }
        ui.end()
    }

    /// What there is to say, or what the control under the pointer is for.
    fn line(&self, hint: &Option<String>) -> (String, canvas::Colour) {
        if let Some(k) = &self.catching {
            let name = k.split_once('.').and_then(|k| controls::CONTROLS.iter().find(|c| c.name == k.1)).map_or("", |c| c.label);
            let now = Some(self.settings.get(k)).filter(|n| !n.is_empty()).unwrap_or("-".into());
            let now = config::caps::of(k, &now);
            let ask = if k.starts_with("controller.") { "Press the new button for {}. Escape keeps {}." } else { "Press the new key for {}. Escape keeps {}." };
            return (fill(ask, &[say(name), &now]), TEXT);
        }
        if let Some(h) = hint {
            return (h.clone(), DIM);
        }
        let goes = match (&self.release, self.dlss, self.checking, self.prepared()) {
            (Release::Fetching(v, f), ..) => fill("Downloading version {}, {} %", &[v, &percent(*f)]),
            (Release::Installing, ..) => say("Installing...").into(),
            (_, Some(f), ..) => fill("Downloading DLSS, {} %", &[&percent(f)]),
            (_, _, Some(f), _) => fill("Checking the files, {} %", &[&percent(f)]),
            (_, _, _, Some(f)) if !self.status.1 => fill("Preparing the game, {} %", &[&percent(f)]),
            _ => String::new(),
        };
        if !goes.is_empty() {
            return (goes, TEXT);
        }
        match &self.release {
            Release::Offered(o) if self.status.0.is_empty() => (fill("Version {} is out.", &[&o.version]), TEXT),
            _ => (self.status.0.clone(), if self.status.1 { BAD } else { TEXT }),
        }
    }
    fn bottom(&mut self, ui: &mut Ui) {
        let (said, colour) = self.line(&ui.hint);
        ui.label((LEFT, 518.0, WIDE, 20.0), &said, colour);
        let busy = matches!(self.release, Release::Fetching(..) | Release::Installing);
        let mut l: Vec<(&str, String, f32, bool)> = vec![("play", say("Play").into(), 120.0, self.can_play()), ("reset", dots("Reset Settings"), 130.0, !self.running), ("logs", say("Open Logs").into(), 100.0, true)];
        if self.package() {
            l.push(("remove", dots("Uninstall"), 110.0, !self.running && !busy));
        }
        match &self.release {
            Release::Offered(_) => l.push(("update", say("Update").into(), 88.0, !self.running)),
            Release::None if update::earlier(&self.root).is_some() => l.push(("back", say("Undo Update").into(), 100.0, !self.running)),
            _ => {}
        }
        // (At the row's right end.)
        l.extend(LINKS.iter().map(|(n, _)| (*n, say(n).into(), 150.0, true)));
        // (Wider where a language's words are longer, narrower where they then don't fit in the row.)
        let mut wide: Vec<f32> = l.iter().map(|(_, n, w, _)| w.max(ui.width(n) + 24.0)).collect();
        let (room, all) = (WIDE - 8.0 * (l.len() - 1) as f32, wide.iter().sum::<f32>());
        if all > room {
            let words: Vec<f32> = l.iter().map(|(_, n, ..)| ui.width(n) + 12.0).collect();
            let spare = (room - words.iter().sum::<f32>()).max(0.0) / l.len() as f32;
            wide = words.iter().map(|w| w + spare).collect();
        }
        let mut x = LEFT;
        let links = l.len() - LINKS.len();
        for (i, ((k, n, _, works), w)) in l.iter().zip(&wide).enumerate() {
            if i == links {
                x = x.max(LEFT + WIDE - wide[links..].iter().sum::<f32>() - 8.0 * (LINKS.len() - 1) as f32);
            }
            if ui.button(id(k), (x, 548.0, *w, 36.0), n, i == 0, *works) {
                self.pressed(k);
            }
            x += w + 8.0;
        }
    }

    fn pressed(&mut self, k: &str) {
        match k {
            "play" => self.play(),
            "reset" => self.ask = asks(say("Put all settings back to default?").into(), &["Reset", "Cancel"], Then::Reset),
            "logs" => self.logs(),
            "dlss" => self.ask = asks(say("Download DLSS from NVIDIA? By doing so you accept NVIDIA's license.").into(), &["Download", "License", "Cancel"], Then::Dlss),
            "remove" => {
                self.ask = asks(say("Remove the port from this PC? The game's files stay.").into(), &["Uninstall", "Cancel"], Then::Remove);
                self.ask.as_mut().unwrap().tick = Some(("Delete saves too", false));
            }
            "update" => {
                if let Release::Offered(o) = std::mem::replace(&mut self.release, Release::None) {
                    self.release = Release::Fetching(o.version.clone(), 0.0);
                    self.say("");
                    self.work.fetch(&self.root, &o);
                }
            }
            "back" => match update::go_back(&self.root) {
                Ok(()) => self.acts.push(Act::Close),
                Err(e) => self.fail(e),
            },
            _ => {
                if let Some((_, to)) = LINKS.iter().find(|(n, _)| *n == k) {
                    self.acts.push(Act::Open(to.to_string()));
                }
            }
        }
    }
    fn logs(&mut self) {
        match self.paths.last_log().and_then(|p| p.parent().map(Path::to_path_buf)) {
            Some(p) => self.acts.push(Act::Open(p.to_string_lossy().into_owned())),
            None => self.say(say("There are no logs yet.")),
        }
    }

    fn question(&mut self, ui: &mut Ui) {
        let (w, h) = ui.size();
        let a = self.ask.as_ref().unwrap();
        let wide = (ui.width(a.text.lines().max_by_key(|l| l.len()).unwrap_or("")) + 60.0).clamp(300.0, 480.0);
        // (Measured first, by writing it outside of the picture.)
        let high = ui.paragraph(0.0, -4000.0, wide - 40.0, &a.text, TEXT) + 4000.0 + if a.tick.is_some() { 30.0 } else { 0.0 } + 44.0 + 46.0;
        let (x, y) = (((w - wide) / 2.0).round(), ((h - high) / 2.0).max(8.0).round());
        ui.sheet((x, y, wide, high), 46.0);
        let at = ui.paragraph(x + 20.0, y + 22.0, wide - 40.0, &a.text, TEXT) + 8.0;
        // (Enter does what was asked for, but for what can't be undone.)
        let first = if a.then == Then::Remove { a.buttons.len() - 1 } else { 0 };
        let mut ids: Vec<_> = (0..a.buttons.len()).map(|i| id(&format!("ask {i}"))).collect();
        ids.swap(0, first);
        ids.push(id("ask tick"));
        ui.keys_on(&ids);
        let turned = a.tick.and_then(|(t, on)| ui.check(id("ask tick"), (x + 20.0, at, wide - 40.0, 20.0), say(t), on, ""));
        let mut right = x + wide - 14.0;
        let mut chosen = None;
        for (i, b) in a.buttons.iter().enumerate().rev() {
            let bw = (ui.width(say(b)) + 28.0).max(88.0);
            if ui.button(id(&format!("ask {i}")), (right - bw, y + high - 36.0, bw, 26.0), say(b), false, true) {
                chosen = Some(i);
            }
            right -= bw + 6.0;
        }
        if ui.input.key == Some(Key::Back) {
            chosen = Some(a.buttons.len() - 1);
        }
        if let (Some(on), Some(t)) = (turned, self.ask.as_mut().and_then(|a| a.tick.as_mut())) {
            t.1 = on;
        }
        if let Some(i) = chosen {
            let a = self.ask.take().unwrap();
            self.answered(&a, i);
        }
    }
    fn answered(&mut self, a: &Ask, i: usize) {
        match (a.then, i) {
            (Then::Close, _) => self.acts.push(Act::Close),
            (Then::Logs, 0) => self.logs(),
            (Then::PlayNow, 0) => self.wait_for_it(),
            (Then::PlayNow, 1) => self.start(),
            (Then::Dlss, 0) => {
                self.dlss = Some(0.0);
                self.say("");
                self.work.dlss(self.root.join(crate::dlss::FOLDER));
            }
            (Then::Dlss, 1) => {
                self.acts.push(Act::Open(crate::dlss::LICENCE.to_string()));
                self.pressed("dlss");
            }
            (Then::Reset, 0) => match list::reset(&self.settings) {
                Ok(_) => {
                    self.say(say("All settings are back to default."));
                    // (What suits this PC is chosen anew.)
                    self.suit = true;
                    self.this_pc();
                }
                Err(e) => self.fail(fill("The settings can't be written. {}", &[&e])),
            },
            (Then::Remove, 0) => {
                let saves = self.saves();
                let r = crate::remove::remove(&self.root, &self.paths, a.tick.is_some_and(|t| t.1).then_some(&saves));
                let text = r.map_or_else(|e| fill("The port is removed. Delete what is left by hand. {}", &[&e]), |()| say("The port is removed.").into());
                self.ask = asks(text, &["OK"], Then::Close);
            }
            _ => {}
        }
    }

    // ---- What the pages are made of ----------------------------------------------------------------------------------------------------------------------------

    /// A list beside its name: which entry was chosen.
    fn list(&mut self, ui: &mut Ui, y: f32, key: &str, label: &str, names: &[String], now: usize, help: &str) -> Option<usize> {
        ui.label((LEFT, y, LIST.0 - LEFT - 8.0, 23.0), say(label), TEXT);
        ui.combo(id(key), (LIST.0, y, LIST.1, 26.0), names, now, help)
    }
    /// A setting: a tick, or its name and what it is set to. How much further down the next one is.
    fn row(&mut self, ui: &mut Ui, y: f32, key: &'static str) -> f32 {
        if key == list::QUALITY_PRESET {
            let now = list::quality(&self.settings);
            let names: Vec<String> = (0..list::QUALITY.len()).map(Some).chain(now.is_none().then_some(None)).map(|i| shown::quality_called(i).to_string()).collect();
            if let Some(i) = self.list(ui, y, key, shown::QUALITY_LABEL, &names, now.unwrap_or(names.len() - 1), say(shown::QUALITY_HELP)).filter(|i| *i < list::QUALITY.len()) {
                list::QUALITY[i].1.iter().for_each(|(k, v)| self.set(k, v));
            }
            return 40.0;
        }
        let Some(s) = self.settings.about(key).copied() else { return 0.0 };
        let now = self.settings.get(key);
        let help = if s.next_start { format!("{} {}", say(s.help), say("Takes effect at the next start.")) } else { say(s.help).into() };
        if matches!(s.kind, Kind::Switch) {
            if let Some(on) = ui.check(id(key), (LEFT, y + 1.0, 540.0, 22.0), say(s.label), now == "on", &help) {
                self.set(key, if on { "on" } else { "off" });
            }
            return 36.0;
        }
        let mut v = shown::listed(&s, &now, &self.here);
        // (The best first.)
        if key == "graphics.render_scale" {
            v.reverse();
        }
        let mut names: Vec<String> = v.iter().map(|v| shown::called(&s, v, &self.here)).collect();
        if key == LIMIT {
            names.push(dots("Custom"));
        }
        let at = v.iter().position(|x| *x == now).unwrap_or(0);
        if let Some(i) = self.list(ui, y, key, s.label, &names, at, &help) {
            self.custom_rate = i >= v.len();
            if let Some(to) = v.get(i) {
                self.set(key, to);
            }
        }
        if key == LIMIT && self.custom_rate {
            let help = say("Enter a number from 20 to 1000.");
            let shown = if now.parse::<u32>().is_ok() { now } else { String::new() };
            if let Some(t) = ui.edit(id("own rate"), (LIST.0 + LIST.1 + 8.0, y, 60.0, 24.0), &shown, 4, help) {
                self.custom_rate = false;
                if t.trim().parse::<i32>().is_ok_and(|n| (20..=1000).contains(&n)) {
                    self.set(key, t.trim());
                } else {
                    self.fail(help);
                }
            }
        }
        40.0
    }
    /// A folder: its name, its place, and what can be done with it. Which button was pressed.
    fn folder(&mut self, ui: &mut Ui, y: f32, label: &str, shown: &str, buttons: &[&'static str]) -> Option<&'static str> {
        let name = say(label);
        let from = LEFT + (ui.width(name) + 12.0).max(100.0);
        ui.label((LEFT, y, from - LEFT, 24.0), name, TEXT);
        let mut right = LEFT + WIDE;
        let mut pressed = None;
        for b in buttons.iter().rev() {
            let w = (ui.width(say(b)) + 20.0).max(96.0);
            if ui.button(id(&format!("{label} {b}")), (right - w, y - 1.0, w, 26.0), say(b), false, true) {
                pressed = Some(*b);
            }
            right -= w + 8.0;
        }
        ui.shown((from, y, right - from, 24.0), shown);
        pressed
    }
    fn switch(&mut self, ui: &mut Ui, y: f32, label: &str, on: bool, help: &str) -> Option<bool> {
        ui.check(id(label), (LEFT, y, WIDE, 22.0), say(label), on, if help.is_empty() { "" } else { say(help) })
    }
    /// Buttons in a row: name, and whether it does anything now. Which was pressed.
    fn buttons(&mut self, ui: &mut Ui, x: f32, y: f32, l: &[(&'static str, String, bool)]) -> Option<&'static str> {
        let (mut x, mut pressed) = (x, None);
        for (k, n, works) in l {
            let w = (ui.width(n) + 28.0).max(100.0);
            if ui.button(id(k), (x, y, w, 28.0), n, false, *works) {
                pressed = Some(*k);
            }
            x += w + 8.0;
        }
        pressed
    }

    fn settings_page(&mut self, ui: &mut Ui, name: &str) {
        let mut y = FIRST;
        // (Rays only where the card can.)
        let there = |k: &&&str| self.here.can.rays || !k.starts_with("graphics.ray_traced");
        for k in PAGES.iter().find(|p| p.name == name).map_or(&[][..], |p| p.keys).iter().filter(there).collect::<Vec<_>>() {
            // (A card that could do DLSS, without NVIDIA's file for it.)
            if *k == "graphics.smoothing" && self.here.can.dlss_file {
                let button = dots("Download DLSS");
                if self.buttons(ui, LIST.0 + LIST.1 + 12.0, y - 3.0, &[("dlss", button, self.dlss.is_none() && !self.running)]).is_some() {
                    self.pressed("dlss");
                }
            }
            y += self.row(ui, y, k);
        }
    }

    fn game_page(&mut self, ui: &mut Ui) {
        let game = self.game();
        let shown = game.display().to_string();
        match self.folder(ui, 64.0, "Game Folder", &shown, if game.is_dir() { &["Choose...", "Open"] } else { &["Choose..."] }) {
            Some("Open") => self.acts.push(Act::Open(shown)),
            Some(_) => self.acts.push(Act::Pick(For::Game, Some(game).filter(|g| g.is_dir()))),
            None => {}
        }
        // What is wrong with it, or that nothing is; and the slow look at every byte.
        let check = say(if self.checking.is_some() { "Cancel" } else { "Check Files" });
        let wide = (ui.width(check) + 20.0).max(96.0);
        let there = self.parts.as_ref().is_some_and(|l| game::code(l) != exit::NO_GAME) && !self.running;
        if there && ui.button(id("check"), (LEFT + WIDE - wide, 97.0, wide, 26.0), check, false, true) {
            if self.checking.is_some() { self.work.stop_checking() } else { self.look_at_game(true) }
        }
        let mut y = 102.0;
        let room = if there { WIDE - wide - 12.0 } else { WIDE };
        match self.parts.as_ref().map(|l| game::problems(l)) {
            None => y += 16.0,
            Some(l) if l.is_empty() => {
                y = ui.paragraph(LEFT, y, room, say(if self.whole { "Every file is undamaged." } else { "The game's files are fine." }), TEXT);
                // (A release that couldn't be tried, or something small that is missing in it.)
                for t in game::notes(self.parts.as_deref().unwrap_or_default()) {
                    y = ui.paragraph(LEFT, y + 2.0, room, &t, TEXT);
                }
            }
            Some(l) => {
                for t in l {
                    y = ui.paragraph(LEFT, y, room, &t, BAD) + 2.0;
                }
            }
        }
        y = (y + 16.0).max(140.0);
        if let Some(on) = self.switch(ui, y, "Safe Mode", self.safe, "Starts once with default graphics.") {
            self.safe = on;
        }
        y += 30.0;
        if update::possible(&self.root) {
            if let Some(on) = self.switch(ui, y, "Check for Updates", self.updates(), "Looks for a new version at every start.") {
                let f = self.paths.user.join(NO_CHECK);
                let _ = if on { std::fs::remove_file(f) } else { files::replace(&f, b"") };
            }
            y += 30.0;
        }
        for (w, label) in [(Where::Desktop, "Desktop Shortcut"), (Where::Menu, if cfg!(windows) { "Start Menu Shortcut" } else { "Menu Entry" })] {
            if !shortcuts::offered(w) {
                continue;
            }
            if let Some(on) = self.switch(ui, y, label, shortcuts::has(w), "") {
                let (own, icon) = (self.own.clone(), self.icon());
                // (The system's own objects make them: on a thread of their own.)
                if let Ok(Err(e)) = std::thread::spawn(move || shortcuts::set(w, on, &own, icon.as_deref())).join() {
                    self.fail(e);
                }
            }
            y += 30.0;
        }
    }
    /// The programs' picture as a file, for systems whose shortcuts want one.
    fn icon(&self) -> Option<PathBuf> {
        if cfg!(any(windows, target_os = "macos")) {
            return None;
        }
        let p = self.paths.user.join("icon.png");
        files::replace(&p, &canvas::png(256, &crate::icon::bytes(256))).ok().map(|()| p)
    }

    fn saves_page(&mut self, ui: &mut Ui) {
        let (own, folder) = (self.settings.get("saves.folder"), self.saves());
        match self.folder(ui, 64.0, "Save Folder", &folder.display().to_string(), if own.is_empty() { &["Choose...", "Open"] } else { &["Default", "Choose...", "Open"] }) {
            Some("Open") => {
                let _ = std::fs::create_dir_all(&folder);
                self.acts.push(Act::Open(folder.to_string_lossy().into_owned()));
            }
            Some("Default") => self.set("saves.folder", ""),
            Some(_) => self.acts.push(Act::Pick(For::Saves, Some(folder.clone()).filter(|f| f.is_dir()))),
            None => {}
        }
        let imported = self.imported.clone();
        if self.folder(ui, 100.0, "Import PS4 Save", &imported, &["Choose..."]).is_some() {
            if self.running { self.fail(say("Close the game first.")) } else { self.acts.push(Act::Pick(For::Import, None)) }
        }
        self.row(ui, 138.0, "saves.backups");
        let rows: Vec<Vec<String>> = self.backups.iter().map(|b| vec![fill("Backup of {}", &[&when(b.when)]), b.saves.len().to_string()]).collect();
        let head = say(if rows.is_empty() { "No Backup" } else { "Save Backups" }).to_string();
        let table = ui.table(id("backups"), (LEFT, 176.0, WIDE, 284.0), &[(head, 400.0), (say("Saves").to_string(), 200.0)], &rows, None);
        let works = !self.running && !self.backups.is_empty();
        let mut back = table.opened.filter(|_| works).map(|(i, _)| i);
        match self.buttons(ui, LEFT, 470.0, &[("restore", say("Restore").into(), works), ("backups folder", say("Open").into(), true)]) {
            Some("restore") => back = Some(table.chosen),
            Some(_) => {
                let d = self.paths.user.join(keeping::BACKUPS);
                let _ = std::fs::create_dir_all(&d);
                self.acts.push(Act::Open(d.to_string_lossy().into_owned()));
            }
            None => {}
        }
        if let Some(b) = back.and_then(|i| self.backups.get(i)) {
            let most = self.settings.number("saves.backups").unwrap_or(0).max(1) as usize;
            let when = when(b.when);
            match saves::restore(&b.folder, &folder, &self.paths.user.join(keeping::BACKUPS), SystemTime::now(), most) {
                Ok(()) => self.say(fill("Restored the backup of {}.", &[&when])),
                Err(e) => self.fail(fill("The backup can't be put back. Nothing was changed. {}", &[&e.to_string()])),
            }
            self.look_at_saves();
        }
    }

    /// Every control with its keys and its controller's buttons.
    fn keys_page(&mut self, ui: &mut Ui) {
        let l: Vec<(&str, &str)> = controls::CONTROLS.iter().map(|c| (c.name, c.label)).collect();
        let key = |c: &str, column: usize| Some(format!("{}.{c}", if column == 2 { "controller" } else { "keys" })).filter(|k| self.settings.about(k).is_some());
        let of = |c: &str, column: usize| key(c, column).map_or(String::new(), |k| config::caps::of(&k, &self.settings.get(&k)));
        let rows: Vec<Vec<String>> = l.iter().map(|(c, label)| vec![say(label).to_string(), of(c, 1), of(c, 2)]).collect();
        let heads = [(String::new(), 220.0), (say("Keyboard & Mouse").to_string(), 290.0), (say("Controller").to_string(), 200.0)];
        let table = ui.table(id("keys"), (LEFT, 58.0, WIDE, 402.0), &heads, &rows, None);
        let c = l[table.chosen].0;
        let mut catch = table.opened.and_then(|(i, column)| key(l[i].0, column));
        let (for_keys, for_pad) = (key(c, 1), key(c, 2));
        let buttons = [("change key", dots("Keyboard & Mouse"), for_keys.is_some()), ("change button", dots("Controller"), for_pad.is_some()), ("reset keys", say("Reset").into(), true)];
        match self.buttons(ui, LEFT, 470.0, &buttons) {
            Some("change key") => catch = for_keys,
            Some("change button") => catch = for_pad,
            Some(_) => {
                let all: Vec<(&str, &str)> = self.settings.list().iter().filter(|s| s.key.starts_with("keys.") || s.key.starts_with("controller.")).map(|s| (s.key, s.default)).collect();
                all.into_iter().for_each(|(k, v)| self.set(k, v));
                self.say(say("All keys and buttons are back to default."));
            }
            None => {}
        }
        self.catching = catch.or(self.catching.take());
    }

    /// For tests: a page by its name.
    pub fn turn_to(&mut self, tab: &str) {
        self.tab = TABS.iter().position(|t| t.starts_with(tab)).unwrap_or(0);
        self.turned = true;
    }
    /// For tests: a setting put as if by hand.
    pub fn give(&mut self, (key, value): (&str, &str)) {
        self.set(key, value);
    }
    /// A setting as it is.
    pub fn value(&self, key: &str) -> String {
        self.settings.get(key)
    }
    /// For tests: what is said at the bottom, and what is asked.
    pub fn said(&self) -> String {
        format!("{}{}", self.line(&None).0, self.ask.as_ref().map_or(String::new(), |a| format!(" [{}]", a.text.replace('\n', " / "))))
    }
}
