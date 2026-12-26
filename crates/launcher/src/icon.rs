//! The programs' picture, as `tools/icon.py` draws it: white letters on a dark ground, one for each size. It lies in the icon's file (`res/app.ico`); what is shown of it elsewhere
//! comes out of that. (On Windows the system takes it out of the program itself, each size as it is.)

const FILE: &[u8] = include_bytes!("../../../res/app.ico");

/// One of its pictures as it lies in the file, by how many points wide it is.
fn one(wide: u32) -> &'static [u8] {
    let n = |at: usize| u32::from_le_bytes(FILE[at..at + 4].try_into().expect("four")) as usize;
    let many = FILE[4] as usize;
    let at = (0..many).map(|i| 6 + 16 * i).find(|at| FILE[*at] as u32 == wide % 256).expect("a size the file has");
    &FILE[n(at + 12)..][..n(at + 8)]
}
/// The large one, 256 points wide, as a PNG file.
pub fn file() -> &'static [u8] {
    one(256)
}
/// How wide the window's is.
pub const WINDOWS: usize = 64;
/// That one: 0xAARRGGBB a point, from above.
pub fn windows() -> Vec<u32> {
    // (Behind forty bytes of what it is, its rows from below.)
    let rows = one(WINDOWS as u32)[40..].chunks_exact(4 * WINDOWS).take(WINDOWS);
    let mut l: Vec<Vec<u32>> = rows.map(|r| r.chunks_exact(4).map(|p| u32::from_le_bytes(p.try_into().expect("four"))).collect()).collect();
    l.reverse();
    l.concat()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_file_has_both() {
        assert!(super::file().starts_with(b"\x89PNG"));
        let p = super::windows();
        assert_eq!(p.len(), super::WINDOWS * super::WINDOWS);
        // Dark at its upper edge, white in the I's stem, round at its corners.
        assert!(p[32] & 0xff < 60 && p[32 * 64 + 9] == 0xfffa_fafa && p[0] >> 24 < 255, "{:x} {:x} {:x}", p[32], p[32 * 64 + 9], p[0]);
    }
}
