//! The mouse's pointer in the game's own menus.
//!
//! The engine's menus know items and a focus (`menus`), but most of this game's keep both in their scripts, which look at the pad. So the pointer works them by
//! what can be seen of them:
//!
//! * **What a button's sign stands on can be clicked** ("(X) Details", "(O) Back", the pages beside a page): every text of the open menu that has a sign in it is
//!   that button.
//! * **The list of options**: the row under the pointer becomes the chosen one (the yellow one) by as many "up"s or "down"s as lie between them. A click presses
//!   it, takes the next value, or sets a bar to where the pointer is.
//! * **The pause menu's three cards**: a click on one that lies behind brings it to the front, one on the front one opens it.
//! * **The map**: it is taken hold of and pulled along; a click brings a place under its cursor, one on the cursor is the button that confirms; the wheel goes
//!   closer and farther.
//! * **The powers**: what the pointer is on is chosen, a click on it buys it, the chart is pulled along or rolled by the wheel.
//!
//! All of it goes by the units of the menu that is open: as if that had the game's own size (`menus::size_of`), whatever size the player gave it.
//!
//! Everything here runs on the game's main thread, before the engine works its menu. (After the owner's First Light port, `crates/ifl/src/pointer.rs`.)

use crate::menus;
use crate::pads::{self, button};
use host::{for_game, ours, theirs};
use pages::Rect;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

fn get<T: Copy>(at: usize) -> T {
    // SAFETY: a field of an object of the engine's, or a word of its data.
    unsafe { (at as *const T).read_unaligned() }
}
fn put<T>(at: usize, v: T) {
    // SAFETY: a field of an object of the engine's, on its main thread.
    unsafe { (at as *mut T).write_unaligned(v) }
}
// (`strong`: how strong a thing's part is drawn; `stands`: where a part stands.)
theirs! {
    strong: 0x562850, fn(usize, i32) -> f32;
    stands: 0x5ab1f0, fn(*mut [[f32; 4]; 4], usize) -> usize;
}

/// Where a thing is, in the units of the menu it hangs on.
fn place_of(o: usize) -> [f32; 2] {
    let size = menus::size_of(o);
    menus::place_of(o).map(|v| v / size)
}
/// The list on the page of options, and its rows: one to press, one with values, one with a bar.
const LIST: u64 = 0xffbd_6b92_06f5_3740;
const ROWS: [(u64, Kind); 3] = [(0x8283_4ad6_9c0b_64b8, Kind::Press), (0x7dcc_9708_afae_190b, Kind::Values), (0x8283_4aff_fd33_5867, Kind::Bar)];
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Press,
    Values,
    Bar,
}
/// The chosen row's letters.
const CHOSEN: u32 = 0xff00_c0f7;
/// Where the list can be seen; how far from a row's middle the pointer may be.
const LIST_AT: Rect = Rect::new(-638.0, -441.0, 97.0, 318.0);
const HALF: f32 = 17.5;
/// The bars: ten steps, over 296 units that end 24 right of the screen's middle.
const BAR: [f32; 2] = [-272.0, 24.0];
const BAR_STEPS: i32 = 10;
fn bar_step(x: f32) -> i32 {
    ((x - BAR[0]) / (BAR[1] - BAR[0]) * BAR_STEPS as f32).round().clamp(0.0, BAR_STEPS as f32) as i32
}

/// The cards of the pause menu. In front one stands here, the next one lies low on the right, the one before it high on the right (measured on a picture).
const CARDS: [u64; 3] = [0x2520_5594_45f4_8c1b, 0x2520_5594_45f3_0066, 0x2520_5594_45f5_54df];
const FRONT: Rect = Rect::new(-846.0, -447.0, 205.0, 440.0);
const NEXT: Rect = Rect::new(297.0, -312.0, 702.0, 90.0);
const BEFORE: Rect = Rect::new(252.0, -15.0, 588.0, 300.0);

/// The pointer: where, whether it moved since a row was last chosen by it, its button (went down just now; is down).
struct Pointer {
    at: Option<[f32; 2]>,
    moved: bool,
    click: bool,
    held: bool,
    /// The bar that is being pulled (its row's thing), and the step it was set to last.
    pulls: Option<(usize, i32)>,
    /// The map: the place in the world that was taken hold of, where the pointer was then, and whether it has moved since (else it is a click).
    grabs: Option<([f32; 2], [f32; 2], bool)>,
    /// The place in the world the map's cursor is on its way to; half the width it is to show, and since when it goes there.
    goes: Option<[f32; 2]>,
    zooms: Option<(f32, Instant)>,
    /// The chart of powers: where it was taken hold of, and whether the pointer has moved since.
    chart: Option<([f32; 2], bool)>,
}
static POINTER: Mutex<Pointer> = Mutex::new(Pointer { at: None, moved: false, click: false, held: false, pulls: None, grabs: None, goes: None, zooms: None, chart: None });
/// In the menus' units: 1080 to the picture's height, from its middle, up is up. None: the mouse isn't in use.
pub fn point(at: Option<[f32; 2]>) {
    let mut p = POINTER.lock().unwrap();
    p.moved |= at.is_some() && at != p.at;
    p.at = at;
    if at.is_none() {
        let_go();
    }
}
pub fn click(down: bool) {
    let mut p = POINTER.lock().unwrap();
    p.click |= down;
    p.held = down;
}

/// It was clicked, and nobody has taken that up yet.
pub fn clicked() -> bool {
    std::mem::take(&mut POINTER.lock().unwrap().click)
}

/// A text of the open menu that can be seen.
struct Seen {
    at: Rect,
    /// The console's button whose sign is in it; nothing but that sign.
    sign: Option<u32>,
    alone: bool,
}
/// All of them, on the menu `top` and what hangs on it, in its units.
fn seen(top: usize) -> Vec<Seen> {
    let mut out = Vec::new();
    let size = menus::size_of(top);
    let sentences = menus::top_name() == menus::PAUSE;
    menus::each_text(|o, text| {
        let lines: i32 = get(text + 0x170);
        if lines < 1 || !menus::hangs_on(o, top) || theirs::strong()(o, get(text + 0xec)) < 0.3 {
            return;
        }
        let mut m = [[0f32; 4]; 4];
        theirs::stands()(&mut m, text);
        let [left, low, right, high]: [f32; 4] = get(text + 0x214);
        let (wide, line): (f32, f32) = (get(text + 0x188), get(text + 0x190));
        let x = match get::<i32>(text + 0x1cc) {
            0 => left,
            1 => (left + right - wide) * 0.5,
            _ => right - wide,
        };
        let (tall, y) = ((line * lines as f32).max(high - low), (low + high) * 0.5);
        let words = menus::words(text);
        let signs: Vec<u32> = words.chars().map(|c| c as u32).filter(|c| (0xf080..0xf0f0).contains(c)).collect();
        let at = |p: [f32; 2]| [p[0] * m[0][0] + p[1] * m[1][0] + m[3][0], p[0] * m[0][1] + p[1] * m[1][1] + m[3][1]];
        let [a, b] = [at([x, y - tall * 0.5]), at([x + wide, y + tall * 0.5])].map(|p| p.map(|v| v / size));
        out.push(Seen {
            at: Rect::new(a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])),
            // (Two more letters stand for "yes" and "back", which change places in Japan.)
            // (On the pause menu whole sentences speak of buttons, what a power is worked with for one: there only a sign at the beginning is one to press.)
            sign: signs.first().filter(|c| !sentences || words.trim_start().starts_with(|w| w as u32 == **c)).and_then(|c| match c {
                0xf08e => Some(pads::confirm()),
                0xf08f => Some(pads::back()),
                c => crate::signs::button_of(*c),
            }),
            alone: words.chars().filter(|c| !c.is_whitespace()).count() == signs.len(),
        });
    });
    out
}
/// The button whose sign's text is under `p`. (A sign that stands alone takes the text beside it on its line along.)
fn button_under(l: &[Seen], p: [f32; 2]) -> Option<u32> {
    let wider = |r: &Rect, by: f32| Rect::new(r.left - by, r.bottom, r.right + by, r.top);
    l.iter().filter_map(|t| t.sign.map(|b| (t, b))).find_map(|(t, b)| {
        let mut hit = wider(&t.at, 10.0).has(p);
        if t.alone && !hit {
            let middle = (t.at.top + t.at.bottom) * 0.5;
            let near = |o: &&Seen| o.sign.is_none() && (o.at.bottom..o.at.top).contains(&middle) && !wider(&t.at, 60.0).and(&o.at).is_empty();
            hit = l.iter().filter(near).any(|o| wider(&o.at, 10.0).has(p));
        }
        hit.then_some(b)
    })
}

// ---------------------------------------------------------------------------
// The list of options. Its script scrolls as the chosen row goes down, so under a pointer the rows would run away: choosing one moves the list, which puts another
// one under the pointer. While the pointer is in use the list stays where it is, and goes by the wheel; keys and a controller have it as it was.

struct Scroll {
    /// How far the list has gone up for the pointer. None: as the script has it.
    mine: Option<f32>,
    /// What the script wants, and what was put there last, on the screen: of the list, and of the mark at its side that says how far down it is.
    list: [f32; 2],
    side: [f32; 2],
    /// How far it can go up.
    most: f32,
}
static SCROLL: Mutex<Scroll> = Mutex::new(Scroll { mine: None, list: [0.0; 2], side: [0.0; 2], most: 258.0 });
/// The mark at the side: where it is while the list is at its beginning, and by how much it goes down for each unit the list goes up (measured: 41 for 15.2).
const SIDE: [f32; 2] = [45.7, -2.697];
/// The last row stands so low when the list is all the way up.
const LOWEST: f32 = -412.0;
/// What the script wants, if somebody else than us has written it since.
fn wanted(now: f32, kept: &mut [f32; 2]) -> f32 {
    if now.to_bits() != kept[1].to_bits() {
        kept[0] = now;
    }
    kept[0]
}
/// An object of the menus has been brought up to date (every one of them, each frame): the list and the mark at its side are put where the pointer wants them.
/// (They are the second joints of the list and of its menu.)
pub fn placed(o: usize) {
    let name = menus::name_of(o);
    let (list, side) = (name == LIST, menus::is_options(name));
    if !(list || side) || get::<i32>(o + 0x290) < 2 || !menus::hangs_on(o, menus::top()) {
        return;
    }
    let mut s = SCROLL.lock().unwrap();
    let at = get::<usize>(o + 0x288) + 64 + 52;
    let size = menus::size_of(o);
    if list {
        let wants = wanted(get(at), &mut s.list);
        let to = s.mine.map_or(wants, |m| m * size);
        s.list[1] = to;
        put(at, to);
    } else {
        let wants = wanted(get(at), &mut s.side);
        let to = s.mine.map_or(wants, |m| (SIDE[0] + m * SIDE[1]) * size);
        s.side[1] = to;
        put(at, to);
    }
}
/// Whether the wheel is the list's, or the map's: the pointer is in use on it.
pub fn scrolls() -> bool {
    match menus::top_name() {
        menus::PAUSE => ON_MAP.load(Relaxed) || ON_CHART.load(Relaxed),
        n => menus::is_options(n) && SCROLL.lock().unwrap().mine.is_some(),
    }
}
static ON_MAP: AtomicBool = AtomicBool::new(false);
/// The wheel over the list, or over the map.
pub fn wheel(by: f32) {
    if ON_CHART.load(Relaxed) {
        // (Up shows what lies further up: the chart goes down.)
        CHART.lock().unwrap().rolls -= by * CHART_NOTCH;
        return;
    }
    if ON_MAP.load(Relaxed) && menus::top_name() == menus::PAUSE {
        let mut p = POINTER.lock().unwrap();
        let now = p.zooms.map_or_else(|| HALF_NOW.load(Relaxed) as f32, |z| z.0);
        p.zooms = Some(((now * NOTCH.powf(by)).clamp(WIDTHS[0], WIDTHS[1]), Instant::now()));
        return;
    }
    let mut s = SCROLL.lock().unwrap();
    if let Some(m) = s.mine {
        s.mine = Some((m - by * 70.0).clamp(0.0, s.most));
        // (Another row is under the pointer now.)
        MOVED.store(true, Relaxed);
    }
}
static MOVED: AtomicBool = AtomicBool::new(false);
/// Half the width the map shows, in centimetres.
static HALF_NOW: AtomicU32 = AtomicU32::new(0);
/// Keys or a controller choose another row: the list is the script's again.
pub fn let_go() {
    SCROLL.lock().unwrap().mine = None;
}

// ---------------------------------------------------------------------------
// The map. Its cursor stays in the middle and the map goes by under it, by the left stick, closer and farther by the right one: the script adds a stick's way to
// what it shows. So it is brought to a place by a stick that is pushed as far as that is away, further than a hand could.

/// The sticks for the next look, if the map is to go somewhere: left, right (right and up are more; 1 is all the way in).
static STICKS: Mutex<[Option<[f32; 2]>; 2]> = Mutex::new([None; 2]);
/// What the map's middle goes in a second with the stick all the way in, in the menus' units (measured: 52,500 cm at 37,500 to half its width); it comes to that
/// speed, and to rest again, in a tenth of a second.
const MAP_SPEED: f32 = 1160.0;
/// How fast it is to go with so much of the way left: so that it can come to rest in time, and no quicker than a part of the way a second near the end.
fn map_quick(left: f32) -> f32 {
    const BRAKES: f32 = 4500.0;
    (2.0 * BRAKES * left).sqrt().min(9.0 * left)
}
/// Where the map can be seen while it is open wide (its legend and the picture of the whole region lie on it).
const MAP_AT: Rect = Rect::new(-830.0, -447.0, 555.0, 447.0);
const REGION: Rect = Rect::new(-865.0, 95.0, -556.0, 405.0);
/// Half the width it shows at the closest and at the farthest, in centimetres; how much closer a notch of the wheel goes.
const WIDTHS: [f32; 2] = [15_000.0, 37_500.0];
const NOTCH: f32 = 0.8;
/// The map that is shown: which way is up on it, how many units a centimetre takes, and the place in its middle.
struct Map {
    way: f32,
    scale: f32,
    middle: [f32; 2],
    half: f32,
    cursor: [f32; 2],
}
impl Map {
    /// The one on the pause menu, if it is open wide: it stands in the middle then.
    fn now(menu: usize) -> Option<Map> {
        let map = menus::map_on(menu)?;
        let cursor = place_of(map);
        let mut m = [[0f32; 4]; 4];
        theirs::stands()(&mut m, map);
        let half: f32 = get(map + 0x5d0);
        let large = m[0][0].hypot(m[0][1]) / menus::size_of(map);
        (cursor[0].abs() < 4.0 && half > 1.0).then(|| Map { way: get(map + 0x5d4), scale: get::<i32>(map + 0x5ec) as f32 * large / (2.0 * half), middle: get(map + 0x5c0), half, cursor })
    }
    /// From a way on the screen to the same in the world, and back.
    fn world(&self, d: [f32; 2]) -> [f32; 2] {
        let (s, c) = self.way.sin_cos();
        [(d[0] * s + d[1] * c) / self.scale, (-d[0] * c + d[1] * s) / self.scale]
    }
    fn screen(&self, w: [f32; 2]) -> [f32; 2] {
        let (s, c) = self.way.sin_cos();
        [(w[0] * s - w[1] * c) * self.scale, (w[0] * c + w[1] * s) * self.scale]
    }
    fn place(&self, at: [f32; 2]) -> [f32; 2] {
        let d = self.world([at[0] - self.cursor[0], at[1] - self.cursor[1]]);
        [self.middle[0] + d[0], self.middle[1] + d[1]]
    }
}
fn map_goes(p: &mut Pointer, m: &Map, at: [f32; 2], click: bool) {
    if click && MAP_AT.has(at) && !REGION.has(at) {
        p.grabs = Some((m.place(at), at, false));
        p.goes = None;
    }
    if let Some((place, from, moved)) = p.grabs {
        let far = (at[0] - from[0]).hypot(at[1] - from[1]) > 8.0;
        if !p.held {
            p.grabs = None;
            if !moved {
                // A click: on the cursor it is the button that confirms, elsewhere the cursor comes there.
                if (at[0] - m.cursor[0]).hypot(at[1] - m.cursor[1]) < 24.0 { pads::tap(&[pads::confirm()]) } else { p.goes = Some(place) }
            }
        } else if far || moved {
            p.grabs = Some((place, from, true));
            // What was taken hold of stays under the pointer.
            let under = m.place(at);
            p.goes = Some([m.middle[0] + place[0] - under[0], m.middle[1] + place[1] - under[1]]);
        }
    }
    let mut sticks = STICKS.lock().unwrap();
    if let Some(to) = p.goes {
        let d = m.screen([to[0] - m.middle[0], to[1] - m.middle[1]]);
        let left = d[0].hypot(d[1]);
        if left < 1.5 {
            p.goes = None;
        } else {
            sticks[0] = Some(d.map(|v| v / left * map_quick(left) / MAP_SPEED));
        }
    }
    if let Some((to, since)) = p.zooms {
        let off = m.half / to - 1.0;
        // (It may be at its end before.)
        if off.abs() < 0.03 || since.elapsed() > Duration::from_millis(1200) {
            p.zooms = None;
        } else {
            sticks[1] = Some([0.0, (off * 5.0).clamp(-1.0, 1.0)]);
        }
    }
}
for_game! {
    /// A pad's bytes become the engine's numbers: of the left stick, right at +8, up at +0xc, how far at +0x10; of the right one behind that.
    fn sticks(pad: usize) {
        own::sticks()(pad);
        for (s, to) in STICKS.lock().unwrap().iter_mut().zip([8, 0x14]) {
            if let Some([x, y]) = s.take() {
                put(pad + to, [x, y, x.hypot(y)]);
            }
        }
    }
}
// ---------------------------------------------------------------------------
// The powers: a chart that the left stick pulls about under a fixed middle. Each frame its script goes through the powers, takes how far each one's field is from
// that middle, across and up, and chooses the nearest. Under a pointer that is in use the pointer stands in the middle's place, so what it is on is chosen at
// once; pulled, the chart goes along with it.

/// The page, open wide, and where; where the chart can be seen then.
const POWERS: u64 = 0x10a7_2761_67f4_43ac;
const POWERS_AT: [f32; 2] = [-85.0, 0.0];
const CHART_AT: Rect = Rect::new(-917.0, -447.0, 312.0, 447.0);
/// How large the script's units come out, and half a field's size in them.
const CHART_LARGE: f32 = 0.99;
const FIELD: [f32; 2] = [140.0, 55.0];
/// Whether these are the script's numbers for how the chart's speed follows the stick: four times and four tenths of the most it may go (48 units, less near a
/// power), and 0.3.
fn is_chart_speed([a, b, c]: [f32; 3]) -> bool {
    c == 0.3 && (10.0..200.0).contains(&a) && (a - 10.0 * b).abs() < 1e-3 * a
}
/// How far a notch of the wheel takes it, and how quickly.
const CHART_NOTCH: f32 = 170.0;

struct Chart {
    /// The pointer on it, in the script's units from the middle. None: the script has its own way.
    at: Option<[f32; 2]>,
    /// While it is pulled: where the pointer was when the chart last went along.
    pulled: Option<[f32; 2]>,
    /// What the wheel still wants.
    rolls: f32,
    /// The script goes through the fields now: between asking for the chart's speed and asking how large the mark on the chosen one is. Which of a field's two
    /// distances comes next, and the first of them.
    fields: bool,
    up: bool,
    across: f32,
    /// Whether the pointer is on a field: in this frame so far, in the one before.
    on: [bool; 2],
    /// How the speed it got last was changed: by how much, and what came on top.
    by: f32,
    on_top: f32,
}
static CHART: Mutex<Chart> = Mutex::new(Chart { at: None, pulled: None, rolls: 0.0, fields: false, up: false, across: 0.0, on: [false; 2], by: 1.0, on_top: 0.0 });
static ON_CHART: AtomicBool = AtomicBool::new(false);
/// For tests: what is known of it.
pub fn chart() -> String {
    let c = CHART.lock().unwrap();
    format!("pointer {:?}, pulled from {:?}, rolls {}, on a field {}, a frame {:.2} of a thirtieth of a second", c.at, c.pulled, c.rolls, c.on[1], c.by)
}
fn on_chart(p: [f32; 2]) -> [f32; 2] {
    std::array::from_fn(|i| (p[i] - POWERS_AT[i]) / CHART_LARGE)
}
/// The pause menu's page of powers, if it is open wide: what the pointer does there. True: the click was the chart's.
fn powers(menu: usize, p: &mut Pointer, at: Option<[f32; 2]>, click: bool) -> bool {
    let open = menus::thing_on(menu, POWERS).is_some_and(|o| (0..2).all(|i| (place_of(o)[i] - POWERS_AT[i]).abs() < 2.0));
    let at = at.filter(|a| open && (CHART_AT.has(*a) || p.chart.is_some()));
    let mut c = CHART.lock().unwrap();
    c.at = at.map(on_chart);
    ON_CHART.store(at.is_some(), Relaxed);
    let Some(at) = at else {
        (p.chart, c.pulled) = (None, None);
        return false;
    };
    if click && CHART_AT.has(at) {
        p.chart = Some((at, false));
    }
    if let Some((from, moved)) = p.chart {
        let moved = moved || (at[0] - from[0]).hypot(at[1] - from[1]) > 8.0;
        if !p.held {
            (p.chart, c.pulled) = (None, None);
            if !moved && c.on[1] {
                pads::tap(&[pads::confirm()]);
            }
        } else if moved {
            p.chart = Some((from, true));
            c.pulled.get_or_insert(on_chart(from));
        }
    }
    click
}
/// The chart's way in this frame (`v`: as its script has it for a frame of a thirtieth of a second, which such a frame has on the PS4: it adds it once a frame,
/// however short, so the chart went the faster the more frames there were).
fn chart_way(c: &mut Chart, v: [f32; 2], seconds: f32) -> [f32; 2] {
    (c.by, c.on_top) = (seconds * 30.0, 0.0);
    if let (Some(at), Some(last)) = (c.at, c.pulled) {
        c.pulled = Some(at);
        return [at[0] - last[0], at[1] - last[1]];
    }
    let rolls = c.rolls * (1.0 - (-seconds / 0.06).exp());
    c.rolls = if c.rolls.abs() < 1.0 { 0.0 } else { c.rolls - rolls };
    c.on_top = rolls;
    [v[0] * c.by, v[1] * c.by + rolls]
}
for_game! {
    /// A script asks for a speed that goes over softly to another one: what it gets back (at `a`), the speed (+0x10), the other (+0x20), how long the frame is
    /// (+0x30), how quickly (+0x40).
    fn softly(o: usize, a: usize) {
        let how: [f32; 3] = get(a + 0x40);
        let chart = is_chart_speed(how) && menus::top_name() == menus::PAUSE;
        if !chart {
            if ON_CHART.load(Relaxed) {
                CHART.lock().unwrap().fields = false;
            }
            return own::softly()(o, a);
        }
        let mut c = CHART.lock().unwrap();
        (c.fields, c.up, c.on) = (true, false, [false, c.on[0]]);
        let was: [f32; 2] = get(a + 0x10);
        put(a + 0x10, [was[0], was[1] - c.on_top].map(|v| v / c.by.max(1e-3)));
        own::softly()(o, a);
        put(a, chart_way(&mut c, get(a), get(a + 0x30)));
    }
    /// How large a number is without its sign (at +4; back at `a`): of a field of the chart, how far off it is across, then up.
    fn size(o: usize, a: usize) {
        if ON_CHART.load(Relaxed) {
            let mut c = CHART.lock().unwrap();
            if let Some(at) = c.at.filter(|_| c.fields) {
                let far = get::<f32>(a + 4) - at[c.up as usize];
                put(a + 4, far);
                if c.up {
                    c.on[0] |= c.across.abs() <= FIELD[0] && far.abs() <= FIELD[1];
                } else {
                    c.across = far;
                }
                c.up = !c.up;
            }
        }
        own::size()(o, a)
    }
    /// The product of two directions: with that the script is through with a field.
    fn dot(o: usize, a: usize) {
        crate::scripts::TELLS.store(crate::scripts::THREAD.load(Relaxed), Relaxed);
        if ON_CHART.load(Relaxed) {
            CHART.lock().unwrap().up = false;
        }
        own::dot()(o, a)
    }
}
ours! {
    sticks(also): 0x24b340, fn(usize), sticks;
    softly(also): 0x29d6e0, fn(usize, usize), softly;
    size(also): 0x29e9a0, fn(usize, usize), size;
    dot(also): 0x29de20, fn(usize, usize), dot;
}

/// So many "up"s or "down"s.
fn steps(from: usize, to: usize) -> Vec<u32> {
    vec![if to > from { button::DOWN } else { button::UP }; from.abs_diff(to)]
}
/// Before the engine works its menu. False: this menu isn't one of these.
pub fn look(menu: usize) -> bool {
    let mut p = POINTER.lock().unwrap();
    p.moved |= MOVED.swap(false, Relaxed);
    let name = menus::top_name();
    if p.at.is_none() {
        if ON_CHART.load(Relaxed) {
            powers(menu, &mut p, None, false);
        }
        return true;
    }
    let size = menus::size_of(menu);
    let Some(at) = p.at.map(|p| p.map(|v| v / size)) else { return true };
    let options = menus::is_options(name);
    // (Of any other menu only the signs, while it has no items of its own.)
    let mut click = std::mem::take(&mut p.click);
    if name == menus::PAUSE {
        click &= !powers(menu, &mut p, Some(at), click);
        if ON_CHART.load(Relaxed) {
            p.moved = false;
            return true;
        }
    }
    let map = if name == menus::PAUSE { Map::now(menu) } else { None };
    ON_MAP.store(map.is_some(), Relaxed);
    if let Some(m) = &map {
        HALF_NOW.store(m.half as u32, Relaxed);
        // (Once it was taken hold of or is on its way it goes on wherever the pointer is.)
        if p.grabs.is_some() || p.goes.is_some() || p.zooms.is_some() {
            map_goes(&mut p, m, at, click);
            p.moved = false;
            return true;
        }
    }
    if !(p.moved || click || p.held) {
        return true;
    }
    // (What was tapped for it is still under way.)
    if pads::taps() {
        p.click = click;
        return true;
    }
    if click {
        let l = seen(menu);
        if let Some(b) = button_under(&l, at) {
            pads::tap(&[b]);
            p.moved = false;
            return true;
        }
    }
    if name == menus::PAUSE {
        if let Some(m) = map {
            map_goes(&mut p, &m, at, click);
        } else if click {
            // (While one is opened wide, none is where the front one stands.)
            let front = CARDS.iter().filter_map(|n| menus::thing_on(menu, *n)).any(|o| (place_of(o)[0] + 398.0).abs() < 6.0);
            let b = [(FRONT, pads::confirm()), (NEXT, button::R2), (BEFORE, button::L2)].into_iter().find(|(r, _)| r.has(at)).map(|x| x.1);
            if let Some(b) = b.filter(|_| front) {
                pads::tap(&[b]);
            }
        }
        p.moved = false;
        return true;
    }
    if !options {
        // (A menu that keeps its items itself, or one with nothing but its signs.)
        p.click = click;
        return false;
    }
    let mut rows: Vec<(usize, Kind, f32)> = ROWS.iter().flat_map(|(n, k)| menus::things_on(menu, *n).into_iter().map(|o| (o, *k, place_of(o)[1]))).collect();
    rows.sort_by(|a, b| b.2.total_cmp(&a.2));
    // A bar that is pulled goes on wherever the pointer is.
    if let Some((o, was)) = p.pulls {
        if !p.held {
            p.pulls = None;
        } else if rows.iter().any(|r| r.0 == o) {
            let to = bar_step(at[0]);
            if to != was {
                p.pulls = Some((o, to));
                pads::tap(&vec![if to > was { button::RIGHT } else { button::LEFT }; to.abs_diff(was) as usize]);
            }
            return true;
        }
    }
    let chosen = rows.iter().position(|r| menus::texts_of(r.0).first().is_some_and(|t| get::<u32>(*t + 0x1dc) == CHOSEN));
    let (Some(now), true) = (chosen, LIST_AT.has(at)) else {
        p.moved = false;
        return true;
    };
    {
        let mut s = SCROLL.lock().unwrap();
        if p.moved && s.mine.is_none() {
            s.mine = Some(s.list[1] / size);
        }
        s.most = (LOWEST - (rows.last().unwrap().2 - s.list[1] / size)).max(0.0);
    }
    let under = rows.iter().position(|r| (r.2 - at[1]).abs() <= HALF);
    let Some(to) = under else {
        p.moved = false;
        return true;
    };
    if to != now && (p.moved || click) {
        p.moved = false;
        p.click = click;
        pads::tap(&steps(now, to));
        return true;
    }
    p.moved = false;
    if click && to == now {
        match rows[now].1 {
            Kind::Press => pads::tap(&[pads::confirm()]),
            Kind::Values => pads::tap(&[button::RIGHT]),
            Kind::Bar => {
                // (Where it is now nobody says: down to nothing, then up.)
                let to = bar_step(at[0]);
                let mut l = vec![button::LEFT; BAR_STEPS as usize];
                l.extend(vec![button::RIGHT; to as usize]);
                pads::tap(&l);
                p.pulls = Some((rows[now].0, to));
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_sign_alone_takes_the_text_beside_it_along() {
        let t = |l: f32, r: f32, sign: Option<u32>, alone: bool| Seen { at: Rect::new(l, 480.0, r, 520.0), sign, alone };
        let l = [t(-900.0, -866.0, Some(button::L2), true), t(-840.0, -650.0, None, false), t(700.0, 760.0, Some(button::CIRCLE), false)];
        assert_eq!(button_under(&l, [-880.0, 500.0]), Some(button::L2));
        assert_eq!(button_under(&l, [-700.0, 500.0]), Some(button::L2));
        assert_eq!(button_under(&l, [-300.0, 500.0]), None);
        assert_eq!(button_under(&l, [730.0, 500.0]), Some(button::CIRCLE));
    }
    #[test]
    fn the_map_there_and_back() {
        // As measured: with the way 3.14 the stick to the right takes the middle to more y, down to more x.
        let m = Map { way: 3.14, scale: 952.0 * 1.75 / 75_000.0, middle: [-89_002.0, -59_590.0], half: 37_500.0, cursor: [0.0; 2] };
        let right = m.world([100.0, 0.0]);
        assert!(right[1] > 4000.0 && right[0].abs() < 20.0, "{right:?}");
        assert!(m.world([0.0, -100.0])[0] > 4000.0);
        let back = m.screen(m.world([30.0, -70.0]));
        assert!((back[0] - 30.0).abs() < 0.01 && (back[1] + 70.0).abs() < 0.01);
        assert_eq!(m.place([0.0; 2]), m.middle);
    }
    #[test]
    fn the_map_comes_to_rest() {
        // As the script goes on by the stick: to its speed within a tenth of a second, at frames of a thirtieth and of a hundredth of a second.
        for time in [1.0 / 30.0, 0.01] {
            let (mut left, mut speed, mut over) = (500.0f32, 0.0f32, 0.0f32);
            let mut frames = 0;
            while left.abs() > 1.5 || speed.abs() > 20.0 {
                let wants = map_quick(left.abs()) * left.signum();
                let most = MAP_SPEED / 0.1 * time;
                speed += (wants - speed).clamp(-most, most);
                left -= speed * time;
                over = over.max(-left);
                frames += 1;
                assert!(frames < 400, "{left} {speed}");
            }
            assert!(over < 6.0 && frames as f32 * time < 1.2, "{over} {frames}");
        }
    }
    #[test]
    fn the_chart_goes_as_far_in_a_second_at_every_rate() {
        let way = |rate: usize| {
            let mut c = Chart { at: None, pulled: None, rolls: 0.0, fields: false, up: false, across: 0.0, on: [false; 2], by: 1.0, on_top: 0.0 };
            (0..rate).map(|_| chart_way(&mut c, [34.0, 0.0], 1.0 / rate as f32)[0]).sum::<f32>()
        };
        assert!([30, 60, 240, 450].iter().all(|r| (way(*r) - 1020.0).abs() < 0.5));
        // The wheel's way is made whole, and pulled it goes just as far as the pointer.
        let mut c = Chart { at: Some([10.0, 5.0]), pulled: None, rolls: -170.0, fields: false, up: false, across: 0.0, on: [false; 2], by: 1.0, on_top: 0.0 };
        let sum: f32 = (0..240).map(|_| chart_way(&mut c, [0.0; 2], 1.0 / 240.0)[1]).sum();
        assert!((sum + 170.0).abs() < 1.1, "{sum}");
        c.pulled = Some([0.0, 0.0]);
        assert_eq!([chart_way(&mut c, [3.0, 3.0], 0.01), chart_way(&mut c, [3.0, 3.0], 0.01)], [[10.0, 5.0], [0.0, 0.0]]);
        assert_eq!(on_chart([150.75, 0.0])[0].round(), 238.0);
        assert!(is_chart_speed([192.33304, 19.233305, 0.3]) && is_chart_speed([154.46277, 15.446277, 0.3]) && !is_chart_speed([2.5, 0.01, 0.2]));
    }
    #[test]
    fn a_bar_has_eleven_places() {
        assert_eq!((bar_step(-500.0), bar_step(-272.0), bar_step(-124.0), bar_step(24.0), bar_step(90.0)), (0, 0, 5, 10, 10));
    }
    #[test]
    fn the_script_is_heard_again_when_it_writes_anew() {
        // The script wants 60; the pointer put 10 there; that isn't taken for the script's wish.
        let mut kept = [0.0, 0.0];
        assert_eq!(wanted(60.0, &mut kept), 60.0);
        kept[1] = 10.0;
        assert_eq!(wanted(10.0, &mut kept), 60.0);
        assert_eq!(wanted(136.0, &mut kept), 136.0);
    }
}
