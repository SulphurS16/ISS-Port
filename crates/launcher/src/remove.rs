//! Takes the port off the PC: its programs (by the package's own list), its shortcuts, what it made for itself, and at the player's word the saves. The game's files stay, and
//! so does whatever else lies in its folders.
//!
//! (After the owner's Bloodborne and First Light ports, `crates/launcher/src/remove.rs`.)

use config::keeping;
use config::paths::Paths;
use std::path::{Path, PathBuf};

/// What else the game writes, beside what `Paths` lists.
const MORE: [&str; 6] = [config::paths::LOCK, "icon.png", "download", crate::app::NO_CHECK, crate::app::RESHELVE_OUT, config::device::FILE];
/// What goes with the saves.
const WITH_SAVES: [&str; 3] = [keeping::BACKUPS, keeping::IMPORT, "trophies.txt"];

/// Removes it all; `saves`: where the player's saves lie, if they are to go too. Ok: nothing is left but what isn't the port's; else what couldn't go.
pub fn remove(root: &Path, paths: &Paths, saves: Option<&Path>) -> Result<(), String> {
    let mut left = Vec::new();
    crate::shortcuts::remove_all();
    let mut gone = |p: &Path| {
        let r = match std::fs::symlink_metadata(p) {
            Ok(m) if m.is_dir() => std::fs::remove_dir_all(p),
            Ok(_) => std::fs::remove_file(p),
            Err(_) => return,
        };
        // (A program that runs can't be deleted on Windows, only moved: out of the way, to the folder for things that go by themselves.)
        let aside = std::env::temp_dir().join(format!("{}-{}", std::process::id(), p.file_name().unwrap_or_default().to_string_lossy()));
        if r.is_err() && std::fs::rename(p, aside).is_err() {
            left.push(p.file_name().unwrap_or_default().to_string_lossy().into_owned());
        }
    };
    // What it made for itself.
    let of = |names: &[&str]| -> Vec<PathBuf> { [&paths.user, &paths.made].iter().flat_map(|d| names.iter().map(|n| d.join(n))).collect() };
    paths.sets().iter().chain(&paths.makes()).chain(&of(&MORE)).for_each(|p| gone(p));
    if let Some(s) = saves {
        // (Only this game's saves, right in it: the player may have chosen a folder with other things, and First Light's saves have the same names. One that waited beside its place goes there first. Until
        // 2026-12-29 every folder below it with a file of that name went, however deep.)
        let _ = saves::settle_all(s, true, keeping::ours);
        keeping::NAMES.iter().map(|n| (n, s.join(n))).filter(|(n, p)| keeping::ours(n, p)).for_each(|(_, p)| gone(&p));
        of(&WITH_SAVES).iter().for_each(|p| gone(p));
        let _ = std::fs::remove_dir(s);
    }
    // Its programs, and NVIDIA's file for DLSS where the player had it fetched.
    let names = crate::update::installed(root);
    names.iter().for_each(|n| gone(&root.join(n)));
    let (dlss, fetched) = (root.join(crate::dlss::FOLDER), paths.made.join(crate::dlss::FOLDER));
    [dlss.join(crate::dlss::FILE), fetched.join(crate::dlss::FILE), root.join(crate::dlss::FILE), root.join(".update"), root.join(config::paths::PORTABLE)].iter().for_each(|p| gone(p));
    // Folders that are empty now, the deepest first.
    let mut folders: Vec<PathBuf> = names.iter().flat_map(|n| Path::new(n).ancestors().skip(1)).filter(|p| !p.as_os_str().is_empty()).map(|p| root.join(p)).chain([dlss, fetched]).collect();
    folders.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    folders.extend([paths.user.join(keeping::IMPORT), paths.user.clone(), paths.made.clone(), root.to_path_buf()]);
    folders.iter().for_each(|d| drop(std::fs::remove_dir(d)));
    if left.is_empty() { Ok(()) } else { Err(left.join(", ")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_the_players_stays() {
        let d = std::env::temp_dir().join(format!("iss-remove-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (root, user) = (d.join("port"), d.join("port/user"));
        let put = |n: &str, t: &str| {
            std::fs::create_dir_all(d.join(n).parent().unwrap()).unwrap();
            std::fs::write(d.join(n), t).unwrap();
        };
        // SAFETY: this test alone looks at it.
        unsafe { std::env::set_var("ISS_SHORTCUTS", d.join("links")) };
        let list = "iss.exe\nupscalers/a/x.dll\nfiles.txt\n../outside.txt\nuser/saves\n";
        put("port/files.txt", list);
        for n in ["port/iss.exe", "port/upscalers/a/x.dll", "port/upscalers/nvngx_dlss.dll", "port/user/upscalers/nvngx_dlss.dll", "port/portable.txt", "port/user/settings.ini", "port/user/logs/1.log", "port/user/programs/p", "port/user/reshelve.txt", "outside.txt", "port/my notes.txt"] {
            put(n, "x");
        }
        put("port/user/saves/infamousssUser0/dis.dat", "save");
        put("port/user/saves-backups/20261224-000000/infamousssUser0/dis.dat", "save");
        let paths = Paths { how: config::paths::How::Portable, ..Paths::in_one(&user) };
        remove(&root, &paths, None).unwrap();
        let there = |n: &str| d.join(n).exists();
        assert!(!there("port/iss.exe") && !there("port/upscalers") && !there("port/files.txt") && !there("port/user/settings.ini") && !there("port/user/logs") && !there("port/user/programs") && !there("port/user/reshelve.txt"));
        assert!(there("port/user/saves/infamousssUser0/dis.dat") && there("port/user/saves-backups") && there("outside.txt") && there("port/my notes.txt"));
        // The saves too, at the player's word, from wherever they lie; another thing in that folder stays, and an empty folder goes.
        put("elsewhere/infamousssAuto0/dis.dat", "{\0\0\0 a save");
        put("elsewhere/infamousssUser2/about.txt", "half a save");
        let others = ["infamousssUser1/dis.dat", "another game/x", "another game/infamousssUser0/dis.dat", "letters.new2/x", "a copy/dis.dat", "dis.dat"].map(|n| format!("elsewhere/{n}"));
        others.iter().for_each(|n| put(n, "{\0\0\0"));
        // (First Light's.)
        std::fs::write(d.join(&others[0]), [0x8a, 0, 0, 0]).unwrap();
        remove(&root, &paths, Some(&d.join("elsewhere"))).unwrap();
        assert!(!there("elsewhere/infamousssAuto0") && !there("elsewhere/infamousssUser2") && others.iter().all(|n| there(n)) && !there("port/user/saves-backups"));
        remove(&root, &paths, Some(&user.join("saves"))).unwrap();
        assert!(!there("port/user") && there("port/my notes.txt"));
        std::fs::remove_file(root.join("my notes.txt")).unwrap();
        remove(&root, &paths, None).unwrap();
        assert!(!root.exists());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
