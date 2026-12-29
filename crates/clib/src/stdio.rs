//! Files by the C functions. The program names them by its own paths; the port says where those lie (`places`).

use crate::{bytes, names, say, string};
use host::for_game;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering::Relaxed};
use std::sync::OnceLock;

/// Where a file of the program's lies; None: there is no such place.
static PLACES: OnceLock<fn(&str) -> Option<PathBuf>> = OnceLock::new();
pub fn places(f: fn(&str) -> Option<PathBuf>) {
    let _ = PLACES.set(f);
}

pub enum Stream {
    /// What the program prints.
    Said,
    File { file: File, read: Vec<u8>, at: usize, end: bool, error: bool, new: bool },
}
/// The program takes the addresses of these two for its streams.
static OUT: [u64; 64] = [0; 64];
static ERROR: [u64; 64] = [0; 64];
pub(crate) fn out() -> *mut Stream {
    (&raw const OUT).cast_mut().cast()
}
fn is_said(s: *const Stream) -> bool {
    s.cast() == &raw const OUT || s.cast() == &raw const ERROR
}

/// Where reading or writing goes on.
fn place(file: &mut File, read: &mut Vec<u8>, at: &mut usize) -> std::io::Result<()> {
    if *at < read.len() {
        // (Read ahead further than the program is.)
        file.seek(SeekFrom::Current(*at as i64 - read.len() as i64))?;
    }
    read.clear();
    *at = 0;
    Ok(())
}
/// How many writes have failed, and the system's word for the last. (Who writes a save by these doesn't look. A new file is on the disk once it is closed, too.)
static FAILED: AtomicU32 = AtomicU32::new(0);
static WHY: AtomicI32 = AtomicI32::new(0);
pub fn failed() -> u32 {
    FAILED.load(Relaxed)
}
pub fn why() -> Option<std::io::Error> {
    Some(WHY.load(Relaxed)).filter(|e| *e != 0).map(std::io::Error::from_raw_os_error)
}
fn not_written(e: std::io::Error) {
    WHY.store(e.raw_os_error().unwrap_or(0), Relaxed);
    FAILED.fetch_add(1, Relaxed);
}
pub(crate) fn write(s: *mut Stream, b: &[u8]) -> usize {
    if is_said(s) {
        say(b);
        return b.len();
    }
    // SAFETY: a stream of ours.
    match unsafe { &mut *s } {
        Stream::Said => say(b),
        Stream::File { file, read, at, error, .. } => {
            if let Err(e) = place(file, read, at).and_then(|_| file.write_all(b)) {
                *error = true;
                not_written(e);
                return 0;
            }
        }
    }
    b.len()
}

const READ_AHEAD: usize = 64 << 10;

// SAFETY, for all of these: streams that `fopen` gave, and the program's own memory.
for_game! {
    fn fopen(name: *const u8, mode: *const u8) -> *mut Stream {
        let (name, mode) = unsafe { (string(name), string(mode)) };
        let Some(path) = PLACES.get().and_then(|p| p(&name)) else { return std::ptr::null_mut() };
        let (m, both) = (mode.as_bytes().first().copied().unwrap_or(b'r'), mode.contains('+'));
        let mut o = OpenOptions::new();
        match m {
            b'r' => o.read(true).write(both),
            b'w' => o.write(true).read(both).create(true).truncate(true),
            _ => o.append(true).read(both).create(true),
        };
        match o.open(path) {
            Ok(file) => Box::into_raw(Box::new(Stream::File { file, read: Vec::new(), at: 0, end: false, error: false, new: m == b'w' })),
            Err(_) => std::ptr::null_mut(),
        }
    }
    fn fclose(s: *mut Stream) -> i32 {
        if !is_said(s) && !s.is_null()
            && let Stream::File { file, new: true, .. } = *unsafe { Box::from_raw(s) }
            && let Err(e) = file.sync_all()
        {
            not_written(e);
            return -1;
        }
        0
    }
    fn fread(to: *mut u8, size: usize, n: usize, s: *mut Stream) -> usize {
        if size * n == 0 || is_said(s) || s.is_null() {
            return 0;
        }
        let Stream::File { file, read, at, end, error, .. } = (unsafe { &mut *s }) else { return 0 };
        let to = unsafe { std::slice::from_raw_parts_mut(to, size * n) };
        let mut got = 0;
        while got < to.len() {
            if *at == read.len() {
                let left = to.len() - got;
                // Large pieces go straight to where they belong.
                if left >= READ_AHEAD {
                    match file.read(&mut to[got..]) {
                        Ok(0) => *end = true,
                        Ok(k) => {
                            got += k;
                            continue;
                        }
                        Err(_) => *error = true,
                    }
                    break;
                }
                read.resize(READ_AHEAD, 0);
                *at = 0;
                let k = file.read(read);
                read.truncate(*k.as_ref().unwrap_or(&0));
                match k {
                    Ok(0) => *end = true,
                    Ok(_) => continue,
                    Err(_) => *error = true,
                }
                break;
            }
            let k = (read.len() - *at).min(to.len() - got);
            to[got..got + k].copy_from_slice(&read[*at..*at + k]);
            (got, *at) = (got + k, *at + k);
        }
        got / size
    }
    fn fwrite(from: *const u8, size: usize, n: usize, s: *mut Stream) -> usize {
        if size * n == 0 {
            return 0;
        }
        write(s, unsafe { std::slice::from_raw_parts(from, size * n) }) / size
    }
    fn fseek(s: *mut Stream, to: i64, from: i32) -> i32 {
        if is_said(s) {
            return -1;
        }
        let Stream::File { file, read, at, end, .. } = (unsafe { &mut *s }) else { return -1 };
        *end = false;
        let to = match from {
            0 => SeekFrom::Start(to as u64),
            1 => SeekFrom::Current(to),
            _ => SeekFrom::End(to),
        };
        if place(file, read, at).and_then(|_| file.seek(to)).is_ok() { 0 } else { -1 }
    }
    fn ftell(s: *mut Stream) -> i64 {
        if is_said(s) {
            return -1;
        }
        let Stream::File { file, read, at, .. } = (unsafe { &mut *s }) else { return -1 };
        file.stream_position().map_or(-1, |p| p as i64 - (read.len() - *at) as i64)
    }
    fn feof(s: *mut Stream) -> i32 {
        (!is_said(s) && matches!(unsafe { &*s }, Stream::File { end: true, .. })) as i32
    }
    fn ferror(s: *mut Stream) -> i32 {
        (!is_said(s) && matches!(unsafe { &*s }, Stream::File { error: true, .. })) as i32
    }
    fn fflush(_s: *mut Stream) -> i32 {
        0
    }
    fn fputc(c: i32, s: *mut Stream) -> i32 {
        write(s, &[c as u8]);
        c & 0xFF
    }
    fn fputs(t: *const u8, s: *mut Stream) -> i32 {
        write(s, unsafe { bytes(t) });
        0
    }
    fn puts(t: *const u8) -> i32 {
        say(&[unsafe { bytes(t) }, b"\n"].concat());
        0
    }
    fn perror(t: *const u8) {
        say(&[unsafe { bytes(t) }, b": error\n"].concat());
    }
}
names! {
    fopen, fclose, fread, fwrite, fseek, ftell, feof, ferror, fflush, fputc, fputs, puts, perror,
    _Stdout = &raw const OUT as usize, _Stderr = &raw const ERROR as usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_written_and_read_back() {
        places(|n| n.strip_prefix("/test/").map(|n| std::env::temp_dir().join(format!("ifl-clib-{}-{n}", std::process::id()))));
        let name = c"/test/a".as_ptr().cast();
        assert!(fopen(c"/elsewhere/a".as_ptr().cast(), c"rb".as_ptr().cast()).is_null() && fopen(name, c"rb".as_ptr().cast()).is_null());
        let b: Vec<u8> = (0..200_000u32).map(|i| (i * 7 >> 3) as u8).collect();
        let f = fopen(name, c"wb".as_ptr().cast());
        assert_eq!((fwrite(b.as_ptr(), 100, 2000, f), ftell(f), fclose(f)), (2000, 200_000, 0));
        let f = fopen(name, c"rb".as_ptr().cast());
        let mut got = vec![0; 200_010];
        assert_eq!((fread(got.as_mut_ptr(), 1, 5, f), ftell(f), feof(f)), (5, 5, 0));
        assert_eq!((fseek(f, 10, 1), ftell(f), fread(got.as_mut_ptr(), 1, 3, f)), (0, 15, 3));
        assert_eq!(got[..3], b[15..18]);
        assert_eq!((fseek(f, -4, 2), fread(got.as_mut_ptr(), 4, 2, f), feof(f)), (0, 1, 1));
        assert_eq!((fseek(f, 0, 0), feof(f), fread(got.as_mut_ptr(), 1, 200_010, f)), (0, 0, 200_000));
        assert!(got[..200_000] == b[..] && feof(f) == 1 && ferror(f) == 0);
        fclose(f);
        std::fs::remove_file(PLACES.get().unwrap()("/test/a").unwrap()).unwrap();
        assert_eq!(write((&raw const ERROR).cast_mut().cast(), b""), 0);
    }
}
