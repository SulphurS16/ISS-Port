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
use config::game::{self, Part, Wrong};
use config::list::{self, PAGES};
use config::paths::Paths;
use config::shown;
use config::texts::{fill, say};
use config::trials::{self, Trials};
use config::{controls, exit, keeping};
use settings::{Kind, Settings};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Where the launcher leads, and what the line above says while the pointer is on it.
const LINKS: [(&str, &str, &str); 2] = [
    ("Join the Discord", "https://discord.gg/rSr5JhxxtZ", ""),
    // (The owner's one launcher for all of their ports, 2026-12-30. Its button stays away until that one is out: `App::reshelve`.)
    (RESHELVE, "https://github.com/SulphurS16/Reshelve-Launcher", "One launcher for all of SulphurS16's ports."),
];
const RESHELVE: &str = "Reshelve Launcher";
/// That it is out is remembered by this file in the player's folder: from then on nobody is asked.
pub const RESHELVE_OUT: &str = "reshelve.txt";

const TABS: [&str; 9] = ["Game", "Display", "Graphics", "Effects", "Audio", "Interface", "Controls", "Key Bindings", "Saves"];

/// Where a page's controls begin, and how wide they can be.
const LEFT: f32 = 16.0;
const WIDE: f32 = 748.0;
/// The lists beside their names.
const LIST: (f32, f32) = (220.0, 340.0);
const FIRST: f32 = 62.0;
/// From row to row, and where a page has more of them than fit so.
const STEPS: [f32; 2] = [40.0, 34.0];
const MANY: usize = 11;
/// This one stands on the first page, where a new player looks for it.
const LANGUAGE: &str = "game.language";

/// How wide the links' buttons are, one alone and two.
const LINK: [f32; 2] = [150.0, 120.0];

/// The setting beside which a number of the player's own can be written, and how many digits it has.
const LIMIT: &str = "display.frame_limit";
const UPSCALING: &str = "graphics.upscaling";
/// As long as Play waits for the word whether the graphics card is prepared. (It is there in a second or so. A driver that doesn't answer keeps nobody from playing.)
const A_MOMENT: Duration = Duration::from_secs(6);
/// As long as a quick look at the game's files may take before it is said that they are looked at.
const LONG: Duration = Duration::from_millis(800);
/// So often the preparing is begun again where it ends before it is through. (What was made by then is kept, and a program the driver crashed over is left out the next time.)
const TRIES: u32 = 8;
/// The switch for the check for a new version: this file in the player's folder.
pub const NO_CHECK: &str = "no-update-check.txt";

/// The row of buttons at the bottom: what stands on each and how wide it would like to be becomes how wide it is; how far they are from each other. A language's longer words make theirs wider, and where
/// that is too much for the row all give the same part of what they have around their words. Not even then is there room for all of them: Discord goes by its name alone, and at the last they move together.
fn bottom_row(l: &mut [(&str, f32)], discord: usize, width: impl Fn(&str, bool) -> f32) -> f32 {
    let mut ways = [(false, 8.0, 12.0), (true, 8.0, 12.0), (true, 4.0, 8.0)].into_iter().peekable();
    while let Some((short, gap, around)) = ways.next() {
        if short {
            l[discord].0 = "Discord";
        }
        let words: Vec<f32> = l.iter().enumerate().map(|(i, b)| width(b.0, i == 0)).collect();
        let (room, least) = (WIDE - gap * (l.len() - 1) as f32, words.iter().sum::<f32>() + around * l.len() as f32);
        if least > room && ways.peek().is_some() {
            continue;
        }
        l.iter_mut().zip(&words).for_each(|(b, w)| b.1 = b.1.max(w + 24.0));
        let all = l.iter().map(|b| b.1).sum::<f32>();
        if all > room {
            let part = ((room - least) / (all - least)).max(0.0);
            l.iter_mut().zip(&words).for_each(|(b, w)| b.1 = w + around + (b.1 - w - around) * part);
        }
        return gap;
    }
    unreachable!()
}

/// What the window has to do for the launcher.
#[derive(Debug, PartialEq)]
pub enum Act {
    Close,
    Hide,
    Show,
    Open(String),
    Pick(For, Option<PathBuf>),
}

/// What is known of the graphics card: whether all is made that the game needs of it.
#[derive(Clone, Copy, PartialEq)]
enum Card {
    Unknown,
    /// The game's program looks at it now. (Nothing is made by that.)
    LookedAt,
    Bare,
    Prepared,
    /// It can't be prepared any further: what is missing is made while the game runs.
    AsFarAsItGoes,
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
    PlayAnyway,
    Nothing,
    Close,
    Logs,
    Dlss,
}
/// So many files that are missing or damaged are named on the page, and where all of them are named if there are more.
const NAMED: usize = 5;
const FILES_LIST: &str = "game-files.txt";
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
    /// Whether the screen is set to HDR.
    pub hdr: Option<bool>,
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
            LANGUAGE => value == "auto" || self.languages.is_empty() || self.languages.iter().any(|l| l == value),
            // (Without NVIDIA's file for it, too: whoever chooses it is asked whether to fetch that.)
            "graphics.upscaling" if value == "dlss" => self.can.dlss || self.can.dlss_file,
            k if k.starts_with("graphics.ray_traced") => self.can.rays,
            _ => self.can.can(value),
        }
    }
    fn rate(&self) -> u32 {
        self.rate
    }
    fn hdr(&self) -> Option<bool> {
        self.hdr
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
    /// Since when they are looked at quickly: said only where that takes its time, as on a slow disk.
    looking: Option<Instant>,
    /// The game's program looks at this PC; and what it finds to suit it is to be set.
    measuring: bool,
    suit: bool,
    /// Whether the shaders are prepared for the graphics card; how far that is while it goes on.
    card: Card,
    preparing: Option<f32>,
    /// How often that ended before it was through.
    tries: u32,
    /// When Play was pressed before it was known whether the shaders are prepared.
    pressed: Option<Instant>,
    running: bool,
    safe: bool,
    custom_rate: bool,
    status: (String, bool),
    ask: Option<Ask>,
    backups: Vec<saves::Copies>,
    /// Where the last save was imported from.
    imported: String,
    release: Release,
    /// The owner's launcher for all of their ports is out.
    reshelve: bool,
    /// How far NVIDIA's file for DLSS is, while it is fetched.
    dlss: Option<f32>,
    /// DLSS didn't start the last time (`config::trials`).
    no_dlss: bool,
    /// The control whose new key or button is waited for (`keys.jump`).
    catching: Option<String>,
    pub work: Work,
    pub acts: Vec<Act>,
}

/// A time as the player's own clock had it.
fn when(t: SystemTime) -> String {
    sys::time::on_the_wall(t).map_or(String::new(), |[y, m, d, h, min]| format!("{y}-{m:02}-{d:02} {h:02}:{min:02}"))
}
fn percent(part: f32) -> String {
    ((part * 100.0) as u32).to_string()
}

impl App {
    pub fn new(paths: Paths, own: PathBuf, here: Here, opened: Opened, mut work: Work) -> App {
        work.made = paths.made.clone();
        let root = own.parent().map(Path::to_path_buf).unwrap_or_default();
        let (settings, wrong) = list::open(&paths.settings());
        crate::words::choose(&settings.get("game.language"));
        let first = settings.first();
        let reshelve = paths.user.join(RESHELVE_OUT).is_file();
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
            looking: None,
            measuring: false,
            suit: first,
            card: Card::Unknown,
            preparing: None,
            tries: 0,
            pressed: None,
            running: false,
            safe: false,
            custom_rate: false,
            status: Default::default(),
            ask: None,
            backups: Vec::new(),
            imported: String::new(),
            release: Release::None,
            reshelve,
            dlss: None,
            no_dlss: false,
            catching: None,
            work,
            acts: Vec::new(),
        };
        if wrong.iter().any(|w| w.contains("can't be read")) {
            a.fail(say("The settings can't be read."));
        }
        // (Started past the launcher, or by another one of it.)
        let (runs, cut) = config::paths::last_run(&a.paths.user);
        if runs {
            a.running = true;
            a.say(say("The game is running."));
            a.work.watch(a.paths.user.clone());
        } else if cut {
            a.say(say("The game didn't close properly last time. Safe Mode may help."));
        }
        a.look_at_saves();
        a.look_at_game(false);
        a.this_pc();
        match opened {
            Opened::Ended(code) => a.ended(code),
            // (The game was started past the launcher: that is as good as Play.)
            Opened::ToPlay => a.pressed = Some(Instant::now()),
            Opened::ByThePlayer => {}
        }
        if a.updates() && update::possible(&a.root) {
            a.work.release();
            if !a.reshelve {
                a.work.reshelve();
            }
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
        self.look_at_dlss();
        if (self.suit || when(&f) < when(&self.program)) && self.program.is_file() && !self.running && !self.measuring {
            self.measuring = true;
            // (The size chosen for the picture counts, else the screen's.)
            self.work.measure(&self.program, self.settings.size("display.resolution").or(self.here.size));
        }
    }
    /// Whether DLSS started the last time the card was opened, by the game or for the launcher.
    fn look_at_dlss(&mut self) {
        self.no_dlss = Trials::at(&self.paths.made).lacked(trials::DLSS);
    }
    /// The settings and saves as their files have them.
    pub fn read_again(&mut self) {
        let (changed, wrong) = self.settings.look();
        if changed.contains(&"game.language") {
            self.speak();
        }
        if !wrong.is_empty() && self.status.0.is_empty() && wrong.iter().any(|w| w.contains("can't be read")) {
            self.fail(say("The settings can't be read."));
        }
        self.look_at_saves();
    }
    fn look_at_saves(&mut self) {
        self.backups = saves::copies(&self.paths.user.join(keeping::BACKUPS), keeping::ours);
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
        self.looking = (!whole).then(Instant::now);
        if !whole {
            self.parts = None;
        }
        self.work.check(self.game(), whole);
    }
    fn ready(&self) -> bool {
        self.parts.as_ref().is_some_and(|l| game::state(l) != game::State::Wrong)
    }
    /// The game's files are right, and nobody else needs the graphics card: is it prepared? (Only the game's program can say so, going by the card, its driver and itself. It makes nothing for that.)
    fn look_at_card(&mut self) {
        if self.card == Card::Unknown && self.preparing.is_none() && self.can_prepare() {
            self.card = Card::LookedAt;
            self.work.is_prepared(&self.program);
        }
    }
    fn can_prepare(&self) -> bool {
        self.ready() && !self.measuring && !self.running && self.program.is_file()
    }
    /// Its driver makes all the game needs. Only the player has that begun, by a button, never the launcher by itself (the owner, 2026-12-28).
    fn prepare(&mut self) {
        if self.preparing.is_none() && self.can_prepare() {
            (self.preparing, self.tries) = (Some(0.0), 0);
            self.say("");
            self.work.prepare(&self.program);
        }
    }
    /// Ends that; what is made by then is kept.
    fn leave_it(&mut self) {
        (self.preparing, self.pressed) = (None, None);
        self.work.leave_it();
    }
    /// Another language: what was said of the game's files is said anew in it.
    fn speak(&mut self) {
        crate::words::choose(&self.settings.get("game.language"));
        // (What stood at the bottom was said in the last one.)
        self.status = Default::default();
        if self.checking.is_none() {
            self.look_at_game(false);
        }
    }
    /// Sets a setting and writes the file.
    fn set(&mut self, key: &str, value: &str) {
        match self.settings.set(key, value) {
            Ok(_) if key == "game.language" => self.speak(),
            Ok(_) => {}
            Err(e) if e.contains("couldn't be read") => self.fail(say("The settings can't be read.")),
            Err(e) => self.fail(fill("The settings can't be saved. {}", &[&e])),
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
            None => self.say(fill("Settings and saves were carried over from {}.", &[&t.from.display().to_string()])),
            Some(e) => self.fail(fill("Some settings or saves weren't carried over. {}", &[e])),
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
            Told::Picked(For::Saves, Some(p)) => {
                let to = keeping::place(&p);
                // (In the port's own folder they lie as they come: among the backups they would go with the oldest of those.)
                self.keep_saves_in(if to.starts_with(&self.paths.user) { String::new() } else { to.to_string_lossy().into_owned() });
            }
            Told::Picked(For::Import, Some(p)) => self.import(&p),
            // (Of a folder that isn't the chosen one any more.)
            Told::Checked { dir, .. } if dir != self.game() => {}
            Told::Checked { parts: None, .. } => (self.checking, self.looking) = (None, None),
            Told::Checked { parts: Some(l), whole, .. } => {
                (self.checking, self.looking) = (None, None);
                self.whole = whole && game::state(&l) != game::State::Wrong;
                self.name_files(&l);
                self.here.languages = game::languages(&self.game());
                self.parts = Some(l);
                self.look_at_card();
            }
            Told::Checking(f) => self.checking = self.checking.map(|_| f),
            Told::Measured(r) => {
                self.measuring = false;
                self.this_pc_is_known(r);
                self.look_at_card();
            }
            // (On a slow PC it may come after Play has given up waiting for it and asked. With everything there the question has its answer.)
            // (Both open the card as the game does.)
            Told::There(Ok(true)) if self.card == Card::Bare && self.preparing.is_none() => {
                self.look_at_dlss();
                self.card = Card::Prepared;
                if self.ask.as_ref().is_some_and(|a| a.then == Then::PlayAnyway) {
                    self.ask = None;
                    self.start();
                }
            }
            // (Something else has come meanwhile.)
            Told::There(_) if self.card != Card::LookedAt => {}
            // (A card that can't do it is better known now than at Play.)
            Told::There(Err(code)) if code == exit::GRAPHICS as u32 => {
                (self.card, self.pressed) = (Card::AsFarAsItGoes, None);
                self.fail(say(exit::says(code)));
            }
            Told::There(r) => {
                self.look_at_dlss();
                self.card_is(if r == Ok(true) { Card::Prepared } else { Card::Bare });
            }
            // (Whole it is only once that is said.)
            Told::Preparing(f) => self.preparing = self.preparing.map(|_| f.min(0.99)),
            Told::Ready if self.preparing.is_some() => self.is_prepared(Card::Prepared),
            Told::Ready => {}
            Told::Prepared(code) => {
                let known = [exit::FINE, exit::ENDED, exit::RUNNING, exit::NO_GAME, exit::GRAPHICS, exit::FOLDER, exit::PROCESSOR].map(u32::from);
                if self.preparing.is_none() || self.running {
                } else if code == exit::GRAPHICS as u32 {
                    (self.card, self.preparing, self.pressed) = (Card::AsFarAsItGoes, None, None);
                    self.fail(say(exit::says(code)));
                } else if [exit::FOLDER, exit::CARD_LOST].map(u32::from).contains(&code) {
                    // (No room on the disk for them, or the card was lost on the way: said as in the game. With some made the player can go on from there.)
                    (self.card, self.preparing, self.pressed) = (Card::Bare, None, None);
                    self.fail(say(exit::says(code)));
                } else if !known.contains(&code) && self.tries < TRIES {
                    // (It crashed, or the driver did under it: on from where it was.)
                    self.tries += 1;
                    self.work.prepare(&self.program);
                } else {
                    // (However it went, nothing keeps the player from playing: what is missing is made then.)
                    self.is_prepared(Card::AsFarAsItGoes);
                }
            }
            Told::Ended(code) => self.ended(code),
            Told::Release(Ok(Some(o))) => {
                if !matches!(self.release, Release::Fetching(..) | Release::Installing) {
                    self.release = Release::Offered(o);
                }
            }
            Told::Release(_) => {}
            Told::Reshelve => {
                self.reshelve = true;
                let _ = files::replace(&self.paths.user.join(RESHELVE_OUT), b"");
            }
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
                    // (Whoever fetched it had chosen it.)
                    Ok(()) => {
                        self.here.can = crate::dlss::noted(&self.paths.made);
                        self.set("graphics.upscaling", "dlss");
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
            Ok((l, card)) if suit => {
                l.iter().for_each(|(k, v)| self.set(k, v));
                if self.status.0.is_empty() && !card.is_empty() {
                    self.say(fill("Settings chosen for your {}.", &[&card]));
                }
            }
            // (What is wrong with the card or its driver, the game would say too.)
            Err(_) if suit => self.fail(say(exit::says(if sys::lacks().is_empty() { exit::GRAPHICS } else { exit::PROCESSOR } as u32))),
            _ => {}
        }
    }
    /// The saves lie there from now on (nothing: in the port's own folder). Those there are go along where there are none yet, and stay where they were besides.
    ///
    /// (Until 2026-12-29 only the game saw to that, which at its start knows of no folder but its own: whoever had chosen one and then chose another found none of what they had played since.)
    fn keep_saves_in(&mut self, to: String) {
        let was = self.saves();
        self.set("saves.folder", &to);
        let now = self.saves();
        // (A game that runs does it itself, as it hears of it.)
        if now != was && !self.running && keeping::has(&was) && !keeping::has(&now) {
            if let Some((_, e)) = saves::go_along(&was, &now, keeping::ours).first() {
                self.fail(fill("Some settings or saves weren't carried over. {}", &[&e.to_string()]));
            }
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
            Some(e) => self.fail(fill("The save can't be imported. {}", &[say(e)])),
            None => {
                self.imported = from.display().to_string();
                self.say(if let [one] = &l[..] { fill("{} is imported.", &[&keeping::describe(one).label]) } else { fill("{} saves are imported.", &[&l.len().to_string()]) });
            }
        }
    }

    fn ended(&mut self, code: u32) {
        let played = std::mem::take(&mut self.running);
        // (Whatever it was at when somebody ended it isn't what ended it.)
        if exit::outside(code) {
            Trials::at(&self.paths.made).stopped();
        }
        self.look_at_dlss();
        self.safe = false;
        self.acts.push(Act::Show);
        self.read_again();
        self.status = Default::default();
        // (A driver may be new since, and what was missing made while the game ran.)
        self.card = Card::Unknown;
        self.look_at_card();
        if code == exit::FINE as u32 {
            if played {
                update::played(&self.root);
            }
            return;
        }
        let text = say(exit::says(code));
        if matches!(u8::try_from(code), Ok(exit::NO_GAME | exit::GAME_UNUSABLE | exit::GAME_VERSION)) {
            (self.tab, self.turned) = (0, true);
            self.look_at_game(false);
            return self.fail(text);
        }
        let logs = exit::in_the_logs(code);
        self.ask = asks(text.into(), if logs { &["Open Logs", "Close"] } else { &["Close"] }, if logs { Then::Logs } else { Then::Nothing });
    }

    /// Play was pressed.
    pub fn play(&mut self) {
        if !self.can_play() {
            return;
        }
        match self.card {
            Card::Prepared | Card::AsFarAsItGoes => self.start(),
            Card::Bare => {
                self.pressed = None;
                self.ask = asks(say("The shaders aren't prepared yet. The game may stutter without them.").into(), &["Prepare Shaders", "Play Anyway", "Cancel"], Then::PlayAnyway);
            }
            // (Right after the launcher opened. As soon as it is known the game starts, or the player is asked.)
            _ if self.pressed.get_or_insert_with(Instant::now).elapsed() <= A_MOMENT => self.look_at_card(),
            _ => self.card_is(Card::Bare),
        }
    }
    /// It is known now whether the graphics card is prepared: whoever pressed Play before that has their answer.
    fn card_is(&mut self, c: Card) {
        self.card = c;
        if self.pressed.is_some() {
            self.play();
        }
    }
    /// All that play needs is there. That is only said, and answers the question whether to play without it: the game starts when the player presses Play, never by itself (the owner, 2026-12-28).
    fn is_prepared(&mut self, c: Card) {
        (self.card, self.preparing) = (c, None);
        if self.ask.as_ref().is_some_and(|a| a.then == Then::PlayAnyway) {
            self.ask = None;
        }
        // (The first page has a line of its own for it.)
        if c == Card::Prepared && self.tab != 0 {
            self.say(say("The shaders are ready."));
        }
    }
    fn start(&mut self) {
        (self.preparing, self.pressed) = (None, None);
        self.work.stop_checking();
        // (The game's program is made for processors with all that the game needs, and can't say so itself on another.)
        if !sys::lacks().is_empty() {
            return self.fail(say(exit::says(exit::PROCESSOR as u32)));
        }
        match self.work.play(&self.program, self.safe, &self.paths) {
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
        let long = |t: Instant| (LONG..LONG + Duration::from_millis(400)).contains(&t.elapsed());
        self.pressed.is_some() || self.looking.is_some_and(long)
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
        // (Pressed before it was known whether the graphics card is prepared.)
        if self.pressed.is_some() {
            if self.can_play() {
                self.play();
            } else if self.parts.is_some() {
                self.pressed = None;
            }
        }
        ui.deaf = self.ask.is_some() || self.catching.is_some();
        let names: Vec<String> = TABS.iter().map(|n| say(n).to_string()).collect();
        if let Some(n) = ui.tabs((12.0, 10.0, 756.0, 30.0), &names, self.tab) {
            (self.tab, self.custom_rate, self.turned) = (n, false, true);
            if !self.running {
                self.status = Default::default();
            }
        }
        match TABS[self.tab] {
            "Game" => self.game_page(&mut ui),
            "Key Bindings" => self.keys_page(&mut ui),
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
            let ask = if k.starts_with("controller.") { "Press the new button for {}. Esc keeps {}." } else { "Press the new key for {}. Esc keeps {}." };
            return (fill(ask, &[say(name), &now]), TEXT);
        }
        if let Some(h) = hint {
            return (h.clone(), DIM);
        }
        let looking = self.looking.filter(|l| l.elapsed() > LONG).map(|_| 0.0);
        let goes = match (&self.release, self.dlss, self.checking.or(looking), self.preparing) {
            (Release::Fetching(v, f), ..) => fill("Downloading version {}, {} %", &[v, &percent(*f)]),
            (Release::Installing, ..) => say("Installing...").into(),
            (_, Some(f), ..) => fill("Downloading DLSS, {} %", &[&percent(f)]),
            (_, _, Some(f), _) => fill("Checking the game's files, {} %", &[&percent(f)]),
            // (The first page has a row for that.)
            (_, _, _, Some(f)) if !self.status.1 && self.tab != 0 => fill("Preparing shaders, {} %", &[&percent(f)]),
            _ => String::new(),
        };
        if !goes.is_empty() {
            return (goes, TEXT);
        }
        match &self.release {
            Release::Offered(o) if self.status.0.is_empty() => (fill("Version {} is out.", &[&o.version]), TEXT),
            _ if self.measuring && self.suit => (say("Choosing settings for this PC...").into(), TEXT),
            _ => (self.status.0.clone(), if self.status.1 { BAD } else { TEXT }),
        }
    }
    /// The links there are now.
    fn links(&self) -> Vec<&'static (&'static str, &'static str, &'static str)> {
        LINKS.iter().filter(|l| l.0 != RESHELVE || self.reshelve).collect()
    }
    fn bottom(&mut self, ui: &mut Ui) {
        let busy = matches!(self.release, Release::Fetching(..) | Release::Installing);
        let mut l: Vec<(&str, &str, f32, bool)> = vec![("play", "Play", 120.0, self.can_play()), ("reset", "Reset Settings...", 130.0, !self.running), ("logs", "Open Logs", 100.0, true)];
        if self.package() {
            l.push(("remove", "Uninstall...", 110.0, !self.running && !busy));
        }
        match &self.release {
            Release::Offered(_) => l.push(("update", "Update", 88.0, !self.running)),
            Release::None if update::earlier(&self.root).is_some() => l.push(("back", "Undo Update", 100.0, !self.running)),
            _ => {}
        }
        // (At the row's right end.)
        let links = self.links();
        l.extend(links.iter().map(|(n, ..)| (*n, *n, LINK[links.len() - 1], true)));
        let first = l.len() - links.len();
        let mut places: Vec<(&str, f32)> = l.iter().map(|b| (say(b.1), b.2)).collect();
        let gap = bottom_row(&mut places, first, |t, large| if large { ui.width_large(t) } else { ui.width(t) });
        let mut x = LEFT;
        for (i, ((k, _, _, works), (n, w))) in l.iter().zip(&places).enumerate() {
            if i == first {
                x = x.max(LEFT + WIDE - places[first..].iter().map(|b| b.1).sum::<f32>() - gap * (links.len() - 1) as f32);
            }
            let what = if i >= first { say(links[i - first].2) } else { "" };
            if ui.button_for(id(k), (x, 548.0, *w, 36.0), n, i == 0, *works, what) {
                self.pressed(k);
            }
            x += w + gap;
        }
        // (After them: it may be one of them that the pointer is on.)
        let (said, colour) = self.line(&ui.hint);
        ui.label((LEFT, 518.0, WIDE, 20.0), &said, colour);
    }

    fn pressed(&mut self, k: &str) {
        match k {
            "play" => self.play(),
            "prepare" if self.preparing.is_some() => {
                self.leave_it();
                self.say("");
            }
            "prepare" => self.prepare(),
            "reset" => self.ask = asks(say("Put all settings back to default?").into(), &["Reset", "Cancel"], Then::Reset),
            "logs" => self.logs(),
            "dlss" if self.dlss.is_some() => {}
            "dlss" => self.ask = asks(say("DLSS needs a file from NVIDIA. Download it now? By doing so you accept NVIDIA's license.").into(), &["Download", "License", "Cancel"], Then::Dlss),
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
                if let Some((_, to, _)) = LINKS.iter().find(|(n, ..)| *n == k) {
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
            // (Or they go on being prepared.)
            (Then::PlayAnyway, 0) => self.prepare(),
            (Then::PlayAnyway, 1) => self.start(),
            (Then::Dlss, 0) => {
                self.dlss = Some(0.0);
                self.say("");
                // (Among the player's things: every later version finds it there.)
                self.work.dlss(self.paths.made.join(crate::dlss::FOLDER));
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
                Err(e) => self.fail(fill("The settings can't be saved. {}", &[&e])),
            },
            (Then::Remove, 0) => {
                let saves = self.saves();
                let r = crate::remove::remove(&self.root, &self.paths, a.tick.is_some_and(|t| t.1).then_some(&saves));
                let text = r.map_or_else(|e| fill("The port is removed. Delete the rest by hand. {}", &[&e]), |()| say("The port is removed.").into());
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
    /// A setting: a tick, or its name and what it is set to. What does nothing as things are is grey, and says why.
    fn row(&mut self, ui: &mut Ui, y: f32, key: &'static str) {
        if key == list::QUALITY_PRESET {
            let (label, help) = shown::QUALITY_LABEL;
            let mut names = shown::quality_names().to_vec();
            let now = list::quality(&self.settings);
            if now.is_none() {
                names.push(say("Custom").into());
            }
            if let Some(i) = self.list(ui, y, key, label, &names, now.unwrap_or(names.len() - 1), say(help)).filter(|i| *i < list::QUALITY.len()) {
                list::QUALITY[i].1.iter().for_each(|(k, v)| self.set(k, v));
            }
            return;
        }
        let Some(s) = self.settings.about(key).copied() else { return };
        let now = self.settings.get(key);
        let help = shown::help(&s, &self.here);
        // (DLSS didn't start: said here, and chosen once more it is tried again.)
        let again = key == UPSCALING && self.no_dlss && shown::Here::can(&self.here, key, trials::DLSS);
        let help = if again { say("DLSS couldn't start. Choose it again to try it once more.").to_string() } else { help };
        let mut v = shown::offered(&s, &now, &self.here);
        ui.off = shown::idle(key, &self.settings, &self.here).map(|why| say(why).to_string());
        // (One that can't be here has nothing to tick: it is shown, and says why.)
        if matches!(s.kind, Kind::Switch) && (v.len() == 2 || ui.off.is_some()) {
            if let Some(on) = ui.check(id(key), (LEFT, y + 1.0, 540.0, 22.0), say(s.label), now == "on", &help) {
                self.set(key, if on { "on" } else { "off" });
            }
            ui.off = None;
            return;
        }
        // (The best first.)
        if key == "graphics.render_scale" {
            v.reverse();
        }
        let mut names: Vec<String> = v.iter().map(|v| shown::called(&s, v, &self.here)).collect();
        if key == LIMIT {
            names.push(say("Custom...").into());
        }
        let at = v.iter().position(|x| *x == now).unwrap_or(0);
        ui.again = again;
        let chosen = self.list(ui, y, key, s.label, &names, at, &help).filter(|i| *i != at || v.get(*i).is_some_and(|x| x == trials::DLSS));
        ui.again = false;
        if let Some(i) = chosen {
            self.custom_rate = i >= v.len();
            if let Some(to) = v.get(i) {
                self.choose(key, to);
            }
        }
        ui.off = None;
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
        let keys: Vec<&'static str> = PAGES.iter().find(|p| p.name == name).map_or(&[][..], |p| p.keys).iter().copied().filter(|k| *k != LANGUAGE).collect();
        let step = STEPS[(keys.len() > MANY) as usize];
        for (i, k) in keys.into_iter().enumerate() {
            self.row(ui, FIRST + i as f32 * step, k);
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
        let check = say(if self.checking.is_some() { "Stop" } else { "Check Files" });
        let wide = (ui.width(check) + 20.0).max(96.0);
        let there = self.parts.as_ref().is_some_and(|l| game::code(l) != exit::NO_GAME) && !self.running;
        if there && ui.button(id("check"), (LEFT + WIDE - wide, 97.0, wide, 26.0), check, false, true) {
            if self.checking.is_some() { self.work.stop_checking() } else { self.look_at_game(true) }
        }
        let mut y = 102.0;
        let room = if there { WIDE - wide - 12.0 } else { WIDE };
        match self.parts.as_ref().map(|l| (game::wrong(l), game::odd(l))) {
            None => y += 16.0,
            Some((l, odd)) if l.is_empty() => {
                y = ui.paragraph(LEFT, y, room, &if self.whole { say("Every file is intact.").to_string() } else { fill("Game found, version {}", &[game::VERSION]) }, TEXT);
                // (A release that couldn't be tried, or something small that is missing in it.)
                y = self.about_files(ui, y + 2.0, room, &odd, TEXT);
            }
            Some((l, _)) => y = self.about_files(ui, y, room, &l, BAD),
        }
        // (A virus scanner may have taken it: Windows' own did in the owner's The Last Guardian port, and Play only stayed grey.)
        if !self.program.is_file() {
            y = ui.paragraph(LEFT, y + 2.0, WIDE, &fill("{} is missing. Unzip the whole download again.", &[&self.program.file_name().unwrap_or_default().to_string_lossy()]), BAD);
        }
        y = (y + 10.0).max(136.0);
        self.row(ui, y, LANGUAGE);
        y = self.about_shaders(ui, y + STEPS[0]) + 14.0;
        if let Some(on) = self.switch(ui, y, "Safe Mode", self.safe, "Starts once in a window with default settings.") {
            self.safe = on;
        }
        y += 30.0;
        if update::possible(&self.root) {
            if let Some(on) = self.switch(ui, y, "Check for Updates", self.updates(), "Looks for a new version when the launcher starts.") {
                let f = self.paths.user.join(NO_CHECK);
                let _ = if on { std::fs::remove_file(f) } else { files::replace(&f, b"") };
            }
            y += 30.0;
        }
        for (w, label) in [(Where::Desktop, "Desktop Shortcut"), (Where::Menu, if cfg!(windows) { "Start Menu Shortcut" } else { "App Menu Shortcut" })] {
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
    /// Whether the shaders are prepared, and the button that has it done, or stopped. How far down that goes.
    fn about_shaders(&mut self, ui: &mut Ui, y: f32) -> f32 {
        if !self.ready() {
            return y;
        }
        ui.label((LEFT, y, LIST.0 - LEFT - 8.0, 23.0), say("Shaders"), TEXT);
        let text = match (self.preparing, self.card) {
            (Some(f), _) => fill("Preparing shaders, {} %", &[&percent(f)]),
            (_, Card::Bare) => say("Not prepared yet, takes a few minutes").into(),
            (_, Card::Prepared) => say("Ready").into(),
            (_, Card::AsFarAsItGoes) => say("Ready, except for some shaders").into(),
            _ => String::new(),
        };
        let button = match (self.preparing, self.card) {
            (Some(_), _) => Some("Stop"),
            (_, Card::Bare) => Some("Prepare Shaders"),
            _ => None,
        };
        let mut wide = 0.0;
        if let Some(b) = button {
            wide = (ui.width(say(b)) + 20.0).max(96.0);
            if ui.button(id("prepare"), (LEFT + WIDE - wide, y - 1.0, wide, 26.0), say(b), false, self.preparing.is_some() || self.can_prepare()) {
                self.pressed("prepare");
            }
        }
        ui.label((LIST.0, y, WIDE + LEFT - LIST.0 - wide - 12.0, 23.0), &text, TEXT);
        y + 26.0
    }
    /// What there is to say of the game's files, with the names of those it is about. How far down that goes.
    fn about_files(&self, ui: &mut Ui, mut y: f32, room: f32, l: &[Wrong], colour: canvas::Colour) -> f32 {
        for w in l {
            y = ui.paragraph(LEFT, y, room, &w.says, colour) + 2.0;
            for f in w.files.iter().take(NAMED) {
                y = ui.paragraph(LEFT + 12.0, y, WIDE - 12.0, f, TEXT);
            }
            if w.files.len() > NAMED {
                y = ui.paragraph(LEFT + 12.0, y, WIDE - 12.0, say("The logs list all of them."), TEXT);
            }
        }
        y
    }
    /// More names than there is room for: all of them lie with the logs, until the files are right.
    fn name_files(&self, l: &[Part]) {
        let all: Vec<Wrong> = game::wrong(l).into_iter().chain(game::odd(l)).collect();
        let list = self.paths.logs().join(FILES_LIST);
        if !all.iter().any(|w| w.files.len() > NAMED) {
            let _ = std::fs::remove_file(list);
            return;
        }
        let text: String = all.iter().map(|w| format!("{}\r\n{}\r\n", w.says, w.files.iter().map(|f| format!("  {f}\r\n")).collect::<String>())).collect();
        let _ = std::fs::create_dir_all(self.paths.logs()).and_then(|()| files::replace(&list, text.as_bytes()));
    }
    /// The programs' picture as a file, for systems whose shortcuts want one.
    fn icon(&self) -> Option<PathBuf> {
        if cfg!(any(windows, target_os = "macos")) {
            return None;
        }
        let p = self.paths.user.join("icon.png");
        files::replace(&p, crate::icon::file()).ok().map(|()| p)
    }

    fn saves_page(&mut self, ui: &mut Ui) {
        let (own, folder) = (self.settings.get("saves.folder"), self.saves());
        match self.folder(ui, 64.0, "Save Folder", &folder.display().to_string(), if own.is_empty() { &["Choose...", "Open"] } else { &["Default", "Choose...", "Open"] }) {
            Some("Open") => {
                let _ = std::fs::create_dir_all(&folder);
                self.acts.push(Act::Open(folder.to_string_lossy().into_owned()));
            }
            Some("Default") => self.keep_saves_in(String::new()),
            Some(_) => self.acts.push(Act::Pick(For::Saves, Some(folder.clone()).filter(|f| f.is_dir()))),
            None => {}
        }
        let imported = self.imported.clone();
        if self.folder(ui, 100.0, "Import PS4 Save", &imported, &["Choose..."]).is_some() {
            if self.running { self.fail(say("Close the game first.")) } else { self.acts.push(Act::Pick(For::Import, None)) }
        }
        self.row(ui, 138.0, "saves.backups");
        let rows: Vec<Vec<String>> = self.backups.iter().map(|b| vec![fill("Backup of {}", &[&when(b.when)]), b.saves.len().to_string()]).collect();
        let head = say(if rows.is_empty() { "No Backup" } else { "Backups" }).to_string();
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
            match saves::restore(&b.folder, &folder, &self.paths.user.join(keeping::BACKUPS), SystemTime::now(), most, keeping::ours) {
                Ok(()) => self.say(fill("Restored the backup of {}.", &[&when])),
                Err(e) => self.fail(fill("The backup can't be restored. Nothing was changed. {}", &[&e.to_string()])),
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
        let buttons = [("change key", say("Change Key...").to_string(), for_keys.is_some()), ("change button", say("Change Button...").to_string(), for_pad.is_some()), ("reset keys", say("Reset Bindings").to_string(), true)];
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

    /// A value was chosen from its list.
    pub fn choose(&mut self, key: &str, to: &str) {
        match to {
            // (NVIDIA's file for it isn't here: it is offered right away, and DLSS is chosen once it is.)
            trials::DLSS if self.here.can.dlss_file => self.pressed("dlss"),
            // (It didn't start: tried as if nothing had been, right away by the look at the card, which nobody sees.)
            trials::DLSS if self.no_dlss => {
                Trials::at(&self.paths.made).again(trials::DLSS);
                self.no_dlss = false;
                self.set(key, to);
                if self.preparing.is_none() && self.card != Card::LookedAt {
                    self.card = Card::Unknown;
                    self.look_at_card();
                }
            }
            _ => self.set(key, to),
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The fullest rows there are (an update to be had, or one to be taken back, and both links) have room for all their words in every language, with the system's letters and with ours.
    #[test]
    fn the_fullest_row_has_room_in_every_language() {
        let mut bad = Vec::new();
        for (number, (name, file)) in config::texts::LANGUAGES.iter().enumerate() {
            let said = |t: &'static str| file.lines().filter_map(|l| l.split_once('\t')).find(|l| l.0 == t).map_or(t, |l| l.1);
            for (font, width) in crate::words::widths(number).iter().enumerate() {
                for (more, like) in [("Update", 88.0), ("Undo Update", 100.0)] {
                    let mut l = [("Play", 120.0), ("Reset Settings...", 130.0), ("Open Logs", 100.0), ("Uninstall...", 110.0), (more, like), (LINKS[0].0, LINK[1]), (LINKS[1].0, LINK[1])].map(|b| (said(b.0), b.1));
                    let gap = bottom_row(&mut l, 5, width);
                    let all = l.iter().map(|b| b.1).sum::<f32>() + 6.0 * gap;
                    // (Words that have less than that beside them end in dots.)
                    if all > WIDE + 0.1 || l.iter().enumerate().any(|(i, b)| b.1 < width(b.0, i == 0) + 7.9) {
                        bad.push(format!("{name}, {more}, {font}: {all:.0} of {WIDE:.0}"));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }
}
