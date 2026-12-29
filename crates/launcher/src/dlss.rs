//! NVIDIA's library for DLSS. It is NVIDIA's software under NVIDIA's licence and no part of the download: the player has the launcher fetch it from NVIDIA's own repository,
//! or puts a copy of their own there. What comes has to be exactly that file.
//!
//! (The owner's Bloodborne port's `crates/launcher/src/dlss.rs`.)

use config::device::Can;
use config::texts::{fill, say};
use sha2::{Digest, Sha256};
use std::path::Path;

pub const FILE: &str = "nvngx_dlss.dll";
/// Where the game looks for the upscalers' libraries: beside the programs, and among the player's things, where this one goes, so that every later version of the port finds it. (Beside the programs until
/// 2026-12-28: a new version unzipped somewhere else had to fetch it again.)
pub const FOLDER: &str = "upscalers";
/// NVIDIA's repository at the release the port was made with: the file, its size and SHA-256, the licence.
const FROM: &str = "https://raw.githubusercontent.com/NVIDIA/DLSS/v310.9.16/lib/Windows_x86_64/rel/nvngx_dlss.dll";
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
    let from = crate::update::here_only("ISS_DLSS_URL").unwrap_or_else(|| FROM.to_string());
    std::fs::create_dir_all(folder).map_err(cant)?;
    let (part, to) = (folder.join(format!("{FILE}.part")), folder.join(FILE));
    crate::update::download(&from, &part, SIZE, &far)?;
    let sum: String = Sha256::digest(std::fs::read(&part).map_err(cant)?).iter().map(|b| format!("{b:02x}")).collect();
    if sum != SUM {
        let _ = std::fs::remove_file(&part);
        return Err(say("The download is damaged. Nothing was changed.").into());
    }
    // (A virus scanner looks at a new library first.)
    files::patiently(std::time::Duration::from_secs(10), || std::fs::rename(&part, &to)).map_err(cant)
}
