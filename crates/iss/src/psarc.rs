//! Archives of the game's (PSARC 1.4): many files in one, packed in blocks of 64 KB with zlib.

use std::collections::HashMap;
use std::fs::File;
use std::path::Path;

struct Entry {
    first_block: usize,
    size: u64,
    at: u64,
}
pub struct Archive {
    file: File,
    block: usize,
    /// How large each block is in the archive (0: as large as it is unpacked).
    blocks: Vec<u32>,
    entries: Vec<Entry>,
    names: HashMap<String, usize>,
    /// The archive's own file name, for messages.
    path: String,
}

fn bad(e: &str) -> std::io::Error {
    std::io::Error::other(e)
}
/// Names are written with and without a slash in front, and in any case.
fn plain(name: &str) -> String {
    name.trim_start_matches(['/', '\\']).replace('\\', "/").to_lowercase()
}
fn number(b: &[u8]) -> u64 {
    b.iter().fold(0, |v, b| v << 8 | *b as u64)
}
fn read_all(f: &File, to: &mut [u8], at: u64) -> std::io::Result<()> {
    let mut n = 0;
    while n < to.len() {
        match sys::file::read_at(f, &mut to[n..], at + n as u64)? {
            0 => return Err(bad("the archive ends too early")),
            k => n += k,
        }
    }
    Ok(())
}

impl Archive {
    pub fn open(path: &Path) -> std::io::Result<Archive> {
        let file = File::open(path)?;
        let mut h = [0; 32];
        read_all(&file, &mut h, 0)?;
        let n = |from: usize, to: usize| number(&h[from..to]) as usize;
        let (table, each, count, block) = (n(12, 16), n(16, 20), n(20, 24), n(24, 28));
        if &h[..4] != b"PSAR" || &h[8..12] != b"zlib" || each != 30 || block == 0 || count == 0 || 32 + count * each > table || table > 1 << 28 {
            return Err(bad("not an archive of the kind the game has"));
        }
        let mut t = vec![0; table - 32];
        read_all(&file, &mut t, 32)?;
        let entries: Vec<Entry> = t[..count * each].chunks_exact(each).map(|e| Entry { first_block: number(&e[16..20]) as usize, size: number(&e[20..25]), at: number(&e[25..30]) }).collect();
        // (As many bytes for each block's size as the size of a block takes.)
        let w = match block {
            0..=0x1_0000 => 2,
            0x1_0001..=0x100_0000 => 3,
            _ => 4,
        };
        let blocks = t[count * each..].chunks_exact(w).map(|b| number(b) as u32).collect();
        let mut a = Archive { file, block, blocks, entries, names: HashMap::new(), path: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() };
        // The first file is the list of the others' names.
        let mut list = vec![0; a.entries[0].size as usize];
        let k = a.read(0, &mut list, 0)?;
        let list = String::from_utf8_lossy(&list[..k]).into_owned();
        a.names = list.split('\n').enumerate().map(|(i, n)| (plain(n.trim_end_matches(['\r', '\0'])), i + 1)).filter(|(_, i)| *i < count).collect();
        Ok(a)
    }
    pub fn len(&self) -> usize {
        self.names.len()
    }
    pub fn find(&self, name: &str) -> Option<usize> {
        self.names.get(&plain(name)).copied()
    }
    pub fn size(&self, i: usize) -> u64 {
        self.entries[i].size
    }
    /// As much as there is from a place in the file on.
    pub fn read(&self, i: usize, to: &mut [u8], from: u64) -> std::io::Result<usize> {
        let e = &self.entries[i];
        let want = (to.len() as u64).min(e.size.saturating_sub(from)) as usize;
        if want == 0 {
            return Ok(0);
        }
        let (first, last) = ((from / self.block as u64) as usize, ((from + want as u64 - 1) / self.block as u64) as usize);
        let unpacked = |b: usize| (e.size - b as u64 * self.block as u64).min(self.block as u64) as usize;
        let packed = |b: usize| -> std::io::Result<usize> {
            let n = *self.blocks.get(e.first_block + b).ok_or_else(|| bad("the archive's table is too short"))? as usize;
            Ok(if n == 0 { unpacked(b) } else { n })
        };
        // All blocks in one go: they lie behind one another.
        let mut at = e.at;
        for b in 0..first {
            at += packed(b)? as u64;
        }
        let sizes = (first..=last).map(packed).collect::<std::io::Result<Vec<_>>>()?;
        let mut raw = vec![0; sizes.iter().sum()];
        read_all(&self.file, &mut raw, at)?;
        let (mut p, mut whole) = (0, Vec::new());
        for (k, n) in sizes.iter().enumerate() {
            let b = first + k;
            let (data, full) = (&raw[p..p + n], unpacked(b));
            p += n;
            // Where this block lies in what is wanted.
            let start = b as u64 * self.block as u64;
            let (skip, put) = ((from.max(start) - start) as usize, (start.max(from) - from) as usize);
            let take = (full - skip).min(want - put);
            let said = |err: std::io::Error| {
                let name = self.names.iter().find(|x| *x.1 == i).map_or("?", |x| x.0.as_str());
                bad(&format!("{err}: {} in {}, block {b} of {}, {n} bytes for {full}, beginning {:02x?}", name, self.path, e.size.div_ceil(self.block as u64), &data[..data.len().min(8)]))
            };
            // (A block is kept packed only where that makes it smaller: one as large as what it holds is stored as it is, whatever its
            // first bytes look like.)
            if *n == full {
                to[put..put + take].copy_from_slice(&data[skip..skip + take]);
            } else if skip == 0 && take == full {
                unpack(data, &mut to[put..put + take]).map_err(said)?;
            } else {
                whole.resize(full, 0);
                unpack(data, &mut whole[..full]).map_err(said)?;
                to[put..put + take].copy_from_slice(&whole[skip..skip + take]);
            }
        }
        Ok(want)
    }
}
fn unpack(data: &[u8], to: &mut [u8]) -> std::io::Result<()> {
    match miniz_oxide::inflate::decompress_slice_iter_to_slice(to, std::iter::once(data), true, true) {
        Ok(n) if n == to.len() => Ok(()),
        _ => Err(bad("a block of the archive is damaged")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An archive made as the game's are: the names first, some blocks packed, some as they are.
    #[test]
    fn files_come_out_as_they_went_in() {
        const BLOCK: usize = 0x1_0000;
        let mut seed = 1u32;
        let noise: Vec<u8> = (0..200_000).map(|_| { seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345); (seed >> 16) as u8 }).collect();
        let even: Vec<u8> = (0..150_000u32).map(|i| (i / 300) as u8).collect();
        let files = [b"Voice/A.wem\nmusic/b.bin".to_vec(), noise.clone(), even.clone()];
        let (mut entries, mut sizes, mut data) = (Vec::new(), Vec::new(), Vec::<u8>::new());
        let table = 32 + 30 * files.len() + 2 * files.iter().map(|f| f.len().div_ceil(BLOCK)).sum::<usize>();
        for f in &files {
            entries.extend([0; 16]);
            entries.extend((sizes.len() as u32).to_be_bytes());
            entries.extend(&(f.len() as u64).to_be_bytes()[3..]);
            entries.extend(&((table + data.len()) as u64).to_be_bytes()[3..]);
            for b in f.chunks(BLOCK) {
                let z = miniz_oxide::deflate::compress_to_vec_zlib(b, 6);
                let d = if z.len() < b.len() { &z[..] } else { b };
                sizes.push(if d.len() == BLOCK { 0u16 } else { d.len() as u16 });
                data.extend(d);
            }
        }
        let mut a = b"PSAR\0\x01\0\x04zlib".to_vec();
        a.extend([table as u32, 30, files.len() as u32, BLOCK as u32, 0].iter().flat_map(|v| v.to_be_bytes()));
        a.extend(entries);
        a.extend(sizes.iter().flat_map(|s| s.to_be_bytes()));
        a.extend(data);
        let p = std::env::temp_dir().join(format!("iss-psarc-{}", std::process::id()));
        std::fs::write(&p, a).unwrap();
        let a = Archive::open(&p).unwrap();
        assert_eq!((a.len(), a.find("/voice/a.WEM"), a.find("music\\b.bin"), a.find("c")), (2, Some(1), Some(2), None));
        for (i, f) in [(1, &noise), (2, &even)] {
            assert_eq!(a.size(i), f.len() as u64);
            for (from, n) in [(0, f.len()), (0, 10), (65_530, 12), (65_536, 65_536), (70_000, 100_000), (f.len() - 5, 99), (f.len(), 4)] {
                let mut b = vec![0; n];
                let k = a.read(i, &mut b, from as u64).unwrap();
                assert!(k == n.min(f.len() - from) && b[..k] == f[from..from + k], "{i} {from} {n}");
            }
        }
        drop(a);
        std::fs::remove_file(p).unwrap();
    }

    /// Every file of every archive of the player's copy (`ISS_GAME`), read whole: `cargo test -p iss --release -- --ignored every_archive`.
    #[test]
    #[ignore]
    fn every_archive_reads_whole() {
        let game = std::env::var("ISS_GAME").expect("ISS_GAME names the player's copy");
        let mut stack = vec![std::path::PathBuf::from(game)];
        let (mut files, mut bad_ones) = (0, Vec::new());
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "psarc") {
                    let a = Archive::open(&p).unwrap();
                    for i in 1..a.entries.len() {
                        let mut v = vec![0; a.size(i) as usize];
                        files += 1;
                        if let Err(e) = a.read(i, &mut v, 0) {
                            bad_ones.push(e.to_string());
                        }
                    }
                }
            }
        }
        println!("{files} files read, {} not", bad_ones.len());
        bad_ones.iter().take(20).for_each(|e| println!("{e}"));
        assert!(bad_ones.is_empty());
    }
}
