//! The player's saves as this game has them: where they lie, what each is called, and taking one over that comes from a PS4 or an emulator. (Copies of all of them
//! and bringing those back are the same for every game: `crates/saves`.)

use crate::NAME;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The file each of the game's saves is made of, and the number one begins with, that of its form: the game reads these nine (0x1dd240) and writes the last. (A sealed one of the console's begins with anything.
/// Until 2026-12-29 First Light's number stood here, 0x8a, and every save of this game was refused.)
pub const FILE: &str = "dis.dat";
const FORMS: std::ops::RangeInclusive<u32> = 0x73..=0x7b;
/// Those First Light reads. It is the same engine one game later, and its saves have the same names.
const FIRST_LIGHTS: std::ops::RangeInclusive<u32> = 0x7c..=0x8a;
/// What the game calls its saves, by the numbers it has for them: two it makes itself at checkpoints, the player's ten, two for its options.
pub const NAMES: [&str; 14] = [
    "infamousssAuto0", "infamousssAuto1", "infamousssUser0", "infamousssUser1", "infamousssUser2", "infamousssUser3", "infamousssUser4", "infamousssUser5", "infamousssUser6", "infamousssUser7", "infamousssUser8",
    "infamousssUser9", "infamousssDpref0", "infamousssDpref1",
];
/// The folders beside the saves' own: copies of them, and where the player puts saves from elsewhere.
pub const BACKUPS: &str = "saves-backups";
pub const IMPORT: &str = "saves-import";

/// Whether a folder of this name, whose files lie there, is a save of this game's. Nothing else in the folder the player chose is looked at, copied or removed (`saves::Ours`).
pub fn ours(name: &str, at: &Path) -> bool {
    NAMES.contains(&name) && !form(at).is_some_and(|f| FIRST_LIGHTS.contains(&f))
}
/// Whether there are any in it.
pub fn has(at: &Path) -> bool {
    !saves::names(at, FILE, ours).is_empty()
}
/// Where the saves go when the player points at a folder: into one of their own in it, so that they never lie among other things, nor where First Light may come to put its own. Unless it is theirs already, by its
/// name or by what is in it.
pub fn place(picked: &Path) -> PathBuf {
    let name = |p: &Path| p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
    // (One of the saves instead of the folder they are in.)
    let picked = picked.parent().filter(|_| ours(&name(picked), picked)).unwrap_or(picked);
    let own = picked.join(NAME);
    if !own.is_dir() && (name(picked) == NAME || has(picked)) { picked.into() } else { own }
}
/// Where the saves lie: in the player's folder, or in the one they chose (a whole path).
pub fn folder(user: &Path, chosen: &str) -> PathBuf {
    Some(PathBuf::from(chosen.trim())).filter(|p| p.is_absolute()).unwrap_or_else(|| user.join("saves"))
}
/// Where the system has its players' saves, if it has such a place.
pub fn systems() -> Option<PathBuf> {
    let var = |n: &str| std::env::var_os(n).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        Some(var("USERPROFILE")?.join("Saved Games").join(NAME))
    } else if cfg!(target_os = "macos") {
        Some(var("HOME")?.join("Library/Application Support").join(NAME))
    } else {
        Some(var("XDG_DATA_HOME").or_else(|| Some(var("HOME")?.join(".local/share")))?.join(NAME))
    }
}

/// One save, as the player knows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Save {
    pub at: PathBuf,
    /// What the game called it, and what it said about it.
    pub label: String,
    pub more: Vec<String>,
    pub time: Option<SystemTime>,
    /// Written by the game itself at a checkpoint.
    pub by_itself: bool,
}
/// What the game called a save: the lines of its `about.txt`, or what the console's record says.
pub fn called(save: &Path) -> Vec<String> {
    if let Ok(t) = std::fs::read_to_string(save.join("about.txt")) {
        return t.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect();
    }
    let sfo = ["sce_sys/param.sfo", "param.sfo", "../param.sfo"].iter().find_map(|f| std::fs::read(save.join(f)).ok()).unwrap_or_default();
    let about = saves::about(&sfo);
    ["SUBTITLE", "DETAIL"].iter().filter_map(|k| about.iter().find(|a| a.0 == *k)).map(|a| a.1.trim().to_string()).filter(|t| !t.is_empty()).collect()
}
pub fn describe(save: &Path) -> Save {
    let name = save.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut l = called(save).into_iter();
    let label = l.next().unwrap_or_else(|| name.clone());
    let time = std::fs::metadata(save.join(FILE)).and_then(|m| m.modified()).ok();
    Save { at: save.into(), label, more: l.collect(), time, by_itself: name.contains("Auto") }
}
/// The number a save begins with.
fn form(save: &Path) -> Option<u32> {
    use std::io::Read;
    let mut b = [0u8; 4];
    std::fs::File::open(save.join(FILE)).and_then(|mut f| f.read_exact(&mut b)).ok().map(|()| u32::from_le_bytes(b))
}
/// Whether a folder holds a save of this game that isn't sealed.
pub fn open(save: &Path) -> bool {
    form(save).is_some_and(|f| FORMS.contains(&f))
}
/// A save from elsewhere goes to the first place of the player's own that is free; none is written over. What is wrong is said in English (`texts::say`).
pub fn taken(from: &Path, to: &Path) -> Result<(), String> {
    if !open(from) {
        return Err("It is still encrypted or from another game.".into());
    }
    let data = std::fs::read(from.join(FILE)).map_err(|e| e.to_string())?;
    // (Ten places are the player's.)
    let free = NAMES[2..12].iter().map(|n| to.join(n)).find(|p| !saves::is_there(p, FILE)).ok_or("All ten save slots are full.")?;
    let mut about = called(from);
    if about.is_empty() {
        about.push(from.file_name().unwrap_or_default().to_string_lossy().into_owned());
    }
    // (Whole before it is there, as the game's own are.)
    let write = || {
        let new = saves::beside(&free)?;
        std::fs::write(new.join("about.txt"), about.join("\n") + "\n")?;
        let mut f = std::fs::File::create(new.join(FILE))?;
        f.write_all(&data)?;
        // (It is as old as it was: "Continue" goes by that.)
        if let Ok(t) = std::fs::metadata(from.join(FILE)).and_then(|m| m.modified()) {
            let _ = f.set_modified(t);
        }
        drop(f);
        saves::put(&new, &free, false).map(|_| ())
    };
    write().map_err(|e: std::io::Error| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_save_from_elsewhere_gets_a_place_of_its_own() {
        let t = std::env::temp_dir().join(format!("iss-taken-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let (from, to) = (t.join("import/CUSA00004/infamousssAuto0"), t.join("saves"));
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join(FILE), [0x7b, 0, 0, 0, 7]).unwrap();
        std::fs::create_dir_all(to.join("infamousssUser0")).unwrap();
        std::fs::write(to.join("infamousssUser0").join(FILE), "the player's").unwrap();
        assert_eq!(taken(&from, &to), Ok(()));
        assert_eq!(std::fs::read(to.join("infamousssUser1").join(FILE)).unwrap(), [0x7b, 0, 0, 0, 7]);
        assert_eq!(called(&to.join("infamousssUser1")), ["infamousssAuto0"]);
        assert_eq!(std::fs::read(to.join("infamousssUser0").join(FILE)).unwrap(), b"the player's");
        let d = describe(&from);
        assert_eq!((d.label.as_str(), d.by_itself), ("infamousssAuto0", true));
        // The oldest the game still reads is; a sealed one, an older one and First Light's aren't.
        for (begins, is) in [([0x73, 0, 0, 0], true), (*b"seal", false), ([0x72, 0, 0, 0], false), ([0x8a, 0, 0, 0], false)] {
            std::fs::write(from.join(FILE), begins).unwrap();
            assert_eq!(open(&from), is);
        }
        assert!(taken(&from, &to).is_err() && !to.join("infamousssUser2").exists());
        std::fs::remove_dir_all(&t).unwrap();
    }
    #[test]
    fn only_this_games_saves_are_its_own() {
        let t = std::env::temp_dir().join(format!("iss-place-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let put = |at: &str, begins: [u8; 4]| {
            std::fs::create_dir_all(t.join(at)).unwrap();
            std::fs::write(t.join(at).join(FILE), begins).unwrap();
        };
        let is = |at: &str| ours(at.rsplit('/').next().unwrap(), &t.join(at));
        put("mine/infamousssUser3", [0x7b, 0, 0, 0]);
        put("theirs/infamousssUser3", [0x8a, 0, 0, 0]);
        put("theirs/another game", [0x7b, 0, 0, 0]);
        put("damaged/infamousssAuto1", [0; 4]);
        for (at, right) in [("mine/infamousssUser3", true), ("theirs/infamousssUser3", false), ("theirs/another game", false), ("damaged/infamousssAuto1", true), ("mine/infamousssUser10", false), ("mine/infamousss", false), ("mine/infamousssUser3.new1", false)] {
            assert_eq!(is(at), right, "{at}");
        }
        // A folder with other things, First Light's saves among them, or with nothing gets one for them; one with this game's saves, and one of that name, is taken as it is.
        std::fs::create_dir_all(t.join("documents/letters")).unwrap();
        std::fs::create_dir_all(t.join("empty")).unwrap();
        for at in ["documents", "empty", "theirs", "nowhere"] {
            assert_eq!(place(&t.join(at)), t.join(at).join(NAME));
        }
        assert_eq!([place(&t.join("mine")), place(&t.join("mine/infamousssUser3")), place(&t.join("damaged"))], [t.join("mine"), t.join("mine"), t.join("damaged")]);
        let own = t.join("documents").join(NAME);
        std::fs::create_dir_all(own.join("a folder")).unwrap();
        assert_eq!([place(&own), place(&t.join("documents"))], [own.clone(), own]);
        // Once they have one of their own there, a save somebody puts beside it changes nothing.
        std::fs::create_dir_all(t.join("mine").join(NAME)).unwrap();
        assert_eq!(place(&t.join("mine")), t.join("mine").join(NAME));
        std::fs::remove_dir_all(&t).unwrap();
    }
}
