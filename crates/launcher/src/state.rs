//! The launcher's pages, and what each of their rows does. Nothing here draws or knows of windows: `page` says what there is now, `done` takes what the player
//! did, `told` what the work in the background came to; what only the program can do (ask for a folder, play, end) comes back as `Act`.
//!
//! (After the owner's SOTC port, `crates/launcher/src/state.rs`.)

use crate::links::{self, Where};
use crate::look::Around;
use crate::words::{fill, say};
use crate::work::{NOT_THERE, Told, Work};
use config::game::{self, Part, State as Whole};
use config::keeping::{self, Save};
use config::paths::{How, Paths};
use config::shown::{self, Here};
use config::{exit, list};
use pages::{Book, Done, Page, Row, What};
use settings::Settings;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// What only the program can do.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Ask for a folder, beginning at this one.
    Folder(Option<PathBuf>),
    /// The window goes until the game has ended.
    Play,
    Open(PathBuf),
    Quit,
}

#[derive(Clone, Debug, PartialEq)]
enum At {
    Home,
    /// The game's files; within the first start or by itself.
    Game,
    Display,
    Shortcuts,
    Saves,
    Backups,
    /// This backup, asked about.
    Restore(usize),
    /// Saves found in a folder, asked about.
    Import(Vec<PathBuf>),
    Help,
    Reset,
    Remove,
    RemoveNow,
    Removed,
    /// The game ended other than it should.
    Stopped(u32),
    /// Play was pressed while the game is still being prepared.
    Almost,
}
/// The first start's steps.
const STEPS: [At; 3] = [At::Game, At::Display, At::Shortcuts];

/// What the launcher can take away: what it is, where, whether it goes unless the player says otherwise.
struct Thing {
    id: &'static str,
    label: &'static str,
    help: String,
    paths: Vec<PathBuf>,
    bytes: u64,
    goes: bool,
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
/// The screen the game would be on, as far as it is known here.
#[derive(Clone, Default)]
pub struct Screen {
    pub names: Vec<String>,
    pub sizes: Vec<[u32; 2]>,
    pub rates: Vec<u32>,
    pub size: Option<[u32; 2]>,
    pub rate: u32,
}
impl Here for Screen {
    fn sizes(&self) -> Vec<[u32; 2]> {
        self.sizes.clone()
    }
    fn rates(&self) -> Vec<u32> {
        self.rates.clone()
    }
    fn screens(&self) -> Vec<String> {
        self.names.clone()
    }
    fn own_size(&self) -> Option<[u32; 2]> {
        self.size
    }
    fn rate(&self) -> u32 {
        self.rate
    }
}

pub struct State {
    paths: Paths,
    /// The game's program and this one.
    iss: PathBuf,
    own: PathBuf,
    settings: Settings,
    pub screen: Screen,
    /// There is a settings file (else the first start hasn't been).
    there: bool,
    game: PathBuf,
    parts: Vec<Part>,
    whole: bool,
    checking: Option<f32>,
    looking: bool,
    measuring: bool,
    /// How much of what the graphics driver has to make is there; None: nothing is being made. And whether that is worth a word (with all there it is over at once).
    preparing: Option<f32>,
    since: Option<Instant>,
    /// The game begins when it is done.
    waits: bool,
    about: String,
    saves: Vec<Save>,
    backups: Vec<saves::Copies>,
    things: Vec<Thing>,
    /// The first start: which step.
    step: Option<usize>,
    at: At,
    book: Book,
    /// Where back leads, with the row that was chosen there.
    before: Vec<(At, usize)>,
    note: String,
    wrong: bool,
    /// What the folder asked for is for.
    asked: Asked,
}
#[derive(Clone, Copy, PartialEq)]
enum Asked {
    Game,
    Import,
}

fn press(id: &str, label: &str, help: &str, word: &str) -> Row {
    Row::new(id, say(label), say(help), What::Press(word.into()))
}
/// The same with a help text that is put together, and in the player's language already.
fn told(id: &str, label: &str, help: String, word: &str) -> Row {
    Row::new(id, say(label), &help, What::Press(word.into()))
}
fn off(mut r: Row, why: &str) -> Row {
    r.off = Some(say(why).into());
    r
}
fn switch(id: &str, label: &str, help: &str, on: bool, [no, yes]: [&str; 2]) -> Row {
    Row::new(id, say(label), help, What::Choice { text: say(if on { yes } else { no }).into(), before: on, after: !on })
}
fn size(bytes: u64) -> String {
    match bytes {
        0 => say("nothing").into(),
        1..1_048_576 => format!("{} KB", bytes.div_ceil(1024)),
        1_048_576..1_073_741_824 => format!("{} {}", bytes >> 20, say("MB")),
        _ => format!("{:.1} {}", bytes as f64 / 1_073_741_824.0, say("GB")),
    }
}
fn weigh(p: &Path) -> u64 {
    if p.is_file() {
        return std::fs::metadata(p).map_or(0, |m| m.len());
    }
    std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| if e.file_type().is_ok_and(|t| t.is_dir()) { weigh(&e.path()) } else { e.metadata().map_or(0, |m| m.len()) }).sum()
}
/// A time as the player's own clock had it, the way the pages in the game write it.
fn when(t: Option<SystemTime>) -> String {
    t.and_then(sys::time::on_the_wall).map_or(String::new(), |[y, m, d, h, min]| format!("{y}-{m:02}-{d:02}  {h:02}:{min:02}"))
}

/// The settings the launcher has too, for before the game starts; everything else is in the game.
const DISPLAY: [&str; 7] = ["display.window", "display.monitor", "display.resolution", "display.frame_limit", "display.v_sync", "graphics.smoothing", "graphics.render_scale"];

impl State {
    pub fn new(paths: Paths, own: PathBuf, screen: Screen, opened: Opened, work: &Work) -> State {
        let iss = own.with_file_name(format!("iss{}", std::env::consts::EXE_SUFFIX));
        let (settings, _) = list::open(&paths.settings());
        crate::words::choose(&settings.get("game.language"));
        let game = PathBuf::from(settings.get("game.folder"));
        let mut s = State {
            paths,
            iss,
            own,
            there: !settings.first(),
            settings,
            screen,
            game,
            parts: Vec::new(),
            whole: false,
            checking: None,
            looking: false,
            measuring: false,
            preparing: None,
            since: None,
            waits: false,
            about: String::new(),
            saves: Vec::new(),
            backups: Vec::new(),
            things: Vec::new(),
            step: None,
            at: At::Home,
            book: Book::default(),
            before: Vec::new(),
            note: String::new(),
            wrong: false,
            asked: Asked::Game,
        };
        s.look(work, false);
        s.gather();
        match opened {
            Opened::Ended(code) => s.at = At::Stopped(code),
            _ if !s.there || s.game.as_os_str().is_empty() => s.begin(0, work),
            Opened::ToPlay => {
                s.before.push((At::Home, 0));
                (s.at, s.waits) = (At::Almost, true);
            }
            Opened::ByThePlayer => {}
        }
        s.open();
        s
    }
    /// An earlier copy's things were taken over.
    pub fn taken(&mut self, t: &config::carry::Taken) {
        let from = config::paths::nobodys(&t.from.display().to_string());
        match &t.wrong {
            None => self.say(fill("Settings and saves were taken over from {}. Nothing there was changed.", &[&from]), false),
            Some(e) => self.say(fill("The settings and saves in {} couldn't all be taken over: {}. They are still there.", &[&from, &config::paths::nobodys(e)]), true),
        }
    }
    /// Looks at the game's folder in the background.
    fn look(&mut self, work: &Work, whole: bool) {
        self.looking = !whole;
        self.checking = whole.then_some(0.0);
        work.check(self.game.clone(), whole);
    }
    /// Where the saves lie, and the backups of them.
    fn dirs(&self) -> (PathBuf, PathBuf) {
        (keeping::folder(&self.paths.user, &self.settings.get("saves.folder")), self.paths.user.join(keeping::BACKUPS))
    }
    /// The saves and backups there are.
    fn gather(&mut self) {
        let (s, b) = self.dirs();
        self.saves = keeping::list(&s);
        self.backups = saves::copies(&b);
    }
    fn kept(&self) -> usize {
        self.settings.number("saves.backups").unwrap_or(0).max(1) as usize
    }
    /// The game's files are right: the graphics driver gets to work while the player looks round.
    fn prepare(&mut self, work: &Work) {
        if self.preparing.is_none() && self.ready() {
            (self.preparing, self.since) = (Some(0.0), Some(Instant::now()));
            work.prepare(self.iss.clone());
        }
    }
    /// How far that is, if it takes its time.
    fn prepared(&self) -> Option<f32> {
        self.preparing.filter(|p| *p < 1.0 && self.since.is_some_and(|t| t.elapsed() > Duration::from_millis(2500)))
    }
    fn ready(&self) -> bool {
        !self.parts.is_empty() && game::state(&self.parts) != Whole::Wrong
    }
    fn begin(&mut self, step: usize, work: &Work) {
        self.step = Some(step);
        self.at = STEPS[step].clone();
        self.before.clear();
        if STEPS[step] == At::Display && !self.there && !self.measuring {
            self.measure(work);
        }
    }
    fn measure(&mut self, work: &Work) {
        self.measuring = true;
        // (The size chosen for the picture counts, else the screen's.)
        work.measure(self.iss.clone(), self.settings.size("display.resolution").or(self.screen.size));
    }
    /// The page was opened: at its first row that does something.
    fn open(&mut self) {
        let p = self.page();
        self.book = Book::new(&p);
        // (Not at one that can't be used just now, if there is another; but Play is what the first page is for, and can be used in a moment.)
        if self.at != At::Home && p.rows.get(self.book.row).is_some_and(|r| r.off.is_some()) {
            self.book.row = p.rows.iter().position(|r| r.can_be_chosen() && r.off.is_none()).unwrap_or(self.book.row);
        }
    }
    fn go(&mut self, to: At) {
        self.before.push((std::mem::replace(&mut self.at, to), self.book.row));
        (self.note, self.wrong) = Default::default();
        self.open();
    }
    fn home(&mut self) {
        self.before.clear();
        self.at = At::Home;
        self.open();
    }
    fn back(&mut self) -> Option<Act> {
        (self.note, self.wrong) = Default::default();
        match (self.before.pop(), self.step) {
            (Some((at, row)), _) => {
                self.waits = false;
                self.at = at;
                self.open();
                self.book.row = row;
            }
            (None, Some(s)) if s > 0 => {
                self.step = Some(s - 1);
                self.at = STEPS[s - 1].clone();
                self.open();
            }
            (None, Some(_)) => return Some(Act::Quit),
            (None, None) if matches!(self.at, At::Home | At::Removed) => return Some(Act::Quit),
            (None, None) => self.home(),
        }
        None
    }
    /// What there is to say: a text of ours, or one that is put together already.
    fn say(&mut self, note: impl AsRef<str>, wrong: bool) {
        (self.note, self.wrong) = (say(note.as_ref()).to_string(), wrong);
    }
    /// Changes a setting, and the file.
    fn set(&mut self, key: &str, value: &str) {
        match self.settings.set(key, value) {
            Ok(_) => self.there = true,
            Err(e) => self.say(fill("The settings can't be written: {}", &[&config::paths::nobodys(&e)]), true),
        }
        if key == "game.language" {
            crate::words::choose(&self.settings.get(key));
        }
    }

    // --- The pages ---------------------------------------------------------------------------------------------------------------

    fn setting(&self, key: &str) -> Option<Row> {
        Some(shown::row(self.settings.about(key)?, self.settings.get(key), &self.screen))
    }
    pub fn page(&self) -> Page {
        let mut rows = Vec::new();
        let title;
        match &self.at {
            At::Home => {
                title = config::NAME;
                let play = press("play", "Play", "Starts the game.", "");
                rows.push(if self.ready() {
                    play
                } else if self.looking {
                    off(play, "The game's files are being looked at.")
                } else {
                    off(play, "The game's files aren't right. See Game Files.")
                });
                rows.push(told("game", "Game Files", format!("{}\n\n{}", self.verdict(), self.game.display()), &self.word()));
                rows.push(press("display", "Display", "What the game needs to know before it starts. Everything else is in the game itself: Options, PC Settings.", ""));
                rows.push(press("saves", "Saves", "Back them up, bring a backup back, or import saves from elsewhere.", &match self.saves.len() { 0 => say("none yet").to_string(), n => n.to_string() }));
                rows.push(press("help", "Help", "When something is wrong: safe mode, new settings, the logs. Shortcuts, and taking everything off this PC.", ""));
                rows.push(press("quit", "Quit", "Closes this window.", ""));
            }
            At::Game => {
                title = if self.step.is_some() { "Your Copy of the Game" } else { "Game Files" };
                let none = self.game.as_os_str().is_empty();
                rows.push(press(
                    "folder",
                    if none { "Choose the folder" } else { "Choose another folder" },
                    "The folder of your dump: the one with CUSA00004 and CUSA00004-patch in it, or the one with eboot.bin if you put the update into the game. Nothing is copied or changed: the game is played from there.",
                    "",
                ));
                if self.step.is_some() {
                    let next = press("next", "Continue", "The game's files are there and can be played.", "");
                    rows.push(if self.ready() { next } else { off(next, if self.looking { "The game's files are being looked at." } else { "First the game's files have to be right." }) });
                }
                if !self.parts.is_empty() && game::code(&self.parts) != exit::NO_GAME {
                    let whole = if self.checking.is_some() { "press to stop" } else if self.whole { "done" } else { "" };
                    rows.push(press(
                        "whole",
                        "Read every byte",
                        "Compares all 31 GB with how they should be. It takes from a few seconds to a few minutes, by how fast the disk is. Worth it when the game stops at the same place again and again.",
                        say(whole),
                    ));
                    rows.push(Row::heading(say("What is there")));
                    rows.extend(self.parts.iter().map(|p| Row::new(&format!("part {}", p.id), &p.name, &p.says, What::Press(p.word.clone()))));
                }
            }
            At::Display => {
                title = "Display";
                let wait = |r: Row| if self.measuring { off(r, "A moment: the graphics card is being looked at.") } else { r };
                if self.step.is_some() {
                    rows.push(wait(press("next", "Continue", "All of this can be changed at any time, here or in the game.", "")));
                }
                rows.extend(DISPLAY.iter().filter_map(|k| self.setting(k)).map(wait));
                rows.push(wait(shown::quality_row(&self.settings)));
                rows.extend(self.setting("game.language").map(wait));
                rows.push(press("measure", "Choose for this PC", "Looks at the graphics card, the processor and the memory, and sets the graphics by them.", say(if self.measuring { "looking" } else { "" })));
            }
            At::Shortcuts => {
                title = "Shortcuts";
                rows.push(press("next", "Finish", "Everything else is on the next page. The game is prepared for your graphics card meanwhile, once; you can play before that is done.", ""));
                self.shortcuts(&mut rows);
            }
            At::Saves => {
                title = "Saves";
                rows.push(press("backup", "Back up now", "Copies all your saves. The game makes such copies by itself too, at each start and while you play.", ""));
                rows.push(press("backups", "Bring back a backup", "Copies of all your saves, made at each start and while you play.", &self.backups.len().to_string()));
                rows.push(press("import", "Import a save", "Saves from a PS4 or an emulator, once they are decrypted. Choose the folder they lie in; each gets a place of its own, nothing is written over.", ""));
                rows.push(told("open saves", "Open the folder", self.dirs().0.display().to_string(), ""));
                if !self.saves.is_empty() {
                    rows.push(Row::heading(say("Your saves")));
                    rows.extend(self.saves.iter().enumerate().map(|(i, s)| {
                        let kind = say(if s.by_itself { "Written by the game itself at a checkpoint." } else { "Written by you." });
                        Row::new(&format!("save {i}"), &s.label, &[s.more.join("\n"), kind.into()].join("\n\n"), What::Press(when(s.time)))
                    }));
                }
            }
            At::Backups => {
                title = "Bring back a backup";
                rows.extend(self.backups.iter().enumerate().map(|(i, b)| Row::new(&format!("back {i}"), &when(Some(b.when)), &said_of(&b.saves), What::Press(b.saves.len().to_string()))));
                if rows.is_empty() {
                    rows.push(off(press("none", "There are no backups yet.", "Back up now makes one; the game makes them by itself while you play.", ""), "Back up now makes one; the game makes them by itself while you play."));
                }
            }
            At::Restore(i) => {
                title = "Bring back a backup";
                rows.push(press("no", "No", "Everything stays as it is.", ""));
                let l = self.backups.get(*i).map_or(String::new(), |b| said_of(&b.saves));
                rows.push(told("restore", "Yes", format!("{l}\n\n{}", say("Your saves of now are backed up first, then these take their place.")), ""));
            }
            At::Import(l) => {
                title = "Import a save";
                rows.push(press("no", "No", "Everything stays as it is.", ""));
                rows.push(told("bring", "Yes", format!("{}\n\n{}", said_of(l), say("Each gets a place of its own, nothing is written over.")), &l.len().to_string()));
            }
            At::Help => {
                title = "Help";
                let r = press("safe", "Start in safe mode", "Starts the game once with settings as on a PS4, in a window. Your own settings stay as they are. For when a setting keeps the game from starting.", "");
                rows.push(if self.ready() { r } else { off(r, "The game's files aren't right. See Game Files.") });
                rows.push(press("game", "Check the game's files", "Whether they are all there, and undamaged.", &self.word()));
                rows.push(press("reset", "Reset the settings", "All settings and keys as they come. The old ones are kept beside them.", ""));
                rows.push(press("logs", "Open the logs", "What the game wrote down each time it ran, the newest last. They hold no names and no personal folders.", ""));
                self.shortcuts(&mut rows);
                rows.push(press("remove", "Remove from this PC", "Takes away what the port has put on this PC: settings, prepared files, logs, shortcuts, and the saves only if you say so.", ""));
            }
            At::Reset => {
                title = "Reset the settings";
                rows.push(press("no", "No", "Everything stays as it is.", ""));
                rows.push(press("reset now", "Yes", "They are chosen anew for this PC. The old settings and keys are kept in the folder settings-before-reset.", ""));
            }
            At::Remove => {
                title = "Remove from this PC";
                rows.extend(self.things.iter().map(|t| {
                    let r = switch(t.id, t.label, &t.help, t.goes, ["stays", "goes"]);
                    if t.bytes == 0 { off(r, "There is none.") } else { r }
                }));
                let l = || self.things.iter().filter(|t| t.goes && t.bytes > 0);
                let r = press("removing", "Remove these", "Asks once more.", &size(l().map(|t| t.bytes).sum()));
                rows.push(if l().count() > 0 { r } else { off(r, "Nothing is chosen.") });
            }
            At::RemoveNow => {
                title = "Remove from this PC";
                rows.push(press("no", "No", "Everything stays as it is.", ""));
                let l: Vec<&str> = self.things.iter().filter(|t| t.goes && t.bytes > 0).map(|t| say(t.label)).collect();
                rows.push(told("remove now", "Yes", format!("{}\n\n{}", l.join("\n"), say("This can't be undone. Your copy of the game stays where it is.")), ""));
            }
            At::Removed => {
                title = "Removed";
                rows.push(press("open own", "Open this program's folder", "Delete it, and nothing of the port is left on this PC. Your copy of the game is where you put it.", ""));
                rows.push(press("quit", "Quit", "Closes this window.", ""));
            }
            At::Almost => {
                title = "Almost Ready";
                rows.push(press("wait", "Wait until it is done", "The game starts by itself then. What is made now is kept: it is needed once, and again after an update of the graphics driver.", ""));
                rows.push(press("play now", "Play now", "The rest is made while you play. Until then the game can stand still for a moment where something is seen for the first time.", ""));
                rows.push(press("no", "Back", "", ""));
            }
            At::Stopped(code) => {
                title = "The Game Stopped";
                let code = u8::try_from(*code).unwrap_or(255);
                if matches!(code, exit::NO_GAME | exit::GAME_UNUSABLE | exit::GAME_VERSION) {
                    rows.push(press("game", "Look at the game's files", "Which of them are missing or wrong, and what to do.", ""));
                }
                rows.push(press("play", "Start it again", "Starts the game.", ""));
                rows.push(press("safe", "Start in safe mode", "Starts the game once with settings as on a PS4, in a window. Your own settings stay as they are. For when a setting keeps the game from starting.", ""));
                if matches!(code, exit::CRASH | exit::CARD_LOST | exit::GAVE_UP) {
                    rows.push(press("game", "Check the game's files", "A damaged file can stop the game at the same place each time.", ""));
                }
                rows.push(press("last log", "Open its log", "The folder with what the game wrote down; the newest file is of this time. Send that one when you report it.", ""));
                rows.push(press("home", "Back to the start", "", ""));
            }
        }
        Page { name: format!("{:?}", std::mem::discriminant(&self.at)), title: say(title).into(), rows }
    }
    fn shortcuts(&self, rows: &mut Vec<Row>) {
        for (id, w) in [("link desktop", Where::Desktop), ("link menu", Where::Menu)] {
            if let Some(name) = links::name(w) {
                rows.push(switch(id, name, say("Leads to this window."), links::has(w), ["Off", "On"]));
            }
        }
    }
    /// How the game's files stand, in a word and in a line.
    fn word(&self) -> String {
        if let Some(p) = self.checking {
            return format!("{:.0} %", p * 100.0);
        }
        say(match (self.parts.is_empty(), self.ready()) {
            (true, _) if self.looking => "looking",
            (_, true) if self.whole => "undamaged",
            (_, true) => "all there",
            _ => "not right",
        })
        .into()
    }
    fn verdict(&self) -> String {
        match self.parts.iter().find(|p| p.state == Whole::Wrong) {
            Some(p) => format!("{}: {}.\n{}", p.name, p.word, p.says),
            None if self.parts.is_empty() => say("The game's files are being looked at.").into(),
            None => self.parts[0].says.clone(),
        }
    }

    pub fn around(&self) -> Around {
        let game_wrong = !self.looking && !self.ready() && !self.parts.is_empty() && !self.game.as_os_str().is_empty();
        let note = if !self.note.is_empty() {
            self.note.clone()
        } else {
            match &self.at {
                At::Game if self.step.is_some() && self.game.as_os_str().is_empty() => {
                    say("This port plays your own copy of the game: the European version, CUSA00004, with its update 1.07, dumped from your PS4 and decrypted with your own tools. It comes with nothing of the game.").into()
                }
                // (Its first line; the rest stands beside the part.)
                At::Game if game_wrong => self.verdict().replacen('\n', " ", 1).lines().next().unwrap_or_default().to_string(),
                At::Display if self.step.is_some() && !self.about.is_empty() => fill("Chosen for this PC and its {}. Change what you like.", &[self.about.split(" (").next().unwrap_or_default()]),
                At::Shortcuts => say("The game is ready to play.").into(),
                At::Restore(i) => fill("Bring back the saves of {}?", &[self.backups.get(*i).map_or(String::new(), |b| when(Some(b.when))).trim()]),
                At::Import(_) => say("Import these saves?").into(),
                At::Reset => say("Put all settings back to how they come?").into(),
                At::Remove => say("Choose what goes. Your copy of the game is never touched.").into(),
                At::RemoveNow => say("Really remove these?").into(),
                At::Almost if self.waits => say("The game starts as soon as it is prepared for your graphics card.").into(),
                At::Almost => say("The game is still being prepared for your graphics card.").into(),
                At::Stopped(NOT_THERE) => say("The game's program (iss) isn't beside this one. Unzip the whole download into one folder.").into(),
                At::Stopped(code) => {
                    let (what, todo) = exit::says(*code);
                    format!("{} {}", say(what), say(todo))
                }
                _ => String::new(),
            }
        };
        let step = self.step.map_or(String::new(), |s| fill("Step {} of {}", &[&(s + 1).to_string(), &STEPS.len().to_string()]));
        Around { note, wrong: self.wrong || self.note.is_empty() && self.at == At::Game && game_wrong, step, done: self.checking.or(self.prepared()), buttons: Vec::new(), version: match self.prepared().filter(|_| self.checking.is_none()) { Some(p) => fill("Preparing the game for your graphics card: {} %", &[&format!("{:.0}", (p * 100.0).floor())]), None => fill("Version {}", &[config::VERSION]) } }
    }
    pub fn book(&mut self) -> &mut Book {
        &mut self.book
    }
    /// Something moves by itself (a bar that fills).
    pub fn busy(&self) -> bool {
        self.checking.is_some()
    }
    fn play(&mut self, safe: bool, work: &Work) -> Option<Act> {
        work.stop();
        (self.note, self.wrong, self.waits, self.preparing) = Default::default();
        work.play(self.iss.clone(), safe);
        Some(Act::Play)
    }

    // --- What the player does ----------------------------------------------------------------------------------------------------

    pub fn done(&mut self, d: Done, work: &Work) -> Option<Act> {
        match d {
            Done::Back => return self.back(),
            Done::Turn(id, by) => self.turn(&id, by),
            Done::Pull(id, full) => {
                if let Some(v) = self.settings.about(&id).and_then(|s| shown::pulled(s, full)) {
                    self.set(&id, &v);
                }
            }
            Done::Reset(id) => {
                if let Some(v) = self.settings.about(&id).map(|s| s.default) {
                    self.set(&id, v);
                } else if id == shown::AT_ONE_STROKE {
                    shown::quality_turned(&self.settings, None).iter().for_each(|(k, v)| self.set(k, v));
                }
            }
            Done::Press(id) => return self.press(&id, work),
            Done::Chose | Done::Ask(_) | Done::Refuse => {}
        }
        None
    }
    fn turn(&mut self, id: &str, by: i32) {
        for (name, w) in [("link desktop", Where::Desktop), ("link menu", Where::Menu)] {
            if id == name {
                if let Err(e) = links::set(w, !links::has(w), &self.own, crate::picture(&self.paths).as_deref()) {
                    self.say(fill("The shortcut couldn't be changed: {}", &[&e]), true);
                }
                return;
            }
        }
        if let Some(t) = self.things.iter_mut().find(|t| t.id == id) {
            t.goes = !t.goes;
        } else if id == shown::AT_ONE_STROKE {
            shown::quality_turned(&self.settings, Some(by)).iter().for_each(|(k, v)| self.set(k, v));
        } else if let Some(s) = self.settings.about(id) {
            let v = shown::turned(s, self.settings.get(id), by, &self.screen);
            self.set(id, &v);
        }
    }
    fn press(&mut self, id: &str, work: &Work) -> Option<Act> {
        let now = SystemTime::now();
        match id {
            // (Close to its end it isn't worth a question.)
            "play" if self.prepared().is_some_and(|p| p < 0.98) => self.go(At::Almost),
            "play" | "safe" | "play now" => return self.play(id == "safe", work),
            "wait" => self.waits = true,
            "quit" => return Some(Act::Quit),
            "no" => return self.back(),
            "home" => self.home(),
            "game" => self.go(At::Game),
            "display" => self.go(At::Display),
            "saves" => {
                self.gather();
                self.go(At::Saves);
            }
            "help" => self.go(At::Help),
            "next" => {
                let s = self.step? + 1;
                (self.note, self.wrong) = Default::default();
                if s < STEPS.len() {
                    self.begin(s, work);
                } else {
                    self.step = None;
                    self.at = At::Home;
                }
                self.open();
            }
            "folder" => {
                self.asked = Asked::Game;
                return Some(Act::Folder(Some(self.game.clone()).filter(|d| d.is_dir())));
            }
            "whole" => {
                if self.checking.is_some() {
                    work.stop();
                } else {
                    self.look(work, true);
                }
            }
            "measure" if !self.measuring => self.measure(work),
            "backup" => {
                let (s, b) = self.dirs();
                match saves::copy(&s, &b, now, self.kept()) {
                    Ok(Some(_)) => self.say("All your saves are backed up.", false),
                    Ok(None) if self.saves.is_empty() => self.say("There are no saves yet.", false),
                    Ok(None) => self.say("Nothing has changed since the last backup.", false),
                    Err(e) => self.say(fill("Nothing was backed up: {}", &[&e.to_string()]), true),
                }
                self.gather();
            }
            "backups" => self.go(At::Backups),
            "import" => {
                self.asked = Asked::Import;
                return Some(Act::Folder(None));
            }
            "open saves" => {
                let d = self.dirs().0;
                let _ = std::fs::create_dir_all(&d);
                return Some(Act::Open(d));
            }
            "restore" => {
                let At::Restore(i) = self.at else { return None };
                let (s, b) = self.dirs();
                let r = self.backups.get(i).map(|x| saves::restore(&x.folder, &s, &b, now, self.kept()));
                // (Past the list of backups, to the saves.)
                self.before.pop();
                self.back();
                match r {
                    Some(Ok(())) => self.say("These saves are back. What they replaced is among the backups.", false),
                    Some(Err(e)) => self.say(format!("{} ({e})", say("That didn't work. Nothing was changed.")), true),
                    None => {}
                }
                self.gather();
            }
            "bring" => {
                let At::Import(l) = self.at.clone() else { return None };
                let to = self.dirs().0;
                let r: Vec<Result<(), String>> = l.iter().map(|s| keeping::taken(s, &to)).collect();
                self.back();
                match r.iter().find_map(|r| r.as_ref().err()) {
                    None => self.say("They can be loaded in the game now.", false),
                    Some(e) => self.say(fill("{} of {} were imported. {}", &[&r.iter().filter(|r| r.is_ok()).count().to_string(), &l.len().to_string(), say(e)]), true),
                }
                self.gather();
            }
            "reset" => self.go(At::Reset),
            "reset now" => {
                let r = list::reset(&self.settings);
                self.back();
                match r {
                    Ok(_) => {
                        self.say("The settings are as they come, chosen for this PC.", false);
                        self.measure(work);
                    }
                    Err(e) => self.say(fill("The settings can't be written: {}", &[&config::paths::nobodys(&e)]), true),
                }
            }
            "logs" | "last log" => {
                let d = if self.paths.how == How::OneFolder { self.paths.user.clone() } else { self.paths.logs() };
                let _ = std::fs::create_dir_all(&d);
                return Some(Act::Open(d));
            }
            "remove" => {
                self.things = self.things();
                self.go(At::Remove);
            }
            "removing" => self.go(At::RemoveNow),
            "remove now" => {
                let mut bad = Vec::new();
                for p in self.things.iter().filter(|t| t.goes).flat_map(|t| &t.paths) {
                    let r = if p.is_dir() { std::fs::remove_dir_all(p) } else if p.exists() { std::fs::remove_file(p) } else { Ok(()) };
                    bad.extend(r.err().map(|e| format!("{} ({e})", config::paths::nobodys(&p.display().to_string()))));
                }
                // (The folders themselves, where nothing is left in them.)
                let _ = std::fs::remove_file(self.paths.user.join("running.lock"));
                for d in [&self.paths.user, &self.paths.made] {
                    let _ = std::fs::remove_dir(d);
                }
                self.before.clear();
                self.at = At::Removed;
                self.open();
                if bad.is_empty() { self.say("What you chose is gone.", false) } else { self.say(fill("Some of it couldn't be removed: {}", &[&bad.join(", ")]), true) }
            }
            "open own" => return self.own.parent().map(|d| Act::Open(d.to_path_buf())),
            _ => {
                if let Some(i) = id.strip_prefix("back ").and_then(|n| n.parse().ok()).filter(|i| *i < self.backups.len()) {
                    self.go(At::Restore(i));
                }
            }
        }
        None
    }
    /// What the port has put on this PC.
    fn things(&self) -> Vec<Thing> {
        let (saves, backups) = self.dirs();
        let links: Vec<PathBuf> = [Where::Desktop, Where::Menu].into_iter().filter(|w| links::has(*w)).filter_map(links::place).collect();
        let at = |p: &Path| p.display().to_string();
        let thing = |id, label, help: String, paths: Vec<PathBuf>, goes| {
            let bytes = paths.iter().map(|p| weigh(p)).sum();
            Thing { id, label, help, paths, bytes, goes: goes && bytes > 0 }
        };
        vec![
            thing("made", "Prepared files and logs", format!("{}\n\n{}", say("What the game makes again when it is needed."), at(&self.paths.made)), self.paths.makes(), true),
            thing("sets", "Settings and keys", at(&self.paths.user), self.paths.sets(), true),
            thing("links", "Shortcuts", say("On the desktop and in the menu of programs.").into(), links, true),
            thing("saves", "Saves and their backups", format!("{}\n\n{}\n{}", say("Everything you have played."), at(&saves), at(&backups)), vec![saves, backups, self.paths.user.join(keeping::IMPORT), self.paths.user.join("download"), self.paths.user.join("trophies.txt")], false),
        ]
    }

    // --- What the work came to ---------------------------------------------------------------------------------------------------

    pub fn told(&mut self, t: Told, work: &Work) -> Option<Act> {
        match t {
            Told::SoFar(p) => self.checking = self.checking.map(|_| p),
            Told::Checked { dir, parts, whole } => {
                if dir != self.game {
                    return None;
                }
                self.looking = false;
                self.checking = self.checking.take().filter(|_| !whole);
                // (Ended before it was through: what was known before still holds.)
                let Some(parts) = parts else {
                    self.say("Reading was stopped.", false);
                    return None;
                };
                (self.parts, self.whole) = (parts, whole);
                if whole {
                    let bad = self.parts.iter().any(|p| p.state == Whole::Wrong);
                    self.say(if bad { "Not everything is as it should be: what is wrong stands beside each part." } else { "Every byte is as it should be." }, bad);
                } else if self.step == Some(0) && self.ready() {
                    // (On to the row that goes on.)
                    self.book.row = self.page().rows.iter().position(|r| r.id == "next").unwrap_or(0);
                }
                // (The first start remembers the folder only once it goes on: `Measured`.)
                if self.there {
                    self.prepare(work);
                }
            }
            Told::Measured(r) => {
                self.measuring = false;
                match r {
                    Ok((set, about)) => {
                        // (What it leaves out is to be as it comes.)
                        let own = ["graphics.render_scale", "graphics.smoothing", "graphics.texture_filtering", "graphics.shadows", "graphics.shadow_distance", "graphics.detail_distance", "graphics.texture_detail"];
                        for k in own.iter().filter(|k| !set.iter().any(|s| s.0 == **k)) {
                            let v = self.settings.about(k).map_or("", |s| s.default);
                            self.set(k, v);
                        }
                        set.iter().for_each(|(k, v)| self.set(k, v));
                        self.about = about;
                    }
                    Err(e) => self.say(fill("The graphics card didn't answer; the settings are as on a PS4. ({})", &[&e]), true),
                }
                // (With the folder, which was only remembered so far, the first start is done as far as the files go.)
                let game = self.game.display().to_string();
                self.set("game.folder", &game);
                if self.at == At::Display && self.step.is_some() {
                    self.book.row = 0;
                }
                self.prepare(work);
            }
            Told::Preparing(p) => self.preparing = self.preparing.map(|_| p),
            Told::Prepared(code) => {
                // (However it went: what is missing is made while playing. But a card that can't do it is better known now than at Play.)
                self.preparing = Some(1.0);
                if code == exit::GRAPHICS as u32 {
                    let (what, todo) = exit::says(code);
                    self.say(format!("{} {}", say(what), say(todo)), true);
                    self.waits = false;
                }
                if std::mem::take(&mut self.waits) {
                    return self.play(false, work);
                }
            }
            Told::Ended(code) => {
                self.gather();
                if code == exit::FINE as u32 {
                    return Some(Act::Quit);
                }
                self.before.clear();
                self.step = None;
                self.at = At::Stopped(code);
                (self.note, self.wrong) = Default::default();
                // (The player may have changed things in the game.)
                let _ = self.settings.look();
                self.look(work, false);
                self.open();
            }
            Told::Folder(None) => {}
            Told::Folder(Some(d)) => match self.asked {
                Asked::Game => {
                    (self.note, self.wrong) = Default::default();
                    if game::find(&d).is_empty() {
                        self.say("There is no game in this folder: neither in it nor in a folder in it is an eboot.bin.", true);
                        return None;
                    }
                    self.game = d;
                    self.parts.clear();
                    self.whole = false;
                    if self.there {
                        let game = self.game.display().to_string();
                        self.set("game.folder", &game);
                    }
                    self.look(work, false);
                }
                Asked::Import => {
                    let l: Vec<PathBuf> = saves::found(&d, keeping::FILE);
                    if l.is_empty() {
                        self.say("There is no save of this game in that folder.", true);
                    } else if !l.iter().any(|s| keeping::open(s)) {
                        self.say("It isn't a save of this game, or it is still encrypted.", true);
                    } else {
                        self.go(At::Import(l.into_iter().filter(|s| keeping::open(s)).collect()));
                    }
                }
            },
        }
        None
    }
}

/// Several saves in words: each once, by what the game called it.
fn said_of(l: &[PathBuf]) -> String {
    let mut names: Vec<String> = l.iter().map(|s| keeping::describe(s).label).collect();
    names.sort();
    names.dedup();
    names.join("\n")
}
