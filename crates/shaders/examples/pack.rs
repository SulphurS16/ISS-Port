//! Programs as `tools/re/orbs.py` keeps them: programs.txt names them, programs.bin holds header and code of each.
use shaders::{Program, Stage};

pub fn programs(folder: &str, only: Option<&str>) -> Vec<(String, u64, Program)> {
    let bin = std::fs::read(format!("{folder}/programs.bin")).expect("programs.bin");
    let text = std::fs::read_to_string(format!("{folder}/programs.txt")).expect("programs.txt");
    let mut out = Vec::new();
    for l in text.lines() {
        let w: Vec<&str> = l.split(' ').collect();
        let n = |i: usize| w[i].parse::<usize>().unwrap();
        let stage = match w[1] {
            "vs" => Stage::Vertex,
            "ps" => Stage::Pixel,
            _ => Stage::Compute,
        };
        let name = format!("{} {}", w[1], w[7]);
        let (at, head, code) = (n(2), n(3), n(4));
        match Program::new(stage, &bin[at..at + head], &bin[at + head..at + head + code]) {
            Ok(p) => {
                let p = p.with_fetch(&[]).unwrap();
                // (The port names programs by the hash of their code alone.)
                if only.is_none_or(|o| name.contains(o) || w[0] == o || format!("{:016x}", shaders::program::hash(&p.code)) == o) {
                    out.push((name, u64::from_str_radix(w[0], 16).unwrap(), p));
                }
            }
            Err(e) => println!("{} {name}: {e}", w[0]),
        }
    }
    out
}
#[allow(dead_code)]
fn main() {}
