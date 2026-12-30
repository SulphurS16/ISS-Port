//! What the device says about its own work, some time later: how many samples a group of draws left in their targets, when it
//! reached a place in a recording.

use super::{Buffer, Commands, Gpu, err};
use ash::vk;
use parking_lot::Mutex;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Query {
    /// Samples that passed every test between its beginning and its end.
    Samples,
    /// The device's clock, in its own units (`Caps::timestamps_ns`).
    Time,
    /// What a pass had to do (`Work`); only with `Caps::counts`.
    Work,
}
/// Triangles, runs of vertex programs, triangles that weren't cut off, runs of pixel programs.
pub type Work = [u64; 4];

/// How many of each.
const COUNTS: [u32; 3] = [16384, 16384, 4096];

pub(crate) struct Queries {
    pools: [vk::QueryPool; 3],
    /// Those longest out of use are taken first.
    free: Mutex<[VecDeque<u32>; 3]>,
}

impl Queries {
    pub fn new(dev: &ash::Device, counts: bool) -> Result<Queries, String> {
        let make = |ty, n| err("queries", unsafe { dev.create_query_pool(&vk::QueryPoolCreateInfo::default().query_type(ty).query_count(n), None) });
        use vk::QueryPipelineStatisticFlags as P;
        let what = P::INPUT_ASSEMBLY_PRIMITIVES | P::VERTEX_SHADER_INVOCATIONS | P::CLIPPING_PRIMITIVES | P::FRAGMENT_SHADER_INVOCATIONS;
        let info = vk::QueryPoolCreateInfo::default().query_type(vk::QueryType::PIPELINE_STATISTICS).query_count(COUNTS[2]).pipeline_statistics(what);
        // SAFETY: plain object creation.
        let work = if counts { err("queries", unsafe { dev.create_query_pool(&info, None) })? } else { vk::QueryPool::null() };
        let pools = [make(vk::QueryType::OCCLUSION, COUNTS[0])?, make(vk::QueryType::TIMESTAMP, COUNTS[1])?, work];
        for (p, n) in pools.iter().zip(COUNTS).filter(|p| *p.0 != vk::QueryPool::null()) {
            // SAFETY: new pools, unused.
            unsafe { dev.reset_query_pool(*p, 0, n) };
        }
        let free = [COUNTS[0], COUNTS[1], if counts { COUNTS[2] } else { 0 }];
        Ok(Queries { pools, free: Mutex::new(free.map(|n| (0..n).collect())) })
    }
}

impl Gpu {
    /// A question to put into one recording. None: too many are open.
    pub fn query(&self, q: Query) -> Option<u32> {
        let at = self.queries.free.lock()[q as usize].pop_front()?;
        // SAFETY: nobody holds this one; its last answer has been read.
        unsafe { self.dev.reset_query_pool(self.queries.pools[q as usize], at, 1) };
        Some(at)
    }

    /// Its answer, once the device has got there; the question is over then.
    pub fn answer(&self, q: Query, at: u32) -> Option<u64> {
        let mut v = [0u64; 1];
        // SAFETY: plain query; `at` came from `query`.
        unsafe { self.dev.get_query_pool_results(self.queries.pools[q as usize], at, &mut v, vk::QueryResultFlags::TYPE_64) }.ok()?;
        self.queries.free.lock()[q as usize].push_back(at);
        Some(v[0])
    }
}

impl Gpu {
    /// How many samples were counted, once the device has got there. The question stays whoever's it is.
    pub fn samples(&self, at: u32) -> Option<u64> {
        let mut v = [0u64; 1];
        // SAFETY: plain query; `at` came from `query`.
        unsafe { self.dev.get_query_pool_results(self.queries.pools[Query::Samples as usize], at, &mut v, vk::QueryResultFlags::TYPE_64) }.ok().map(|()| v[0])
    }
    /// `answer`, for a pass' work.
    pub fn answer_work(&self, at: u32) -> Option<Work> {
        let mut v = [[0u64; 4]; 1];
        // SAFETY: plain query; `at` came from `query`.
        unsafe { self.dev.get_query_pool_results(self.queries.pools[Query::Work as usize], at, &mut v, vk::QueryResultFlags::TYPE_64) }.ok()?;
        self.forget(Query::Work, at);
        Some(v[0])
    }
    /// A question that was never put into a recording.
    pub fn forget(&self, q: Query, at: u32) {
        self.queries.free.lock()[q as usize].push_back(at);
    }
}

impl Commands {
    /// Starts or ends counting a pass' work: within it.
    pub fn count_work(&mut self, at: u32, start: bool) {
        let (d, pool) = (&self.gpu().dev, self.gpu().queries.pools[Query::Work as usize]);
        // SAFETY: recording.
        unsafe { if start { d.cmd_begin_query(self.raw(), pool, at, vk::QueryControlFlags::empty()) } else { d.cmd_end_query(self.raw(), pool, at) } };
    }
    /// Starts or ends counting samples: both within one pass, or both outside any.
    pub fn count_samples(&mut self, at: u32, start: bool) {
        let (d, pool) = (&self.gpu().dev, self.gpu().queries.pools[0]);
        let exact = if self.gpu().caps.exact_samples { vk::QueryControlFlags::PRECISE } else { vk::QueryControlFlags::empty() };
        // SAFETY: recording.
        unsafe {
            if start {
                d.cmd_begin_query(self.raw(), pool, at, exact);
            } else {
                d.cmd_end_query(self.raw(), pool, at);
            }
        }
    }

    /// Writes how many samples were counted (64 bits), once that is known. Not within a pass.
    pub fn put_samples(&mut self, at: u32, to: &Buffer, offset: u64) {
        let flags = vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WAIT;
        // SAFETY: recording.
        unsafe { self.gpu().dev.cmd_copy_query_pool_results(self.raw(), self.gpu().queries.pools[0], at, 1, to.raw, offset, 8, flags) };
    }

    /// Notes when the device has finished all that comes before.
    pub fn note_time(&mut self, at: u32) {
        // (A queue's family may keep no time: the question stays without an answer then.)
        if self.for_copies() || self.compute_only && !self.gpu().side_times {
            return;
        }
        // SAFETY: recording.
        unsafe { self.gpu().dev.cmd_write_timestamp2(self.raw(), vk::PipelineStageFlags2::ALL_COMMANDS, self.gpu().queries.pools[1], at) };
    }
}

impl Gpu {
    /// The device's time (as its time queries give it) and the system clock's ticks at the same moment, where the driver can tell.
    pub fn calibrated(&self, clock: crate::HostClock) -> Option<(u64, u64)> {
        let (d, domains) = self.calibrated.as_ref()?;
        let host = match clock {
            crate::HostClock::PerformanceCounter => vk::TimeDomainKHR::QUERY_PERFORMANCE_COUNTER,
            crate::HostClock::MonotonicRaw => vk::TimeDomainKHR::CLOCK_MONOTONIC_RAW,
        };
        if !domains.contains(&host) || !domains.contains(&vk::TimeDomainKHR::DEVICE) {
            return None;
        }
        let info = [vk::CalibratedTimestampInfoKHR::default().time_domain(vk::TimeDomainKHR::DEVICE), vk::CalibratedTimestampInfoKHR::default().time_domain(host)];
        // SAFETY: a plain question to the device.
        let (t, _) = unsafe { d.get_calibrated_timestamps(&info) }.ok()?;
        Some((t[0], t[1]))
    }
}
