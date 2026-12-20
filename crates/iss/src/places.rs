//! Where the game's paths lie on this PC.

use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

pub struct Places {
    /// The player's copy: the update's files first, then the game's.
    pub game: Vec<PathBuf>,
    /// The add-ons the player has, by the names the game knows them by.
    pub add_ons: Vec<String>,
    /// The port's own folder: saves, settings, logs.
    pub own: PathBuf,
}
static PLACES: OnceLock<Places> = OnceLock::new();
pub fn set(p: Places) {
    let _ = PLACES.set(p);
}
pub fn get() -> &'static Places {
    PLACES.get().expect("set at the start")
}

/// Finds the game and its update in a folder: the folder itself, or `CUSA…` folders in it. The update's comes first.
pub fn find_game(folder: &Path) -> Vec<PathBuf> {
    let has = |p: &Path| p.join("eboot.bin").is_file();
    let mut l: Vec<PathBuf> = std::fs::read_dir(folder).map(|d| d.flatten().map(|e| e.path()).filter(|p| has(p)).collect()).unwrap_or_default();
    if has(folder) {
        l.push(folder.into());
    }
    // ("CUSA00575-patch", "CUSA00575-UPDATE" and the like; a name by itself is the game.)
    let update = |p: &PathBuf| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains('-') || n.to_lowercase().contains("patch") || n.to_lowercase().contains("update"));
    l.sort_by_key(|p| (!update(p), p.clone()));
    l
}

/// Finds the player's add-ons in a folder or up to three below it. They hold no data: one that is there is owned.
pub fn find_add_ons(folder: &Path) -> Vec<String> {
    fn look(folder: &Path, deeper: u32, found: &mut Vec<String>) {
        for p in std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            if name.len() == 16 && name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()) && p.join("sce_sys/param.sfo").is_file() {
                found.push(name.into());
            } else if deeper > 0 && !p.join("eboot.bin").is_file() {
                look(&p, deeper - 1, found);
            }
        }
    }
    let mut l = Vec::new();
    look(folder, 3, &mut l);
    l.sort();
    l.dedup();
    l
}

/// A path of the game's that may be read: the newest there is. None: there is no such file.
pub fn read(name: &str) -> Option<PathBuf> {
    let (root, rest) = split(name)?;
    match root {
        "app0" => get().game.iter().find_map(|g| in_folder(g, rest)),
        "download0" => in_folder(&get().own.join("download"), rest),
        "save" => Some(crate::saves::place(clean(rest).to_str()?)).filter(|p| p.exists()),
        _ => None,
    }
}
/// A path of the game's that may be written.
pub fn write(name: &str) -> Option<PathBuf> {
    let (root, rest) = split(name)?;
    match root {
        "download0" => Some(get().own.join("download").join(clean(rest))),
        "save" => Some(crate::saves::place(clean(rest).to_str()?)),
        _ => None,
    }
}
/// For the C functions, which don't say yet what they want.
pub fn any(name: &str) -> Option<PathBuf> {
    read(name).or_else(|| write(name))
}

/// "/app0/art/x" is "app0" and "art/x".
fn split(name: &str) -> Option<(&str, &str)> {
    name.strip_prefix('/').map(|n| n.split_once('/').unwrap_or((n, "")))
}
/// Without ways up and out.
fn clean(rest: &str) -> PathBuf {
    Path::new(rest).components().filter(|c| matches!(c, Component::Normal(_))).collect()
}
fn in_folder(folder: &Path, rest: &str) -> Option<PathBuf> {
    let p = folder.join(clean(rest));
    if p.exists() {
        return Some(p);
    }
    // Where letters' cases count, the files may be written another way than the game does.
    let mut at = folder.to_path_buf();
    for c in clean(rest).components() {
        let want = c.as_os_str().to_str()?;
        at = std::fs::read_dir(&at).ok()?.flatten().map(|e| e.path()).find(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case(want)))?;
    }
    Some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_updates_files_come_first_and_nothing_leads_outside() {
        let t = std::env::temp_dir().join(format!("iss-places-{}", std::process::id()));
        for f in ["CUSA1/eboot.bin", "CUSA1/art/a.x", "CUSA1/art/b.x", "CUSA1-patch/eboot.bin", "CUSA1-patch/art/A.x"] {
            let p = t.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, f).unwrap();
        }
        let game = find_game(&t);
        assert_eq!(game, [t.join("CUSA1-patch"), t.join("CUSA1")]);
        for f in ["DLC/CUSA1/UNLOCKONE0000000/sce_sys/param.sfo", "DLC/CUSA1/UNLOCKTWO0000000/nothing", "CUSA1/art/UNLOCKTHREE00000/sce_sys/param.sfo"] {
            std::fs::create_dir_all(t.join(f).parent().unwrap()).unwrap();
            std::fs::write(t.join(f), "").unwrap();
        }
        assert_eq!(find_add_ons(&t), ["UNLOCKONE0000000"]);
        set(Places { game, add_ons: Vec::new(), own: t.join("own") });
        let text = |n: &str| read(n).map(|p| std::fs::read_to_string(p).unwrap());
        assert_eq!((text("/app0/art/a.x").as_deref(), text("/app0/art/B.X").as_deref()), (Some("CUSA1-patch/art/A.x"), Some("CUSA1/art/b.x")));
        assert!(read("/app0/../x").is_none() && read("/data/app/x").is_none() && write("/app0/x").is_none());
        assert_eq!(write("/download0/../a/b"), Some(t.join("own/download/a/b")));
        std::fs::remove_dir_all(t).unwrap();
    }
}
