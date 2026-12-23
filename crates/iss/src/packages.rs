//! The engine's packages: a gap in how it gives up loading one, closed.
//!
//! A package is read in step 9, its file closed in step 10, its contents made known in step 11 (docs/ENGINE.md). A load given up in step 9
//! hands back every place its segments were read to (0x30f8b0). Given up in step 10 it went straight on to the end, and those places stayed
//! taken for good. Before other clothes come, the engine waits until the last ones' places are back (0x3d5bb0): it stood still for ever, now
//! and then, when one mission followed another quickly.

/// The engine's object that hands out places for segments.
const PLACES: u32 = 0x1d2d0f0;
/// A segment's bytes in a package's list of them.
const SEGMENT: usize = 0x28;

/// The places a package's segments still have: the segments themselves.
/// # Safety
/// `package` is one of the engine's, and nobody else is at work on it.
unsafe fn placed(package: usize) -> Vec<usize> {
    unsafe {
        let read = |at: usize| *(at as *const usize);
        let head = read(package + 0x80);
        let lists = if head == 0 { 0 } else { read(head + 0xb8) };
        if lists == 0 {
            return Vec::new();
        }
        let (first, n) = (read(lists + 0x30), *((lists + 0x38) as *const i32));
        (0..n.max(0) as usize).map(|i| first + i * SEGMENT).filter(|s| read(s + 0x10) != 0).collect()
    }
}

host::for_game! {
    /// Step 10: the package's file is closed.
    fn close(package: usize) {
        // SAFETY: the engine's package, which this thread takes through its steps; what the engine itself does for one given up in step 9.
        unsafe {
            let request = *((package + 0xe0) as *const usize);
            if request != 0 && *((request + 0x6c) as *const i32) == 0 {
                let all = placed(package);
                crate::say!("a load given up as its file was closed: {} places go back", all.len());
                // (A pointer into one of them.)
                *((package + 0x90) as *mut usize) = 0;
                for s in all {
                    theirs::give_back()(host::at(PLACES), package, s);
                }
            }
        }
        own::close()(package)
    }
}
host::ours! {
    close(also): 0x30ecc0, fn(usize), close;
}
host::theirs! {
    give_back: 0x3082f0, fn(usize, usize, usize);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only what has a place is given back; a package without a head has nothing to give.
    #[test]
    fn segments_with_a_place() {
        let mut segments = [0u64; 3 * SEGMENT / 8];
        segments[2] = 0x1000;
        segments[2 * SEGMENT / 8 + 2] = 0x2000;
        let mut lists = [0u64; 8];
        lists[6] = segments.as_ptr() as u64;
        lists[7] = 3;
        let mut head = [0u64; 24];
        head[0xb8 / 8] = lists.as_ptr() as u64;
        let mut package = [0u64; 32];
        // SAFETY: made above, as the engine lays them out.
        unsafe {
            assert!(placed(package.as_ptr() as usize).is_empty());
            package[0x80 / 8] = head.as_ptr() as u64;
            let first = segments.as_ptr() as usize;
            assert_eq!(placed(package.as_ptr() as usize), [first, first + 2 * SEGMENT]);
        }
    }
}
