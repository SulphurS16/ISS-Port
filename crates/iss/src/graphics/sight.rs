//! What the port writes over the picture where the game had something standing in the world: how much of that spot is in sight. The game's own thing went behind walls and wrecks because it
//! was drawn against the scene's depth. The letters aren't, so the card tells how deep the scene is at a few points there, and the next frames go by it.

use super::{calls, core, frame};
use gnm::gpu::Buffer;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Points of a spot, three by three, this far from its middle (in parts of the way to its edges).
const POINTS: usize = 9;
const OUT: f32 = 0.7;
/// Spots a frame asks for at most, frames under way at most.
const MOST: usize = 32;
const FRAMES: usize = 8;
/// The scene counts as in front from this far on (in the game's units, centimetres): what the thing hangs on isn't.
const ROOM: f64 = 12.0;
/// How long a spot takes from out of sight to in sight.
const FADES: f32 = 0.12;

/// A spot: whose it is, its middle on the picture and from there to its edges (the picture goes from -1 to 1, up is up), how far ahead of the camera it lies.
pub struct Spot {
    pub of: usize,
    pub middle: [f32; 2],
    pub half: [f32; 2],
    pub ahead: f64,
}
struct Asked {
    frame: u64,
    /// Whose the spot is, its depth, how many points of it lie in the picture (they stand one after another).
    spots: Vec<(usize, f32, usize)>,
}
struct Known {
    of: usize,
    share: f32,
    shown: f32,
    last: Instant,
}
struct State {
    buffer: Option<Arc<Buffer>>,
    asked: [Option<Asked>; FRAMES],
    known: Vec<Known>,
}
static STATE: Mutex<State> = Mutex::new(State { buffer: None, asked: [const { None }; FRAMES], known: Vec::new() });

/// The share of a spot's points the scene leaves free. (A depth is 10 over the distance ahead, so what is nearer is more.)
fn free(scene: &[f32], spot: f32) -> f32 {
    scene.iter().filter(|d| **d <= spot).count() as f32 / scene.len().max(1) as f32
}
/// The points of a picture that a spot is looked at by.
fn points(s: &Spot, (w, h): (u32, u32)) -> Vec<[i32; 2]> {
    let at = |k: usize| {
        let (x, y) = ((k % 3) as f32 - 1.0, (k / 3) as f32 - 1.0);
        [s.middle[0] + x * OUT * s.half[0], s.middle[1] + y * OUT * s.half[1]]
    };
    (0..POINTS).map(at).filter(|p| p.iter().all(|x| x.abs() < 1.0)).map(|p| [((p[0] + 1.0) * 0.5 * w as f32) as i32, ((1.0 - p[1]) * 0.5 * h as f32) as i32]).collect()
}

/// Asks where the game would have drawn it: in that context, against the depth that is set there.
pub fn ask(context: usize, x: &Spot) {
    let mut s = STATE.lock().unwrap();
    s.answers();
    let number = frame::handed_over() + 1;
    let slot = number as usize % FRAMES;
    // (The card is that far behind: this frame goes without.)
    if s.asked[slot].as_ref().is_some_and(|a| a.frame != number) {
        return;
    }
    if s.buffer.is_none() {
        s.buffer = core().g.readback_buffer((FRAMES * MOST * POINTS * 4) as u64).ok().map(Arc::new);
    }
    let Some(to) = s.buffer.clone() else { return };
    let a = s.asked[slot].get_or_insert_with(|| Asked { frame: number, spots: Vec::new() });
    if a.spots.len() == MOST {
        return;
    }
    let first = slot * MOST * POINTS + a.spots.iter().map(|x| x.2).sum::<usize>();
    let mut n = 0;
    calls::aside(context, |c| {
        c.copy_depth(&to, |size| {
            let p = points(x, size);
            n = p.len();
            p.into_iter().enumerate().map(|(i, p)| (p, ((first + i) * 4) as u64)).collect()
        })
    });
    a.spots.push((x.of, (10.0 / (x.ahead - ROOM).max(1.0)) as f32, n));
}
/// How strong a spot is to be shown, from 0 to 1. Once a frame for each.
pub fn share(of: usize) -> f32 {
    let mut s = STATE.lock().unwrap();
    s.answers();
    let now = Instant::now();
    let Some(k) = s.known.iter_mut().find(|k| k.of == of) else { return 0.0 };
    let step = now.duration_since(std::mem::replace(&mut k.last, now)).as_secs_f32() / FADES;
    // (Whole or not at all, for longer than it takes to change: half of it at least. What is shown stays until most of it is hidden.)
    let goal = if k.share > if k.shown > 0.5 { 0.4 } else { 0.6 } { 1.0 } else { 0.0 };
    k.shown += f32::clamp(goal - k.shown, -step, step);
    k.shown
}
impl State {
    /// Takes in what the card has answered.
    fn answers(&mut self) {
        let Some(b) = &self.buffer else { return };
        let mut done: Vec<_> = self.asked.iter_mut().enumerate().filter(|(_, a)| a.as_ref().is_some_and(|a| frame::is_done_with(a.frame))).filter_map(|(k, a)| Some((k, a.take()?))).collect();
        done.sort_by_key(|(_, a)| a.frame);
        let now = Instant::now();
        for (slot, a) in done {
            let mut from = slot * MOST * POINTS;
            for (of, depth, n) in a.spots {
                // SAFETY: inside the buffer, which the card is done with for that frame.
                let scene = unsafe { std::slice::from_raw_parts((b.ptr() as *const f32).add(from), n) };
                from += n;
                let share = free(scene, depth);
                match self.known.iter_mut().find(|k| k.of == of) {
                    Some(k) => k.share = share,
                    None => self.known.push(Known { of, share, shown: 0.0, last: now }),
                }
            }
        }
        self.known.retain(|k| now.duration_since(k.last).as_secs() < 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_nearer_hides() {
        // At 5 m; the scene at 7 m, at 5 m (what it hangs on) and at 2 m.
        let spot = (10.0 / (500.0 - ROOM)) as f32;
        let scene = [700.0f32, 500.0, 200.0, 200.0].map(|m| 10.0 / m);
        assert_eq!(free(&scene, spot), 0.5);
        assert_eq!(free(&[], spot), 0.0);
        // Nothing there but sky.
        assert_eq!(free(&[0.0], spot), 1.0);
    }
    #[test]
    fn points_stay_in_the_picture() {
        let s = |x: f32| Spot { of: 1, middle: [x, 0.0], half: [0.1, 0.2], ahead: 500.0 };
        let l = points(&s(0.0), (1000, 500));
        assert_eq!((l.len(), l[4], l[0], l[8]), (9, [500, 250], [465, 285], [535, 215]));
        // Half of it beyond the right edge.
        assert_eq!(points(&s(0.99), (1000, 500)).len(), 6);
        assert!(points(&s(0.99), (1000, 500)).iter().all(|p| (0..1000).contains(&p[0])));
        assert!(points(&s(3.0), (1000, 500)).is_empty());
    }
}
