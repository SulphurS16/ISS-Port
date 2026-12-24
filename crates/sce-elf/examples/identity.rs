//! Which program a file holds (`Module::identity`): cargo run -p sce-elf --example identity -- <eboot.bin>
fn main() {
    let f = std::env::args().nth(1).expect("which file?");
    let m = sce_elf::Module::parse(std::fs::read(f).expect("it can't be read")).unwrap_or_else(|e| panic!("{}", e.0));
    println!("{}", m.identity().expect("a part of it is missing"));
}
