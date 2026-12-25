//! Files that must not be lost, a player's settings above all: read with patience (a virus scanner or a backup may hold one for a moment, and that is not the same as there
//! being none), read however an editor saved them, and written beside and then put in their place, so that a program or a PC that stops in the middle leaves the old one whole.
//!
//! (The owner's Bloodborne port's `crates/files`.)

use std::io;
use std::path::Path;
use std::time::Duration;

/// Tries again for a third of a second what somebody else is in the way of.
fn patiently<T>(mut f: impl FnMut() -> io::Result<T>, over: impl Fn(&io::Error) -> bool) -> io::Result<T> {
    let mut tries = 0;
    loop {
        match f() {
            Err(e) if tries < 10 && !over(&e) => std::thread::sleep(Duration::from_millis(30)),
            r => return r,
        }
        tries += 1;
    }
}

/// What a file holds. None: there is none. An error: there is one, and it can't be read now.
pub fn there(p: &Path) -> io::Result<Option<Vec<u8>>> {
    let gone = |e: &io::Error| matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory);
    match patiently(|| std::fs::read(p), gone) {
        Err(e) if gone(&e) => Ok(None),
        r => r.map(Some),
    }
}

/// The text in a file however an editor saved it: UTF-8 with its mark or without, UTF-16 with its mark, else a byte a letter as Western Europe's old pages have them.
pub fn text(b: &[u8]) -> String {
    let wide = |b: &[u8], of: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b.chunks_exact(2).map(|c| of([c[0], c[1]])).collect::<Vec<u16>>());
    match b {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
        _ => String::from_utf8(b.to_vec()).unwrap_or_else(|_| b.iter().map(|c| *c as char).collect()),
    }
}

/// The text of a file that is there.
pub fn read(p: &Path) -> io::Result<Option<String>> {
    Ok(there(p)?.map(|b| text(&b)))
}

/// Puts new contents in a file's place: written beside it and on the disk first, then the one name goes over to them.
pub fn replace(p: &Path, contents: &[u8]) -> io::Result<()> {
    use std::io::Write;
    if let Some(d) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d)?;
    }
    let mut name = p.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_os_string();
    name.push(format!(".{}.new", std::process::id()));
    let beside = p.with_file_name(name);
    let r = patiently(
        || {
            let mut f = std::fs::File::create(&beside)?;
            f.write_all(contents)?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(&beside, p)
        },
        |e| matches!(e.kind(), io::ErrorKind::StorageFull | io::ErrorKind::ReadOnlyFilesystem),
    );
    if r.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_text_is_read_however_it_was_saved() {
        let wide = |mark: [u8; 2], of: fn(u16) -> [u8; 2]| mark.into_iter().chain("a = ü".encode_utf16().flat_map(of)).collect::<Vec<u8>>();
        for b in ["a = ü".as_bytes().to_vec(), "\u{feff}a = ü".as_bytes().to_vec(), wide([0xFF, 0xFE], u16::to_le_bytes), wide([0xFE, 0xFF], u16::to_be_bytes), b"a = \xFC".to_vec()] {
            assert_eq!(text(&b), "a = ü");
        }
    }

    #[test]
    fn a_file_is_replaced_whole_and_none_is_none() {
        let d = std::env::temp_dir().join(format!("files-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let f = d.join("deep").join("settings.ini");
        assert!(there(&f).unwrap().is_none());
        replace(&f, b"one").unwrap();
        replace(&f, b"two, longer").unwrap();
        assert_eq!(read(&f).unwrap().as_deref(), Some("two, longer"));
        // Nothing is left beside it.
        assert_eq!(std::fs::read_dir(f.parent().unwrap()).unwrap().count(), 1);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
