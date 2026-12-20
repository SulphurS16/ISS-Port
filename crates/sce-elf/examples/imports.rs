//! What a program asks of the system: `imports <eboot.bin> [<list of names>]`. One to a line: function or data, size, name.
use sce_elf::{Module, nid};
use std::collections::HashMap;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let m = Module::parse(std::fs::read(&a[1]).expect("the program")).expect("a program");
    let d = m.dynamic().expect("its tables");
    let names = a.get(2).map(|f| std::fs::read_to_string(f).expect("the names")).unwrap_or_default();
    let names: HashMap<String, &str> = names.lines().map(str::trim).filter(|l| !l.is_empty()).map(|n| (nid::nid_for_name(n), n)).collect();
    for s in d.symbols.iter().filter(|s| !s.is_defined() && !s.name.is_empty()) {
        let (n, lib) = nid::split_symbol(&s.name).map_or((s.name.as_str(), "?"), |p| (p.0, d.import_lib_by_id(p.1).map_or("?", |l| l.name.as_str())));
        let kind = match s.sym_type() {
            sce_elf::STT_OBJECT => "data",
            sce_elf::STT_FUNC => "function",
            sce_elf::STT_TLS => "thread data",
            _ => "other",
        };
        println!("{kind} {} {n} {lib} {}", s.size, names.get(n).unwrap_or(&"?"));
    }
}
