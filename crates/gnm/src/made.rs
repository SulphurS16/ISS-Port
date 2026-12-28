//! What earlier runs made of the game's programs, so that a start translates none of them again: what each one's translation says of it
//! (`shaders::Shader::said`), and the names the driver's finished forms are kept by (`gpu::BINARIES`).
//!
//! One file, only ever added to: "GNMMADE1", the mark (which translator, for what device: another one's are begun anew), then records: a kind (1 what is
//! said, 2 a name), the key (64 bits), how long, the bytes. A last record cut short by a crash is written over. (After the owner's Demon's Souls port, where the same
//! took a start from 6.3 to 0.8 s.)

use parking_lot::Mutex;
use std::collections::HashMap;
use std::io::{Seek, SeekFrom, Write};

const MAGIC: &[u8; 8] = b"GNMMADE1";
const SAID: u8 = 1;
const NAME: u8 = 2;

#[derive(Default)]
struct Known {
    all: HashMap<(u8, u64), Box<[u8]>>,
    file: Option<std::fs::File>,
}
#[derive(Default)]
pub struct Made(Mutex<Known>);

impl Made {
    /// What the file knows, if it is this translator's; what is made from here on goes into it, if this program `writes` it (no two may).
    pub fn open(&self, path: &std::path::Path, mark: u64, writes: bool) {
        let head = [&MAGIC[..], &mark.to_le_bytes()].concat();
        let whole = match gpu::read_there(path) {
            Ok(w) => w.unwrap_or_default(),
            // (It stays as it is: begun anew, all of it would have to be made again.)
            Err(e) => {
                gpu::say(1, &format!("what is known of the game's programs from earlier runs can't be read now ({e}): it is worked out anew this time, and the file stays"));
                *self.0.lock() = Known::default();
                return;
            }
        };
        let mut k = Known::default();
        let mut good = 0;
        if let Some(mut b) = whole.strip_prefix(&head[..]) {
            good = head.len();
            while let Some((what, key, d, rest)) = record(b) {
                k.all.insert((what, key), d.into());
                good = whole.len() - rest.len();
                b = rest;
            }
        }
        if !writes {
            *self.0.lock() = k;
            return;
        }
        let opened = std::fs::OpenOptions::new().create(true).truncate(good == 0).write(true).open(path).and_then(|mut f| {
            if good == 0 {
                f.write_all(&head)?;
            } else {
                f.set_len(good as u64)?;
                f.seek(SeekFrom::End(0))?;
            }
            Ok(f)
        });
        match opened {
            Ok(f) => k.file = Some(f),
            Err(e) => gpu::say(1, &format!("what is made of the game's programs can't be kept: {e}")),
        }
        *self.0.lock() = k;
    }
    fn get(&self, what: u8, key: u64) -> Option<Box<[u8]>> {
        self.0.lock().all.get(&(what, key)).cloned()
    }
    fn put(&self, what: u8, key: u64, d: &[u8]) {
        let mut k = self.0.lock();
        let k = &mut *k;
        let Some(f) = k.file.as_mut() else { return };
        if k.all.get(&(what, key)).is_some_and(|x| **x == *d) {
            return;
        }
        let r = [&[what][..], &key.to_le_bytes(), &(d.len() as u32).to_le_bytes(), d].concat();
        match f.write_all(&r) {
            Ok(()) => _ = k.all.insert((what, key), d.into()),
            // (Behind a record cut short nothing would be found again: that is where it ends.)
            Err(e) => {
                k.file = None;
                gpu::say(1, &format!("what is made of the game's programs isn't kept any more: {e}"));
            }
        }
    }
    /// What a program's translation says of it, by its key.
    pub fn said(&self, program: u64) -> Option<shaders::Shader> {
        shaders::Shader::from_said(&self.get(SAID, program)?)
    }
    pub fn put_said(&self, program: u64, s: &shaders::Shader) {
        if self.is_open() {
            self.put(SAID, program, &s.said());
        }
    }
    pub fn has_said(&self, program: u64) -> bool {
        self.0.lock().all.contains_key(&(SAID, program))
    }
    /// What the driver's finished form is kept by, by the form's key.
    pub fn name(&self, form: u64) -> Option<Box<[u8]>> {
        self.get(NAME, form)
    }
    pub fn put_name(&self, form: u64, name: Option<&[u8]>) {
        if let Some(n) = name {
            self.put(NAME, form, n);
        }
    }
    /// Whether what is made now goes into it.
    pub fn keeps(&self) -> bool {
        self.is_open()
    }
    fn is_open(&self) -> bool {
        self.0.lock().file.is_some()
    }
    /// How many programs it knows, and finished forms.
    pub fn count(&self) -> (usize, usize) {
        let k = self.0.lock();
        let n = |w: u8| k.all.keys().filter(|x| x.0 == w).count();
        (n(SAID), n(NAME))
    }
}
/// The first record, and what stands behind it.
fn record(b: &[u8]) -> Option<(u8, u64, &[u8], &[u8])> {
    let what = *b.first()?;
    let key = u64::from_le_bytes(b.get(1..9)?.try_into().ok()?);
    let n = u32::from_le_bytes(b.get(9..13)?.try_into().ok()?) as usize;
    let d = b.get(13..13usize.checked_add(n)?)?;
    Some((what, key, d, &b[13 + n..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_made_comes_back() {
        let path = std::env::temp_dir().join(format!("gnm-made-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let open = |mark| {
            let m = Made::default();
            m.open(&path, mark, true);
            m
        };
        let m = open(1);
        m.put_name(5, Some(b"a name"));
        m.put_name(6, None);
        m.put_name(5, Some(b"another"));
        m.put_name(7, Some(b"the last"));
        let size = std::fs::metadata(&path).unwrap().len();
        m.put_name(7, Some(b"the last"));
        assert_eq!(std::fs::metadata(&path).unwrap().len(), size, "nothing new, nothing written");
        drop(m);
        // Cut short in the last record: the others are there, and what comes next is too.
        std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(size - 3).unwrap();
        let m = open(1);
        assert_eq!((m.name(5).as_deref(), m.name(6), m.name(7), m.count()), (Some(&b"another"[..]), None, None, (0, 1)));
        m.put_name(7, Some(b"again"));
        drop(m);
        assert_eq!(open(1).name(7).as_deref(), Some(&b"again"[..]));
        // Only read: known, and not added to.
        let m = Made::default();
        m.open(&path, 1, false);
        m.put_name(9, Some(b"new"));
        assert_eq!((m.count(), open(1).name(9)), ((0, 2), None));
        // One that is there and can't be read (here: a folder in its place) isn't begun anew; once it can, all of it is there.
        let away = path.with_extension("away");
        std::fs::rename(&path, &away).unwrap();
        std::fs::create_dir(&path).unwrap();
        let m = open(1);
        m.put_name(10, Some(b"lost"));
        assert_eq!((m.count(), m.is_open()), ((0, 0), false));
        std::fs::remove_dir(&path).unwrap();
        std::fs::rename(&away, &path).unwrap();
        assert_eq!(open(1).count(), (0, 2));
        // Another translator's are nothing to go by.
        assert_eq!(open(2).count(), (0, 0));
        let _ = std::fs::remove_file(&path);
    }
}
