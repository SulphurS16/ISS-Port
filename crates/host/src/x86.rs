//! All that writes x86 code: jumps to our functions, the way to the program's own where ours go on with it, the place of the thread's
//! data, and AMD's SSE4a for processors that don't have it.

use crate::table::{Frames, Since, TICKS, Watched};
use crate::{Call, Error, Replace, Result, Swap, broken};
use iced_x86::code_asm::*;
use iced_x86::{BlockEncoder, BlockEncoderOptions, Code, Decoder, DecoderOptions, FlowControl, Instruction, InstructionBlock, Mnemonic, OpKind};
use std::sync::atomic::{AtomicUsize, Ordering::*};

/// The program's memory while it is prepared, and room near it.
pub(crate) struct Writer<'a> {
    base: usize,
    pub image: &'a mut [u8],
    near: &'a mut [u8],
    used: usize,
}

fn no(e: impl std::fmt::Display) -> Error {
    Error::Broken(e.to_string())
}

/// Where a way for ours goes (`Writer::back`): to a place near the program, or to what stands at an address.
enum To {
    Near(usize),
    Named(usize),
}
/// So many words are laid on the stack once more at most: an even number, as calls want it.
const WORDS: usize = 8;
/// Ways for functions that are named later: how many, for how many words on the stack (0, or up to so many).
const MANY: usize = 512;
const WAYS: [(usize, usize); 2] = [(MANY, 0), (MANY / 8, WORDS)];
/// For both: where each goes, where each lies, how many are given out.
static TO: [[AtomicUsize; MANY]; 2] = [const { [const { AtomicUsize::new(0) }; MANY] }; 2];
static LIE: [[AtomicUsize; MANY]; 2] = [const { [const { AtomicUsize::new(0) }; MANY] }; 2];
static GIVEN: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
/// A way to `to` with the wide registers' upper halves empty behind it (`words`: `on_the_stack`); `to` itself where there is none left, or it is given too much for that.
pub fn way(to: usize, words: usize) -> usize {
    let kind = (words > 0) as usize;
    if words > WORDS {
        return to;
    }
    let n = GIVEN[kind].fetch_add(1, Relaxed);
    let at = if n < WAYS[kind].0 { LIE[kind][n].load(Relaxed) } else { 0 };
    if at == 0 {
        return to;
    }
    TO[kind][n].store(to, Release);
    at
}

impl<'a> Writer<'a> {
    pub fn new(base: usize, image: &'a mut [u8], near: &'a mut [u8]) -> Writer<'a> {
        Writer { base, image, near, used: 0 }
    }
    /// Where the next piece near the program will lie.
    fn next(&self) -> usize {
        self.base + self.image.len() + self.used
    }
    fn put(&mut self, code: &[u8]) -> Result<usize> {
        let at = self.next();
        let Some(room) = self.near.get_mut(self.used..self.used + code.len()) else { return broken("no room near the program's code") };
        room.copy_from_slice(code);
        self.used = (self.used + code.len() + 15) & !15;
        Ok(at)
    }
    /// A jump to any address, near the program. `rests`: with the upper halves of the wide registers empty from there on.
    ///
    /// The game's code never empties them, as the console's processor doesn't mind, nor any other of AMD's: 11,375 instructions in 1,780 of its functions use those registers, and two functions
    /// empty them. On Intel's every plain vector instruction behind such a function waits for the one before it (since 2015), or costs some 70 steps at each change from the one kind of code to the
    /// other (2011 to 2015): this port's, Rust's, Windows' and the graphics driver's. Nobody hands anything on in those halves: behind none of the program's 113,333 calls, nor at the beginning of
    /// one of the functions the port changes, is a wide register read before it is written (`tools/re/wide.py`). So they are emptied wherever the program's code goes over to other code: here, where
    /// it calls ours and the system's, and in `back`, where ours have called one of its own. (Found by the owner's First Light port, 514353c, who empties them on the first of these ways.)
    pub fn hop(&mut self, to: usize, rests: bool) -> Result<usize> {
        let mut c = if rests { vec![0xC5, 0xF8, 0x77] } else { vec![] }; // vzeroupper
        c.extend_from_slice(&[0xFF, 0x25, 0, 0, 0, 0]); // jmp [rip]
        c.extend_from_slice(&(to as u64).to_le_bytes());
        self.put(&c)
    }
    /// A way for ours to a function of the program's, near it, that comes back with the upper halves of the wide registers empty. `words`: so many of what it is given may lie on the stack
    /// (`on_the_stack`): they are laid there once more. None: too many for that.
    fn back(&mut self, to: To, words: usize) -> Result<Option<usize>> {
        let mut a = CodeAssembler::new(64).map_err(no)?;
        let call = |a: &mut CodeAssembler| match to {
            To::Near(at) => a.call(at as u64),
            // (r11 is nobody's: nothing is given in it, and it needn't be kept.)
            To::Named(place) => a.mov(r11, place as u64).and_then(|_| a.call(qword_ptr(r11))),
        };
        // (Its frame begins as every one of the program's does: by that the system finds its way up the stack through it, `sys::fault::code`.)
        a.push(rbp).map_err(no)?;
        a.mov(rbp, rsp).map_err(no)?;
        if words == 0 {
            call(&mut a).map_err(no)?;
            a.pop(rbp).map_err(no)?;
        } else if words <= WORDS {
            a.sub(rsp, 8 * WORDS as i32).map_err(no)?;
            // (Behind rbp and the way back. What nobody put there is laid down with it and does no harm.)
            for i in 0..WORDS as i32 {
                a.mov(r11, qword_ptr(rbp + 16 + 8 * i)).map_err(no)?;
                a.mov(qword_ptr(rsp + 8 * i), r11).map_err(no)?;
            }
            call(&mut a).map_err(no)?;
            a.leave().map_err(no)?;
        } else {
            return Ok(None);
        }
        a.vzeroupper().map_err(no)?;
        a.ret().map_err(no)?;
        let c = a.assemble(self.next() as u64).map_err(no)?;
        self.put(&c).map(Some)
    }
    /// Such ways for functions that are named only later on, when the program can't be written to any more: each goes where its place in `TO` says.
    pub fn ways(&mut self) -> Result<()> {
        for (kind, (many, words)) in WAYS.into_iter().enumerate() {
            for i in 0..many {
                let place = &raw const TO[kind][i] as usize;
                let at = self.back(To::Named(place), words)?.unwrap_or(0);
                LIE[kind][i].store(at, Relaxed);
            }
        }
        Ok(())
    }
    /// Puts a jump at `at` (an offset), over `len` bytes of code nobody runs any more.
    fn jump(&mut self, at: usize, len: usize, to: usize) -> Result<()> {
        let rel = i32::try_from(to as i64 - (self.base + at + 5) as i64).map_err(no)?;
        self.image[at] = 0xE9;
        self.image[at + 1..at + 5].copy_from_slice(&rel.to_le_bytes());
        self.image[at + 5..at + len].fill(0xCC);
        Ok(())
    }

    /// Has one call go elsewhere.
    pub fn redirect(&mut self, c: &Call) -> Result<()> {
        let at = c.at as usize;
        let there = self.image.get(at..at + 5).is_some_and(|i| i[0] == 0xE8 && at as i64 + 5 + i32::from_le_bytes(i[1..5].try_into().unwrap()) as i64 == c.from as i64);
        if !there {
            return broken(format!("there is no call of {:#x} at {at:#x}", c.from));
        }
        let hop = self.hop(c.ours, true)?;
        let rel = i32::try_from(hop as i64 - (self.base + at + 5) as i64).map_err(no)?;
        self.image[at + 1..at + 5].copy_from_slice(&rel.to_le_bytes());
        Ok(())
    }
    /// Has a few instructions call ours instead (`Swap`).
    pub fn swap(&mut self, s: &Swap) -> Result<()> {
        let (at, len) = (s.at as usize, s.len as usize);
        // (Whole instructions, the last one ending where they end. That the program is the right one has been told before.)
        let whole = |code: &[u8]| {
            let mut d = Decoder::with_ip(64, code, (self.base + at) as u64, DecoderOptions::NONE);
            while d.can_decode() {
                if d.decode().is_invalid() {
                    return false;
                }
            }
            true
        };
        if len < 5 || !self.image.get(at..at + len).is_some_and(whole) {
            return broken(format!("the code at {at:#x} isn't what the port expects there"));
        }
        // (In the midst of a function: what it has in its registers stays. Only where the instructions called something themselves had it nothing there any more.)
        let calls = Decoder::with_ip(64, &self.image[at..at + len], (self.base + at) as u64, DecoderOptions::NONE).iter().any(|i| matches!(i.flow_control(), FlowControl::Call | FlowControl::IndirectCall));
        let hop = self.hop(s.ours, calls)?;
        let rel = i32::try_from(hop as i64 - (self.base + at + 5) as i64).map_err(no)?;
        self.image[at] = 0xE8;
        self.image[at + 1..at + 5].copy_from_slice(&rel.to_le_bytes());
        self.image[at + 5..at + len].fill(0x90);
        Ok(())
    }
    /// Has a place that turns ticks into a number go by the time as it was (`Since`): a jump to a piece of code near the program, which does the same, adds what is missing
    /// and goes on behind the instructions the jump took the place of.
    pub fn since(&mut self, s: &Since) -> Result<()> {
        const LEFT: i32 = 16;
        const { assert!(size_of::<Frames>() == LEFT as usize + 16 * TICKS) };
        let at = s.at as usize;
        let wrong = || broken(format!("no ticks become a number at {at:#x}"));
        let Some(code) = self.image.get(at..at + 32) else { return wrong() };
        let mut d = Decoder::with_ip(64, code, (self.base + at) as u64, DecoderOptions::NONE);
        let first = d.decode();
        if first.code() != Code::VEX_Vcvtsi2sd_xmm_xmm_rm32 || first.op2_kind() != OpKind::Register {
            return wrong();
        }
        let (Some(to), Some(ticks)) = (registers::xmm::get_xmm(first.op0_register()), registers::gpr32::get_gpr32(first.op2_register())) else { return wrong() };
        let (mut behind, mut len) = (vec![], first.len());
        while len < 5 {
            let i = d.decode();
            if i.is_invalid() || i.flow_control() != FlowControl::Next {
                return wrong();
            }
            len += i.len();
            behind.push(i);
        }
        // Three registers of its own to work with, none of them the ticks'.
        let mut free = [r8d, r9d, r10d, r11d].into_iter().filter(|r| *r != ticks);
        let mut one = || free.next().unwrap_or(r8d);
        let (start, clock, place) = (one(), one(), one());
        let wide = |r: AsmRegister32| registers::gpr64::get_gpr64(iced_x86::Register::from(r).full_register()).unwrap_or(r8);
        let mut c = CodeAssembler::new(64).map_err(no)?;
        let mut end = c.create_label();
        c.add_instruction(first).map_err(no)?;
        // (A function that calls nothing may keep things below the top of the stack.)
        c.lea(rsp, rsp - 128).map_err(no)?;
        c.pushfq().map_err(no)?;
        for r in [start, clock, place] {
            c.push(wide(r)).map_err(no)?;
        }
        if let Some(w) = s.watched {
            c.mov(wide(clock), w as *const Watched as u64).map_err(no)?;
            c.inc(qword_ptr(wide(clock) + 8)).map_err(no)?;
            c.cmp(dword_ptr(wide(clock)), 0).map_err(no)?;
            c.je(end).map_err(no)?;
        }
        let Some(likelier) = s.clocks.first() else { return broken("ticks of no clock") };
        let mut now = c.create_label();
        for f in s.clocks {
            // The tick it began at, and what was left over then.
            let mut next = c.create_label();
            c.mov(wide(clock), *f as *const Frames as u64).map_err(no)?;
            c.mov(start, dword_ptr(wide(clock))).map_err(no)?;
            c.sub(start, ticks).map_err(no)?;
            c.mov(place, start).map_err(no)?;
            c.and(place, TICKS as i32 - 1).map_err(no)?;
            c.shl(place, 4).map_err(no)?;
            c.cmp(dword_ptr(wide(clock) + wide(place) + LEFT), start).map_err(no)?;
            c.jne(next).map_err(no)?;
            c.vsubsd(to, to, qword_ptr(wide(clock) + wide(place) + LEFT + 8)).map_err(no)?;
            c.jmp(now).map_err(no)?;
            c.set_label(&mut next).map_err(no)?;
        }
        // (At no frame's time, or too long ago.)
        c.mov(wide(clock), *likelier as *const Frames as u64).map_err(no)?;
        c.set_label(&mut now).map_err(no)?;
        c.mov(place, dword_ptr(wide(clock))).map_err(no)?;
        c.and(place, TICKS as i32 - 1).map_err(no)?;
        c.shl(place, 4).map_err(no)?;
        c.vaddsd(to, to, qword_ptr(wide(clock) + wide(place) + LEFT + 8)).map_err(no)?;
        c.set_label(&mut end).map_err(no)?;
        for r in [place, clock, start] {
            c.pop(wide(r)).map_err(no)?;
        }
        c.popfq().map_err(no)?;
        c.lea(rsp, rsp + 128).map_err(no)?;
        for i in behind {
            c.add_instruction(i).map_err(no)?;
        }
        c.jmp((self.base + at + len) as u64).map_err(no)?;
        let code = c.assemble(self.next() as u64).map_err(no)?;
        let there = self.put(&code)?;
        self.jump(at, len, there)
    }
    pub fn replace(&mut self, r: &Replace) -> Result<()> {
        let why = |e: Error| Error::Broken(format!("{} (+{:#x}) can't be replaced: {e}", r.name, r.at));
        let at = r.at as usize;
        let Some(code) = self.image.get(at..at + 64).map(<[u8]>::to_vec) else { return broken(format!("{} lies outside the program", r.name)) };
        if code[0] == 0xE9 && self.is_ours(at) {
            return broken(format!("{} (+{:#x}) is replaced twice", r.name, r.at));
        }
        let mut len = 5;
        if let Some((own, words)) = r.own {
            let (first, n) = beginning(&code, self.base + at).map_err(why)?;
            let way = moved(&first, self.base + at + n, self.next()).map_err(why)?;
            let way = self.put(&way).map_err(why)?;
            own.store(self.back(To::Near(way), words).map_err(why)?.unwrap_or(way), SeqCst);
            len = n;
        }
        let hop = self.hop(r.ours, true).map_err(why)?;
        self.jump(at, len, hop).map_err(why)
    }
    /// Whether the jump at `at` goes to what was put near the program.
    fn is_ours(&self, at: usize) -> bool {
        let rel = i32::from_le_bytes(self.image[at + 1..at + 5].try_into().unwrap());
        let to = (at as i64 + 5 + rel as i64) as usize;
        (self.image.len()..self.image.len() + self.used).contains(&to)
    }

    /// What is called for an import nobody has: `tell(i)`, on a straight stack.
    pub fn nobody(&mut self, i: usize, tell: usize) -> Result<usize> {
        let mut a = CodeAssembler::new(64).map_err(no)?;
        a.and(rsp, -16).map_err(no)?;
        a.mov(edi, i as i32).map_err(no)?;
        a.mov(rax, tell as u64).map_err(no)?;
        a.call(rax).map_err(no)?;
        a.ud2().map_err(no)?;
        let c = a.assemble(self.next() as u64).map_err(no)?;
        self.put(&c)
    }

    /// `mov <register>, fs:[0]` becomes `mov <register>, gs:[<our word>]`, in the same nine bytes. `known`: how many there have to be, where that is known.
    pub fn thread_reads(&mut self, code: (usize, usize)) -> Result<usize> {
        let Some(place) = sys::thread::word_place() else { return broken("this system has no place for the threads' data") };
        let (mut n, mut i) = (0, code.0);
        while i + 9 <= code.1 {
            let b = &mut self.image[i..i + 9];
            if b[0] == 0x64 && b[1] & 0xFB == 0x48 && b[2] == 0x8B && b[3] & 0xC7 == 0x04 && b[4] == 0x25 && b[5..9] == [0; 4] {
                b[0] = 0x65;
                b[5..9].copy_from_slice(&place.to_le_bytes());
                n += 1;
                i += 9;
            } else {
                i += 1;
            }
        }
        Ok(n)
    }

    /// Functions with SSE4a get a copy that does without, where the processor doesn't have it. (HOST_NO_SSE4A: here too, to try it.)
    pub fn sse4a(&mut self, functions: &[(u32, u32)]) -> Result<()> {
        if sse4a::have() && std::env::var_os("HOST_NO_SSE4A").is_none() {
            return Ok(());
        }
        for &(from, to) in functions {
            let code = self.image[from as usize..to as usize].to_vec();
            let c = sse4a::without(&code, self.base + from as usize, self.next()).map_err(|e| Error::Broken(format!("+{from:#x} can't do without SSE4a: {e}")))?;
            let at = self.put(&c)?;
            self.jump(from as usize, 5, at)?;
        }
        super::WITHOUT.store(functions.len() as u32, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }
}

/// The instructions at the start of a function that a jump would write over, and their length.
fn beginning(code: &[u8], ip: usize) -> Result<(Vec<Instruction>, usize)> {
    let mut d = Decoder::with_ip(64, code, ip as u64, DecoderOptions::NONE);
    let (mut list, mut n) = (Vec::new(), 0);
    while n < 5 {
        let i = d.decode();
        if i.is_invalid() {
            return broken("its first bytes aren't instructions");
        }
        n += i.len();
        let ends = matches!(i.flow_control(), FlowControl::Return | FlowControl::UnconditionalBranch | FlowControl::IndirectBranch | FlowControl::Interrupt | FlowControl::Exception);
        list.push(i);
        if ends && n < 5 {
            return broken("it is shorter than a jump");
        }
    }
    Ok((list, n))
}
/// Those instructions at another place, then a jump back.
fn moved(list: &[Instruction], back: usize, to: usize) -> Result<Vec<u8>> {
    let mut l = list.to_vec();
    l.push(Instruction::with_branch(Code::Jmp_rel32_64, back as u64).map_err(no)?);
    BlockEncoder::encode(64, InstructionBlock::new(&l, to as u64), BlockEncoderOptions::NONE).map(|r| r.code_buffer).map_err(no)
}

/// AMD's SSE4a (EXTRQ, INSERTQ). Only the low half of the target is defined afterwards; here the upper half stays as it was.
pub mod sse4a {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Op {
        Extract { to: u8, len: u8, from: u8 },
        /// Length and place stand in the second register.
        ExtractBy { to: u8, by: u8 },
        Insert { to: u8, what: u8, len: u8, at: u8 },
        /// Length and place stand in the upper half of the second register.
        InsertBy { to: u8, what: u8 },
    }
    pub fn have() -> bool {
        // SAFETY: every x86-64 processor answers.
        #[allow(unused_unsafe)]
        let r = unsafe { std::arch::x86_64::__cpuid(0x8000_0001) };
        r.ecx & 1 << 6 != 0
    }
    fn op(i: &Instruction) -> Option<Op> {
        let x = |n| i.op_register(n).number() as u8;
        match (i.mnemonic(), i.op_count()) {
            (Mnemonic::Extrq, 3) if i.op1_kind() == OpKind::Immediate8 => Some(Op::Extract { to: x(0), len: i.immediate8() & 63, from: i.immediate8_2nd() & 63 }),
            (Mnemonic::Extrq, 2) => Some(Op::ExtractBy { to: x(0), by: x(1) }),
            (Mnemonic::Insertq, 4) => Some(Op::Insert { to: x(0), what: x(1), len: i.immediate8() & 63, at: i.immediate8_2nd() & 63 }),
            (Mnemonic::Insertq, 2) => Some(Op::InsertBy { to: x(0), what: x(1) }),
            _ => None,
        }
    }
    /// So many bits; none means all 64.
    fn bits(n: u8) -> u64 {
        u64::MAX >> ((64 - n as u32) & 63)
    }

    /// A whole function at another place, without SSE4a.
    pub fn without(code: &[u8], ip: usize, to: usize) -> std::result::Result<Vec<u8>, String> {
        let mut list = Vec::new();
        for i in Decoder::with_ip(64, code, ip as u64, DecoderOptions::NONE) {
            if i.is_invalid() {
                return Err(format!("no instruction at {:#x}", i.ip()));
            }
            if i.flow_control() == FlowControl::IndirectBranch {
                return Err("it jumps through a table".into());
            }
            match op(&i) {
                None => list.push(i),
                Some(o) => {
                    let mut a = CodeAssembler::new(64).map_err(|e| e.to_string())?;
                    same(o, &mut a).map_err(|e| e.to_string())?;
                    let n = list.len();
                    list.extend_from_slice(a.instructions());
                    list[n..].iter_mut().for_each(|i| i.set_ip(0));
                    // (Jumps to it find the first of those in its place.)
                    list[n].set_ip(i.ip());
                }
            }
        }
        BlockEncoder::encode(64, InstructionBlock::new(&list, to as u64), BlockEncoderOptions::NONE).map(|r| r.code_buffer).map_err(|e| e.to_string())
    }

    const X: [AsmRegisterXmm; 16] = [xmm0, xmm1, xmm2, xmm3, xmm4, xmm5, xmm6, xmm7, xmm8, xmm9, xmm10, xmm11, xmm12, xmm13, xmm14, xmm15];
    /// The same with instructions every processor here has; nothing but the target changes, not even what lies below the stack.
    fn same(o: Op, a: &mut CodeAssembler) -> std::result::Result<(), IcedError> {
        let x = |n: u8| X[n as usize];
        a.lea(rsp, ptr(rsp - 128))?;
        a.pushfq()?;
        for r in [rax, rcx, rdx, r8, r9] {
            a.push(r)?;
        }
        let to = match o {
            Op::Extract { to, len, from } => {
                a.vmovq(rax, x(to))?;
                a.shr(rax, from as u32)?;
                a.mov(rdx, bits(len))?;
                a.and(rax, rdx)?;
                to
            }
            Op::ExtractBy { to, by } => {
                a.vmovq(rax, x(to))?;
                a.vmovq(rdx, x(by))?;
                a.mov(ecx, edx)?;
                a.shr(ecx, 8)?;
                a.shr(rax, cl)?;
                a.mov(ecx, edx)?;
                a.neg(ecx)?;
                a.mov(rdx, -1i64)?;
                a.shr(rdx, cl)?;
                a.and(rax, rdx)?;
                to
            }
            Op::Insert { to, what, len, at } => {
                a.vmovq(rax, x(to))?;
                a.vmovq(rdx, x(what))?;
                a.mov(rcx, bits(len))?;
                a.and(rdx, rcx)?;
                a.shl(rdx, at as u32)?;
                a.mov(rcx, !(bits(len) << at))?;
                a.and(rax, rcx)?;
                a.or(rax, rdx)?;
                to
            }
            Op::InsertBy { to, what } => {
                a.vmovq(rax, x(to))?;
                a.vmovq(rdx, x(what))?;
                a.vpextrq(r8, x(what), 1)?;
                a.mov(r9, -1i64)?;
                a.mov(ecx, r8d)?;
                a.neg(ecx)?;
                a.shr(r9, cl)?;
                a.and(rdx, r9)?;
                a.mov(ecx, r8d)?;
                a.shr(ecx, 8)?;
                a.shl(rdx, cl)?;
                a.shl(r9, cl)?;
                a.not(r9)?;
                a.and(rax, r9)?;
                a.or(rax, rdx)?;
                to
            }
        };
        // (Whatever is defined afterwards stands in the lower half. As all around it, it is an instruction that leaves nothing in the upper half of the wide register: a plain one in the midst of
        // these is what Intel's processors are slow with, see `hop`.)
        a.vpinsrq(x(to), x(to), rax, 0)?;
        for r in [r9, r8, rdx, rcx, rax] {
            a.pop(r)?;
        }
        a.popfq()?;
        a.lea(rsp, ptr(rsp + 128))
    }

    #[cfg(test)]
    mod tests {
        use super::super::tests::run_at;
        use super::*;

        /// By AMD's manual (volume 4).
        fn by_the_book(o: Op, x: &mut [[u64; 2]; 16]) {
            let (to, v) = match o {
                Op::Extract { to, len, from } => (to, x[to as usize][0] >> from & bits(len)),
                Op::ExtractBy { to, by } => {
                    let c = x[by as usize][0];
                    (to, x[to as usize][0] >> (c >> 8 & 63) & bits((c & 63) as u8))
                }
                Op::Insert { to, what, len, at } => (to, x[to as usize][0] & !(bits(len) << at) | (x[what as usize][0] & bits(len)) << at),
                Op::InsertBy { to, what } => {
                    let c = x[what as usize][1];
                    let (m, at) = (bits((c & 63) as u8), c >> 8 & 63);
                    (to, x[to as usize][0] & !(m << at) | (x[what as usize][0] & m) << at)
                }
            };
            x[to as usize][0] = v;
        }
        fn encoded(o: Op) -> Vec<u8> {
            // 66 0F 78 /0 ib ib; 66 0F 79 /r; F2 0F 78 /r ib ib; F2 0F 79 /r
            let (first, second, reg, rm, tail) = match o {
                Op::Extract { to, len, from } => (0x66, 0x78, 0, to, vec![len, from]),
                Op::ExtractBy { to, by } => (0x66, 0x79, to, by, vec![]),
                Op::Insert { to, what, len, at } => (0xF2, 0x78, to, what, vec![len, at]),
                Op::InsertBy { to, what } => (0xF2, 0x79, to, what, vec![]),
            };
            let mut c = vec![first, 0x40 | (reg >> 3) << 2 | rm >> 3, 0x0F, second, 0xC0 | (reg & 7) << 3 | rm & 7];
            c.extend(tail);
            c
        }
        #[test]
        fn the_same_without_sse4a() {
            let mut seed = 0x1234_5678_9ABC_DEF0u64;
            let mut any = || {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed
            };
            for case in 0..2000 {
                let mut x: [[u64; 2]; 16] = std::array::from_fn(|_| [any(), any()]);
                let (to, other, len) = ((any() % 16) as u8, (any() % 16) as u8, (any() % 64) as u8);
                // (Length and place together past 64 isn't defined; a length of nothing means all 64, from 0.)
                let place = if len == 0 { 0 } else { (any() % (65 - len as u64)) as u8 & 63 };
                let by = len as u64 | (place as u64) << 8;
                let o = match case % 4 {
                    0 => Op::Extract { to, len, from: place },
                    1 => {
                        x[other as usize][0] = x[other as usize][0] & !0x3F3F | by;
                        Op::ExtractBy { to, by: other }
                    }
                    2 => Op::Insert { to, what: other, len, at: place },
                    _ => {
                        x[other as usize][1] = x[other as usize][1] & !0x3F3F | by;
                        Op::InsertBy { to, what: other }
                    }
                };
                // A function that loads all registers, does it up to three times over in a loop, and stores them.
                let mut a = CodeAssembler::new(64).unwrap();
                (0..16).for_each(|i| a.movdqu(X[i], ptr(rdi + i as i32 * 16)).unwrap());
                let load = a.assemble(0).unwrap();
                let mut a = CodeAssembler::new(64).unwrap();
                (0..16).for_each(|i| a.movdqu(ptr(rdi + i as i32 * 16), X[i]).unwrap());
                a.ret().unwrap();
                let store = a.assemble(0).unwrap();
                let middle = encoded(o);
                // dec esi; jnz back to the instruction
                let jump = [0xFF, 0xCE, 0x75, (-(middle.len() as i8 + 4)) as u8];
                let whole = [&load[..], &middle, &jump, &store].concat();
                let rounds = 1 + case % 3;
                let mut want = x;
                // (Where target and control are one register, a second round would leave what is defined.)
                let rounds = if to == other { 1 } else { rounds };
                (0..rounds).for_each(|_| by_the_book(o, &mut want));
                let go = |x: &mut [[u64; 2]; 16], make: &dyn Fn(usize) -> Vec<u8>| run_at(make, |f: extern "sysv64" fn(*mut [[u64; 2]; 16], u32)| f(x, rounds));
                let mut got = x;
                go(&mut got, &|at| without(&whole, 0x10_0000, at).unwrap());
                assert_eq!(got, want, "{o:?} {rounds}");
                if have() {
                    // The processor's own, for the book's sake.
                    let mut got = x;
                    go(&mut got, &|_| whole.clone());
                    assert_eq!(got[to as usize][0], want[to as usize][0], "{o:?} {rounds}");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use sys::{Access, memory};

    /// Runs code made for the place it gets.
    pub fn run_at<F: Copy, R>(make: &dyn Fn(usize) -> Vec<u8>, go: impl FnOnce(F) -> R) -> R {
        let at = memory::take(0, memory::PAGE).unwrap();
        assert!(memory::fill(at, memory::PAGE, Access::Write));
        let c = make(at);
        // SAFETY: the memory just taken; `F` is a function pointer.
        let f = unsafe {
            std::ptr::copy_nonoverlapping(c.as_ptr(), at as *mut u8, c.len());
            assert!(memory::set_access(at, memory::PAGE, Access::Run));
            std::mem::transmute_copy::<usize, F>(&at)
        };
        let r = go(f);
        memory::give_back(at, memory::PAGE);
        r
    }

    #[test]
    fn a_function_is_replaced_and_its_own_still_works() {
        static OWN: AtomicUsize = AtomicUsize::new(0);
        extern "sysv64" fn ours(a: u64) -> u64 {
            // SAFETY: made by `replace`.
            let own: extern "sysv64" fn(u64) -> u64 = unsafe { std::mem::transmute(OWN.load(SeqCst)) };
            own(a) * 1000
        }
        let size = 2 * memory::PAGE;
        let at = memory::take(0, size).unwrap();
        assert!(memory::fill(at, size, Access::Write));
        // SAFETY: taken just now.
        let (image, near) = unsafe { std::slice::from_raw_parts_mut(at as *mut u8, size) }.split_at_mut(memory::PAGE);
        // A function that begins with a value read relative to where it stands: it must still find it when moved.
        let mut a = CodeAssembler::new(64).unwrap();
        let mut value = a.create_label();
        a.mov(rax, ptr(value)).unwrap();
        a.add(rax, rdi).unwrap();
        a.ret().unwrap();
        a.set_label(&mut value).unwrap();
        a.dq(&[7]).unwrap();
        let c = a.assemble(at as u64).unwrap();
        image[..c.len()].copy_from_slice(&c);
        let mut w = Writer::new(at, image, near);
        let r = Replace { at: 0, name: "test", ours: ours as *const () as usize, own: Some((&OWN, 0)) };
        w.replace(&r).unwrap();
        assert!(w.replace(&r).is_err());
        assert!(memory::set_access(at, size, Access::Run));
        // SAFETY: the function at the start, which is ours now.
        let f: extern "sysv64" fn(u64) -> u64 = unsafe { std::mem::transmute(at) };
        assert_eq!(f(5), 12_000);
        memory::give_back(at, size);
    }

    /// The sixteen wide registers as they are.
    #[unsafe(naked)]
    unsafe extern "sysv64" fn wide(_to: *mut [[u64; 4]; 16]) {
        core::arch::naked_asm!(
            "vmovdqu [rdi], ymm0", "vmovdqu [rdi + 32], ymm1", "vmovdqu [rdi + 64], ymm2", "vmovdqu [rdi + 96], ymm3",
            "vmovdqu [rdi + 128], ymm4", "vmovdqu [rdi + 160], ymm5", "vmovdqu [rdi + 192], ymm6", "vmovdqu [rdi + 224], ymm7",
            "vmovdqu [rdi + 256], ymm8", "vmovdqu [rdi + 288], ymm9", "vmovdqu [rdi + 320], ymm10", "vmovdqu [rdi + 352], ymm11",
            "vmovdqu [rdi + 384], ymm12", "vmovdqu [rdi + 416], ymm13", "vmovdqu [rdi + 448], ymm14", "vmovdqu [rdi + 480], ymm15",
            "ret",
        );
    }
    /// Memory with room for a program and what is put near it, and a writer for it.
    fn room() -> (usize, usize, Writer<'static>) {
        let size = 32 * memory::PAGE;
        let at = memory::take(0, size).unwrap();
        assert!(memory::fill(at, size, Access::Write));
        // SAFETY: taken just now, given back at the test's end.
        let (image, near) = unsafe { std::slice::from_raw_parts_mut(at as *mut u8, size) }.split_at_mut(memory::PAGE);
        (at, size, Writer::new(at, image, near))
    }
    /// Code of a program's: fills all wide registers with ones (their lower halves of 1 to 15 with what is there already), as the game's code leaves them.
    fn fills(a: &mut CodeAssembler) {
        const Y: [AsmRegisterYmm; 16] = [ymm0, ymm1, ymm2, ymm3, ymm4, ymm5, ymm6, ymm7, ymm8, ymm9, ymm10, ymm11, ymm12, ymm13, ymm14, ymm15];
        a.sub(rsp, 24).unwrap();
        a.mov(qword_ptr(rsp), -1).unwrap();
        a.mov(qword_ptr(rsp + 8), -1).unwrap();
        Y.iter().for_each(|y| a.vinsertf128(*y, *y, xmmword_ptr(rsp), 1).unwrap());
        a.add(rsp, 24).unwrap();
    }

    #[test]
    fn nothing_is_left_in_the_wide_registers() {
        static OWN: AtomicUsize = AtomicUsize::new(0);
        static MANY_OWN: AtomicUsize = AtomicUsize::new(0);
        type Few = extern "sysv64" fn(f32, u64, f64) -> f64;
        type Many = extern "sysv64" fn(f32, u64, u64, u64, u64, u64, u64, u64, u64, u64, u64, u64, u64) -> u64;
        // How they come to ours, and how they are behind the program's own that ours call.
        static CAME: std::sync::Mutex<([[u64; 4]; 16], [[u64; 4]; 16])> = std::sync::Mutex::new(([[0; 4]; 16], [[0; 4]; 16]));
        extern "sysv64" fn ours(a: f32, b: u64, c: f64) -> f64 {
            let (mut first, mut then) = ([[0; 4]; 16], [[0; 4]; 16]);
            // SAFETY: it only writes there; made by `replace`.
            let own: Few = unsafe {
                wide(&mut first);
                std::mem::transmute(OWN.load(SeqCst))
            };
            let r = own(a, b, c);
            // SAFETY: as above.
            unsafe { wide(&mut then) };
            *CAME.lock().unwrap() = (first, then);
            r + 0.5
        }
        #[allow(clippy::too_many_arguments)]
        extern "sysv64" fn many(a: f32, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, h: u64, i: u64, j: u64, k: u64, l: u64, m: u64) -> u64 {
            // SAFETY: made by `replace`.
            let own: Many = unsafe { std::mem::transmute(MANY_OWN.load(SeqCst)) };
            own(a, b, c, d, e, f, g, h, i, j, k, l, m) + 1
        }
        let (at, size, mut w) = room();
        w.ways().unwrap();
        // At 0: the sum of all three, with the wide registers left full; at 512: its caller, which fills them first. At 1024: the last six words, which lie on the stack, and the sixth.
        let mut a = CodeAssembler::new(64).unwrap();
        fills(&mut a);
        a.vcvtss2sd(xmm0, xmm0, xmm0).unwrap();
        a.vaddsd(xmm0, xmm0, xmm1).unwrap();
        a.vcvtsi2sd(xmm1, xmm1, rdi).unwrap();
        a.vaddsd(xmm0, xmm0, xmm1).unwrap();
        fills(&mut a);
        a.ret().unwrap();
        let sum = a.assemble(at as u64).unwrap();
        let mut a = CodeAssembler::new(64).unwrap();
        a.push(rbp).unwrap();
        fills(&mut a);
        a.call(at as u64).unwrap();
        fills(&mut a);
        a.pop(rbp).unwrap();
        a.ret().unwrap();
        let caller = a.assemble(at as u64 + 512).unwrap();
        let mut a = CodeAssembler::new(64).unwrap();
        fills(&mut a);
        a.mov(rax, r9).unwrap();
        (1..7).for_each(|i| a.add(rax, qword_ptr(rsp + 8 * i)).unwrap());
        a.ret().unwrap();
        let six = a.assemble(at as u64 + 1024).unwrap();
        for (place, c) in [(0, &sum), (512, &caller), (1024, &six)] {
            w.image[place..place + c.len()].copy_from_slice(c);
        }
        w.replace(&Replace { at: 0, name: "few", ours: ours as *const () as usize, own: Some((&OWN, 0)) }).unwrap();
        w.replace(&Replace { at: 1024, name: "many", ours: many as *const () as usize, own: Some((&MANY_OWN, 7)) }).unwrap();
        assert!(w.back(To::Near(at), WORDS + 1).unwrap().is_none());
        assert!(memory::set_access(at, size, Access::Run));
        // SAFETY: the code made above.
        let (f, g): (Few, Many) = unsafe { (std::mem::transmute(at + 512), std::mem::transmute(at + 1024)) };
        assert_eq!(f(1.25, 3, 2.0), 6.75);
        let came = *CAME.lock().unwrap();
        for (k, l) in [came.0, came.1].iter().enumerate() {
            assert!(l.iter().all(|r| r[2..] == [0; 2]), "{k}: {l:x?}");
        }
        assert_eq!(g(0.5, 1, 2, 3, 4, 5, 6, 10, 20, 30, 40, 50, 60), 6 + 210 + 1);
        // One that is named only now, and more of them than there are ways for: the function itself then.
        // SAFETY: as above.
        let named: Few = unsafe { std::mem::transmute(way(OWN.load(SeqCst), 0)) };
        assert!(named as usize != OWN.load(SeqCst) && named(1.0, 2, 3.0) == 6.0);
        // SAFETY: as above.
        let named: Many = unsafe { std::mem::transmute(way(at + 1024, 7)) };
        assert!(named as usize != at + 1024 && named(0.5, 1, 2, 3, 4, 5, 6, 10, 20, 30, 40, 50, 60) == 217);
        assert_eq!(way(at, WORDS + 1), at);
        assert_eq!((0..MANY).map(|_| way(at, 7)).last(), Some(at));
        memory::give_back(at, size);
    }

    /// What it costs here: nanoseconds a call. (`cargo test -p host --release -- --ignored what_it_costs --nocapture`)
    #[test]
    #[ignore = "a measurement"]
    fn what_it_costs() {
        static OWN: AtomicUsize = AtomicUsize::new(0);
        type F = extern "sysv64" fn(u64) -> u64;
        extern "sysv64" fn ours(a: u64) -> u64 {
            a + 1
        }
        extern "sysv64" fn through(a: u64) -> u64 {
            // SAFETY: made by `replace`.
            let own = unsafe { std::mem::transmute::<usize, F>(OWN.load(Relaxed)) };
            own(a) + 1
        }
        let (at, size, mut w) = room();
        for i in 0..4 {
            // lea rax, [rdi+7]; nop; ret
            w.image[i * 64..i * 64 + 8].copy_from_slice(&[0x48, 0x8D, 0x47, 7, 0x90, 0x90, 0x90, 0xC3]);
        }
        let hops = [w.hop(ours as *const () as usize, false).unwrap(), w.hop(ours as *const () as usize, true).unwrap()];
        w.replace(&Replace { at: 0, name: "through", ours: through as *const () as usize, own: Some((&OWN, 0)) }).unwrap();
        let back = w.back(To::Near(at + 64), 0).unwrap().unwrap();
        assert!(memory::set_access(at, size, Access::Run));
        let time = |name: &str, f: usize| {
            // SAFETY: code made above.
            let f: F = unsafe { std::mem::transmute(std::hint::black_box(f)) };
            const N: u64 = 50_000_000;
            let best = (0..5).map(|_| {
                let t = std::time::Instant::now();
                let mut x = 0;
                (0..N).for_each(|_| x = f(x));
                std::hint::black_box(x);
                t.elapsed().as_secs_f64() * 1e9 / N as f64
            });
            println!("{name}: {:.2} ns a call", best.fold(f64::MAX, f64::min));
        };
        time("a function of the program's itself", at + 64);
        time("the same by a way back", back);
        time("over to ours", hops[0]);
        time("over to ours, the wide registers emptied", hops[1]);
        time("ours in its place, which goes on to it", at);
        memory::give_back(at, size);
    }

    #[test]
    fn instructions_become_a_call_of_ours() {
        #[unsafe(naked)]
        extern "sysv64" fn ours() {
            core::arch::naked_asm!("mov edx, 40", "ret");
        }
        let size = 2 * memory::PAGE;
        let at = memory::take(0, size).unwrap();
        assert!(memory::fill(at, size, Access::Write));
        // SAFETY: taken just now.
        let (image, near) = unsafe { std::slice::from_raw_parts_mut(at as *mut u8, size) }.split_at_mut(memory::PAGE);
        // mov edx, 7; add edx, 1 (the ones swapped); lea eax, [rdx+2]; ret
        const CODE: [u8; 12] = [0xBA, 7, 0, 0, 0, 0x83, 0xC2, 1, 0x8D, 0x42, 2, 0xC3];
        image[..12].copy_from_slice(&CODE);
        let mut w = Writer::new(at, image, near);
        let swap = |len| Swap { at: 0, len, ours: ours as *const () as usize };
        // (Too short for a call, and one that would cut an instruction in two.)
        assert!(w.swap(&swap(4)).is_err());
        assert!(w.swap(&swap(7)).is_err());
        w.swap(&swap(8)).unwrap();
        assert_eq!(&w.image[5..8], &[0x90; 3]);
        assert!(memory::set_access(at, size, Access::Run));
        // SAFETY: the code at the start, with the call of ours in it.
        let f: extern "sysv64" fn() -> u32 = unsafe { std::mem::transmute(at) };
        assert_eq!(f(), 42);
        memory::give_back(at, size);
    }

    #[test]
    fn ticks_become_the_time_as_it_was() {
        static GAME: Frames = Frames::new();
        static OTHER: Frames = Frames::new();
        static WATCHED: Watched = Watched::new(true);
        static CLOCKS: [&Frames; 2] = [&GAME, &OTHER];
        let size = 2 * memory::PAGE;
        let at = memory::take(0, size).unwrap();
        assert!(memory::fill(at, size, Access::Write));
        // SAFETY: taken just now.
        let (image, near) = unsafe { std::slice::from_raw_parts_mut(at as *mut u8, size) }.split_at_mut(memory::PAGE);
        // For each register the ticks between may stand in: what is around the two instructions leaves its caller's registers alone and hands the flags on.
        let mut places = vec![];
        for (k, r) in [edx, ecx, eax, edi, r8d, r11d].into_iter().enumerate() {
            let from = k * 64;
            let mut c = CodeAssembler::new(64).unwrap();
            let mut tick = c.create_label();
            // (Below the top of the stack: a function that calls nothing keeps things there.)
            c.mov(qword_ptr(rsp - 8), 77).unwrap();
            c.mov(r, edi).unwrap();
            c.stc().unwrap();
            let here = c.instructions().len();
            c.vcvtsi2sd(xmm3, xmm0, r).unwrap();
            c.vmulsd(xmm3, xmm3, qword_ptr(tick)).unwrap();
            c.vmovapd(xmm0, xmm3).unwrap();
            c.setc(al).unwrap();
            c.add(eax, dword_ptr(rsp - 8)).unwrap();
            c.and(eax, 0xff).unwrap();
            c.mov(dword_ptr(rsi), eax).unwrap();
            c.ret().unwrap();
            c.set_label(&mut tick).unwrap();
            c.dq(&[(1.0f64 / 1440.0).to_bits()]).unwrap();
            let code = c.assemble((at + from) as u64).unwrap();
            image[from..from + code.len()].copy_from_slice(&code);
            let mut d = Decoder::with_ip(64, &code, from as u64, DecoderOptions::NONE);
            (0..here).for_each(|_| _ = d.decode());
            places.push((from, d.ip() as u32));
        }
        let mut w = Writer::new(at, image, near);
        assert!(w.since(&Since { at: 0, clocks: &CLOCKS, watched: None }).is_err());
        for (k, p) in places.iter().enumerate() {
            let clocks = if k % 2 == 0 { &CLOCKS[..] } else { &CLOCKS[..1] };
            w.since(&Since { at: p.1, clocks, watched: (k == 0).then_some(&WATCHED) }).unwrap();
        }
        assert!(memory::set_access(at, size, Access::Run));
        // (The ticks between; out: what the flag was, plus what was kept below the stack's top.)
        let since = |k: usize, ticks: i32| {
            // SAFETY: the code made above.
            let f: extern "sysv64" fn(i32, *mut i32) -> f64 = unsafe { std::mem::transmute(at + places[k].0) };
            let mut kept = 0;
            let r = f(ticks, &mut kept);
            assert_eq!(kept, 78, "{k}");
            r
        };
        // At 450 frames a second: the clock's ticks as the game counts them, something begun anew every frame, something begun at the start, something that began at no frame.
        let (step, mut over, mut tick) = (1.0f32 / 450.0, 0.0f32, 1000);
        let (first, mut before, mut gone) = (tick, tick, 0.0f64);
        GAME.now(tick, 0.0);
        for frame in 1..=1200 {
            let t = over + step;
            let whole = (t * 1440.0 + 0.5) as i32;
            over = t - whole as f32 * (1.0 / 1440.0);
            tick += whole;
            GAME.now(tick, over as f64 * 1440.0);
            let k = frame % places.len();
            assert!((since(k, tick - before) - step as f64).abs() < 1e-6, "frame {frame}: {}", since(k, tick - before));
            gone += step as f64;
            assert!((since(k, tick - first) - gone).abs() < 1e-5);
            assert!((since(k, tick - first + 7) - gone - 7.0 / 1440.0).abs() < 1e-5);
            before = tick;
        }
        // The other clock, where only that has a frame then; and a frame shorter than a tick: what began at that tick began with the first.
        OTHER.now(500_000, 0.0001 * 1440.0);
        OTHER.now(505_001, -0.0002 * 1440.0);
        assert!((since(0, 5001) - (5001.0 / 1440.0 - 0.0003)).abs() < 1e-9);
        OTHER.now(505_001, 0.0003 * 1440.0);
        assert!((since(2, 5001) - (5001.0 / 1440.0 - 0.0003)).abs() < 1e-9);
        // Switched off it is the program's own; and it was counted.
        let n = WATCHED.seen.load(SeqCst);
        WATCHED.on.store(0, SeqCst);
        assert!((since(0, 5001) - 5001.0 / 1440.0).abs() < 1e-12 && n > 400 && WATCHED.seen.load(SeqCst) == n + 1);
        memory::give_back(at, size);
    }

    #[test]
    fn threads_data_is_read_through_gs() {
        // mov r13, fs:[0]; mov rax, r13
        const READ: [u8; 12] = [0x64, 0x4C, 0x8B, 0x2C, 0x25, 0, 0, 0, 0, 0x4C, 0x89, 0xE8];
        let mut near = [0; 16];
        let mut image = vec![0xCC; 0x1000];
        image[..12].copy_from_slice(&READ);
        assert_eq!(Writer::new(0, &mut image, &mut near).thread_reads((0, 0x1000)).unwrap(), 1);
        // push r13 first, and pop it: it belongs to the caller.
        let c = [&[0x41, 0x55][..], &image[..12], &[0x41, 0x5D, 0xC3]].concat();
        sys::thread::set_word(0x1234);
        assert_eq!(run_at(&|_| c.clone(), |f: extern "sysv64" fn() -> usize| f()), 0x1234);
    }
}
