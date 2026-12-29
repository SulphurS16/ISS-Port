//! Files that must not be lost, a player's settings above all: read with patience (a virus scanner or a backup may hold one for a moment, and that is not the same as there
//! being none), read however an editor saved them, and written beside and then put in their place, so that a program or a PC that stops in the middle leaves the old one whole.
//!
//! (The owner's Bloodborne port's `crates/files`.)

use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

/// Whether an error says what the system is up to just now, somebody else in the way above all, and not what the file is: trying again may help.
pub fn in_the_way(e: &io::Error) -> bool {
    use io::ErrorKind::*;
    !matches!(e.kind(), NotFound | NotADirectory | IsADirectory | AlreadyExists | InvalidInput | InvalidData | UnexpectedEof | Unsupported | StorageFull | QuotaExceeded | ReadOnlyFilesystem)
}
/// Tries again for so long what somebody else is in the way of. (A virus scanner is through with a small file after some milliseconds.)
pub fn patiently<T>(long: Duration, mut f: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let (since, mut wait) = (Instant::now(), Duration::from_millis(2));
    loop {
        match f() {
            Err(e) if in_the_way(&e) && since.elapsed() < long => std::thread::sleep(wait),
            r => return r,
        }
        wait = (wait * 2).min(Duration::from_millis(30));
    }
}
/// So long for a file of the port's own.
const LONG: Duration = Duration::from_millis(300);

/// What a file holds. None: there is none. An error: there is one, and it can't be read now.
pub fn there(p: &Path) -> io::Result<Option<Vec<u8>>> {
    match patiently(LONG, || std::fs::read(p)) {
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => Ok(None),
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
    let r = patiently(LONG, || {
        let mut f = std::fs::File::create(&beside)?;
        f.write_all(contents)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&beside, p)
    });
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
    fn what_is_refused_for_a_moment_comes_and_what_is_settled_isnt_waited_for() {
        let mut n = 0;
        let r = patiently(Duration::from_secs(5), || {
            n += 1;
            // (Windows' words for a file somebody else has.)
            if n < 4 { Err(io::Error::from(io::ErrorKind::PermissionDenied)) } else { Ok(n) }
        });
        assert_eq!(r.unwrap(), 4);
        for k in [io::ErrorKind::NotFound, io::ErrorKind::StorageFull] {
            let mut n = 0;
            assert!(patiently(Duration::from_secs(5), || -> io::Result<()> { n += 1; Err(k.into()) }).is_err());
            assert_eq!(n, 1);
        }
        if cfg!(windows) {
            assert!([5, 32, 33].into_iter().all(|n| in_the_way(&io::Error::from_raw_os_error(n))) && !in_the_way(&io::Error::from_raw_os_error(112)));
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
