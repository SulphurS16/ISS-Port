//! Which of the game's programs its draws and dispatches use, and how commonly: until the driver has made everything once, what is used nearly everywhere is
//! made first, then what is used somewhere, then the rest (two in five of the programs were never seen used). Two lists: one that comes with the
//! port, gathered by going through the whole game, and the player's own, which every run adds to.
//!
//! A line of a list: `visit` (a run begins, or in a test another place; `visits <n>`: so many), or a program's key and what is known of it: how many visits used it
//! (`x<n>`; once where nothing is said), the special ways it is used in (`<n>,<n>,<n>,<n>`, with a fifth where that isn't 0), and `light` where one of its samplers turns display values into light
//! (`Programs::light`: a form of its own. Until 2026-12-26 nobody noted that, and five such held up a new player's first minute with everything else prepared).

use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering::*};

/// A special use of a program (`Programs::variant`): inputs missing, targets of the other kind of number, the register of a counted draw's pointer, a second
/// colour, a plane that cuts what it draws.
pub type Way = (u32, u8, u8, bool, bool);

#[derive(Default)]
struct List {
    visits: u32,
    all: HashMap<u64, (u32, Vec<Way>)>,
    light: HashSet<u64>,
}
impl List {
    fn read(&mut self, text: &str) {
        for l in text.lines() {
            let mut w = l.split_whitespace();
            match w.next() {
                Some("visit") => self.visits += 1,
                Some("visits") => self.visits += w.next().and_then(|n| n.parse().ok()).unwrap_or(0),
                Some(k) => {
                    let Ok(k) = u64::from_str_radix(k, 16) else { continue };
                    let e = self.all.entry(k).or_default();
                    let mut once = true;
                    for t in w {
                        once = false;
                        if t == "light" {
                            self.light.insert(k);
                        } else if let Some(n) = t.strip_prefix('x') {
                            e.0 += n.parse::<u32>().unwrap_or(0);
                        } else if let [m, f, r, two, ref cut @ ..] = t.split(',').filter_map(|n| n.parse::<u32>().ok()).collect::<Vec<_>>()[..] {
                            let way = (m, f as u8, r as u8, two != 0, cut.first().is_some_and(|c| *c != 0));
                            if !e.1.contains(&way) {
                                e.1.push(way);
                            }
                        }
                    }
                    e.0 += once as u32;
                }
                None => {}
            }
        }
    }
    fn write(&self) -> String {
        let mut l: Vec<_> = self.all.iter().collect();
        l.sort_by_key(|x| (std::cmp::Reverse(x.1.0), *x.0));
        let line = |(k, (n, ways)): (&u64, &(u32, Vec<Way>))| std::iter::once(format!("{k:016x} x{n}")).chain(ways.iter().map(text)).chain(self.light.contains(k).then(|| "light".into())).collect::<Vec<_>>().join(" ");
        std::iter::once(format!("visits {}", self.visits)).chain(l.into_iter().map(line)).chain([String::new()]).collect::<Vec<_>>().join("\n")
    }
    fn common(&self, key: u64) -> bool {
        self.all.get(&key).is_some_and(|e| e.0 > 0 && e.0 * 3 >= self.visits)
    }
}
fn text(w: &Way) -> String {
    format!("{},{},{},{}{}", w.0, w.1, w.2, w.3 as u8, if w.4 { ",1" } else { "" })
}

#[derive(Default)]
struct Both {
    shipped: List,
    own: List,
    file: Option<std::fs::File>,
}
#[derive(Default)]
pub struct Uses {
    l: Mutex<Both>,
    /// The number of the visit under way.
    now: AtomicU32,
}
impl Uses {
    /// Reads both lists, writes the player's own anew where its runs are still told one by one, and begins a visit.
    pub fn keep(&self, file: &Path, shipped: &str) {
        let mut b = Both::default();
        b.shipped.read(shipped);
        let before = std::fs::read_to_string(file).unwrap_or_default();
        b.own.read(&before);
        if before.lines().filter(|l| *l == "visit").count() > 8 {
            // (Whole or not at all.)
            let next = file.with_extension("new");
            let _ = std::fs::write(&next, b.own.write()).and_then(|_| std::fs::rename(&next, file));
        }
        b.file = std::fs::OpenOptions::new().append(true).create(true).open(file).map_err(|e| gpu::say(1, &format!("which programs are used can't be kept: {e}"))).ok();
        *self.l.lock() = b;
        self.visit();
    }
    /// Another run, or in a test that goes through the game another place: what is used from now on counts once more.
    pub fn visit(&self) {
        self.now.fetch_add(1, Relaxed);
        let mut b = self.l.lock();
        if let Some(f) = &mut b.file {
            let _ = writeln!(f, "visit");
        }
    }
    /// Notes that a program is used; `last`: its own mark of the last visit that did.
    #[inline]
    pub fn used(&self, key: u64, last: &AtomicU32) {
        let now = self.now.load(Relaxed);
        if last.load(Relaxed) != now && last.swap(now, Relaxed) != now {
            self.note(key);
        }
    }
    fn note(&self, key: u64) {
        if let Some(f) = &mut self.l.lock().file {
            let _ = writeln!(f, "{key:016x}");
        }
    }
    /// A program is used in a special way.
    pub fn way(&self, key: u64, way: Way) {
        let mut b = self.l.lock();
        let b = &mut *b;
        if [&b.shipped, &b.own].iter().any(|l| l.all.get(&key).is_some_and(|e| e.1.contains(&way))) {
            return;
        }
        b.own.all.entry(key).or_default().1.push(way);
        if let Some(f) = &mut b.file {
            let _ = writeln!(f, "{key:016x} {}", text(&way));
        }
    }
    /// One of a program's samplers turns display values into light.
    pub fn light(&self, key: u64) {
        let mut b = self.l.lock();
        let b = &mut *b;
        if b.shipped.light.contains(&key) || !b.own.light.insert(key) {
            return;
        }
        b.own.all.entry(key).or_default();
        if let Some(f) = &mut b.file {
            let _ = writeln!(f, "{key:016x} light");
        }
    }
    pub fn is_light(&self, key: u64) -> bool {
        let b = self.l.lock();
        b.shipped.light.contains(&key) || b.own.light.contains(&key)
    }
    /// 0: used nearly everywhere; 1: used somewhere; 2: nobody has seen it used.
    pub fn rarity(&self, key: u64) -> usize {
        let b = self.l.lock();
        if b.shipped.common(key) || b.own.common(key) {
            0
        } else if b.shipped.all.contains_key(&key) || b.own.all.contains_key(&key) {
            1
        } else {
            2
        }
    }
    /// How many are known to be used.
    pub fn count(&self) -> usize {
        let b = self.l.lock();
        b.shipped.all.len() + b.own.all.keys().filter(|k| !b.shipped.all.contains_key(k)).count()
    }
    pub fn ways(&self, key: u64) -> Vec<Way> {
        let b = self.l.lock();
        let mut l: Vec<Way> = vec![];
        for x in [&b.shipped, &b.own].iter().filter_map(|l| l.all.get(&key)).flat_map(|e| &e.1) {
            if !l.contains(x) {
                l.push(*x);
            }
        }
        l
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_used_most_comes_first() {
        let file = std::env::temp_dir().join(format!("gnm-uses-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let shipped = "visits 9\n00000000000000aa x9 0,0,2,0\n00000000000000bb x1\n";
        for run in 0..12 {
            let u = Uses::default();
            u.keep(&file, shipped);
            let marks: [AtomicU32; 3] = Default::default();
            for _ in 0..5 {
                u.used(0xcc, &marks[0]);
            }
            if run == 0 {
                u.used(0xdd, &marks[1]);
                u.way(0xdd, (1, 0, 255, true, false));
                u.way(0xdd, (0, 0, 255, false, true));
                u.way(0xaa, (0, 0, 2, false, false));
                (0..2).for_each(|_| u.light(0xaa));
            }
        }
        let u = Uses::default();
        u.keep(&file, shipped);
        assert_eq!([0xaa, 0xbb, 0xcc, 0xdd, 0xee].map(|k| u.rarity(k)), [0, 1, 0, 1, 2]);
        assert_eq!([0xaa, 0xbb].map(|k| u.is_light(k)), [true, false]);
        assert_eq!((u.ways(0xdd), u.ways(0xaa), u.ways(0xee)), (vec![(1, 0, 255, true, false), (0, 0, 255, false, true)], vec![(0, 0, 2, false, false)], vec![]));
        // (Told together by now, but for the last runs.)
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.starts_with("visits ") && text.lines().filter(|l| *l == "visit").count() < 9, "{text}");
        let mut l = List::default();
        l.read(&text);
        assert_eq!((l.visits, l.all[&0xcc].0, l.all[&0xdd].0), (13, 12, 1));
        // Another place in the same run.
        let mark = AtomicU32::new(0);
        u.used(0xee, &mark);
        u.visit();
        u.used(0xee, &mark);
        let mut l = List::default();
        l.read(&std::fs::read_to_string(&file).unwrap());
        assert_eq!((l.visits, l.all[&0xee].0), (14, 2));
        let _ = std::fs::remove_file(&file);
    }
}
