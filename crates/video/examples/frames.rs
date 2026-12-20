//! Decodes a plain H.264 stream and prints how many pictures it has and the SHA-256 of all of them, as NV12 one after another:
//! frames <folder of the decoder library> <stream>. `tools/video/compare.sh` holds it against another decoder.

use sha2::{Digest, Sha256};
use video::{Decoder, Took};

/// Where each coded picture begins: at a delimiter where the stream has them, else at what can only come before a new one.
fn pictures(s: &[u8]) -> Vec<usize> {
    let units: Vec<(usize, u8, bool)> = (0..s.len().saturating_sub(4))
        .filter(|&i| s[i..i + 3] == [0, 0, 1])
        .map(|i| (if i > 0 && s[i - 1] == 0 { i - 1 } else { i }, s[i + 3] & 31, s[i + 4] & 0x80 != 0))
        .collect();
    if units.iter().any(|u| u.1 == 9) {
        return units.iter().filter(|u| u.1 == 9).map(|u| u.0).collect();
    }
    let (mut l, mut slices) = (Vec::new(), true);
    for (at, kind, first) in units {
        let slice = (1..=5).contains(&kind);
        if slices && (!slice || first) {
            l.push(at);
            slices = false;
        }
        slices |= slice;
    }
    l
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    video::load(a[1].as_ref()).unwrap();
    let s = std::fs::read(&a[2]).unwrap();
    let mut at = pictures(&s);
    let coded = at.len();
    at.push(s.len());
    let (mut d, mut h, mut n, mut damaged, mut size) = (Decoder::new(4).unwrap(), Sha256::new(), 0, 0, (0, 0));
    let mut out = Vec::new();
    let mut take = |d: &mut Decoder| loop {
        match d.take() {
            Took::Picture(p) => {
                size = (p.width, p.height);
                out.resize(p.width * p.height * 3 / 2, 0);
                assert!(p.write(&mut out, p.width, p.height));
                h.update(&out);
                n += 1;
            }
            Took::Damaged(_) => damaged += 1,
            Took::Nothing | Took::End => break,
        }
    };
    for (i, w) in at.windows(2).enumerate() {
        while !d.feed(&s[w[0]..w[1]], i as i64).unwrap() {
            take(&mut d);
        }
        take(&mut d);
    }
    d.end();
    take(&mut d);
    let sum: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    println!("{n} pictures of {coded} coded, {}x{}, {damaged} damaged, {sum}", size.0, size.1);
}
