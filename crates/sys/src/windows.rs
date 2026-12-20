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
pub fn empty(at: usize, size: usize) -> bool {
    // SAFETY: as above.
    unsafe { VirtualFree(at as *mut c_void, size, MEM_DECOMMIT) != 0 }
}
pub fn give_back(at: usize, _size: usize) -> bool {
    // SAFETY: as above.
    unsafe { VirtualFree(at as *mut c_void, 0, MEM_RELEASE) != 0 }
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

pub fn watch_faults() {
    // SAFETY: both only look at what they are given.
    unsafe {
        AddVectoredExceptionHandler(1, Some(at_once));
        SetUnhandledExceptionFilter(Some(nobody_else));
    }
}
/// What is watched, and who hears of it.
static WATCHED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static HEARS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub fn watch_writes(at: usize, tell: fn(&Fault) -> bool) -> bool {
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    if cfg!(not(target_arch = "x86_64")) {
        return false;
    }
    HEARS.store(tell as usize, std::sync::atomic::Ordering::SeqCst);
    WATCHED.store(at, std::sync::atomic::Ordering::SeqCst);
    // (From a thread of its own: each of the others has to stand still for it.)
    let all = std::thread::spawn(move || {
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
        let mut n = 0;
        for id in ids {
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
/// (The system wants a thread's state at a multiple of 16.)
#[repr(align(16))]
struct Box16<T>(T);
/// (CONTEXT_DEBUG_REGISTERS of 64-bit PCs.)
const DEBUG_PART: u32 = 0x0010_0010;
#[cfg(target_arch = "x86_64")]
fn set_watch(c: &mut CONTEXT, at: u64) {
    c.Dr0 = at;
    // (The first place, in this thread only; writes; eight bytes.)
    c.Dr7 = 1 | 1 << 16 | 2 << 18;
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
    let ours = CODE.get().is_some_and(|(lo, hi)| (*lo..*hi).contains(&at));
    // (Nobody's code lies in the lowest megabyte: a call through a pointer that was never set.)
    if r.ExceptionCode as u32 & 0xC000_0000 == 0xC000_0000 && (ours || at < 0x10_0000) || r.ExceptionCode == EXCEPTION_BREAKPOINT && ours {
        told(p);
    }
    EXCEPTION_CONTINUE_SEARCH
}
unsafe extern "system" fn nobody_else(p: *const EXCEPTION_POINTERS) -> i32 {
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
