//! The translator's version for kept translations: a hash of its own source and the analysis' (`keep::VERSION`). Lines that are nothing but a comment don't count: players would prepare all shaders
//! again for them.
use std::path::Path;

/// Translators that make the same of the game's programs as an earlier one: their own number, and the one that counts, so that what players have prepared stays good. Only after both have been held
/// against each other over all of the programs (docs/TESTING.md, "The same shaders"). Any later change of the sources has another number again.
/// - 0.1.1 as 0.1.0: of 10,378 programs one is another (code c5b90c1e4af903fd, a table behind its code that was read as zeros), which the game never uses.
const SAME: [(u64, u64); 1] = [(0xbe37_9d0f_00b2_a527, 0x4183_1d15_4afc_143f)];

fn walk(d: &Path, files: &mut Vec<std::path::PathBuf>) {
    let Ok(r) = std::fs::read_dir(d) else { return };
    for e in r.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, files);
        } else if p.extension().is_some_and(|x| x == "rs") {
            files.push(p);
        }
    }
}

fn main() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for d in [here.join("src"), here.join("../gcn/src")] {
        println!("cargo:rerun-if-changed={}", d.display());
        walk(&d, &mut files);
    }
    files.sort();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for f in files {
        let name = f.strip_prefix(here.parent().unwrap()).unwrap_or(&f).to_string_lossy().replace('\\', "/");
        let text = std::fs::read_to_string(&f).unwrap_or_default();
        let code = text.lines().filter(|l| !l.trim_start().starts_with("//")).flat_map(|l| l.bytes().chain([b'\n']));
        for b in name.bytes().chain(code) {
            h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
        }
    }
    let h = SAME.iter().find(|x| x.0 == h).map_or(h, |x| x.1);
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("version.rs");
    std::fs::write(out, format!("0x{h:016x}")).unwrap();
}
