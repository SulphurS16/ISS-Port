//! What a graphics card does by the system's own numbers, those its task manager shows: how long its engines ran, for this program and for all of them together, how fast they run, how warm they are. Nobody's name is asked for.
//! (Windows; no other system tells it for every maker's card in one way. There it isn't known.)

/// One of the card's engines: what it is for, and for how long it has worked so far, in units of 100 ns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Engine {
    pub kind: Kind,
    /// For this program, and for every program.
    pub own: u64,
    pub all: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Draws, and calculates in between.
    Draws,
    Calculates,
    Copies,
    /// Packs films: somebody records.
    Packs,
    Unpacks,
    Other,
}
/// How it runs. (Nought: not told.)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    /// MHz, now and at most: the engine that draws, the memory.
    pub clock: [u32; 2],
    pub memory: [u32; 2],
    /// Parts of the power it may have, 1 all of it. Degrees.
    pub power: f32,
    pub warm: f32,
    /// It puts its own work in order, not the system ("hardware-accelerated GPU scheduling"). None: not told.
    pub orders_itself: Option<bool>,
}
/// A card, by the number the system knows it under (Vulkan's `deviceLUID`).
pub struct Card(own::Card);
impl Card {
    pub fn open(number: [u8; 8]) -> Option<Card> {
        own::Card::open(number).map(Card)
    }
    pub fn engines(&self) -> Vec<Engine> {
        self.0.engines()
    }
    pub fn state(&self) -> State {
        self.0.state()
    }
}

#[cfg(windows)]
mod own {
    use super::{Engine, Kind, State};
    use std::ffi::c_void;
    use windows_sys::Wdk::Graphics::Direct3D::*;
    use windows_sys::Win32::Foundation::LUID;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    pub struct Card {
        link: u32,
        number: LUID,
        kinds: Vec<Kind>,
    }
    /// Asks for one of the structures the system fills in, whose first words say what of.
    fn asked<T>(link: u32, what: KMTQUERYADAPTERINFOTYPE, t: &mut T) -> bool {
        let mut q = D3DKMT_QUERYADAPTERINFO { hAdapter: link, Type: what, pPrivateDriverData: std::ptr::from_mut(t).cast::<c_void>(), PrivateDriverDataSize: size_of::<T>() as u32 };
        // SAFETY: room for the structure of that number, as large as said.
        unsafe { D3DKMTQueryAdapterInfo(&mut q) >= 0 }
    }
    impl Card {
        pub fn open(number: [u8; 8]) -> Option<Card> {
            let word = |i: usize| u32::from_le_bytes(number[i..i + 4].try_into().unwrap());
            let number = LUID { LowPart: word(0), HighPart: word(4) as i32 };
            let mut o = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: number, hAdapter: 0 };
            // SAFETY: a plain question for a link, given back with this.
            if unsafe { D3DKMTOpenAdapterFromLuid(&mut o) } < 0 {
                return None;
            }
            let mut c = Card { link: o.hAdapter, number, kinds: vec![] };
            for i in 0..64 {
                // SAFETY: plain numbers.
                let mut m: D3DKMT_NODEMETADATA = unsafe { std::mem::zeroed() };
                m.NodeOrdinalAndAdapterIndex = i;
                if !asked(c.link, KMTQAITYPE_NODEMETADATA, &mut m) {
                    break;
                }
                let name = m.NodeData.FriendlyName;
                let name = String::from_utf16_lossy(&name[..name.iter().position(|c| *c == 0).unwrap_or(name.len())]).to_lowercase();
                c.kinds.push(match m.NodeData.EngineType {
                    DXGK_ENGINE_TYPE_3D => Kind::Draws,
                    DXGK_ENGINE_TYPE_COPY => Kind::Copies,
                    DXGK_ENGINE_TYPE_VIDEO_ENCODE => Kind::Packs,
                    DXGK_ENGINE_TYPE_VIDEO_DECODE => Kind::Unpacks,
                    // (Those for calculating have no number of their own, only names: "Compute_0", "Cuda".)
                    _ if name.contains("compute") || name.contains("cuda") => Kind::Calculates,
                    _ => Kind::Other,
                });
            }
            Some(c)
        }
        fn ran(&self, engine: u32, own: bool) -> u64 {
            // SAFETY: plain numbers.
            let mut q: D3DKMT_QUERYSTATISTICS = unsafe { std::mem::zeroed() };
            (q.Type, q.AdapterLuid) = (if own { D3DKMT_QUERYSTATISTICS_PROCESS_NODE } else { D3DKMT_QUERYSTATISTICS_NODE }, self.number);
            q.Anonymous.QueryNode = D3DKMT_QUERYSTATISTICS_QUERY_NODE { NodeId: engine };
            // SAFETY: this program's own handle; the system writes the answer into the structure itself, whose first number it is either way.
            unsafe {
                if own {
                    q.hProcess = GetCurrentProcess();
                }
                if D3DKMTQueryStatistics(&raw mut q) < 0 {
                    return 0;
                }
                (if own { q.QueryResult.ProcessNodeInformation.RunningTime } else { q.QueryResult.NodeInformation.GlobalInformation.RunningTime }).max(0) as u64
            }
        }
        pub fn engines(&self) -> Vec<Engine> {
            self.kinds.iter().enumerate().map(|(i, k)| Engine { kind: *k, own: self.ran(i as u32, true), all: self.ran(i as u32, false) }).collect()
        }
        pub fn state(&self) -> State {
            let mut s = State::default();
            let mhz = |n: u64| (n / 1_000_000) as u32;
            // SAFETY: plain numbers, all three.
            let (mut n, mut a, mut w): (D3DKMT_NODE_PERFDATA, D3DKMT_ADAPTER_PERFDATA, D3DKMT_WDDM_2_7_CAPS) = unsafe { std::mem::zeroed() };
            n.NodeOrdinal = self.kinds.iter().position(|k| *k == Kind::Draws).unwrap_or(0) as u32;
            if asked(self.link, KMTQAITYPE_NODEPERFDATA, &mut n) {
                s.clock = [mhz(n.Frequency), mhz(n.MaxFrequency.max(n.MaxFrequencyOC))];
            }
            if asked(self.link, KMTQAITYPE_ADAPTERPERFDATA, &mut a) {
                s.memory = [mhz(a.MemoryFrequency), mhz(a.MaxMemoryFrequency.max(a.MaxMemoryFrequencyOC))];
                (s.power, s.warm) = (a.Power as f32 / 1e3, a.Temperature as f32 / 10.0);
            }
            if asked(self.link, KMTQAITYPE_WDDM_2_7_CAPS, &mut w) {
                // SAFETY: the same bits as a number: whether it can, whether it does.
                s.orders_itself = Some(unsafe { w.Anonymous.Value } & 2 != 0);
            }
            s
        }
    }
    impl Drop for Card {
        fn drop(&mut self) {
            // SAFETY: our own link.
            unsafe { D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: self.link }) };
        }
    }
}
#[cfg(not(windows))]
mod own {
    use super::{Engine, State};
    pub struct Card;
    impl Card {
        pub fn open(_number: [u8; 8]) -> Option<Card> {
            None
        }
        pub fn engines(&self) -> Vec<Engine> {
            vec![]
        }
        pub fn state(&self) -> State {
            State::default()
        }
    }
}
