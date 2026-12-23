//! Which of the processor's cores the program runs on.
//!
//! Some threads of a game hand a frame's work to one another all the time, and how fast that goes depends on where they run: two on one
//! core (as most cores run two threads) get in each other's way, and what one wrote reaches another many times as slowly across the halves
//! of a processor that have a cache each. Systems spread them over everything there is. So the program gets a home (`choose`): the cores
//! that share one cache, one thread each, if there are enough of them. Threads of the port that work beside the game's (`Side::Beside`) may
//! go to the other half, those whose work can wait (`Side::Away`) stay out of the home.
//!
//! On Windows this is said as a wish ("CPU sets", made for this), which the system may go beyond; on Linux it is each thread's own setting;
//! on macOS there is none. After the owner's Bloodborne port, by way of their First Light port (`docs/PROVENANCE.md`).

use std::sync::Mutex;

impl Plan {
    pub fn parse(word: &str) -> Option<Plan> {
        Some(match word {
            "all" => Plan::All,
            "home" => Plan::Home,
            "split" => Plan::Split,
            _ => return None,
        })
    }
}

/// A thread that a core can run at once.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    /// What the system calls it.
    id: u32,
    /// Its number, its core's, its largest cache's and how much that holds.
    number: u32,
    core: u32,
    cache: u32,
    size: u64,
    /// The higher, the faster (processors with two kinds of cores).
    class: u8,
}

/// Where a thread belongs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// With the game's own threads (what a thread is that says nothing).
    Home,
    /// It takes over what the game's threads made, and works on it for a while.
    Beside,
    /// Its work can wait.
    Away,
}
/// How the threads are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    /// As the system likes.
    All,
    /// Everything but what can wait at home.
    Home,
    /// The game's threads at home, the port's beside them on the other cores.
    Split,
}

/// Fewer cores than this are no home: the game's main thread and its five workers.
const ENOUGH: usize = 6;

/// The places of the home. None: there are too few cores to leave any out.
fn choose(all: &[Place]) -> Option<Vec<Place>> {
    let best = all.iter().map(|p| p.class).max()?;
    // One of each core, the first.
    let mut one: Vec<Place> = all.iter().filter(|p| p.class == best).copied().collect();
    one.sort_by_key(|p| p.number);
    let mut seen = Vec::new();
    one.retain(|p| !seen.contains(&p.core) && { seen.push(p.core); true });
    let mut caches: Vec<u32> = one.iter().map(|p| p.cache).collect();
    caches.sort_unstable();
    caches.dedup();
    // Of several halves the one with the most cache; else the last: other programs are mostly found on the first.
    let half = |c: u32| -> Vec<Place> { one.iter().filter(|p| p.cache == c).copied().collect() };
    let home = caches.iter().map(|c| half(*c)).filter(|h| h.len() >= ENOUGH).max_by_key(|h| h[0].size).unwrap_or_else(|| one.clone());
    (home.len() >= ENOUGH && home.len() < all.len()).then_some(home)
}

struct State {
    plan: Plan,
    home: Vec<u32>,
    rest: Vec<u32>,
    /// The threads that said where they belong, by the system's names for them.
    said: Vec<(own::Thread, Side)>,
}
static STATE: Mutex<State> = Mutex::new(State { plan: Plan::All, home: Vec::new(), rest: Vec::new(), said: Vec::new() });

impl State {
    fn places(&self, side: Side) -> &[u32] {
        match (self.plan, side) {
            (Plan::All, _) | (_, Side::Home) | (Plan::Home, Side::Beside) => &[],
            _ => &self.rest,
        }
    }
}

/// Lays the program's threads out; what became of it, in words.
pub fn settle(plan: Plan) -> String {
    let all = own::places();
    let home = choose(&all).filter(|_| plan != Plan::All);
    let mut s = STATE.lock().unwrap();
    s.plan = if home.is_some() { plan } else { Plan::All };
    let home = home.unwrap_or_default();
    s.home = home.iter().map(|p| p.id).collect();
    s.rest = all.iter().filter(|p| !home.contains(p)).map(|p| p.id).collect();
    if s.plan == Plan::All {
        s.rest.clear();
    }
    let said: Vec<own::Thread> = s.said.iter().map(|t| t.0).collect();
    own::program(&s.home, &said);
    for (t, side) in &s.said {
        own::thread(*t, s.places(*side), &s.home);
    }
    match s.plan {
        Plan::All => format!("the processor's {} places are left to the system", all.len()),
        p => format!("the game on {} of the processor's {} places: {:?}{}", home.len(), all.len(), home.iter().map(|p| p.number).collect::<Vec<_>>(), if p == Plan::Split { ", the port's own threads on the others" } else { "" }),
    }
}
/// The calling thread says where it belongs.
pub fn mine(side: Side) {
    let mut s = STATE.lock().unwrap();
    let t = own::this_thread();
    s.said.push((t, side));
    own::thread(t, s.places(side), &s.home);
}

#[cfg(windows)]
mod own {
    use super::Place;
    use windows_sys::Win32::System::SystemInformation::*;
    use windows_sys::Win32::System::Threading::*;

    /// A thread's number.
    pub type Thread = u32;

    /// How much the largest cache of each logical processor holds.
    fn caches() -> Vec<(usize, u64)> {
        let mut l = Vec::new();
        // SAFETY: the buffer is as large as Windows says it has to be, and read record by record as it lays them out.
        unsafe {
            let mut n = 0;
            GetLogicalProcessorInformationEx(RelationCache, std::ptr::null_mut(), &mut n);
            let mut b = vec![0u64; (n as usize).div_ceil(8)];
            if GetLogicalProcessorInformationEx(RelationCache, b.as_mut_ptr() as _, &mut n) == 0 {
                return l;
            }
            let mut at = 0;
            while at < n as usize {
                let r = &*((b.as_ptr() as *const u8).add(at) as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX);
                let c = &r.Anonymous.Cache;
                if c.Level == 3 {
                    l.push((c.Anonymous.GroupMask.Mask, c.CacheSize as u64));
                }
                at += r.Size.max(1) as usize;
            }
        }
        l
    }
    pub fn places() -> Vec<Place> {
        let caches = caches();
        let mut l = Vec::new();
        // SAFETY: as above.
        unsafe {
            let mut n = 0;
            GetSystemCpuSetInformation(std::ptr::null_mut(), 0, &mut n, GetCurrentProcess(), 0);
            let mut b = vec![0u64; (n as usize).div_ceil(8)];
            if n == 0 || GetSystemCpuSetInformation(b.as_mut_ptr() as _, n, &mut n, GetCurrentProcess(), 0) == 0 {
                return l;
            }
            let mut at = 0;
            while at < n as usize {
                let r = &*((b.as_ptr() as *const u8).add(at) as *const SYSTEM_CPU_SET_INFORMATION);
                let c = &r.Anonymous.CpuSet;
                // (Past 64 of them there is a second group: the game stays in the first.)
                if r.Type == CpuSetInformation && c.Group == 0 {
                    let number = c.LogicalProcessorIndex as u32;
                    let size = caches.iter().find(|(m, _)| m >> number & 1 != 0).map_or(0, |c| c.1);
                    l.push(Place { id: c.Id, number, core: c.CoreIndex as u32, cache: c.LastLevelCacheIndex as u32, size, class: c.EfficiencyClass });
                }
                at += r.Size.max(1) as usize;
            }
        }
        l
    }
    pub fn this_thread() -> Thread {
        // SAFETY: only asks.
        unsafe { GetCurrentThreadId() }
    }
    /// All threads that say nothing.
    pub fn program(ids: &[u32], _said: &[Thread]) {
        // SAFETY: this program's own setting; none: it has no wish any more.
        unsafe { SetProcessDefaultCpuSets(GetCurrentProcess(), if ids.is_empty() { std::ptr::null() } else { ids.as_ptr() }, ids.len() as u32) };
    }
    /// One thread: `ids`, none: as the program.
    pub fn thread(t: Thread, ids: &[u32], _program: &[u32]) {
        // SAFETY: a thread of this program (one that has ended isn't opened).
        unsafe {
            let h = OpenThread(THREAD_SET_LIMITED_INFORMATION, 0, t);
            if !h.is_null() {
                SetThreadSelectedCpuSets(h, if ids.is_empty() { std::ptr::null() } else { ids.as_ptr() }, ids.len() as u32);
                windows_sys::Win32::Foundation::CloseHandle(h);
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod own {
    use super::Place;

    pub type Thread = i32;

    /// The numbers of a list like `0-5,12-17`.
    fn numbers(s: &str) -> Vec<u32> {
        s.trim().split(',').filter_map(|r| { let (a, b) = r.split_once('-').unwrap_or((r, r)); Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)) }).flat_map(|(a, b)| a..=b).collect()
    }
    pub fn places() -> Vec<Place> {
        let read = |n: u32, what: &str| std::fs::read_to_string(format!("/sys/devices/system/cpu/cpu{n}/{what}")).unwrap_or_default();
        let fast = |n: u32| read(n, "cpufreq/cpuinfo_max_freq").trim().parse::<u64>().unwrap_or(0);
        let online = numbers(&std::fs::read_to_string("/sys/devices/system/cpu/online").unwrap_or_default());
        let most = online.iter().map(|n| fast(*n)).max().unwrap_or(0);
        online
            .iter()
            .map(|&n| {
                let first = |s: String| numbers(&s).first().copied().unwrap_or(n);
                let size = read(n, "cache/index3/size").trim().trim_end_matches('K').parse::<u64>().unwrap_or(0) << 10;
                // (Slow cores beside fast ones reach a good deal less.)
                Place { id: n, number: n, core: first(read(n, "topology/thread_siblings_list")), cache: first(read(n, "cache/index3/shared_cpu_list")), size, class: (fast(n) * 10 >= most * 8) as u8 }
            })
            .collect()
    }
    pub fn this_thread() -> Thread {
        // SAFETY: only asks.
        unsafe { libc::syscall(libc::SYS_gettid) as i32 }
    }
    fn set(t: Thread, ids: &[u32]) {
        // SAFETY: a set as large as the system's; a thread that has ended isn't found.
        unsafe {
            let mut s: libc::cpu_set_t = std::mem::zeroed();
            ids.iter().filter(|i| (**i as usize) < 8 * size_of::<libc::cpu_set_t>()).for_each(|i| libc::CPU_SET(*i as usize, &mut s));
            libc::sched_setaffinity(t, size_of::<libc::cpu_set_t>(), &s);
        }
    }
    fn every() -> Vec<u32> {
        numbers(&std::fs::read_to_string("/sys/devices/system/cpu/online").unwrap_or_default())
    }
    /// All threads there are but those that said something (new ones do as the one that starts them).
    pub fn program(ids: &[u32], said: &[Thread]) {
        let ids = if ids.is_empty() { every() } else { ids.to_vec() };
        for t in std::fs::read_dir("/proc/self/task").into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok()).filter(|t| !said.contains(t)) {
            set(t, &ids);
        }
    }
    pub fn thread(t: Thread, ids: &[u32], program: &[u32]) {
        if !ids.is_empty() {
            set(t, ids);
        } else if !program.is_empty() {
            set(t, program);
        } else {
            set(t, &every());
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod own {
    pub type Thread = u32;
    pub fn places() -> Vec<super::Place> {
        Vec::new()
    }
    pub fn this_thread() -> Thread {
        0
    }
    pub fn program(_: &[u32], _: &[Thread]) {}
    pub fn thread(_: Thread, _: &[u32], _: &[u32]) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Cores of `threads` places each, `per` of them to a cache.
    fn cpu(cores: u32, threads: u32, per: u32, class: u8, from: u32) -> Vec<Place> {
        (0..cores * threads).map(|i| Place { id: 256 + from + i, number: from + i, core: from + i / threads * threads, cache: from + i / threads / per, size: 32 << 20, class }).collect()
    }
    fn numbers(l: &[Place]) -> Option<Vec<u32>> {
        choose(l).map(|h| h.iter().map(|p| p.number).collect())
    }

    #[test]
    fn one_half_one_thread_a_core() {
        // Two halves of six: the second, as the first is everybody's.
        assert_eq!(numbers(&cpu(12, 2, 6, 0, 0)), Some(vec![12, 14, 16, 18, 20, 22]));
        // The first has three times the cache.
        let mut l = cpu(16, 2, 8, 0, 0);
        l[..16].iter_mut().for_each(|p| p.size *= 3);
        assert_eq!(numbers(&l), Some(vec![0, 2, 4, 6, 8, 10, 12, 14]));
        // One half only, two threads a core.
        assert_eq!(numbers(&cpu(6, 2, 6, 0, 0)), Some(vec![0, 2, 4, 6, 8, 10]));
        // Eight fast cores and sixteen others: the fast ones.
        let mut l = cpu(8, 2, 8, 1, 0);
        l.extend(cpu(16, 1, 16, 0, 16).into_iter().map(|p| Place { cache: 0, ..p }));
        assert_eq!(numbers(&l), Some(vec![0, 2, 4, 6, 8, 10, 12, 14]));
    }
    #[test]
    fn small_processors_are_left_alone() {
        assert_eq!(numbers(&cpu(4, 2, 4, 0, 0)), None);
        assert_eq!(numbers(&cpu(6, 1, 6, 0, 0)), None);
        assert_eq!(numbers(&[]), None);
    }
}
