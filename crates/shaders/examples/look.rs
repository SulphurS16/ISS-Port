//! Shows programs as `tools/re/orbs.py` keeps them: look <folder> <hash, of all or of the code as the port's log names it, or text of the package> [--spirv <file>] [--own: the card blends between a triangle's corners itself]
use shaders::{Options, Variant};
#[path = "pack.rs"]
mod pack;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    for (name, h, p) in pack::programs(&a[0], Some(&a[1])) {
        println!("==== {h:016x} (code {:016x}) {name}: {} words, {} constants behind it, {} user registers{}", shaders::program::hash(&p.code), p.code.len(), p.embedded.len(), p.user_registers(), if p.for_pro() { ", for the PS4 Pro" } else { "" });
        println!("registers {:x?}\nthreads {:?}", p.registers, p.threads());
        for u in &p.usage { println!("  slot {u:x?}"); }
        for x in &p.vertex_inputs { println!("  vertex input {x:?}"); }
        for x in &p.pixel_inputs { println!("  input {x:?}"); }
        for x in &p.exports { println!("  export {x:?}"); }
        match p.translate(&Options { blends: a.iter().any(|x| x == "--own"), ..Options::default() }, &Variant::default()) {
            Ok(x) => {
                println!("images {:?}\nwarnings {:?}", x.images, x.warnings);
                if a.get(2).is_some_and(|x| x == "--spirv") {
                    std::fs::write(&a[3], x.spirv.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
                }
            }
            Err(e) => println!("not translated: {e}"),
        }
        println!("{}", gcn::listing(&gcn::decode_program(&p.code).expect("decodes")));
    }
}
