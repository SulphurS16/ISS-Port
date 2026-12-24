//! How many of a pack's programs read formatted elements, and for how many descriptions a draw's formats can be told beforehand: formats <folder>
#[path = "pack.rs"]
mod pack;
use shaders::{Options, Variant};
fn main() {
    let folder = std::env::args().nth(1).expect("a folder of programs");
    for kind in ["vs", "ps"] {
        let (mut all, mut with, mut loads, mut constants, mut most, mut none) = (0, 0, 0, 0, 0, vec![]);
        for (name, h, p) in pack::programs(&folder, None) {
            if !name.starts_with(kind) || p.for_pro() {
                continue;
            }
            all += 1;
            let Ok(code) = gcn::decode_program(&p.code) else { continue };
            let n = code.iter().filter(|i| i.name().starts_with("buffer_load_format")).count();
            if n == 0 {
                continue;
            }
            let Ok(s) = p.translate(&Options::default(), &Variant::default()) else { continue };
            (with, loads, constants, most) = (with + 1, loads + n, constants + s.formats.len(), most.max(s.formats.len()));
            if s.formats.is_empty() {
                none.push(format!("{h:016x} {name}"));
            }
        }
        println!("{kind}: {all} programs, {with} with {loads} such loads; {constants} formats told beforehand, {most} at most in one; {} programs with none: {:?}", none.len(), &none[..none.len().min(6)]);
    }
}
