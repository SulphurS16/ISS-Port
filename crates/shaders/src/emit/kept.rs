//! What a translation says of its program besides the program for the card, as bytes and back: so that a later run, whose driver's work is kept
//! (`gnm::made`), needs no translation at all. Good for this translator only (`VERSION`).

use super::formats::Formats;
use super::reach::{How, Memory, Reach};
use super::shapes::{Class, ImageUse, Shape};
use super::sources::{SamplerSource, Source};
use crate::{Shader, Stage};
use gcn::analysis::{Prov, Ptr, SOp};
use std::sync::Arc;

const SHAPES: [Shape; 7] = [Shape::D1, Shape::D2, Shape::D3, Shape::Cube, Shape::D1Array, Shape::D2Array, Shape::CubeArray];
const CLASSES: [Class; 3] = [Class::Float, Class::Int, Class::Uint];
const HOWS: [How; 4] = [How::Read, How::Added, How::Appended, How::Written];
#[rustfmt::skip]
const OPS: [SOp; 23] = [
    SOp::Add, SOp::Sub, SOp::Mul, SOp::And, SOp::Or, SOp::Xor, SOp::AndN2, SOp::OrN2, SOp::Nand, SOp::Nor, SOp::Xnor, SOp::Shl, SOp::Shr, SOp::Ashr,
    SOp::BfeU, SOp::BfeI, SOp::Bfm, SOp::MinI, SOp::MinU, SOp::MaxI, SOp::MaxU, SOp::Carry, SOp::Borrow,
];
/// No chain of pointers of the game's is as long: a damaged file ends here, not the stack.
const DEEP: u32 = 64;

/// Numbers, seven bits a byte (most are small).
#[derive(Default)]
struct Out(Vec<u8>);
impl Out {
    fn n(&mut self, mut v: u64) {
        while v >= 128 {
            self.0.push(v as u8 | 128);
            v >>= 7;
        }
        self.0.push(v as u8);
    }
    fn many<T>(&mut self, l: &[T], mut f: impl FnMut(&mut Out, &T)) {
        self.n(l.len() as u64);
        l.iter().for_each(|x| f(self, x));
    }
    fn of<T: PartialEq>(&mut self, all: &[T], x: &T) {
        self.0.push(all.iter().position(|y| y == x).expect("all there are") as u8);
    }
    fn image(&mut self, i: &ImageUse) {
        self.n(i.resource as u64);
        self.of(&SHAPES, &i.shape);
        self.of(&CLASSES, &i.class);
        self.0.push(i.storage as u8);
    }
    fn two(&mut self, k: u8, p: &(Prov, Prov)) {
        self.0.push(k);
        self.prov(&p.0);
        self.prov(&p.1);
    }
    fn ptr(&mut self, p: &Ptr) {
        match p {
            Ptr::User(r) => (self.0.push(0), self.n(*r as u64)).1,
            Ptr::Mem(b, at) => (self.0.push(1), self.n(*at as u64), self.ptr(b)).2,
            Ptr::Abs(a) => (self.0.push(2), self.n(*a)).1,
            Ptr::Pair(x) => self.two(3, x),
        }
    }
    fn prov(&mut self, p: &Prov) {
        match p {
            Prov::Unknown => self.0.push(0),
            Prov::User(r) => (self.0.push(1), self.n(*r as u64)).1,
            Prov::Const(c) => (self.0.push(2), self.n(*c as u64)).1,
            Prov::Mem(p, at) => (self.0.push(3), self.n(*at as u64), self.ptr(p)).2,
            Prov::PtrLo(p, at) => (self.0.push(4), self.n(*at as u64), self.ptr(p)).2,
            Prov::PtrHi(p, at) => (self.0.push(5), self.n(*at as u64), self.ptr(p)).2,
            Prov::Op(o, x) => (self.0.push(6), self.of(&OPS, o), self.prov(&x.0), self.prov(&x.1)).3,
            Prov::DynLo(x) => (self.0.push(7), self.prov(x)).1,
            Prov::DynHi(x) => self.two(8, x),
        }
    }
}

struct In<'a>(&'a [u8]);
impl In<'_> {
    fn byte(&mut self) -> Option<u8> {
        let (b, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(*b)
    }
    fn n(&mut self) -> Option<u64> {
        let mut v = 0;
        for i in 0..10 {
            let b = self.byte()?;
            v |= (b as u64 & 127) << (7 * i);
            if b < 128 {
                return Some(v);
            }
        }
        None
    }
    fn u(&mut self) -> Option<u32> {
        self.n()?.try_into().ok()
    }
    fn many<T>(&mut self, mut f: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let n = self.u()? as usize;
        (n <= self.0.len()).then(|| (0..n).map(|_| f(self)).collect())?
    }
    fn of<T: Copy>(&mut self, all: &[T]) -> Option<T> {
        all.get(self.byte()? as usize).copied()
    }
    fn image(&mut self) -> Option<ImageUse> {
        Some(ImageUse { resource: self.u()?, shape: self.of(&SHAPES)?, class: self.of(&CLASSES)?, storage: self.byte()? != 0 })
    }
    fn ptr(&mut self, left: u32) -> Option<Ptr> {
        let left = left.checked_sub(1)?;
        Some(match self.byte()? {
            0 => Ptr::User(self.u()?.try_into().ok()?),
            1 => {
                let at = self.u()?;
                Ptr::Mem(Arc::new(self.ptr(left)?), at)
            }
            2 => Ptr::Abs(self.n()?),
            3 => Ptr::Pair(Arc::new((self.prov(left)?, self.prov(left)?))),
            _ => return None,
        })
    }
    fn prov(&mut self, left: u32) -> Option<Prov> {
        let left = left.checked_sub(1)?;
        Some(match self.byte()? {
            0 => Prov::Unknown,
            1 => Prov::User(self.u()?.try_into().ok()?),
            2 => Prov::Const(self.u()?),
            k @ 3..=5 => {
                let at = self.u()?;
                let p = self.ptr(left)?;
                [Prov::Mem, Prov::PtrLo, Prov::PtrHi][k as usize - 3](p, at)
            }
            6 => {
                let o = self.of(&OPS)?;
                Prov::Op(o, Arc::new((self.prov(left)?, self.prov(left)?)))
            }
            7 => Prov::DynLo(Arc::new(self.prov(left)?)),
            8 => Prov::DynHi(Arc::new((self.prov(left)?, self.prov(left)?))),
            _ => return None,
        })
    }
}

impl Shader {
    /// All but the program for the card itself.
    pub fn said(&self) -> Vec<u8> {
        let mut o = Out::default();
        o.0.push(self.stage as u8);
        let switches = [self.writes_depth, self.writes_memory, self.wave, self.wave64, self.subgroups, self.structured, self.notes_ways, self.reach.unknown];
        o.0.extend([self.targets, self.whole_targets, switches.iter().enumerate().fold(0, |v, (i, s)| v | (*s as u8) << i)]);
        o.n(self.outputs as u64);
        o.n(self.inputs as u64);
        o.many(&self.images, |o, i| o.image(i));
        o.many(&self.sources, |o, s| (o.image(&s.image), s.words.iter().for_each(|w| o.prov(w))).1);
        o.many(&self.samplers, |o, s| {
            o.prov(&s.word);
            o.many(&s.images, |o, w| w.iter().for_each(|w| o.prov(w)));
        });
        o.many(&self.reach.buffers, |o, m| {
            m.base.iter().chain([&m.records]).for_each(|p| o.prov(p));
            let (a, b) = m.part.map_or((0, 0), |p| (p.0 as u64 + 1, p.1 as u64));
            o.n(a);
            o.n(b);
            o.of(&HOWS, &m.how);
        });
        o.many(&self.reach.images, |o, (p, h)| (o.prov(p), o.of(&HOWS, h)).1);
        o.many(&self.reach.tables, |o, (p, a, b)| (o.ptr(p), o.n(*a as u64), o.n(*b as u64)).2);
        o.many(&self.formats.words, |o, p| o.prov(p));
        o.many(&self.warnings, |o, w| o.many(w.as_bytes(), |o, b| o.0.push(*b)));
        o.0
    }
    /// The same back, without the program for the card. None: it isn't of this form.
    pub fn from_said(b: &[u8]) -> Option<Shader> {
        let mut i = In(b);
        let stage = i.of(&[Stage::Vertex, Stage::Pixel, Stage::Compute])?;
        let (targets, whole_targets, s) = (i.byte()?, i.byte()?, i.byte()?);
        let is = |k: u32| s >> k & 1 != 0;
        let x = Shader {
            spirv: vec![],
            stage,
            targets,
            whole_targets,
            writes_depth: is(0),
            writes_memory: is(1),
            wave: is(2),
            wave64: is(3),
            subgroups: is(4),
            structured: is(5),
            notes_ways: is(6),
            outputs: i.u()?,
            inputs: i.u()?,
            images: i.many(|i| i.image())?,
            sources: i.many(|i| Some(Source { image: i.image()?, words: [i.prov(DEEP)?, i.prov(DEEP)?] }))?,
            samplers: i.many(|i| Some(SamplerSource { word: i.prov(DEEP)?, images: i.many(|i| Some([i.prov(DEEP)?, i.prov(DEEP)?]))? }))?,
            reach: Reach {
                buffers: i.many(|i| {
                    let (base, records) = ([i.prov(DEEP)?, i.prov(DEEP)?], i.prov(DEEP)?);
                    let (a, b) = (i.u()?, i.u()?);
                    Some(Memory { base, records, part: a.checked_sub(1).map(|a| (a, b)), how: i.of(&HOWS)? })
                })?,
                images: i.many(|i| Some((i.prov(DEEP)?, i.of(&HOWS)?)))?,
                tables: i.many(|i| Some((i.ptr(DEEP)?, i.u()?, i.u()?)))?,
                unknown: is(7),
            },
            formats: Formats::of(i.many(|i| i.prov(DEEP))?),
            warnings: i.many(|i| String::from_utf8(i.many(|i| i.byte())?).ok())?,
        };
        i.0.is_empty().then_some(x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_said_comes_back() {
        let chain = Ptr::Mem(Arc::new(Ptr::Mem(Arc::new(Ptr::User(4)), 0x30)), 0x110);
        let two = Arc::new((Prov::User(3), Prov::Const(u32::MAX)));
        let all = [
            Prov::Unknown,
            Prov::User(7),
            Prov::Mem(chain.clone(), 12),
            Prov::PtrLo(Ptr::Abs(0x1234_5678_9abc_def0), 1),
            Prov::PtrHi(Ptr::Pair(two.clone()), 2),
            Prov::Op(SOp::Borrow, two.clone()),
            Prov::DynLo(Arc::new(Prov::Const(300))),
            Prov::DynHi(two),
        ];
        let image = ImageUse { resource: 200, shape: Shape::CubeArray, class: Class::Uint, storage: true };
        let s = Shader {
            spirv: vec![],
            stage: Stage::Pixel,
            targets: 5,
            whole_targets: 1,
            writes_depth: true,
            writes_memory: false,
            wave: true,
            wave64: false,
            subgroups: true,
            structured: false,
            notes_ways: true,
            outputs: 0x8000_0001,
            inputs: 77,
            images: vec![image, image],
            sources: vec![Source { image, words: [all[2].clone(), all[5].clone()] }],
            samplers: vec![SamplerSource { word: all[1].clone(), images: vec![[all[3].clone(), all[4].clone()], [all[6].clone(), all[7].clone()]] }],
            reach: Reach {
                buffers: vec![Memory { base: [all[0].clone(), all[2].clone()], records: all[5].clone(), part: Some((0, 64)), how: How::Appended }, Memory { base: [all[0].clone(), all[0].clone()], records: all[0].clone(), part: None, how: How::Read }],
                images: vec![(all[4].clone(), How::Written)],
                tables: vec![(chain, 16, 4096)],
                unknown: true,
            },
            formats: Formats::of(vec![all[2].clone(), all[1].clone()]),
            warnings: vec!["not all of it is known".into(), String::new()],
        };
        let b = s.said();
        assert_eq!(format!("{:?}", Shader::from_said(&b).unwrap()), format!("{s:?}"));
        // Cut short anywhere, or longer, it is nothing.
        assert!((0..b.len()).all(|n| Shader::from_said(&b[..n]).is_none()));
        assert!(Shader::from_said(&[&b[..], &[0]].concat()).is_none());
        // A chain without an end is no reason to run out of stack.
        let mut deep = Out::default();
        (0..100_000).for_each(|_| deep.0.push(7));
        assert!(In(&deep.0).prov(DEEP).is_none());
    }
}
