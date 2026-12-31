//! NVIDIA's library for DLSS. It is NVIDIA's software under NVIDIA's licence and no part of the download: the player has the launcher fetch it from NVIDIA's own repository,
//! or puts a copy of their own there. What comes has to be exactly that file.
//!
//! (The owner's Bloodborne port's `crates/launcher/src/dlss.rs`.)

use config::device::Can;
use crate::update::By;
use config::texts::{fill, say};
use sha2::{Digest, Sha256};
use std::path::Path;

pub const FILE: &str = "nvngx_dlss.dll";
/// Where the game looks for the upscalers' libraries: beside the programs, and among the player's things, where this one goes, so that every later version of the port finds it. (Beside the programs until
/// 2026-12-28: a new version unzipped somewhere else had to fetch it again.)
pub const FOLDER: &str = "upscalers";
/// Where NVIDIA's repository gives it at the release the port was made with, and what it is asked for as: GitHub's servers for files, and its interface for programs. Some lines reach only one of them, and what comes is
/// checked wherever it comes from. (After the owner's Demon's Souls port, 0.3.1, where a player's download had failed.) Then its size and SHA-256, and the licence.
const PLACES: [(&str, &str); 2] = [
    ("https://raw.githubusercontent.com/NVIDIA/DLSS/v310.9.16/lib/Windows_x86_64/rel/nvngx_dlss.dll", crate::update::FILE),
    ("https://api.github.com/repos/NVIDIA/DLSS/contents/lib/Windows_x86_64/rel/nvngx_dlss.dll?ref=v310.9.16", "application/vnd.github.raw+json"),
];
/// How it is tried, one after the other, each going on where the last one stopped.
const WAYS: [(usize, By); 4] = [(0, By::Curl), (1, By::System), (0, By::System), (1, By::Curl)];
const SIZE: u64 = 58_956_912;
const SUM: &str = "d00b5b0ab29c3ca101b70c3a5ecb3a01b7ef33766a3383a28a18623083e6123e";
pub const LICENCE: &str = "https://github.com/NVIDIA/DLSS/blob/v310.9.16/LICENSE.txt";

/// It is there now: noted among what the card can do, for the launcher the next time.
pub fn noted(made: &Path) -> Can {
    let file = made.join(config::device::FILE);
    let can = Can { dlss: true, dlss_file: false, ..Can::read(&std::fs::read_to_string(&file).unwrap_or_default()) };
    let _ = files::replace(&file, can.text().as_bytes());
    can
}

/// Fetches it into `folder`. `far`: how far it is, 0 to 1.
pub fn fetch(folder: &Path, far: impl Fn(f32)) -> Result<(), String> {
    let cant = |e: std::io::Error| fill("The file can't be saved. {}", &[&e.to_string()]);
    // (A test's own two places, on this PC only.)
    let own = ["ISS_DLSS_URL", "ISS_DLSS_URL_2"].map(crate::update::here_only);
    std::fs::create_dir_all(folder).map_err(cant)?;
    let (part, to) = (folder.join(format!("{FILE}.part")), folder.join(FILE));
    let long = || std::fs::metadata(&part).map_or(0, |m| m.len());
    let right = || long() == SIZE && std::fs::read(&part).is_ok_and(|b| Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect::<String>() == SUM);
    if long() >= SIZE && !right() {
        let _ = std::fs::remove_file(&part);
    }
    let mut wrong = None;
    let mut ways = WAYS.iter().filter(|w| (w.1 == By::Curl || sys::web::THERE) && (own[0].is_none() || own[w.0].is_some()));
    while !right() {
        let Some(&(at, by)) = ways.next() else { return Err(wrong.unwrap_or_else(|| say("The download is damaged. Nothing was changed.").into())) };
        if wrong.is_some() {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        let (url, accept) = PLACES[at];
        let e = match crate::update::download(own[at].as_deref().unwrap_or(url), accept, by, &part, SIZE, &far) {
            Ok(()) if right() => break,
            // (Something else came, a page of the line's owner say: nothing of it is gone on with.)
            Ok(()) => {
                let _ = std::fs::remove_file(&part);
                say("The download is damaged. Nothing was changed.").to_string()
            }
            Err(e) => e,
        };
        // (Told is what was wrong the first time.)
        wrong.get_or_insert(e);
    }
    // (A virus scanner looks at a new library first.)
    files::patiently(std::time::Duration::from_secs(10), || std::fs::rename(&part, &to)).map_err(cant)
}
