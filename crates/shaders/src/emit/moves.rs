//! Programs that move things (`Moves`): each lane reads one from a list, moves it, writes it into another and appends a record of it for
//! the draws. Beside each record they note how far its thing went in this step, so that a picture between two frames can show it a part
//! of that way further. Programs that copy records to other places among them (to bring a ribbon's pieces in order) take the note along.
//!
//! A note is four words: the way (three floats), and the record's own first word, by which whoever reads it sees that it belongs to that
//! record (programs that don't note anything append to the same list, and the memory is used frame after frame). Where the notes lie
//! says the row `ROW_WAYS` of the globals: the card's address, and how the second of the two lists of records that take turns is told from the first.
//!
//! (After the owner's First Light port, docs/PROVENANCE.md.)

use super::{R, T, e, ok};
use crate::program::{Program, usage};
use crate::{Moves, WAYS};
use gcn::analysis::{Plan, Prov, Ptr};
use gcn::{Enc, Inst};
use rspirv::spirv::Word;
use std::collections::BTreeSet;

/// The instructions that matter, by their place in the program: those that read a thing's place, write its new one, write a record's.
#[derive(Clone, Default, Debug)]
pub(crate) struct Found {
    read: BTreeSet<u32>,
    /// Those that read something else of a thing first, where its place isn't read at all (it is worked out anew each time, as for
    /// what sits on something that moves): with them it is read all the same.
    beside: BTreeSet<u32>,
    now: BTreeSet<u32>,
    into: BTreeSet<u32>,
    /// Of a program that copies records: those that read a record's place.
    copied: BTreeSet<u32>,
}

/// The operand that is nought.
const NOUGHT: u16 = 128;

/// The slot an instruction's buffer was given in: its kind and number.
fn slot(p: &Program, plan: &Plan, i: &Inst) -> Option<(u8, u8)> {
    let beyond = p.usage.iter().find(|u| u.kind == usage::EXTENDED).map(|u| u.register as u16);
    let at = match plan.inst_res.get(&i.pc).and_then(|r| plan.resources[r.0].dwords.first())? {
        Prov::User(r) => *r as u32,
        Prov::Mem(Ptr::User(b), off) if Some(*b) == beyond => 16 + off / 4,
        _ => return None,
    };
    p.usage.iter().find(|u| u.register as u32 == at && matches!(u.kind, usage::RESOURCE | usage::RW_RESOURCE)).map(|u| (u.kind, u.slot))
}

/// None: it isn't such a program.
pub(crate) fn find(p: &Program, plan: &Plan, code: &[Inst], m: Moves) -> Option<Found> {
    let mut f = Found::default();
    // (For each of the two lists things are read from: the first read of anything, whether one is of the place.)
    let mut lists = [(None, false); 2];
    for i in code {
        // (Plain words of an element by its number.)
        if i.enc != Enc::Mubuf || !i.buf_idxen() || i.buf_offen() || i.buf_soffset() != NOUGHT {
            continue;
        }
        let Some(u) = slot(p, plan, i) else { continue };
        let place = i.buf_offset() < 12;
        let list = match u {
            (usage::RESOURCE, s) if s == m.before => 0,
            (usage::RW_RESOURCE, s) if s == m.now => 1,
            (usage::RW_RESOURCE, s) if s == m.into && i.buf_offset() == 0 && matches!(i.op, 28..=31) => {
                f.into.insert(i.pc);
                continue;
            }
            (usage::RW_RESOURCE, s) if s == m.into && i.buf_offset() == 0 && matches!(i.op, 14 | 15) => {
                f.copied.insert(i.pc);
                continue;
            }
            _ => continue,
        };
        match i.op {
            12..=15 => {
                let (first, whole) = &mut lists[list];
                first.get_or_insert(i.pc);
                *whole |= place;
                if place {
                    f.read.insert(i.pc);
                }
            }
            28..=31 if list == 1 && place => {
                f.now.insert(i.pc);
            }
            _ => {}
        }
    }
    f.beside = lists.iter().filter(|l| !l.1).filter_map(|l| l.0).collect();
    let moves = lists[0].0.is_some() && !f.now.is_empty();
    if moves {
        f.copied.clear();
    }
    ((moves || !f.copied.is_empty() && f.now.is_empty()) && !f.into.is_empty()).then_some(f)
}

/// What a lane keeps: the place its thing was read with and the one it was written with, whether that has been.
pub(crate) struct Vars {
    found: Found,
    was: [Word; 3],
    now: [Word; 3],
    moved: Word,
    /// The number of the record whose place was read last, and the lower half of its list's address.
    from: [Word; 2],
}

pub(crate) fn declare(tr: &mut T, found: Found) {
    let ty = tr.t.fn_u32;
    let zero = tr.u(0);
    let mut var = |_| tr.b.variable(ty, None, rspirv::spirv::StorageClass::Function, Some(zero));
    let (was, now, moved, from) = (std::array::from_fn(&mut var), std::array::from_fn(&mut var), var(0), std::array::from_fn(&mut var));
    tr.moves = Some(Vars { found, was, now, moved, from });
}

/// Words of an element of number `index` were read, at `at` on the card, of a list that begins at an address whose lower half is `low`: where they
/// are of its place they are kept, by the lanes at work (`go`).
pub(crate) fn read(tr: &mut T, ins: &Inst, words: &[Word], (at, go): (Word, Word), index: Option<Word>, low: Word) -> R<()> {
    let Some(v) = &tr.moves else { return Ok(()) };
    let (was, u) = (v.was, tr.t.u32);
    if let Some(i) = index.filter(|_| v.found.copied.contains(&ins.pc)) {
        for (p, new) in v.from.into_iter().zip([i, low]) {
            let old = e(tr.b.load(u, None, p, None, []))?;
            let new = e(tr.b.select(u, None, go, new, old))?;
            ok(tr.b.store(p, new, None, []))?;
        }
        return Ok(());
    }
    let (from, words) = if v.found.read.contains(&ins.pc) {
        (ins.buf_offset() as usize / 4, words.to_vec())
    } else if v.found.beside.contains(&ins.pc) {
        (0, super::memory::first_words(tr, at, ins.buf_offset(), go, 3)?)
    } else {
        return Ok(());
    };
    for (k, w) in words.iter().enumerate() {
        let Some(&p) = was.get(from + k) else { break };
        let old = e(tr.b.load(u, None, p, None, []))?;
        let new = e(tr.b.select(u, None, go, *w, old))?;
        ok(tr.b.store(p, new, None, []))?;
    }
    Ok(())
}

/// A lane writes words into an element of number `index`, of a list that begins at an address whose lower half is `low` (it is at work, and the
/// element is there): its thing's new place, or a record's.
pub(crate) fn written(tr: &mut T, ins: &Inst, words: &[Word], index: Option<Word>, low: Word) -> R<()> {
    let Some(v) = &tr.moves else { return Ok(()) };
    let (u, f) = (tr.t.u32, tr.t.f32);
    if v.found.now.contains(&ins.pc) {
        let (now, moved) = (v.now, v.moved);
        for (k, w) in words.iter().enumerate() {
            let Some(&p) = now.get(ins.buf_offset() as usize / 4 + k) else { break };
            ok(tr.b.store(p, *w, None, []))?;
        }
        let one = tr.u(1);
        return ok(tr.b.store(moved, one, None, []));
    }
    let Some(index) = index.filter(|_| v.found.into.contains(&ins.pc)) else { return Ok(()) };
    let (was, now, moved, from, copies) = (v.was, v.now, v.moved, v.from, !v.found.copied.is_empty());
    let to = place(tr, index, low)?;
    if copies {
        // (The whole note: the record's first word comes along with the record.)
        let [i, low] = [e(tr.b.load(u, None, from[0], None, []))?, e(tr.b.load(u, None, from[1], None, []))?];
        let from = place(tr, i, low)?;
        for (k, w) in super::memory::words(tr, from, 4)?.into_iter().enumerate() {
            super::memory::put(tr, to, k as u32, w)?;
        }
        return Ok(());
    }
    let zero = tr.u(0);
    let m = e(tr.b.load(u, None, moved, None, []))?;
    let m = e(tr.b.i_not_equal(tr.t.bool_, None, m, zero))?;
    for k in 0..3 {
        let (a, b) = (e(tr.b.load(u, None, now[k], None, []))?, e(tr.b.load(u, None, was[k], None, []))?);
        let (a, b) = (e(tr.b.bitcast(f, None, a))?, e(tr.b.bitcast(f, None, b))?);
        let d = e(tr.b.f_sub(f, None, a, b))?;
        let d = e(tr.b.bitcast(u, None, d))?;
        let d = e(tr.b.select(u, None, m, d, zero))?;
        super::memory::put(tr, to, k as u32, d)?;
    }
    super::memory::put(tr, to, 3, words[0])
}
/// Where the note of record `index` lies: behind those of the first list if its list is the second.
fn place(tr: &mut T, index: Word, low: Word) -> R<Word> {
    let u = tr.t.u32;
    let row = super::memory::global(tr, crate::ROW_WAYS)?;
    let (second, zero, most) = (e(tr.b.composite_extract(u, None, row, [2]))?, tr.u(0), tr.u(WAYS));
    let other = e(tr.b.i_equal(tr.t.bool_, None, low, second))?;
    let first = e(tr.b.select(u, None, other, most, zero))?;
    let last = tr.u(WAYS - 1);
    let i = e(tr.b.bitwise_and(u, None, index, last))?;
    let i = e(tr.b.i_add(u, None, first, i))?;
    super::memory::note(tr, row, i)
}
