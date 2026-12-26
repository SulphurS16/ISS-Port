//! Whether another program is the same wherever something of the port's goes into it. A list has each function the port replaces or changes a piece of (and no others): where it begins, how long it
//! is, a sum of its bytes. Where all of these lie unchanged, every distance in them the same, what ours were written for is there; where one doesn't, nothing is changed at all and the game
//! isn't started: a program that was built a little differently would be changed in the wrong places.
//!
//! A line of the list: `<offset> <length> <sum>`, all in hex. The port's tests see to it that none is missing, and make it (`crates/iss/src/main.rs`).

struct Place {
    at: usize,
    len: usize,
    sum: u64,
}
fn read(list: &str) -> Vec<Place> {
    let one = |l: &str| {
        let mut w = l.split_whitespace().map(|w| u64::from_str_radix(w, 16).ok());
        Some(Place { at: w.next()?? as usize, len: w.next()?? as usize, sum: w.next()?? })
    };
    let mut l: Vec<Place> = list.lines().filter_map(one).collect();
    l.sort_by_key(|p| p.at);
    l
}
/// FNV-1a over 64 bits.
fn sum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3))
}
fn of(l: &[Place], at: u32) -> Option<&Place> {
    let at = at as usize;
    l[..l.partition_point(|p| p.at <= at)].last().filter(|p| at < p.at + p.len)
}
/// Those of `taken` (where, what it is called) that lie in no function of the list.
pub fn missing<'a>(list: &str, taken: &[(u32, &'a str)]) -> Vec<(u32, &'a str)> {
    let l = read(list);
    taken.iter().filter(|t| of(&l, t.0).is_none()).copied().collect()
}
/// Those of `taken` whose function isn't the known one in this program.
pub fn others<'a>(list: &str, image: &[u8], taken: &[(u32, &'a str)]) -> Vec<(u32, &'a str)> {
    let l = read(list);
    let same = |p: &Place| image.get(p.at..p.at + p.len).is_some_and(|b| sum(b) == p.sum);
    taken.iter().filter(|t| !of(&l, t.0).is_some_and(same)).copied().collect()
}
/// Makes the list out of the known program's file and the list of all its functions (`kin`).
#[cfg(target_arch = "x86_64")]
pub fn make(file: Vec<u8>, functions: &[u8], taken: &[(u32, &str)]) -> Result<String, String> {
    let m = sce_elf::Module::parse(file).map_err(|e| e.0)?;
    let mut image = vec![0; m.image_span(sys::memory::PAGE as u64) as usize];
    for (i, p) in m.phdrs.iter().enumerate().filter(|(_, p)| matches!(p.p_type, sce_elf::PT_LOAD | sce_elf::PT_SCE_RELRO)) {
        let d = m.segment_data(i).ok_or("a part of it is missing")?;
        image[p.p_vaddr as usize..p.p_vaddr as usize + d.len()].copy_from_slice(d);
    }
    let all = crate::kin::Kin(functions).functions();
    let mut l = std::collections::BTreeSet::new();
    for (at, name) in taken {
        let f = all[..all.partition_point(|f| f.0 <= *at)].last().filter(|f| *at < f.0 + f.1).ok_or(format!("{name} ({at:#x}) lies in no function"))?;
        l.insert(*f);
    }
    Ok(l.into_iter().map(|(at, len)| format!("{at:x} {len:x} {:016x}\n", sum(&image[at as usize..(at + len) as usize]))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_changed_function_is_noticed() {
        let mut image: Vec<u8> = (0..=255).collect();
        let list = format!("40 20 {:016x}\n10 8 {:016x}\n", sum(&image[0x40..0x60]), sum(&image[0x10..0x18]));
        let taken = [(0x10, "a"), (0x5f, "b"), (0x40, "c")];
        assert!(others(&list, &image, &taken).is_empty() && missing(&list, &taken).is_empty());
        // In none of them, right in front of one, right behind one.
        assert_eq!(missing(&list, &[(0, "x"), (0xf, "y"), (0x18, "z"), (0x17, "a")]), [(0, "x"), (0xf, "y"), (0x18, "z")]);
        image[0x50] ^= 1;
        assert_eq!(others(&list, &image, &taken), [(0x5f, "b"), (0x40, "c")]);
        // A program that ends before it.
        assert_eq!(others(&list, &image[..0x14], &taken).len(), 3);
    }
}
