//! NVIDIA's file for DLSS, fetched while the game runs, once the player has chosen DLSS and said yes (`pages`). The game itself reaches no network: the launcher's program does it (`iss-launcher
//! --fetch-dlss`), says how far it is, and puts the file among the player's things, where the upscalers are looked for as well.

use crate::say;
use std::io::BufRead;
use std::process::{Command, Stdio};
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq)]
pub enum Stands {
    Not,
    /// In percent.
    Going(u32),
    There,
    Wrong(String),
}
static STANDS: Mutex<Stands> = Mutex::new(Stands::Not);
pub fn stands() -> Stands {
    STANDS.lock().unwrap().clone()
}
/// Fetches it, unless that is under way. Once it is there DLSS is on.
pub fn begin() {
    {
        let mut s = STANDS.lock().unwrap();
        if matches!(*s, Stands::Going(_) | Stands::There) {
            return;
        }
        *s = Stands::Going(0);
    }
    let _ = std::thread::Builder::new().name("fetches DLSS".into()).spawn(|| {
        let end = fetch();
        say!("DLSS: {}", match &end {
            Stands::There => "NVIDIA's file is there".into(),
            e => format!("{e:?}"),
        });
        *STANDS.lock().unwrap() = end.clone();
        if end == Stands::There
            && let Err(e) = crate::settings::set("graphics.upscaling", "dlss")
        {
            say!("DLSS: {e}");
        }
    });
}
fn fetch() -> Stands {
    let beside = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.to_path_buf())).unwrap_or_default();
    let mut c = Command::new(beside.join(format!("iss-launcher{}", std::env::consts::EXE_SUFFIX)));
    c.current_dir(&beside).arg("--fetch-dlss").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    sys::quiet(&mut c);
    let mut c = match c.spawn() {
        Ok(c) => c,
        Err(e) => return Stands::Wrong(e.to_string()),
    };
    let mut said = String::new();
    for l in c.stdout.take().into_iter().flat_map(|o| std::io::BufReader::new(o).lines()).map_while(Result::ok) {
        match l.trim().parse::<u32>() {
            Ok(n) => *STANDS.lock().unwrap() = Stands::Going(n.min(100)),
            Err(_) => said = l.trim().to_string(),
        }
    }
    let _ = c.wait();
    if said == "ready" { Stands::There } else { Stands::Wrong(said) }
}
