//! A program that is almost the one the port knows: the same version for another region, say, built a little differently. Every place the port takes hold of was found in the known one. Here
//! each is looked for in the other: functions by a print of what they do (their instructions without the distances to other places, which change when anything moves), data by the
//! instructions that point at it. What comes out is by how much each part of the program lies elsewhere (`Moves`).
//!
//! The list it goes by (`Kin`) holds numbers alone: where each function begins, how long it is, its print; and for each place in the data one or two instructions that name it. `examples/kin.rs`
//! makes it, tries it on a program, and rearranges one to try it with.

use crate::Error;
use iced_x86::{Decoder, DecoderOptions, FlowControl, Instruction, OpKind};
use std::collections::{HashMap, HashSet};

/// By how much parts of a program lie elsewhere than in the known one: from each of these offsets on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moves {
    /// In the known program's terms, and in the other's.
    to: Vec<(u32, i32)>,
    back: Vec<(u32, i32)>,
    /// Functions of the known program that weren't found again: from where to where.
    lost: Vec<(u32, u32)>,
}
impl Moves {
    fn by(l: &[(u32, i32)], at: u32) -> i32 {
        l.partition_point(|m| m.0 <= at).checked_sub(1).map_or(0, |i| l[i].1)
    }
    /// Where something of the known program lies in this one.
    pub fn to(&self, at: u32) -> u32 {
        at.wrapping_add_signed(Moves::by(&self.to, at))
    }
    /// The other way round.
    pub fn back(&self, at: u32) -> u32 {
        at.wrapping_add_signed(Moves::by(&self.back, at))
    }
    /// Whether the function that lies there was found again as it was.
    pub fn sure(&self, at: u32) -> bool {
        let i = self.lost.partition_point(|l| l.0 <= at);
        i == 0 || self.lost[i - 1].1 <= at
    }
    /// The functions that weren't found again.
    pub fn lost(&self) -> &[(u32, u32)] {
        &self.lost
    }
    /// In words, for a log.
    pub fn told(&self) -> String {
        let far = self.to.iter().map(|m| m.1.unsigned_abs()).max().unwrap_or(0);
        format!("{} parts lie elsewhere, {far:#x} at most; {} functions are others", self.to.len().saturating_sub(1), self.lost.len())
    }
    /// (Neighbours that moved alike are one.)
    fn of(mut parts: Vec<(u32, i32)>, lost: Vec<(u32, u32)>) -> Moves {
        parts.sort();
        let mut back: Vec<(u32, i32)> = parts.iter().map(|(at, by)| (at.wrapping_add_signed(*by), -by)).collect();
        back.sort();
        for l in [&mut parts, &mut back] {
            l.dedup_by(|b, a| a.1 == b.1);
        }
        Moves { to: parts, back, lost }
    }
}

struct Function {
    at: u32,
    len: u32,
    print: u32,
    head: u16,
}
/// How many of a function's first instructions its `head` is made of.
const HEAD: usize = 12;
/// Shorter ones look like each other: nothing is told from one alone.
const TELLING: u32 = 24;
/// So far from where it was a part of the program is looked for.
const FAR: i64 = 8 << 20;

/// The list: `b"KIN1"`, how many functions, how many places; then 14 bytes for each function (where, how long, its print, its head's print) and 12 for each place (where, two instructions that
/// name it, or one and 0), all by their offsets.
#[derive(Clone, Copy)]
pub struct Kin<'a>(pub &'a [u8]);

fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
fn mix(h: u32, b: u8) -> u32 {
    (h ^ b as u32).wrapping_mul(0x0100_0193)
}
/// The print of the code at `at`: all of `len` bytes, or its first so many instructions.
fn print(image: &[u8], at: usize, len: usize, most: usize) -> Option<u32> {
    let code = image.get(at..at + len)?;
    let mut d = Decoder::with_ip(64, code, at as u64, DecoderOptions::NONE);
    let (mut h, mut i, mut n) = (0x811C_9DC5u32, Instruction::default(), 0);
    while d.can_decode() && n < most {
        let from = d.position();
        d.decode_out(&mut i);
        n += 1;
        let bytes = &code[from..d.position()];
        let o = d.get_constant_offsets(&i);
        // (Distances to places outside: they change with whatever lies between.)
        let mut hidden = 0..0;
        if !i.is_invalid() && i.is_ip_rel_memory_operand() {
            hidden = o.displacement_offset()..o.displacement_offset() + o.displacement_size();
        } else if matches!(i.op0_kind(), OpKind::NearBranch64) && !(at as u64..(at + len) as u64).contains(&i.near_branch_target()) {
            hidden = o.immediate_offset()..o.immediate_offset() + o.immediate_size();
        }
        for (k, b) in bytes.iter().enumerate() {
            h = mix(h, if hidden.contains(&k) { 0 } else { *b });
        }
    }
    Some(h)
}
/// The same of its first instructions only, whatever they lead to. (A head's jumps count as leading outside: where the function ends isn't known when one is looked for.)
fn head(image: &[u8], at: usize) -> Option<u16> {
    let code = image.get(at..(at + HEAD * 15).min(image.len()))?;
    let mut d = Decoder::with_ip(64, code, at as u64, DecoderOptions::NONE);
    let (mut h, mut i) = (0x811C_9DC5u32, Instruction::default());
    for _ in 0..HEAD {
        d.decode_out(&mut i);
        if i.is_invalid() {
            break;
        }
        h = (0..4).fold(h, |h, k| mix(h, (i.code() as u32 >> (8 * k)) as u8));
        h = mix(h, i.op0_register() as u8);
        h = mix(h, i.op1_register() as u8);
        if matches!(i.flow_control(), FlowControl::Return | FlowControl::UnconditionalBranch) {
            break;
        }
    }
    Some((h ^ h >> 16) as u16)
}
/// What an instruction names by its distance.
fn names(image: &[u8], at: usize) -> Option<u32> {
    let code = image.get(at..(at + 15).min(image.len()))?;
    let i = Decoder::with_ip(64, code, at as u64, DecoderOptions::NONE).decode();
    (!i.is_invalid() && i.is_ip_rel_memory_operand()).then(|| i.ip_rel_memory_address() as u32)
}

impl Kin<'_> {
    /// Makes the list. `functions`: where each begins and how long it is; `refs`: instructions and what they name.
    pub fn make(image: &[u8], functions: &[(u32, u32)], refs: &[(u32, u32)]) -> Vec<u8> {
        let mut places: Vec<(u32, [u32; 2])> = Vec::new();
        let mut refs: Vec<(u32, u32)> = refs.iter().filter(|(at, to)| names(image, *at as usize) == Some(*to)).map(|(at, to)| (*to, *at)).collect();
        refs.sort();
        for (to, at) in refs {
            match places.last_mut() {
                // (The first, and the one farthest from it: most likely of another function.)
                Some(p) if p.0 == to => p.1[1] = at,
                _ => places.push((to, [at, 0])),
            }
        }
        let mut out = b"KIN1".to_vec();
        [functions.len() as u32, places.len() as u32].iter().for_each(|n| out.extend(n.to_le_bytes()));
        for &(at, len) in functions {
            [at, len, print(image, at as usize, len as usize, usize::MAX).unwrap_or(0)].iter().for_each(|n| out.extend(n.to_le_bytes()));
            out.extend(head(image, at as usize).unwrap_or(0).to_le_bytes());
        }
        for (to, by) in places {
            [to, by[0], by[1]].iter().for_each(|n| out.extend(n.to_le_bytes()));
        }
        out
    }
    /// Every function: where it begins, how long it is.
    pub fn functions(&self) -> Vec<(u32, u32)> {
        self.read().map_or(vec![], |l| l.0.iter().map(|f| (f.at, f.len)).collect())
    }
    fn read(&self) -> Option<(Vec<Function>, Vec<(u32, [u32; 2])>)> {
        let b = self.0.strip_prefix(b"KIN1")?;
        let (functions, places) = (word(b.get(..8)?, 0) as usize, word(b, 4) as usize);
        let (f, p) = b.get(8..8 + functions * 14 + places * 12)?.split_at(functions * 14);
        let f = f.chunks_exact(14).map(|c| Function { at: word(c, 0), len: word(c, 4), print: word(c, 8), head: u16::from_le_bytes([c[12], c[13]]) }).collect();
        Some((f, p.chunks_exact(12).map(|c| (word(c, 0), [word(c, 4), word(c, 8)])).collect()))
    }

    /// How another program lies against the known one. `image`: what it loads, `code`: where in it the code is.
    pub fn find(&self, image: &[u8], code: (usize, usize)) -> Result<Moves, Error> {
        let Some((l, places)) = self.read() else { return Err(Error::Broken("the list of the program's functions is damaged".into())) };
        let same = |f: &Function, by: i64| usize::try_from(f.at as i64 + by).is_ok_and(|at| print(image, at, f.len as usize, usize::MAX) == Some(f.print));
        // Where in the other program each head occurs: made when something isn't where it was.
        let heads = std::cell::OnceCell::new();
        let at_heads = |h: u16| -> &[u32] {
            let all: &HashMap<u16, Vec<u32>> = heads.get_or_init(|| {
                let mut m: HashMap<u16, Vec<u32>> = HashMap::new();
                // (Functions begin at multiples of 16.)
                for at in (code.0.next_multiple_of(16)..code.1).step_by(16) {
                    if let Some(h) = head(image, at) {
                        m.entry(h).or_default().push(at as u32);
                    }
                }
                m
            });
            all.get(&h).map_or(&[], Vec::as_slice)
        };
        let mut found: Vec<Option<i64>> = vec![None; l.len()];
        let (mut by, mut i) = (0i64, 0);
        while i < l.len() {
            if same(&l[i], by) {
                found[i] = Some(by);
                i += 1;
                continue;
            }
            // Changed where it is: those behind it lie as before. Or all from here on lie elsewhere: what the next ones agree on.
            let next = || l[i + 1..(i + 40).min(l.len())].iter().filter(|f| f.len >= TELLING);
            if next().take(6).any(|f| same(f, by)) {
                i += 1;
                continue;
            }
            let mut votes: HashMap<i64, u32> = HashMap::new();
            for f in next().take(16) {
                for at in at_heads(f.head) {
                    let to = *at as i64 - f.at as i64;
                    if (to - by).abs() < FAR && same(f, to) {
                        *votes.entry(to).or_default() += 1;
                    }
                }
            }
            match votes.into_iter().filter(|v| v.1 >= 3).max_by_key(|v| (v.1, -(v.0 - by).abs())) {
                Some((to, _)) if to != by => by = to,
                _ => i += 1,
            }
        }
        // Single ones that lie among others now: like it, where none of the others is, the nearest first.
        let mut taken: HashSet<u32> = l.iter().zip(&found).filter_map(|(f, to)| Some((f.at as i64 + (*to)?) as u32)).collect();
        for i in 0..l.len() {
            if found[i].is_none() && l[i].len >= TELLING {
                let near = l[..i].iter().zip(&found).rev().find_map(|(_, to)| *to).unwrap_or(0);
                let mut free: Vec<i64> = at_heads(l[i].head).iter().filter(|at| !taken.contains(at)).map(|at| *at as i64 - l[i].at as i64).collect();
                free.sort_by_key(|to| (to - near).abs());
                if let Some(to) = free.into_iter().find(|to| same(&l[i], *to)) {
                    found[i] = Some(to);
                    taken.insert((l[i].at as i64 + to) as u32);
                }
            }
        }
        let mut parts: Vec<(u32, i32)> = Vec::new();
        let mut lost = Vec::new();
        for (f, to) in l.iter().zip(&found) {
            match to {
                Some(to) => parts.push((f.at, *to as i32)),
                None => lost.push((f.at, f.at + f.len)),
            }
        }
        // Data, by the instructions that name it: both, where both were found, have to say the same.
        let of = |at: u32| {
            let i = l.partition_point(|f| f.at <= at).checked_sub(1)?;
            let to = found[i].filter(|_| at < l[i].at + l[i].len)?;
            names(image, (at as i64 + to) as usize)
        };
        let (mut known, mut odd) = (0, 0);
        for (to, by) in &places {
            let l: Vec<u32> = by.iter().filter(|a| **a != 0).filter_map(|a| of(*a)).collect();
            match l[..] {
                [a] => parts.push((*to, a.wrapping_sub(*to) as i32)),
                [a, b] if a == b => parts.push((*to, a.wrapping_sub(*to) as i32)),
                [_, _] => odd += 1,
                _ => continue,
            }
            known += 1;
        }
        // (A program of another kind, or an older one: most of it isn't found again.)
        if found.iter().flatten().count() * 10 < l.len() * 9 || known * 10 < places.len() * 9 || odd * 100 > places.len() {
            return Err(Error::Broken(format!("{} of {} functions and {} of {} places in its data were found again, {odd} in two places", found.iter().flatten().count(), l.len(), known, places.len())));
        }
        Ok(Moves::of(parts, lost))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program of `order.len()` functions, in that order: each adds a number of its own from the data to one in its code, and calls the next by its number. `more`: so much is added to the
    /// numbers in the code of these. Its image, where each function lies and how long it is, the instructions that name data and what they name.
    fn program(order: &[usize], front: usize, data: usize, more: &[usize]) -> (Vec<u8>, Vec<(u32, u32)>, Vec<(u32, u32)>) {
        const LONG: usize = 48;
        let n = order.len();
        let mut image = vec![0xCC; data + n * 8];
        let place = |f: usize| front + order.iter().position(|o| *o == f).unwrap() * LONG;
        let (mut functions, mut refs) = (vec![(0, 0); n], vec![]);
        for f in 0..n {
            let at = place(f);
            let mut c: Vec<u8> = vec![0x55, 0x48, 0x89, 0xE5, 0xB8]; // push rbp; mov rbp, rsp; mov eax, number
            c.extend(((f * 7919 + 13 + if more.contains(&f) { 1 } else { 0 }) as u32).to_le_bytes());
            let named = data + f * 8;
            refs.push(((at + c.len()) as u32, named as u32));
            c.extend([0x03, 0x05]); // add eax, [rip + distance]
            c.extend((named as i32 - (at + c.len() + 4) as i32).to_le_bytes());
            c.push(0xE8); // call the next
            c.extend((place((f + 1) % n) as i32 - (at + c.len() + 4) as i32).to_le_bytes());
            c.extend([0x69, 0xC0]); // imul eax, eax, number
            c.extend(((f * f + 3) as u32).to_le_bytes());
            c.extend([0x74, 0xF8, 0x5D, 0xC3]); // je back; pop rbp; ret
            functions[f] = (at as u32, c.len() as u32);
            image[at..at + c.len()].copy_from_slice(&c);
        }
        (image, functions, refs)
    }

    #[test]
    fn a_program_that_lies_otherwise_is_found_again() {
        const N: usize = 60;
        let all: Vec<usize> = (0..N).collect();
        let (known, f, refs) = program(&all, 0x100, 0x2000, &[]);
        let list = Kin::make(&known, &f, &refs);
        let k = Kin(&list);
        // Itself: nothing lies elsewhere.
        assert_eq!(k.find(&known, (0x100, 0x1000)).unwrap(), Moves { to: vec![(0x100, 0)], back: vec![(0x100, 0)], lost: vec![] });
        // Everything further on, the data further still, two functions in each other's places, one that does something else.
        let mut order = all.clone();
        order.swap(20, 21);
        let (other, g, there) = program(&order, 0x340, 0x2800, &[40]);
        let m = k.find(&other, (0x100, 0x1400)).unwrap();
        for i in 0..N {
            assert_eq!((m.sure(f[i].0), m.sure(f[i].0 + 5)), (i != 40, i != 40), "{i}");
            assert_eq!((m.to(f[i].0), m.back(g[i].0)), (g[i].0, f[i].0), "{i}");
            assert_eq!((m.to(refs[i].1), m.back(there[i].1)), (there[i].1, refs[i].1), "{i}");
        }
        assert_eq!(m.lost(), [(f[40].0, f[40].0 + f[40].1)]);
        // Another program altogether.
        let (strange, ..) = program(&all, 0x100, 0x2000, &all);
        assert!(k.find(&strange, (0x100, 0x1000)).is_err());
        assert!(Kin(b"KIN1").find(&known, (0, 0)).is_err());
    }
}
