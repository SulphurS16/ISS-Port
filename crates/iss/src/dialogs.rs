//! The screens the game asks the PS4's system for, inside its own picture: lists of saves, questions, messages, errors.
//!
//! The engine opens one on a thread of its own (0x1e5720 to 0x1e6140 for saves), then looks four times a second whether it is over, while its main thread goes
//! on drawing. So the system's calls are answered here as they are meant (`Open` notes what is asked, `UpdateStatus` says that it is still open, `GetResult`
//! what the player chose), and `pages` shows what is open with the game's own letters and hears the player's hands meanwhile.

use crate::{paper::Theirs, say, saves};
use ::pages::{Draw, Letters, Look, Page, Rect, Row, Style, What};
use config::texts::{fill, say as words, upper};
use host::for_game;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The system's words for how a screen stands.
const NONE: i32 = 0;
const READY: i32 = 1;
const OPEN: i32 = 2;
const OVER: i32 = 3;
/// Its kinds of screens for saves.
const LIST: i32 = 1;
const MESSAGE: i32 = 2;
const SYSTEMS: i32 = 3;
const FAILED: i32 = 4;
/// What the player did: took something, or went back; and which button that was.
const TOOK: i32 = 0;
const WENT_BACK: i32 = 1;
const YES: i32 = 1;
const NO: i32 = 2;
/// With no picture to show it on for so long the question answers itself: with what does no harm.
const NOBODY: Duration = Duration::from_secs(4);

#[derive(Clone, PartialEq, Debug)]
enum Asked {
    /// One of these saves (their names); whether a new one may be made instead.
    Saves { saving: bool, names: Vec<String>, new: bool },
    /// Something to read, and what can be answered: how it is called, which button it is.
    Message { title: String, text: String, answers: Vec<(&'static str, i32)> },
}
#[derive(Clone, PartialEq, Debug, Default)]
struct Answer {
    how: i32,
    button: i32,
    /// The save's name; nothing: a new one.
    name: String,
}
struct Screen {
    status: i32,
    kind: i32,
    asked: Option<Asked>,
    answer: Answer,
    since: Option<Instant>,
    /// It was shown last.
    seen: Option<Instant>,
    /// Goes up with each that is opened.
    number: u32,
}
static SCREEN: Mutex<Screen> = Mutex::new(Screen { status: NONE, kind: 0, asked: None, answer: Answer { how: 0, button: 0, name: String::new() }, since: None, seen: None, number: 0 });

fn open(kind: i32, asked: Asked) {
    say!("the game asks: {asked:?}");
    let mut s = SCREEN.lock().unwrap();
    (s.status, s.kind, s.asked, s.answer) = (OPEN, kind, Some(asked), Answer::default());
    (s.since, s.seen) = (Some(Instant::now()), None);
    s.number += 1;
}
impl Screen {
    fn close(&mut self, answer: Answer) {
        if self.asked.take().is_some() {
            say!("answered: {answer:?}");
            (self.status, self.answer) = (OVER, answer);
        }
    }
    /// What leaves everything as it is: back, or the only answer there is. (Back isn't "no": asked whether to save before a new game begins, that would
    /// begin it without saving. The engine takes it as "don't do any of it", 0x1e5720 gives it -1.)
    fn back(&mut self) {
        let answer = match &self.asked {
            Some(Asked::Message { answers, .. }) if answers.len() == 1 => Answer { how: TOOK, button: answers[0].1, name: String::new() },
            _ => Answer { how: WENT_BACK, button: 0, name: String::new() },
        };
        self.close(answer);
    }
}

// --- For the pages ------------------------------------------------------------------------------------------------------------------------

/// The number of the screen that is open now.
pub fn wanted() -> Option<u32> {
    let s = SCREEN.lock().unwrap();
    s.asked.is_some().then_some(s.number)
}
/// Whether it is a list, which stands where the game's list of options is.
pub fn lists() -> bool {
    matches!(SCREEN.lock().unwrap().asked, Some(Asked::Saves { .. }))
}
/// What it says, as a page: its rows are what can be chosen.
pub fn page() -> Page {
    let press = |id: &str, label: &str, value: String, help: &str| Row::new(id, words(label), words(help), What::Press(value));
    match &SCREEN.lock().unwrap().asked {
        Some(Asked::Saves { saving, names, new }) => {
            let title = if *saving { "Save Game" } else { "Load Game" };
            let mut rows = vec![Row::heading(&upper(words(if *saving { "Save to" } else { "Saves" })))];
            if *new {
                rows.push(press("new", "New save", String::new(), "Keeps all other saves as they are."));
            }
            for n in names {
                let a = saves::about(n);
                rows.push(press(&format!("save {n}"), &a.title, a.when.clone(), &format!("{}\n{}\n{}", a.detail, words(&a.kind), a.when)));
            }
            if rows.len() == 1 {
                rows.push(press("back", "Back", String::new(), "There is no save yet."));
            }
            Page { name: "dialog".into(), title: words(title).into(), rows }
        }
        Some(Asked::Message { title, answers, .. }) => {
            Page { name: "dialog".into(), title: title.clone(), rows: answers.iter().map(|(t, b)| press(&format!("answer {b}"), t, String::new(), "")).collect() }
        }
        None => Page::default(),
    }
}
/// A row was taken.
pub fn pressed(id: &str) {
    let mut s = SCREEN.lock().unwrap();
    match id.split_once(' ') {
        Some(("save", name)) => s.close(Answer { how: TOOK, button: YES, name: name.into() }),
        Some(("answer", b)) => s.close(Answer { how: TOOK, button: b.parse().unwrap_or(YES), name: String::new() }),
        _ if id == "new" => s.close(Answer { how: TOOK, button: YES, name: String::new() }),
        _ => s.back(),
    }
}
/// The player went back.
pub fn back() {
    SCREEN.lock().unwrap().back();
}
/// How it looks: a list of saves as the settings do; a message on a panel of its own in the middle, its answers below. (The panel, and what is written on it.)
pub fn look(usual: Look, strength: f32) -> (Look, Option<(Rect, Vec<Draw>)>) {
    let mut s = SCREEN.lock().unwrap();
    s.seen = Some(Instant::now());
    let Some(Asked::Message { title, text, answers }) = &s.asked else { return (usual, None) };
    const WIDE: f32 = 470.0;
    let line = Theirs.line(usual.help_text) * 1.05;
    let lines = ::pages::draw::wrapped(&Theirs, usual.help_text, text, WIDE * 2.0 - 96.0);
    let high = 150.0 + lines.len() as f32 * line + answers.len() as f32 * usual.step;
    let panel = Rect::new(-WIDE, -high * 0.5, WIDE, high * 0.5);
    let mut out = Vec::new();
    let faded = |c: [f32; 4]| [c[0], c[1], c[2], c[3] * strength];
    let head = Style { font: usual.heading.font, size: usual.heading.size * 1.2 };
    out.push(Draw::Text { x: panel.left + 48.0, y: panel.top - 48.0, style: head, colour: faded(usual.accent), text: upper(title), clip: panel });
    for (i, t) in lines.into_iter().enumerate() {
        out.push(Draw::Text { x: panel.left + 48.0, y: panel.top - 100.0 - i as f32 * line, style: usual.help_text, colour: faded(usual.headings), text: t, clip: panel });
    }
    let list = Rect::new(panel.left, panel.bottom + 12.0, panel.right, panel.bottom + 28.0 + answers.len() as f32 * usual.step);
    (Look { list, first: usual.step * 0.5 + 6.0, label_in: 48.0, value_in: 48.0, help: Rect::new(5000.0, 0.0, 5001.0, 1.0), ..usual }, Some((panel, out)))
}

// --- For the game -------------------------------------------------------------------------------------------------------------------------

/// How it stands; with nothing drawn that could show it, it answers itself.
fn status() -> i32 {
    let mut s = SCREEN.lock().unwrap();
    if s.asked.is_some() && s.seen.or(s.since).is_some_and(|t| t.elapsed() > NOBODY) {
        say!("nothing is drawn that could show the question");
        s.back();
    }
    s.status
}
fn at<T: Copy>(p: usize, by: usize) -> T {
    // SAFETY: what the game hands the system: its own description of a screen, as the system lays it out.
    unsafe { ((p + by) as *const T).read_unaligned() }
}
/// A text of the game's that ends with nought. (None: nothing there.)
fn text(p: usize) -> Option<String> {
    // SAFETY: as above.
    (p != 0).then(|| unsafe { clib::string(p as *const u8) }).filter(|t| !t.is_empty())
}
/// The buttons by the system's number for them.
fn answers(kind: i32) -> Vec<(&'static str, i32)> {
    match kind {
        1 => vec![("Yes", YES), ("No", NO)],
        3 => vec![("OK", YES), ("Cancel", NO)],
        _ => vec![("OK", YES)],
    }
}
/// The system's own messages about saves, by their number; `what`: 1 saving, 2 loading, 3 deleting.
fn systems(number: i32, what: i32) -> (&'static str, bool) {
    match (number, what) {
        (1, _) => ("There are no saves.", false),
        (2, 2) => ("Do you want to load this save?", true),
        (2, 3) => ("Do you want to delete this save?", true),
        (2, _) => ("Do you want to save the game?", true),
        (3, _) => ("Do you want to overwrite this save?", true),
        (4 | 8, _) => ("There is not enough free space to save the game.", false),
        (6, _) => ("This save is damaged and can't be used.", false),
        (7, 2) => ("The game was loaded.", false),
        (7, 3) => ("The save was deleted.", false),
        (7, _) => ("The game was saved.", false),
        _ => ("Please wait.", false),
    }
}
/// What a description of a screen for saves asks.
fn asked(p: usize) -> (i32, Asked) {
    let (kind, what): (i32, i32) = (at(p, 0x34), at(p, 0x38));
    let title = ["Saves", "Save Game", "Load Game", "Delete Save"][what.clamp(0, 3) as usize];
    let title = words(title).to_string();
    let part = |by: usize| -> usize { at(p, by) };
    let message = |text: String, answers: Vec<(&'static str, i32)>| Asked::Message { title: title.clone(), text, answers };
    let a = match kind {
        LIST => {
            let items = part(0x48);
            let (names, n, new): (usize, u32, usize) = if items == 0 { (0, 0, 0) } else { (at(items, 0x10), at(items, 0x18), at(items, 0x20)) };
            let names = (0..if names == 0 { 0 } else { n as usize }).filter_map(|i| text(names + i * 0x20)).collect();
            Asked::Saves { saving: what == 1, names, new: new != 0 }
        }
        MESSAGE => {
            let m = part(0x50);
            message(text(if m == 0 { 0 } else { at(m, 8) }).unwrap_or_default(), answers(if m == 0 { 0 } else { at(m, 0) }))
        }
        SYSTEMS => {
            let m = part(0x58);
            let (t, question) = systems(if m == 0 { 0 } else { at(m, 0) }, what);
            message(words(t).into(), answers(question as i32))
        }
        _ => {
            let m = part(0x60);
            message(fill("Something went wrong with this save ({}).", &[&format!("0x{:08X}", if m == 0 { 0 } else { at::<u32>(m, 0) })]), answers(0))
        }
    };
    (if (LIST..=FAILED).contains(&kind) { kind } else { MESSAGE }, a)
}

for_game! {
    fn begin() -> i32 {
        SCREEN.lock().unwrap().status = READY;
        0
    }
    fn end() -> i32 {
        let mut s = SCREEN.lock().unwrap();
        (s.status, s.asked) = (NONE, None);
        0
    }
    fn stands() -> i32 {
        status()
    }
    fn saves_open(p: usize) -> i32 {
        let (kind, a) = asked(p);
        open(kind, a);
        0
    }
    /// The kind, what the player did, the button; the save's name and what it says about itself go where the game has room for them.
    fn saves_result(to: usize) -> i32 {
        let s = SCREEN.lock().unwrap();
        // SAFETY: the game's room for the answer.
        unsafe {
            let put = |by: usize, v: i32| ((to + by) as *mut i32).write_unaligned(v);
            put(0, s.kind);
            put(4, s.answer.how);
            put(8, s.answer.button);
            let name = ((to + 0x10) as *const *mut [u8; 32]).read_unaligned();
            if !name.is_null() {
                let mut n = [0u8; 32];
                let t = &s.answer.name.as_bytes()[..s.answer.name.len().min(31)];
                n[..t.len()].copy_from_slice(t);
                name.write_unaligned(n);
            }
        }
        0
    }
    fn message_open(p: usize) -> i32 {
        // (Its own message; of the system's others the game has none.)
        let m: usize = at(p, 0x40);
        let a = Asked::Message { title: words("Message").into(), text: text(if m == 0 { 0 } else { at(m, 8) }).unwrap_or_default(), answers: answers(if m == 0 { 0 } else { at(m, 0) }) };
        open(MESSAGE, a);
        0
    }
    fn error_open(p: usize) -> i32 {
        open(FAILED, Asked::Message { title: words("Error").into(), text: fill("Something went wrong ({}).", &[&format!("0x{:08X}", at::<u32>(p, 4))]), answers: answers(0) });
        0
    }
    /// The saves whose name is like the one asked for (% stands for anything): how many there are, and their names, as far as there is room.
    fn search(what: usize, to: usize) -> i32 {
        let like = text(at(what, 0x10)).unwrap_or("%".into());
        let l = saves::like(&like);
        // SAFETY: the game's room for the answer.
        unsafe {
            let (names, room): (*mut [u8; 32], u32) = (at(to, 8), at(to, 0x10));
            (to as *mut u32).write_unaligned(l.len() as u32);
            let n = if names.is_null() { 0 } else { l.len().min(room as usize) };
            for (i, name) in l.iter().take(n).enumerate() {
                let mut b = [0u8; 32];
                b[..name.len().min(31)].copy_from_slice(&name.as_bytes()[..name.len().min(31)]);
                names.add(i).write_unaligned(b);
            }
            ((to + 0x14) as *mut u32).write_unaligned(n as u32);
        }
        0
    }
}
crate::system! {
    sceSaveDataDialogInitialize = begin as *const () as usize,
    sceSaveDataDialogOpen = saves_open as *const () as usize,
    sceSaveDataDialogUpdateStatus = stands as *const () as usize,
    sceSaveDataDialogGetResult = saves_result as *const () as usize,
    sceSaveDataDialogTerminate = end as *const () as usize,
    sceSaveDataDirNameSearch = search as *const () as usize,
    sceMsgDialogInitialize = begin as *const () as usize,
    sceMsgDialogOpen = message_open as *const () as usize,
    sceMsgDialogUpdateStatus = stands as *const () as usize,
    sceErrorDialogInitialize = begin as *const () as usize,
    sceErrorDialogOpen = error_open as *const () as usize,
    sceErrorDialogUpdateStatus = stands as *const () as usize,
    sceErrorDialogTerminate = end as *const () as usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A description as the engine fills it (0x1e6140): a list of two saves and a new one.
    #[test]
    fn a_list_is_read_and_answered() {
        let mut names = [[0u8; 32]; 2];
        names[0][..15].copy_from_slice(b"infamousssUser0");
        names[1][..15].copy_from_slice(b"infamousssUser3");
        let new = [0usize; 3];
        let mut items = [0u64; 16];
        items[2] = names.as_ptr() as u64;
        items[3] = 2;
        items[4] = new.as_ptr() as u64;
        let mut p = [0u64; 0x98 / 8];
        p[0x30 / 8] = 0x98 | 1 << 32;
        p[0x38 / 8] = 1;
        p[0x48 / 8] = items.as_ptr() as u64;
        let (kind, a) = asked(p.as_ptr() as usize);
        assert_eq!((kind, &a), (LIST, &Asked::Saves { saving: true, names: vec!["infamousssUser0".into(), "infamousssUser3".into()], new: true }));
        let mut s = Screen { status: OPEN, kind, asked: Some(a), answer: Answer::default(), since: None, seen: None, number: 1 };
        s.back();
        assert_eq!((s.status, s.answer.how), (OVER, WENT_BACK));
    }
    /// A question of the system's: whether to overwrite; back is no answer to it. What can only be read is over with its only answer.
    #[test]
    fn back_does_no_harm() {
        let system = [3u64, 0];
        let mut p = [0u64; 0x98 / 8];
        p[0x30 / 8] = 0x98 | 3 << 32;
        p[0x38 / 8] = 1;
        p[0x58 / 8] = system.as_ptr() as u64;
        let (kind, a) = asked(p.as_ptr() as usize);
        let mut s = Screen { status: OPEN, kind, asked: Some(a), answer: Answer::default(), since: None, seen: None, number: 1 };
        s.back();
        assert_eq!((s.kind, s.answer.how, s.answer.button), (SYSTEMS, WENT_BACK, 0));
        s.asked = Some(Asked::Message { title: String::new(), text: String::new(), answers: answers(0) });
        s.back();
        assert_eq!((s.answer.how, s.answer.button), (TOOK, YES));
    }
}
