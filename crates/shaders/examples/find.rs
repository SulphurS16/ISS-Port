//! Programs of a pack by what they are made of: find <folder> <vs|ps|cs> <most words> <text>... : those whose listing holds every text.
//! With `-l<n>` in front: each line that holds the first text, and the n lines after it.
#[path = "pack.rs"]
mod pack;
fn main() {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    let lines: Option<usize> = a.first().and_then(|x| x.strip_prefix("-l")).and_then(|n| n.parse().ok());
    if lines.is_some() {
        a.remove(0);
    }
    let most: usize = a[2].parse().expect("how many words at most");
    let mut out = String::new();
    for (name, h, p) in pack::programs(&a[0], None) {
        if !name.starts_with(&a[1]) || p.code.len() > most || p.for_pro() {
            continue;
        }
        let Ok(code) = gcn::decode_program(&p.code) else { continue };
        let l = gcn::listing(&code);
        if a[3..].iter().all(|t| l.contains(t.as_str())) {
            out += &format!("{h:016x} (code {:016x}) {name}: {} words, {} user registers, threads {:?}, slots {}\n", shaders::program::hash(&p.code), p.code.len(), p.user_registers(), p.threads(), p.usage.iter().map(|u| format!("{:x}:{:x}", u.kind, u.slot)).collect::<Vec<_>>().join(" "));
            if let Some(n) = lines {
                let l: Vec<&str> = l.lines().collect();
                for i in (0..l.len()).filter(|i| l[*i].contains(a[3].as_str())) {
                    out += &(l[i..(i + n + 1).min(l.len())].join("\n") + "\n--\n");
                }
            }
        }
    }
    use std::io::Write;
    let _ = std::io::stdout().write_all(out.as_bytes());
}
