//! Windows' part.

use crate::fault::{CODE, Fault, Kind, TELL};
use crate::{Access, thread::Rank};
use std::ffi::c_void;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Diagnostics::Debug::*;
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;

fn protection(a: Access) -> u32 {
    match a {
        Access::None => PAGE_NOACCESS,
        Access::Read => PAGE_READONLY,
        Access::Write => PAGE_READWRITE,
        Access::Run => PAGE_EXECUTE_READ,
    }
}
pub fn take(at: usize, size: usize) -> Option<usize> {
    // SAFETY: only address space that is free is taken.
    let p = unsafe { VirtualAlloc(at as *const c_void, size, MEM_RESERVE, PAGE_NOACCESS) } as usize;
    if p == 0 {
        return None;
    }
    if at != 0 && p != at {
        give_back(p, size);
        return None;
    }
    Some(p)
}
pub fn fill(at: usize, size: usize, access: Access) -> bool {
    // SAFETY: the caller's own address space.
    unsafe { !VirtualAlloc(at as *const c_void, size, MEM_COMMIT, protection(access)).is_null() }
}
pub fn set_access(at: usize, size: usize, access: Access) -> bool {
    let mut old = 0;
    // SAFETY: as above.
    unsafe { VirtualProtect(at as *const c_void, size, protection(access), &mut old) != 0 }
}
pub fn forget(at: usize, size: usize) {
    // SAFETY: the caller's own memory, whose contents don't matter any more.
    unsafe { DiscardVirtualMemory(at as *mut c_void, size) };
}
pub fn empty(at: usize, size: usize) -> bool {
    // SAFETY: as above.
    unsafe { VirtualFree(at as *mut c_void, size, MEM_DECOMMIT) != 0 }
}
/// The net: from, to; how often it caught something; what, by whom, called from where, the first times.
static NET: [std::sync::atomic::AtomicU64; 3] = [const { std::sync::atomic::AtomicU64::new(0) }; 3];
static FELL: [[std::sync::atomic::AtomicU64; 3]; 24] = [const { [const { std::sync::atomic::AtomicU64::new(0) }; 3] }; 24];
pub fn net(from: usize, to: usize) -> bool {
    use std::sync::atomic::Ordering::SeqCst;
    NET[0].store(from as u64, SeqCst);
    // SAFETY: the system's own list of who hears of faults.
    NET[1].swap(to as u64, SeqCst) != 0 || unsafe { !AddVectoredExceptionHandler(1, Some(fell)).is_null() }
}
pub fn caught() -> (u64, Vec<[u64; 3]>) {
    let n = NET[2].load(std::sync::atomic::Ordering::Relaxed);
    (n, FELL.iter().take(n as usize).map(|l| [0, 1, 2].map(|i| l[i].load(std::sync::atomic::Ordering::Relaxed))).collect())
}
unsafe extern "system" fn fell(p: *mut EXCEPTION_POINTERS) -> i32 {
    use std::sync::atomic::Ordering::Relaxed;
    // SAFETY: as the system gives it.
    let r = unsafe { &*(*p).ExceptionRecord };
    let at = r.ExceptionInformation[1] as u64;
    // (8: something was to run there.)
    if r.ExceptionCode != EXCEPTION_ACCESS_VIOLATION || r.ExceptionInformation[0] == 8 || !(NET[0].load(Relaxed)..NET[1].load(Relaxed)).contains(&at) {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    // (It may end in the next piece.)
    let from = at as usize & !0xffff;
    let there = fill(from, 0x1_0000, Access::Write);
    if from + 0x2_0000 <= NET[1].load(Relaxed) as usize && at & 0xffff > 0xff00 {
        fill(from + 0x1_0000, 0x1_0000, Access::Write);
    }
    if let Some(l) = FELL.get(NET[2].fetch_add(1, Relaxed) as usize) {
        // SAFETY: the stack of the thread that fell, which waits here.
        let from = unsafe { ((*(*p).ContextRecord).Rsp as *const u64).read_unaligned() };
        l.iter().zip([at, r.ExceptionAddress as u64, from]).for_each(|(to, x)| to.store(x, Relaxed));
    }
    if there { EXCEPTION_CONTINUE_EXECUTION } else { EXCEPTION_CONTINUE_SEARCH }
}
pub fn give_back(at: usize, _size: usize) -> bool {
    // SAFETY: as above.
    unsafe { VirtualFree(at as *mut c_void, 0, MEM_RELEASE) != 0 }
}
/// (MEM_WRITE_WATCH and WRITE_WATCH_FLAG_RESET, which the bindings leave out.)
const NOTED: u32 = 0x0020_0000;
const FROM_NOW_ON: u32 = 1;
pub fn take_noted(at: usize, size: usize) -> Option<usize> {
    // SAFETY: as `take`.
    let p = unsafe { VirtualAlloc(at as *const c_void, size, MEM_RESERVE | MEM_COMMIT | NOTED, PAGE_READWRITE) } as usize;
    (p != 0).then_some(p)
}
pub fn written(at: usize, size: usize) -> Vec<usize> {
    let mut l: Vec<*mut c_void> = vec![std::ptr::null_mut(); size / 4096];
    let (mut n, mut page) = (l.len(), 0);
    // SAFETY: memory taken above, with room for every page of it.
    let r = unsafe { GetWriteWatch(FROM_NOW_ON, at as *const c_void, size, l.as_mut_ptr(), &mut n, &mut page) };
    if r != 0 {
        return vec![];
    }
    l.truncate(n);
    l.into_iter().map(|p| p as usize).collect()
}
pub fn peek(at: usize, to: &mut [u8]) -> bool {
    let mut n = 0;
    // SAFETY: the system itself looks whether it can be read.
    unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const c_void, to.as_mut_ptr().cast(), to.len(), &mut n) != 0 && n == to.len() }
}
pub fn writable() -> Vec<(usize, usize)> {
    let (mut out, mut a) = (Vec::new(), 0x10000usize);
    while a < 0x7fff_ffff_0000 {
        // SAFETY: only asks about the address.
        let mut i: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { VirtualQuery(a as *const c_void, &mut i, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
            break;
        }
        let (start, size) = (i.BaseAddress as usize, i.RegionSize);
        if i.State == MEM_COMMIT && i.Protect == PAGE_READWRITE {
            out.push((start, size));
        }
        a = (start + size).max(a + 0x1000);
    }
    out
}
pub fn code_written(at: usize, size: usize) {
    // SAFETY: no effect but on what the processor remembers of the code.
    unsafe { FlushInstructionCache(GetCurrentProcess(), at as *const c_void, size) };
}

pub fn start(name: &str, stack: usize, run: Box<dyn FnOnce() + Send>) -> std::io::Result<()> {
    unsafe extern "system" fn first(p: *mut c_void) -> u32 {
        // SAFETY: made below, for this thread alone.
        let run = unsafe { Box::from_raw(p as *mut Box<dyn FnOnce() + Send>) };
        run();
        0
    }
    let p = Box::into_raw(Box::new(run)) as *mut c_void;
    // (Without STACK_SIZE_PARAM_IS_A_RESERVATION the size is what is filled from the start: nothing to grow, nothing to ask.)
    // SAFETY: `first` takes what `p` points to.
    let h = unsafe { CreateThread(std::ptr::null(), (stack + 0xFFFF) & !0xFFFF, Some(first), p, 0, std::ptr::null_mut()) };
    if h.is_null() {
        let e = std::io::Error::last_os_error();
        // SAFETY: no thread took it.
        drop(unsafe { Box::from_raw(p as *mut Box<dyn FnOnce() + Send>) });
        return Err(e);
    }
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: the handle of the thread just made.
    unsafe {
        SetThreadDescription(h, name.as_ptr());
        CloseHandle(h);
    }
    Ok(())
}
pub fn set_rank(rank: Rank) {
    let p = match rank {
        Rank::Behind => THREAD_PRIORITY_BELOW_NORMAL,
        Rank::Same => THREAD_PRIORITY_NORMAL,
        Rank::First => THREAD_PRIORITY_ABOVE_NORMAL,
        Rank::OnTime => THREAD_PRIORITY_TIME_CRITICAL,
    };
    // SAFETY: the calling thread's own.
    unsafe { SetThreadPriority(GetCurrentThread(), p) };
}

pub fn stand_back() {
    set_rank(Rank::Behind);
    // SAFETY: the calling thread's own. (Its reads are "very low" from then on, as those of Windows' own upkeep.)
    unsafe { SetThreadPriority(GetCurrentThread(), windows_sys::Win32::System::Threading::THREAD_MODE_BACKGROUND_BEGIN) };
}

pub fn stack() -> (usize, usize) {
    let (mut low, mut high) = (0, 0);
    // SAFETY: the calling thread's own.
    unsafe { GetCurrentThreadStackLimits(&mut low, &mut high) };
    (low, high)
}
pub fn leave(code: i32) -> ! {
    // SAFETY: this very program.
    unsafe { TerminateProcess(GetCurrentProcess(), code as u32) };
    std::process::abort()
}

/// (By its whole path, and what it needs from its own folder or the system's: nowhere else is looked.)
pub fn open_library(file: &std::path::Path) -> Result<usize, String> {
    use std::os::windows::ffi::OsStrExt;
    let whole = std::path::absolute(file).map_err(|e| e.to_string())?;
    let name: Vec<u16> = whole.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a file of the port's own.
    let h = unsafe { LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if h.is_null() { Err(std::io::Error::last_os_error().to_string()) } else { Ok(h as usize) }
}
pub fn in_library(library: usize, name: &std::ffi::CStr) -> Option<usize> {
    // SAFETY: a library from `open_library`.
    unsafe { GetProcAddress(library as HMODULE, name.as_ptr().cast()) }.map(|f| f as usize)
}

/// One of the 64 slots that lie in the thread's own block, where `gs` points.
fn slot() -> u32 {
    static SLOT: OnceLock<u32> = OnceLock::new();
    *SLOT.get_or_init(|| {
        // SAFETY: a slot of our own.
        let s = unsafe { TlsAlloc() };
        assert!(s < 64, "no free slot for the game threads' word ({s})");
        s
    })
}
pub fn word_place() -> Option<u32> {
    cfg!(target_arch = "x86_64").then(|| 0x1480 + slot() * 8)
}
pub fn set_word(v: usize) {
    // SAFETY: our own slot.
    unsafe { TlsSetValue(slot(), v as *const c_void) };
}
pub fn word() -> usize {
    // SAFETY: our own slot.
    unsafe { TlsGetValue(slot()) as usize }
}

/// Whether a program with this number runs just now.
pub fn runs(process: u32) -> bool {
    // SAFETY: a question about a program, its handle closed.
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        if p.is_null() {
            return false;
        }
        let mut code = 0;
        let there = GetExitCodeProcess(p, &mut code) != 0 && code == STILL_ACTIVE as u32;
        CloseHandle(p);
        there
    }
}

pub fn events(list: &str, which: &str, most: usize) -> Vec<String> {
    use windows_sys::Win32::System::EventLog::{EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath, EvtQueryReverseDirection, EvtRender, EvtRenderEventXml};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (list, which, mut out) = (wide(list), wide(which), Vec::new());
    // SAFETY: the system's own calls with buffers of the sizes told; every handle is closed.
    unsafe {
        let q = EvtQuery(0, list.as_ptr(), which.as_ptr(), EvtQueryChannelPath | EvtQueryReverseDirection);
        if q == 0 {
            return out;
        }
        let (mut e, mut n) = (0, 0);
        while out.len() < most && EvtNext(q, 1, &mut e, 1000, 0, &mut n) != 0 {
            let (mut used, mut parts) = (0, 0);
            EvtRender(0, e, EvtRenderEventXml, 0, std::ptr::null_mut(), &mut used, &mut parts);
            let mut b = vec![0u16; used as usize / 2 + 1];
            if used > 0 && EvtRender(0, e, EvtRenderEventXml, 2 * b.len() as u32, b.as_mut_ptr().cast(), &mut used, &mut parts) != 0 {
                out.push(String::from_utf16_lossy(&b).trim_end_matches('\0').to_string());
            }
            EvtClose(e);
        }
        EvtClose(q);
    }
    out
}

pub fn watch_faults() {
    // SAFETY: both only look at what they are given.
    unsafe {
        own_programs();
        AddVectoredExceptionHandler(1, Some(at_once));
        SetUnhandledExceptionFilter(Some(nobody_else));
    }
}
/// What is watched, and who hears of it.
static WATCHED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static HEARS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// What the processor's watch reacts to: 1 writes, 3 reads and writes.
static WATCH_KIND: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
pub fn watch_access(at: usize, tell: fn(&Fault) -> bool) -> bool {
    WATCH_KIND.store(3, std::sync::atomic::Ordering::SeqCst);
    watch_with(at, tell)
}
pub fn watch_writes(at: usize, tell: fn(&Fault) -> bool) -> bool {
    WATCH_KIND.store(1, std::sync::atomic::Ordering::SeqCst);
    watch_with(at, tell)
}
fn watch_with(at: usize, tell: fn(&Fault) -> bool) -> bool {
    if cfg!(not(target_arch = "x86_64")) {
        return false;
    }
    HEARS.store(tell as usize, std::sync::atomic::Ordering::SeqCst);
    WATCHED.store(at, std::sync::atomic::Ordering::SeqCst);
    // (From a thread of its own: each of the others has to stand still for it.)
    let all = std::thread::spawn(move || {
        let mut n = 0;
        for id in others() {
            // SAFETY: threads of this process, stopped for the moment their state is changed; nothing is allocated meanwhile.
            unsafe {
                let h = OpenThread(THREAD_GET_CONTEXT | THREAD_SET_CONTEXT | THREAD_SUSPEND_RESUME, 0, id);
                if h.is_null() {
                    continue;
                }
                if SuspendThread(h) != u32::MAX {
                    let mut c: Box16<CONTEXT> = Box16(std::mem::zeroed());
                    c.0.ContextFlags = DEBUG_PART;
                    if GetThreadContext(h, &mut c.0) != 0 {
                        set_watch(&mut c.0, at as u64);
                        n += (SetThreadContext(h, &c.0) != 0) as u32;
                    }
                    ResumeThread(h);
                }
                CloseHandle(h);
            }
        }
        n
    });
    all.join().is_ok_and(|n| n > 0)
}
/// The program's other threads.
fn others() -> Vec<u32> {
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    let mut ids = Vec::new();
    // SAFETY: a list of the system's threads, read as it says.
    unsafe {
        let l = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        let mut t = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..std::mem::zeroed() };
        let mut more = Thread32First(l, &mut t);
        while more != 0 {
            if t.th32OwnerProcessID == GetCurrentProcessId() && t.th32ThreadID != GetCurrentThreadId() {
                ids.push(t.th32ThreadID);
            }
            more = Thread32Next(l, &mut t);
        }
        CloseHandle(l);
    }
    ids
}

#[cfg(not(target_arch = "x86_64"))]
pub fn sample(_: std::time::Duration, _: std::time::Duration, _: &[&str], _: (u64, u64)) -> (u32, Vec<crate::sample::Found>) {
    (0, vec![])
}
/// Threads of this program looked at while they run.
#[cfg(target_arch = "x86_64")]
struct Watched {
    thread: HANDLE,
    name: std::sync::Arc<str>,
    /// Looked at while it waits too.
    always: bool,
    /// Where its stack ends, and what it had run when it was looked at last.
    high: u64,
    ran: u64,
}
#[cfg(target_arch = "x86_64")]
const DEEP: usize = 64;
#[cfg(target_arch = "x86_64")]
impl Watched {
    /// All threads there are now but the calling one; `always`: by their names ("*": all of them), those that count while they wait too.
    fn all(always: &[&str]) -> Vec<Watched> {
        let mut all = vec![];
        for id in others() {
            // SAFETY: threads of this process; what the system hands out is given back.
            unsafe {
                let h = OpenThread(THREAD_GET_CONTEXT | THREAD_SUSPEND_RESUME | THREAD_QUERY_INFORMATION, 0, id);
                if h.is_null() {
                    continue;
                }
                let mut name = std::ptr::null_mut();
                let mut n = String::new();
                if GetThreadDescription(h, &mut name) >= 0 && !name.is_null() {
                    n = String::from_utf16_lossy(std::slice::from_raw_parts(name, (0..).position(|i| *name.add(i) == 0).unwrap_or(0)));
                    LocalFree(name.cast());
                }
                let name = if n.is_empty() { format!("thread {id}") } else { n };
                let mut l = Watched { thread: h, always: always.contains(&"*") || always.contains(&name.as_str()), name: name.into(), high: 0, ran: 0 };
                QueryThreadCycleTime(h, &mut l.ran);
                all.push(l);
            }
        }
        all
    }
    /// Where it is, from the innermost place out, and whether it ran since the last look. None: it waits and nobody asks, or it is gone.
    fn look(&mut self, code: (u64, u64), places: &mut [u64; DEEP]) -> Option<(bool, usize)> {
        // SAFETY: the thread stands still only while its way is read, and goes on in any case.
        unsafe {
            let mut ran = 0;
            QueryThreadCycleTime(self.thread, &mut ran);
            let running = ran != self.ran;
            self.ran = ran;
            if !running && !self.always || SuspendThread(self.thread) == u32::MAX {
                return None;
            }
            let mut c: Box16<CONTEXT> = Box16(std::mem::zeroed());
            c.0.ContextFlags = CONTEXT_FULL_AMD64;
            let mut n = 0;
            if GetThreadContext(self.thread, &mut c.0) != 0 {
                if self.high == 0 {
                    let mut m: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
                    VirtualQuery(c.0.Rsp as *const c_void, &mut m, size_of::<MEMORY_BASIC_INFORMATION>());
                    self.high = m.BaseAddress as u64 + m.RegionSize as u64;
                }
                n = walk(&mut c.0, self.high, code, places);
            }
            ResumeThread(self.thread);
            (n > 0).then_some((running, n))
        }
    }
}
#[cfg(target_arch = "x86_64")]
impl Drop for Watched {
    fn drop(&mut self) {
        // SAFETY: opened by `all`.
        unsafe { CloseHandle(self.thread) };
    }
}
/// From the innermost place out. Nothing may be allocated here: the thread stands still, whatever it holds.
#[cfg(target_arch = "x86_64")]
unsafe fn walk(c: &mut CONTEXT, high: u64, code: (u64, u64), out: &mut [u64; DEEP]) -> usize {
    // SAFETY: only the stopped thread's own stack is read, between where it is and its end.
    unsafe {
        let read = |a: u64, low: u64| (a >= low && a + 8 <= high && a & 7 == 0).then(|| *(a as *const u64));
        let mut n = 0;
        while n < DEEP && c.Rip != 0 {
            out[n] = c.Rip;
            n += 1;
            let low = c.Rsp;
            if (code.0..code.1).contains(&c.Rip) {
                let (Some(next), Some(at)) = (read(c.Rbp, low), read(c.Rbp.wrapping_add(8), low)) else { break };
                (c.Rsp, c.Rbp, c.Rip) = (c.Rbp + 16, next, at);
                continue;
            }
            let mut base = 0;
            let f = RtlLookupFunctionEntry(c.Rip, &mut base, std::ptr::null_mut());
            if f.is_null() {
                let Some(at) = read(c.Rsp, low) else { break };
                (c.Rsp, c.Rip) = (c.Rsp + 8, at);
            } else {
                // A function that keeps a frame register is unwound from that register's value, which, coming out of the
                // game's code (which has no tables), may be anything: the system would read wherever it points. Its
                // tables' head says which register (the low four bits of the fourth byte, 0: none).
                let frame_register = *((base + (*f).Anonymous.UnwindData as u64 + 3) as *const u8) & 15;
                if frame_register != 0 {
                    let r = [c.Rax, c.Rcx, c.Rdx, c.Rbx, c.Rsp, c.Rbp, c.Rsi, c.Rdi, c.R8, c.R9, c.R10, c.R11, c.R12, c.R13, c.R14, c.R15][frame_register as usize];
                    if r < low || r > high {
                        break;
                    }
                }
                let (mut data, mut frame) = (std::ptr::null_mut(), 0);
                RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, c.Rip, f, c, &mut data, &mut frame, std::ptr::null_mut());
            }
            if c.Rsp < low || c.Rsp > high {
                break;
            }
        }
        n
    }
}
#[cfg(target_arch = "x86_64")]
pub fn sample(long: std::time::Duration, every: std::time::Duration, always: &[&str], code: (u64, u64)) -> (u32, Vec<crate::sample::Found>) {
    use std::collections::HashMap;
    let mut all: Vec<_> = Watched::all(always).into_iter().map(|w| (w, HashMap::<(bool, Vec<u64>), u32>::new())).collect();
    let (begin, mut looks, mut places) = (std::time::Instant::now(), 0, [0; DEEP]);
    while begin.elapsed() < long {
        std::thread::sleep(every);
        looks += 1;
        for (w, found) in &mut all {
            if let Some((running, n)) = w.look(code, &mut places) {
                *found.entry((running, places[..n].to_vec())).or_default() += 1;
            }
        }
    }
    let mut out = vec![];
    for (w, found) in all {
        out.extend(found.into_iter().map(|((running, places), times)| crate::sample::Found { thread: w.name.to_string(), running, places, times }));
    }
    (looks, out)
}
#[cfg(not(target_arch = "x86_64"))]
pub fn sample_frames(_: std::time::Duration, _: std::time::Duration, _: std::time::Duration, _: &[&str], _: (u64, u64), _: &dyn Fn() -> u64) -> Vec<crate::sample::Frame> {
    vec![]
}
#[cfg(target_arch = "x86_64")]
pub fn sample_frames(long: std::time::Duration, every: std::time::Duration, over: std::time::Duration, names: &[&str], code: (u64, u64), frame: &dyn Fn() -> u64) -> Vec<crate::sample::Frame> {
    use std::time::Instant;
    let mut all: Vec<_> = Watched::all(names).into_iter().filter(|w| w.always).collect();
    all.sort_by_key(|w| names.iter().position(|n| *n == &*w.name));
    let (begin, mut places) = (Instant::now(), [0; DEEP]);
    let mut out: Vec<crate::sample::Frame> = vec![];
    let (mut number, mut since) = (frame(), begin);
    let (mut looks, mut ran, mut last) = (vec![], std::time::Duration::ZERO, begin);
    let mut next = begin;
    while begin.elapsed() < long {
        // (No sleep is short enough.)
        while Instant::now() < next {
            std::hint::spin_loop();
        }
        next = Instant::now() + every;
        let (now, n) = (Instant::now(), frame());
        if n != number {
            // (The one that ended here: a look too late at most. Only those that took long are kept.)
            if ran >= over && since != begin {
                out.push(crate::sample::Frame { number, began: since - begin, took: now - since, ran, looks: std::mem::take(&mut looks) });
            }
            looks.clear();
            (number, since, ran) = (n, now, std::time::Duration::ZERO);
        }
        for (i, w) in all.iter_mut().enumerate() {
            if let Some((running, n)) = w.look(code, &mut places) {
                if i == 0 && running {
                    ran += now - last;
                }
                looks.push(crate::sample::Look { at: since.elapsed(), thread: w.name.clone(), running, places: places[..n].to_vec() });
            }
        }
        last = now;
    }
    out
}
pub fn called(at: u64) -> Option<String> {
    // (The system's library for names takes one question at a time.)
    static READY: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
    let mut ready = READY.lock().unwrap();
    #[repr(C, align(8))]
    struct Room(SYMBOL_INFO, [i8; 512]);
    // SAFETY: the library's own calls, with room for the name behind the structure as it wants it.
    unsafe {
        let p = GetCurrentProcess();
        if !*ready {
            SymSetOptions(SYMOPT_DEFERRED_LOADS | SYMOPT_UNDNAME);
            // (It doesn't look beside the program by itself.)
            let beside = std::env::current_exe().ok().and_then(|e| std::ffi::CString::new(e.parent()?.to_string_lossy().as_bytes()).ok());
            SymInitialize(p, beside.as_ref().map_or(std::ptr::null(), |b| b.as_ptr().cast()), 1);
            *ready = true;
        }
        let mut m: IMAGEHLP_MODULE64 = std::mem::zeroed();
        m.SizeOfStruct = size_of::<IMAGEHLP_MODULE64>() as u32;
        if SymGetModuleInfo64(p, at, &mut m) == 0 {
            return None;
        }
        let text = |t: &[i8]| t.iter().take_while(|c| **c != 0).map(|c| *c as u8 as char).collect::<String>();
        let mut r = Room(std::mem::zeroed(), [0; 512]);
        (r.0.SizeOfStruct, r.0.MaxNameLen) = (size_of::<SYMBOL_INFO>() as u32, 500);
        let mut off = 0;
        let name = if SymFromAddr(p, at, &mut off, &mut r.0) != 0 { text(std::slice::from_raw_parts(r.0.Name.as_ptr(), 512)) } else { String::new() };
        Some(format!("{}!{name}", text(&m.ModuleName)))
    }
}

/// (The system wants a thread's state at a multiple of 16.)
#[repr(align(16))]
struct Box16<T>(T);
/// (CONTEXT_DEBUG_REGISTERS of 64-bit PCs.)
const DEBUG_PART: u32 = 0x0010_0010;
#[cfg(target_arch = "x86_64")]
fn set_watch(c: &mut CONTEXT, at: u64) {
    c.Dr0 = at;
    // (The first place, in this thread only; writes, or reads and writes; eight bytes.)
    c.Dr7 = 1 | WATCH_KIND.load(std::sync::atomic::Ordering::SeqCst) << 16 | 2 << 18;
    c.ContextFlags = DEBUG_PART;
}
#[cfg(not(target_arch = "x86_64"))]
fn set_watch(_: &mut CONTEXT, _: u64) {}
/// What the processor's own watch finds. True: dealt with.
#[cfg(target_arch = "x86_64")]
fn watch(r: &EXCEPTION_RECORD, c: &mut CONTEXT) -> bool {
    use std::sync::atomic::Ordering::SeqCst;
    if r.ExceptionCode as u32 != 0x8000_0004 || c.Dr6 & 1 == 0 {
        return false;
    }
    let f = Fault { kind: Kind::Writing(c.Dr0), at: c.Rip, registers: registers(c) };
    // SAFETY: put there by `watch_writes`.
    let tell = unsafe { std::mem::transmute::<usize, fn(&Fault) -> bool>(HEARS.load(SeqCst)) };
    if !tell(&f) {
        c.Dr7 = 0;
    }
    c.Dr6 = 0;
    c.ContextFlags |= DEBUG_PART;
    true
}
#[cfg(target_arch = "x86_64")]
fn registers(c: &CONTEXT) -> [u64; 16] {
    [c.Rax, c.Rcx, c.Rdx, c.Rbx, c.Rsp, c.Rbp, c.Rsi, c.Rdi, c.R8, c.R9, c.R10, c.R11, c.R12, c.R13, c.R14, c.R15]
}
/// Every fault comes here first: those in the game's code are told now. (Windows would look for the caller's way to deal with it,
/// and the game's functions have none it knows.)
unsafe extern "system" fn at_once(p: *mut EXCEPTION_POINTERS) -> i32 {
    // SAFETY: as the system gives it.
    let r = unsafe { &*(*p).ExceptionRecord };
    #[cfg(target_arch = "x86_64")]
    // SAFETY: as the system gives it; what is changed there holds when the thread goes on.
    if watch(r, unsafe { &mut *(*p).ContextRecord }) {
        return EXCEPTION_CONTINUE_EXECUTION;
    }
    let at = r.ExceptionAddress as u64;
    // (In the port's own code too: a thread that came here through the game's code can't be followed back by the system, as that code says nothing of its
    // stack. It would end the program without a word before it asks `nobody_else`.)
    let ours = CODE.get().is_some_and(|(lo, hi)| (*lo..*hi).contains(&at)) || own_programs().iter().any(|r| r.contains(&at));
    // (Nobody's code lies in the lowest megabyte: a call through a pointer that was never set.)
    if r.ExceptionCode as u32 & 0xC000_0000 == 0xC000_0000 && (ours || at < 0x10_0000) || r.ExceptionCode == EXCEPTION_BREAKPOINT && ours {
        told(p);
    }
    EXCEPTION_CONTINUE_SEARCH
}
/// Tells the system how the stack goes on through code it knows nothing of: every function there keeps its caller's frame in rbp, as the console's compiler makes them. When something faults in
/// a library that code called (the graphics driver, the C library), the system looks for whoever handles it up the stack. It found no way past the game's code, and ended the program before it
/// asked `nobody_else`: without a word in the log, and none for the player.
#[cfg(target_arch = "x86_64")]
pub fn follow_through(from: usize, to: usize) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::{IMAGE_RUNTIME_FUNCTION_ENTRY, RtlAddFunctionTable};
    // (Its description has to lie less than 4 GB from the code, both behind one address: a page of its own in front of it.)
    // SAFETY: free memory of ours, or none.
    let Some(page) = (1..0x4000).filter_map(|k| from.checked_sub(k << 16)).find_map(|at| {
        let p = unsafe { VirtualAlloc((at & !0xffff) as *const c_void, 4096, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        (p != 0).then_some(p)
    }) else {
        return false;
    };
    if to - page >= 1 << 32 {
        return false;
    }
    // `push rbp`, `mov rbp, rsp`: version 1, four bytes of prologue, two notes, rbp as the frame, then the notes, the last first.
    const HOW: [u8; 8] = [1, 4, 2, 5, 4, 3, 1, 5 << 4];
    // SAFETY: the page just taken, which stays; the entry names the code and the note beside it.
    unsafe {
        let mut e: IMAGE_RUNTIME_FUNCTION_ENTRY = std::mem::zeroed();
        (e.BeginAddress, e.EndAddress, e.Anonymous.UnwindInfoAddress) = ((from - page) as u32, (to - page) as u32, 64);
        ((page + 64) as *mut [u8; 8]).write(HOW);
        (page as *mut IMAGE_RUNTIME_FUNCTION_ENTRY).write(e);
        RtlAddFunctionTable(page as *const IMAGE_RUNTIME_FUNCTION_ENTRY, 1, page as u64)
    }
}
#[cfg(not(target_arch = "x86_64"))]
pub fn follow_through(_from: usize, _to: usize) -> bool {
    false
}
/// Where this program's own code lies, and that of the library with its functions for copying and filling memory, which handle no fault themselves.
fn own_programs() -> &'static [std::ops::Range<u64>; 2] {
    static AT: OnceLock<[std::ops::Range<u64>; 2]> = OnceLock::new();
    AT.get_or_init(|| {
        let name: Vec<u16> = "VCRUNTIME140.dll\0".encode_utf16().collect();
        // SAFETY: programs' own headers, which stay where they are: the size stands 0x50 behind the place 0x3c names. (None: it isn't loaded.)
        [std::ptr::null(), name.as_ptr()].map(|n| unsafe {
            let h = GetModuleHandleW(n) as u64;
            if h == 0 {
                return 0..0;
            }
            let size = ((h + *((h + 0x3c) as *const u32) as u64 + 0x50) as *const u32).read_unaligned();
            h..h + size as u64
        })
    })
}
unsafe extern "system" fn nobody_else(p: *const EXCEPTION_POINTERS) -> i32 {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: as the system gives it; what is changed there holds when the thread goes on.
    unsafe {
        let (r, c) = (&*(*p).ExceptionRecord, &mut *(*p).ContextRecord);
        let kind = matches!(r.ExceptionCode, EXCEPTION_ACCESS_VIOLATION | EXCEPTION_ILLEGAL_INSTRUCTION | EXCEPTION_PRIV_INSTRUCTION | EXCEPTION_INT_DIVIDE_BY_ZERO);
        if let Some((stack, at)) = crate::fault::BACK.get().filter(|_| kind).and_then(|f| f(r.ExceptionCode as u32, r.ExceptionAddress as u64)) {
            (c.Rsp, c.Rip, c.EFlags) = (stack, at, c.EFlags & !0x400);
            return EXCEPTION_CONTINUE_EXECUTION;
        }
    }
    told(p);
    EXCEPTION_CONTINUE_SEARCH
}
fn told(p: *const EXCEPTION_POINTERS) {
    static ONCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if ONCE.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    // SAFETY: as the system gives it.
    let (r, c) = unsafe { (&*(*p).ExceptionRecord, &*(*p).ContextRecord) };
    let kind = match r.ExceptionCode {
        EXCEPTION_ACCESS_VIOLATION => match r.ExceptionInformation[0] {
            0 => Kind::Reading(r.ExceptionInformation[1] as u64),
            8 => Kind::Running(r.ExceptionInformation[1] as u64),
            _ => Kind::Writing(r.ExceptionInformation[1] as u64),
        },
        EXCEPTION_ILLEGAL_INSTRUCTION | EXCEPTION_PRIV_INSTRUCTION => Kind::Instruction,
        EXCEPTION_BREAKPOINT => Kind::Breakpoint,
        EXCEPTION_INT_DIVIDE_BY_ZERO => Kind::Division,
        EXCEPTION_STACK_OVERFLOW => Kind::Stack,
        n => Kind::Other(n as u32),
    };
    #[cfg(target_arch = "x86_64")]
    let registers = registers(c);
    #[cfg(not(target_arch = "x86_64"))]
    let registers = {
        let _ = c;
        [0; 16]
    };
    if let Some(tell) = TELL.get() {
        tell(&Fault { kind, at: r.ExceptionAddress as u64, registers });
    }
}

pub fn module(at: usize) -> Option<(String, usize)> {
    use windows_sys::Win32::System::LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW};
    let (mut h, mut name) = (std::ptr::null_mut(), [0u16; 600]);
    // SAFETY: asked by an address, which is only compared; room for the name.
    let n = unsafe {
        if GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, at as *const u16, &mut h) == 0 {
            return None;
        }
        GetModuleFileNameW(h, name.as_mut_ptr(), name.len() as u32) as usize
    };
    let whole = String::from_utf16_lossy(&name[..n.min(name.len())]);
    Some((whole.rsplit(['\\', '/']).next().unwrap_or("").to_string(), at - h as usize))
}
pub fn memory_of_this_program() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    // SAFETY: plain numbers.
    let mut c: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
    let n = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    // SAFETY: a structure of the size told.
    let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut c).cast::<PROCESS_MEMORY_COUNTERS>(), n) };
    (ok != 0).then_some((c.PrivateUsage as u64, c.WorkingSetSize as u64))
}

pub fn worked_by_all() -> Option<std::time::Duration> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::GetSystemTimes;
    let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 3];
    let [idle, kernel, user] = &mut t;
    // SAFETY: room for each of the three it writes.
    let ok = unsafe { GetSystemTimes(idle, kernel, user) };
    let ticks = |t: &FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
    // (100 ns each. Being idle counts among the system's own.)
    (ok != 0).then(|| std::time::Duration::from_nanos((ticks(&t[1]) + ticks(&t[2])).saturating_sub(ticks(&t[0])) * 100))
}
pub fn worked() -> Option<std::time::Duration> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::GetProcessTimes;
    let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
    let [a, b, c, d] = &mut t;
    // SAFETY: room for each of the four it writes: begun, ended, in the system, in the program (100 ns each).
    let ok = unsafe { GetProcessTimes(GetCurrentProcess(), a, b, c, d) };
    let of = |f: &FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    (ok != 0).then(|| std::time::Duration::from_nanos((of(&t[2]) + of(&t[3])) * 100))
}

pub fn local_time(seconds: i64) -> [i32; 5] {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    // (Counted in 100 ns since 1601.)
    let n = ((seconds + 11_644_473_600) as u64).wrapping_mul(10_000_000);
    let f = FILETIME { dwLowDateTime: n as u32, dwHighDateTime: (n >> 32) as u32 };
    // SAFETY: plain numbers in and out; without a zone it is the one in force here.
    let t = unsafe {
        let (mut all, mut here): (SYSTEMTIME, SYSTEMTIME) = (std::mem::zeroed(), std::mem::zeroed());
        FileTimeToSystemTime(&f, &mut all);
        if SystemTimeToTzSpecificLocalTime(std::ptr::null(), &all, &mut here) != 0 { here } else { all }
    };
    [t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute].map(|v| v as i32)
}

// --- What a launcher asks for (from the owner's First Light port, `crates/sys`) ------------------------------------------------------

pub fn installed() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: filled by the system, which goes by the length in it.
    unsafe {
        let mut m: MEMORYSTATUSEX = std::mem::zeroed();
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut m) != 0 { m.ullTotalPhys } else { 0 }
    }
}
/// "Windows 10.0.26300", as it calls itself.
pub fn system() -> String {
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
    // SAFETY: as the system's headers declare it; filled by the system.
    unsafe {
        let mut v: OSVERSIONINFOW = std::mem::zeroed();
        v.dwOSVersionInfoSize = size_of::<OSVERSIONINFOW>() as u32;
        if windows_sys::Wdk::System::SystemServices::RtlGetVersion(&mut v) != 0 {
            return "Windows".into();
        }
        format!("Windows {}.{}.{}", v.dwMajorVersion, v.dwMinorVersion, v.dwBuildNumber)
    }
}
pub fn console() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE};
    // SAFETY: plain calls; without a console they do nothing.
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        if h.is_null() || h == INVALID_HANDLE_VALUE {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

pub fn window_behind(handle: usize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{HWND_BOTTOM, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos};
    // SAFETY: a window of this program's.
    unsafe { SetWindowPos(handle as _, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE) };
}

pub fn let_in_front(process: u32) {
    // SAFETY: a number.
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(process) };
}

pub fn light_frame(handle: usize) {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    let dark = 0i32;
    // SAFETY: a window of this program's; a number as large as it is said to be.
    unsafe { DwmSetWindowAttribute(handle as _, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, &dark as *const i32 as *const _, 4) };
}

// --- Words ----------------------------------------------------------------------------------------------------------------

/// Windows' own, by GDI. (After the owner's Bloodborne port, `crates/launcher/src/words.rs`.)
pub struct Words {
    dc: windows_sys::Win32::Graphics::Gdi::HDC,
    /// The picture a line is written on before it goes back to where it belongs.
    bits: *mut u8,
    fonts: std::cell::RefCell<std::collections::HashMap<(i32, bool), windows_sys::Win32::Graphics::Gdi::HFONT>>,
}
impl Words {
    const WIDE: i32 = 2048;
    const HIGH: i32 = 128;

    pub fn new() -> Option<Words> {
        use windows_sys::Win32::Graphics::Gdi::*;
        // SAFETY: a drawing place in memory and a picture for it, kept until the program ends.
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            let mut about: BITMAPINFO = std::mem::zeroed();
            about.bmiHeader =
                BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: Self::WIDE, biHeight: -Self::HIGH, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
            let mut bits = std::ptr::null_mut();
            let b = CreateDIBSection(dc, &about, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            if dc.is_null() || b.is_null() || bits.is_null() {
                return None;
            }
            SelectObject(dc, b as _);
            SetBkMode(dc, TRANSPARENT as _);
            Some(Words { dc, bits: bits as *mut u8, fonts: Default::default() })
        }
    }
    /// The font of the system's dialogs, as large as the desktop has it there; the bold one a tenth larger.
    fn font(&self, k: f32, bold: bool) -> windows_sys::Win32::Graphics::Gdi::HFONT {
        use windows_sys::Win32::UI::HiDpi::SystemParametersInfoForDpi;
        use windows_sys::Win32::UI::WindowsAndMessaging::{NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS};
        let dpi = (k * 96.0).round() as i32;
        *self.fonts.borrow_mut().entry((dpi, bold)).or_insert_with(|| {
            // SAFETY: a record of the size it says it has.
            unsafe {
                let mut m: NONCLIENTMETRICSW = std::mem::zeroed();
                m.cbSize = std::mem::size_of::<NONCLIENTMETRICSW>() as u32;
                SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS, m.cbSize, &mut m as *mut _ as *mut _, 0, dpi as u32);
                let mut f = m.lfMessageFont;
                if bold {
                    f.lfHeight = f.lfHeight * 110 / 100;
                    f.lfWeight = 600;
                }
                windows_sys::Win32::Graphics::Gdi::CreateFontIndirectW(&f)
            }
        })
    }
    /// A line's letters, with the font for them chosen, and how much room they take.
    fn line(&self, text: &str, k: f32, bold: bool) -> (Vec<u16>, [i32; 2]) {
        use windows_sys::Win32::Graphics::Gdi::{GetTextExtentPoint32W, SelectObject};
        let w: Vec<u16> = text.encode_utf16().collect();
        let mut e = windows_sys::Win32::Foundation::SIZE { cx: 0, cy: 0 };
        // SAFETY: a font made above; the text's letters and their number.
        unsafe {
            SelectObject(self.dc, self.font(k, bold) as _);
            GetTextExtentPoint32W(self.dc, w.as_ptr(), w.len() as i32, &mut e);
        }
        (w, [e.cx, e.cy])
    }
    pub fn width(&self, text: &str, k: f32, bold: bool) -> f32 {
        self.line(text, k, bold).1[0] as f32
    }
    #[allow(clippy::too_many_arguments)]
    pub fn write(&self, pixels: &mut [u8], size: [u32; 2], text: &str, [x, y]: [f32; 2], k: f32, bold: bool, c: [f32; 4], clip: [f32; 4]) {
        use windows_sys::Win32::Graphics::Gdi::{GdiFlush, SetTextColor, TextOutW};
        let (w, [wide, high]) = self.line(text, k, bold);
        let (left, top) = (x.round() as i32, (y - high as f32 / 2.0).round() as i32);
        // (With a margin: letters may reach beyond their own width.)
        let (from, high, wide) = (left - 4, high.min(Self::HIGH), (wide + 8).min(Self::WIDE));
        let px = |v: f32| v.round() as i32;
        let area = [from.max(px(clip[0])).max(0), top.max(px(clip[1])).max(0), (from + wide).min(px(clip[2])).min(size[0] as i32), (top + high).min(px(clip[3])).min(size[1] as i32)];
        if area[2] <= area[0] || area[3] <= area[1] {
            return;
        }
        let n = (area[2] - area[0]) as usize * 4;
        let mut each = |f: &dyn Fn(&mut [u8], &mut [u8])| {
            for v in area[1]..area[3] {
                let at = (v as usize * size[0] as usize + area[0] as usize) * 4;
                // SAFETY: a part of a row of the picture made above: `area` is inside of what the line covers.
                let row = unsafe { std::slice::from_raw_parts_mut(self.bits.add(((v - top) * Self::WIDE + area[0] - from) as usize * 4), n) };
                f(&mut pixels[at..at + n], row);
            }
        };
        // (Its blue comes first.)
        each(&|p, q| p.chunks_exact(4).zip(q.chunks_exact_mut(4)).for_each(|(p, q)| q.copy_from_slice(&[p[2], p[1], p[0], 255])));
        // SAFETY: the text's letters; everything drawn is done before the bits are read.
        unsafe {
            let b = c.map(|v| (v * 255.0).round() as u32);
            SetTextColor(self.dc, b[0] | b[1] << 8 | b[2] << 16);
            TextOutW(self.dc, 4, 0, w.as_ptr(), w.len() as i32);
            GdiFlush();
        }
        each(&|p, q| p.chunks_exact_mut(4).zip(q.chunks_exact(4)).for_each(|(p, q)| p.copy_from_slice(&[q[2], q[1], q[0], 255])));
    }
}

/// The folder of the player's the system keeps for that.
pub fn shortcuts(w: crate::shortcut::Where) -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Programs, SHGetKnownFolderPath};
    let id = if w == crate::shortcut::Where::Desktop { FOLDERID_Desktop } else { FOLDERID_Programs };
    // SAFETY: the system's own text, copied and given back.
    unsafe {
        let mut p = std::ptr::null_mut();
        let ok = SHGetKnownFolderPath(&id, 0, std::ptr::null_mut(), &mut p) >= 0;
        let r = (ok && !p.is_null()).then(|| {
            let n = (0..).take_while(|i| *p.add(*i) != 0).count();
            std::ffi::OsString::from_wide(std::slice::from_raw_parts(p, n)).into()
        });
        CoTaskMemFree(p as *const c_void);
        r
    }
}
/// Windows makes its shortcuts by objects of its own ("IShellLinkW", "IPersistFile"): their functions by their places in the tables the system's headers give.
pub fn shortcut(at: &std::path::Path, name: &str, program: &std::path::Path, _icon: Option<&std::path::Path>) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx};
    use windows_sys::core::GUID;
    const fn id(first: u32) -> GUID {
        GUID { data1: first, data2: 0, data3: 0, data4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46] }
    }
    const LINK: GUID = id(0x0002_1401);
    const LINK_FUNCTIONS: GUID = id(0x0002_14F9);
    const FILE_FUNCTIONS: GUID = id(0x0000_010B);
    const ASK: usize = 0;
    const LET_GO: usize = 2;
    const SET_ABOUT: usize = 7;
    const SET_FOLDER: usize = 9;
    const SET_PATH: usize = 20;
    const SAVE: usize = 6;
    type Text = unsafe extern "system" fn(*mut c_void, *const u16) -> i32;
    let wide = |t: &std::ffi::OsStr| t.encode_wide().chain([0]).collect::<Vec<u16>>();
    // SAFETY: the objects are used on this thread alone and let go; every function is called as the headers declare it.
    unsafe {
        let function = |o: *mut c_void, n: usize| *(*(o as *const *const usize)).add(n);
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let mut link = std::ptr::null_mut();
        let r = CoCreateInstance(&LINK, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &LINK_FUNCTIONS, &mut link);
        if r < 0 || link.is_null() {
            return Err(format!("Windows can't make one ({r:#x})"));
        }
        let set = |n: usize, t: &std::ffi::OsStr| std::mem::transmute::<usize, Text>(function(link, n))(link, wide(t).as_ptr());
        let mut r = set(SET_PATH, program.as_os_str());
        if let Some(d) = program.parent() {
            r = r.min(set(SET_FOLDER, d.as_os_str()));
        }
        r = r.min(set(SET_ABOUT, name.as_ref()));
        let mut file = std::ptr::null_mut();
        r = r.min(std::mem::transmute::<usize, unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32>(function(link, ASK))(link, &FILE_FUNCTIONS, &mut file));
        let let_go = |o: *mut c_void| std::mem::transmute::<usize, unsafe extern "system" fn(*mut c_void) -> u32>(function(o, LET_GO))(o);
        if !file.is_null() {
            r = r.min(std::mem::transmute::<usize, unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32>(function(file, SAVE))(file, wide(at.as_os_str()).as_ptr(), 1));
            let_go(file);
        }
        let_go(link);
        if r < 0 { Err(format!("Windows can't make one ({r:#x})")) } else { Ok(()) }
    }
}

// --- The steady clock -----------------------------------------------------------------------------------------------------

/// (After the owner's Bloodborne port, `crates/runtime/src/hle/kernel/time.rs`.)
pub fn exact() -> bool {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling,
        SetProcessInformation,
    };
    let asked = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
        StateMask: 0,
    };
    // SAFETY: a record of the size it says it has, for this program's own process. (Windows 10 knows no such thing as the second: it forgets nothing.)
    unsafe {
        SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, &raw const asked as *const _, size_of_val(&asked) as u32);
        windows_sys::Win32::Media::timeBeginPeriod(1) == 0
    }
}
pub fn ticks() -> u64 {
    let mut t = 0i64;
    // SAFETY: a place of ours.
    unsafe { windows_sys::Win32::System::Performance::QueryPerformanceCounter(&mut t) };
    t as u64
}
/// (The system counts it in the processor's steady ticks; how many of those make a second is learned from its clock, over at least a twentieth of one.)
#[cfg(target_arch = "x86_64")]
pub fn of_this_thread() -> Option<f64> {
    static FROM: std::sync::OnceLock<(u64, u64)> = std::sync::OnceLock::new();
    // SAFETY: a counter every such processor has, and the system's own question about the calling thread.
    let now = || (unsafe { std::arch::x86_64::_rdtsc() }, ticks());
    let from = *FROM.get_or_init(now);
    let (mut a, mut t) = now();
    while (t - from.1) * 20 < per_second() {
        std::thread::yield_now();
        (a, t) = now();
    }
    let mut used = 0;
    if unsafe { windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime(GetCurrentThread(), &mut used) } == 0 {
        return None;
    }
    let second = (a - from.0) as f64 / ((t - from.1) as f64 / per_second() as f64);
    Some(used as f64 / second)
}
#[cfg(not(target_arch = "x86_64"))]
pub fn of_this_thread() -> Option<f64> {
    None
}
pub fn per_second() -> u64 {
    static PER_SECOND: OnceLock<u64> = OnceLock::new();
    *PER_SECOND.get_or_init(|| {
        let mut f = 0i64;
        // SAFETY: a place of ours.
        unsafe { windows_sys::Win32::System::Performance::QueryPerformanceFrequency(&mut f) };
        f.max(1) as u64
    })
}
pub fn clock() -> crate::time::Clock {
    crate::time::Clock::PerformanceCounter
}
