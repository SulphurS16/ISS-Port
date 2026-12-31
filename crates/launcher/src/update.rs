//! Updates. At its start the launcher asks GitHub for the newest release (one request, which can be turned off; with it goes another one, whether the owner's launcher for all of
//! their ports is out, until it is); a newer one is offered, and nothing is downloaded or changed until the player says so. Then: the release's signature and its zip are fetched, the signature is checked against the key built in here, the files are unpacked beside the
//! installed ones and must be of the version offered (the zip's README says it, so an old zip can't pass for a new one), the installed files go into a folder of their own
//! and the new ones in their place, written down before the first and after the last so that a start after an interruption puts everything back. The new launcher then says
//! that it is up; if it doesn't, the old files come back. What isn't in the package's own list (`files.txt`), such as saves, settings and mods, is never touched.
//!
//! (The owner's Bloodborne port's `crates/launcher/src/update.rs`: `curl`, which Windows, macOS and nearly every Linux have, fetches. What it can't get is tried by the system's own means as well, `sys::web`.)

use config::texts::{fill, say};
use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Where the releases are. (The owner names the repository when the first one is published.)
const LATEST: &str = "https://api.github.com/repos/SulphurS16/ISS-Port/releases/latest";
/// Where those of the owner's launcher for all of their ports are.
const RESHELVE: &str = "https://api.github.com/repos/SulphurS16/Reshelve-Launcher/releases/latest";
/// The public half of the key the releases are signed with, in base64. Its private half is the owner's, made before the first release (`tools/release/key.sh`). Nothing in it:
/// there is no such key yet, and nothing is offered.
const KEY: &str = include_str!("../update-key.txt");
/// What a release's files are called: `<NAME>-<version>.zip`, and `.sig` after that.
pub const NAME: &str = "ISS-Port";
/// The package's own list of its files, in it.
pub const LIST: &str = "files.txt";
const README: &str = "README.txt";
const WRONG: &str = "The download is damaged. Nothing was changed.";
/// No package is as large as that.
const MOST: u64 = 1 << 30;
/// The update's own folder in the port's, and what is in it.
const PLACE: &str = ".update";

#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub version: String,
    zip: String,
    size: u64,
    signature: String,
    /// What the release says has changed.
    pub changes: String,
}

/// `0.1.9` or `v0.1.9` as numbers. None: anything else, such as a version for testers.
pub fn version(s: &str) -> Option<(u32, u32, u32)> {
    let s = s.trim();
    let mut it = s.strip_prefix('v').unwrap_or(s).split('.');
    let v = (it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?);
    it.next().is_none().then_some(v)
}

/// The two programs beside each other, and where one of them is.
pub const LAUNCHER: &str = "iss-launcher";
pub const GAME: &str = "iss";
pub fn program(root: &Path, name: &str) -> PathBuf {
    root.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

fn place(root: &Path) -> PathBuf {
    root.join(PLACE)
}
/// The files of the version before, kept until the new one has been played.
fn before(root: &Path) -> PathBuf {
    place(root).join("before")
}
fn journal(root: &Path) -> PathBuf {
    place(root).join("journal.txt")
}
/// Written by the new launcher once its window is there.
fn up(root: &Path) -> PathBuf {
    place(root).join("up")
}

/// A test's own release and key, on this PC only.
fn test() -> Option<(String, String)> {
    here_only("ISS_UPDATE_URL").map(|u| (u, std::env::var("ISS_UPDATE_KEY").unwrap_or_default()))
}
fn here(url: &str) -> bool {
    ["http://127.0.0.1:", "http://localhost:"].iter().any(|h| url.starts_with(h))
}
/// An address on this PC that a test has in the environment.
pub fn here_only(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|u| here(u))
}

fn key() -> Option<[u8; 32]> {
    let text = test().map_or(KEY.to_string(), |t| t.1);
    let line = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#'))?.to_string();
    let b = base64(&line)?;
    // (The last 32 bytes: the key itself, with or without what a PEM file has before it.)
    b.len().checked_sub(32).map(|n| b[n..].try_into().unwrap())
}

/// Whether updates can be had at all.
pub fn possible(root: &Path) -> bool {
    key().is_some() && root.join(LIST).is_file()
}

// ---- What GitHub says ------------------------------------------------------------------------------------------------------------------------------------

fn curl(args: &[&str]) -> Command {
    // (Windows' own, by its whole path: never one that lies beside the program.)
    let mut c = Command::new(match std::env::var_os("SystemRoot").filter(|_| cfg!(windows)) {
        Some(r) => Path::new(&r).join("System32").join("curl.exe"),
        None => PathBuf::from("curl"),
    });
    // (The address comes last.)
    let web = if args.last().is_some_and(|u| here(u)) { "=http" } else { "=https" };
    c.args(["--silent", "--show-error", "--fail", "--location", "--proto", web, "--proto-redir", web, "--connect-timeout", "20", "--user-agent", WHO]);
    c.args(args).stdin(Stdio::null()).stderr(Stdio::piped());
    sys::quiet(&mut c);
    c
}

/// What the launcher calls itself where it fetches something.
const WHO: &str = "ISS-Port-launcher";
/// By what something is fetched.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum By {
    Curl,
    /// The system's own means (`sys::web`).
    System,
}

fn get(url: &str, most: usize) -> Result<Vec<u8>, String> {
    by_curl(url, most).or_else(|e| {
        let mut all = Vec::new();
        let r = sys::web::get(WHO, url, 0, "*/*", &mut |_, b| {
            all.extend_from_slice(b);
            if all.len() > most { Err("more than there can be".into()) } else { Ok(()) }
        });
        if r == Ok(200) { Ok(all) } else { Err(e) }
    })
}
fn by_curl(url: &str, most: usize) -> Result<Vec<u8>, String> {
    let o = curl(&["--max-time", "60", "--max-filesize", &most.to_string(), "--", url]).stdout(Stdio::piped()).output().map_err(|e| fill("The download stopped. {}", &[&e.to_string()]))?;
    if !o.status.success() || o.stdout.len() > most {
        return Err(String::from_utf8_lossy(&o.stderr).trim().to_string());
    }
    Ok(o.stdout)
}

/// The newest release, if it is newer than this one.
pub fn check() -> Result<Option<Offer>, String> {
    let url = test().map_or(LATEST.to_string(), |t| t.0);
    let v = serde_json::from_slice(&get(&url, 1 << 20)?).map_err(|e| e.to_string())?;
    Ok(offer(&v, env!("CARGO_PKG_VERSION")))
}

/// Whether the owner's launcher for all of their ports has a release. (GitHub says 404 until then, and no answer is no.)
pub fn reshelve() -> bool {
    // (A test with a release of its own asks nobody else.)
    let url = here_only("ISS_RESHELVE_URL").or_else(|| test().is_none().then(|| RESHELVE.to_string()));
    url.and_then(|u| get(&u, 4 << 20).ok()).is_some_and(|b| out(&b))
}
fn out(said: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(said).is_ok_and(|v| v["tag_name"].as_str().is_some_and(|t| !t.is_empty()))
}

/// What a file is asked for as.
pub const FILE: &str = "application/octet-stream";

fn offer(v: &serde_json::Value, now: &str) -> Option<Offer> {
    let s = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string();
    let yes = |k: &str| v.get(k).and_then(|x| x.as_bool()).unwrap_or(false);
    let tag = s(v, "tag_name");
    let new = version(&tag)?;
    if yes("draft") || yes("prerelease") || new <= version(now)? {
        return None;
    }
    let name = format!("{NAME}-{}.{}.{}.zip", new.0, new.1, new.2);
    let assets = v.get("assets")?.as_array()?;
    let asset = |n: &str| assets.iter().find(|a| s(a, "name") == n).map(|a| (s(a, "browser_download_url"), a.get("size").and_then(|x| x.as_u64()).unwrap_or(0)));
    let ((zip, size), (signature, _)) = (asset(&name)?, asset(&format!("{name}.sig"))?);
    (size > 0 && size < MOST).then(|| Offer { version: format!("{}.{}.{}", new.0, new.1, new.2), zip, size, signature, changes: changes(&s(v, "body")) })
}

/// The part of a release's page that lists its changes, without its marks.
fn changes(body: &str) -> String {
    let mut l = body.lines().skip_while(|l| !(l.starts_with('#') && l.trim_start_matches('#').trim().eq_ignore_ascii_case("changes"))).skip(1).take_while(|l| !l.starts_with('#')).map(|l| l.trim_end().replace(['*', '`'], "")).collect::<Vec<_>>();
    l.retain(|l| !l.trim().is_empty());
    l.truncate(12);
    l.join("\n")
}

// ---- Fetched, checked, unpacked ------------------------------------------------------------------------------------------------------------------------

/// Fetches a file of `size` bytes into `part`; what an earlier try left there is gone on with. `accept`: what it is asked for as.
pub fn download(from: &str, accept: &str, by: By, part: &Path, size: u64, far: &dyn Fn(f32)) -> Result<(), String> {
    let there = || std::fs::metadata(part).map_or(0, |m| m.len());
    if there() > size {
        let _ = std::fs::remove_file(part);
    }
    if there() == size {
        return Ok(());
    }
    if by == By::System {
        return by_system(from, accept, part, size, far).map_err(|e| fill("The download stopped. {}", &[&e]));
    }
    match by_curl_into(from, accept, part, size, far) {
        // (A server that doesn't go on in the middle: curl's number for that. It is asked for all of it.)
        Err((Some(33), _)) => {
            let _ = std::fs::remove_file(part);
            by_curl_into(from, accept, part, size, far)
        }
        r => r,
    }
    .map_err(|(_, why)| why)
}
fn by_system(from: &str, accept: &str, part: &Path, size: u64, far: &dyn Fn(f32)) -> Result<(), String> {
    let have = std::fs::metadata(part).map_or(0, |m| m.len());
    let (mut to, mut n, mut last) = (None::<std::fs::File>, 0, Instant::now());
    let status = sys::web::get(WHO, from, have, accept, &mut |a, b| {
        // (What the server says about something that went wrong isn't the file.)
        if !matches!(a.status, 200 | 206) {
            return Ok(());
        }
        let f = match &mut to {
            Some(f) => f,
            // (From where the earlier try stopped, or, where the server sends all of it, from the beginning.)
            None => {
                let on = a.status == 206 && a.from == Some(have);
                n = if on { have } else { 0 };
                // (Another part than the one asked for, or something else altogether, a page of the line's owner say.)
                if a.status == 206 && !on || a.long.is_some_and(|l| n + l != size) {
                    return Err("something else came".into());
                }
                to.insert(std::fs::OpenOptions::new().create(true).write(true).append(on).truncate(!on).open(part).map_err(|e| e.to_string())?)
            }
        };
        f.write_all(b).map_err(|e| e.to_string())?;
        n += b.len() as u64;
        if n > size {
            return Err("more than there can be".into());
        }
        if last.elapsed() > Duration::from_millis(200) {
            last = Instant::now();
            far(n as f32 / size as f32);
        }
        Ok(())
    })?;
    match status {
        200 | 206 if n < size => Err("it broke off".into()),
        200 | 206 => Ok(()),
        _ => Err(format!("the server's answer was {status}")),
    }
}
/// What went wrong comes with curl's number for it.
fn by_curl_into(from: &str, accept: &str, part: &Path, size: u64, far: &dyn Fn(f32)) -> Result<(), (Option<i32>, String)> {
    let there = || std::fs::metadata(part).map_or(0, |m| m.len());
    let no = |e: std::io::Error| (None, fill("The download stopped. {}", &[&e.to_string()]));
    let to = part.to_string_lossy().into_owned();
    let most = size.to_string();
    let mut c = curl(&["--continue-at", "-", "--speed-limit", "1000", "--speed-time", "60", "--max-filesize", &most, "--header", &format!("Accept: {accept}"), "--output", &to, "--", from]).stdout(Stdio::null()).spawn().map_err(no)?;
    let r = loop {
        if let Some(r) = c.try_wait().map_err(no)? {
            break r;
        }
        far(there() as f32 / size as f32);
        std::thread::sleep(Duration::from_millis(200));
    };
    if !r.success() || there() != size {
        let mut why = String::new();
        if let Some(mut e) = c.stderr.take() {
            let _ = std::io::Read::read_to_string(&mut e, &mut why);
        }
        return Err((r.code(), fill("The download stopped. {}", &[why.trim()])));
    }
    Ok(())
}

/// Fetches a release and unpacks it beside the installed files. `far`: how far it is, 0 to 1. Its files' names.
pub fn fetch(root: &Path, o: &Offer, far: impl Fn(f32)) -> Result<Vec<String>, String> {
    let dir = place(root);
    std::fs::create_dir_all(&dir).map_err(|e| fill("The update can't be installed. {}", &[&e.to_string()]))?;
    let signature = get(&o.signature, 1024)?;
    let part = dir.join(format!("{}.part", o.version));
    // (What another version left goes; what this one has already is gone on with.)
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten().filter(|e| e.path() != part && e.path().extension().is_some_and(|x| x == "part")) {
        let _ = std::fs::remove_file(e.path());
    }
    let by = |by| download(&o.zip, FILE, by, &part, o.size, &far);
    by(By::Curl).or_else(|e| if sys::web::THERE { by(By::System).map_err(|_| e) } else { Err(e) })?;
    far(1.0);
    let zip = std::fs::read(&part).map_err(|e| e.to_string())?;
    let fine = key().is_some_and(|k| signed(&k, &zip, &signature));
    if !fine || zip.len() as u64 != o.size {
        let _ = std::fs::remove_file(&part);
        return Err(say(WRONG).into());
    }
    let to = dir.join("new");
    let _ = std::fs::remove_dir_all(&to);
    let names = unpack(&zip, &to)?;
    if said_version(&to) != version(&o.version) || !names.iter().any(|n| n == LIST) {
        let _ = std::fs::remove_dir_all(&to);
        let _ = std::fs::remove_file(&part);
        return Err(say(WRONG).into());
    }
    let _ = std::fs::remove_file(&part);
    Ok(names)
}

fn signed(key: &[u8; 32], data: &[u8], signature: &[u8]) -> bool {
    let (Ok(k), Ok(s)) = (ed25519_compact::PublicKey::from_slice(key), ed25519_compact::Signature::from_slice(signature)) else { return false };
    k.verify(data, &s).is_ok()
}

fn base64(s: &str) -> Option<Vec<u8>> {
    let (mut out, mut bits, mut n) = (Vec::new(), 0u32, 0);
    for b in s.bytes().filter(|b| *b != b'=') {
        let v = match b { b'A'..=b'Z' => b - b'A', b'a'..=b'z' => b - b'a' + 26, b'0'..=b'9' => b - b'0' + 52, b'+' => 62, b'/' => 63, _ => return None };
        (bits, n) = (bits << 6 | v as u32, n + 6);
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    Some(out)
}

/// The version a package's README names in its first line: `inFAMOUS Second Son Port 0.1.9 ...`.
fn said_version(dir: &Path) -> Option<(u32, u32, u32)> {
    files::read(&dir.join(README)).ok()??.lines().next()?.split_whitespace().find_map(version)
}

/// A name out of a zip that is only a place in the folder it is unpacked to; None: it isn't.
fn plain(n: &str) -> Option<String> {
    let n = n.replace('\\', "/");
    let part = |p: &str| {
        let device = p.split('.').next().unwrap_or("").to_ascii_uppercase();
        let device = matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL") || device.len() == 4 && (device.starts_with("COM") || device.starts_with("LPT"));
        !p.is_empty() && !p.starts_with('.') && !p.ends_with(['.', ' ']) && !device && !p.contains(|c: char| c.is_control() || ":*?\"<>|~".contains(c))
    };
    // (Nothing of the player's: a portable copy has saves and settings in `user`.)
    (n.split('/').all(part) && !n.split('/').next().unwrap_or("").eq_ignore_ascii_case("user")).then_some(n)
}

/// Unpacks a zip (stored or deflated, each file checked) into a new folder. Its files' names.
fn unpack(z: &[u8], to: &Path) -> Result<Vec<String>, String> {
    let bad = || say(WRONG).to_string();
    let u16_at = |o: usize| z.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).ok_or_else(bad);
    let u32_at = |o: usize| z.get(o..o + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize).ok_or_else(bad);
    let end = (0..z.len().saturating_sub(21)).rev().take(1 << 16).find(|&i| z[i..].starts_with(b"PK\x05\x06")).ok_or_else(bad)?;
    let (n, mut at) = (u16_at(end + 10)?, u32_at(end + 16)?);
    let mut names = Vec::new();
    for _ in 0..n {
        if u32_at(at)? != 0x0201_4B50 {
            return Err(bad());
        }
        let (how, crc, packed, size, named, more, note, from) = (u16_at(at + 10)?, u32_at(at + 16)?, u32_at(at + 20)?, u32_at(at + 24)?, u16_at(at + 28)?, u16_at(at + 30)?, u16_at(at + 32)?, u32_at(at + 42)?);
        let name = std::str::from_utf8(z.get(at + 46..at + 46 + named).ok_or_else(bad)?).map_err(|_| bad())?.to_string();
        at += 46 + named + more + note;
        if name.ends_with(['/', '\\']) {
            continue;
        }
        let name = plain(&name).ok_or_else(bad)?;
        let data = from + 30 + u16_at(from + 26)? + u16_at(from + 28)?;
        let data = z.get(data..data + packed).ok_or_else(bad)?;
        let out = match how {
            0 => data.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(data, size).map_err(|_| bad())?,
            _ => return Err(bad()),
        };
        if out.len() != size || crc32(&out) != crc as u32 {
            return Err(bad());
        }
        let f = to.join(&name);
        std::fs::create_dir_all(f.parent().unwrap()).map_err(|e| e.to_string())?;
        let mut w = std::fs::File::create(&f).map_err(|e| e.to_string())?;
        w.write_all(&out).and_then(|()| w.sync_all()).map_err(|e| fill("The update can't be installed. {}", &[&e.to_string()]))?;
        names.push(name);
    }
    if names.is_empty() { Err(bad()) } else { Ok(names) }
}

pub fn crc32(b: &[u8]) -> u32 {
    let table: [u32; 256] = std::array::from_fn(|i| (0..8).fold(i as u32, |c, _| if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 }));
    !b.iter().fold(!0u32, |c, b| table[((c ^ *b as u32) & 0xFF) as usize] ^ (c >> 8))
}

// ---- Put in place, and back -----------------------------------------------------------------------------------------------------------------------------

/// The installed package's files, by its own list.
pub fn installed(root: &Path) -> Vec<String> {
    files::read(&root.join(LIST)).ok().flatten().unwrap_or_default().lines().filter_map(|l| plain(l.trim())).collect()
}

/// Moves a file; one that a virus scanner still looks at is tried again.
fn mv(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(d) = to.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let t = Instant::now();
    loop {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if t.elapsed() > Duration::from_secs(5) => return Err(fill("The update can't be installed. {}", &[&format!("{} {e}", from.file_name().unwrap_or_default().to_string_lossy())])),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// The installed files go to `out`, those of `from` in their place. What was moved is put back when anything fails.
fn swap(root: &Path, from: &Path, new: &[String], old: &[String], out: &Path) -> Result<(), String> {
    let _ = std::fs::remove_dir_all(out);
    // (The launcher last out and first in: whatever happens in between, a player finds one.)
    let launcher = |n: &&String| n.starts_with(LAUNCHER);
    let mut leaving: Vec<&String> = old.iter().chain(new).collect::<BTreeSet<_>>().into_iter().filter(|n| root.join(n).is_file()).collect();
    leaving.sort_by_key(launcher);
    let mut coming: Vec<&String> = new.iter().collect();
    coming.sort_by_key(|n| !launcher(n));
    let list = |l: &[&String], w: &str| l.iter().map(|n| format!("{w} {n}\n")).collect::<String>();
    files::replace(&journal(root), format!("{}{}", list(&leaving, "out"), list(&coming, "in")).as_bytes()).map_err(|e| e.to_string())?;
    let r = leaving.iter().try_for_each(|n| mv(&root.join(n), &out.join(n))).and_then(|()| coming.iter().try_for_each(|n| mv(&from.join(n), &root.join(n))));
    if let Err(e) = r {
        undo(root, from, out);
        return Err(e);
    }
    std::fs::remove_file(journal(root)).map_err(|e| e.to_string())
}

/// Takes back what a swap has done so far, by its journal.
fn undo(root: &Path, from: &Path, out: &Path) {
    let text = files::read(&journal(root)).ok().flatten().unwrap_or_default();
    let names = |w: &str| text.lines().filter_map(|l| l.strip_prefix(w)).filter_map(plain).collect::<Vec<_>>();
    let mut whole = true;
    for n in names("in ") {
        // (A new file is in its place when it isn't where it came from any more.)
        if !from.join(&n).exists() && root.join(&n).exists() {
            whole &= mv(&root.join(&n), &from.join(&n)).is_ok();
        }
    }
    for n in names("out ") {
        if out.join(&n).exists() {
            whole &= mv(&out.join(&n), &root.join(&n)).is_ok();
        }
    }
    if whole {
        let _ = std::fs::remove_file(journal(root));
        let _ = std::fs::remove_dir_all(out);
    }
}

/// At the start: an update that was interrupted is taken back.
pub fn recover(root: &Path) -> bool {
    let there = journal(root).is_file();
    if there {
        undo(root, &place(root).join("new"), &before(root));
    }
    // (What a version before left on its way out.)
    let _ = std::fs::remove_dir_all(place(root).join("away"));
    there
}

/// Puts the fetched files in place and starts their launcher; the old files come back if it doesn't come up. Then this launcher has to close.
pub fn install(root: &Path, names: &[String], o: &Offer) -> Result<(), String> {
    let new = place(root).join("new");
    let _ = std::fs::remove_file(up(root));
    let _ = files::replace(&place(root).join("changes.txt"), o.changes.as_bytes());
    swap(root, &new, names, &installed(root), &before(root))?;
    let _ = std::fs::remove_dir_all(&new);
    if comes_up(root, "--updated") {
        return Ok(());
    }
    back(root)?;
    Err(say("The new version didn't start. The old one is back.").into())
}

/// Starts the launcher that is there now, and waits until its window is.
fn comes_up(root: &Path, how: &str) -> bool {
    let Ok(mut c) = Command::new(program(root, LAUNCHER)).arg(how).current_dir(root).spawn() else { return false };
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(45) {
        if up(root).is_file() {
            let _ = std::fs::remove_file(up(root));
            return true;
        }
        if matches!(c.try_wait(), Ok(Some(_)) | Err(_)) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = c.kill();
    let _ = c.wait();
    false
}

/// The new launcher's window is there. What has changed, for the player.
pub fn came_up(root: &Path) -> String {
    let _ = std::fs::write(up(root), "");
    files::read(&place(root).join("changes.txt")).ok().flatten().unwrap_or_default()
}

/// The version before, while its files are still there.
pub fn earlier(root: &Path) -> Option<String> {
    said_version(&before(root)).filter(|v| Some(*v) != said_version(root)).map(|v| format!("{}.{}.{}", v.0, v.1, v.2))
}

/// The version before again, its files in place of the new ones.
fn back(root: &Path) -> Result<(), String> {
    let (from, out) = (before(root), place(root).join("away"));
    let old = installed(&from);
    swap(root, &from, &old.into_iter().filter(|n| from.join(n).is_file()).collect::<Vec<_>>(), &installed(root), &out)?;
    let _ = std::fs::remove_dir_all(&from);
    Ok(())
}
/// The same at the player's word; its launcher is started. (One of before the updater doesn't say that it is up: it is enough that it stays.)
pub fn go_back(root: &Path) -> Result<(), String> {
    back(root)?;
    Command::new(program(root, LAUNCHER)).current_dir(root).spawn().map(drop).map_err(|e| e.to_string())
}

/// The game has ended well: the version before isn't needed any more.
pub fn played(root: &Path) {
    if !journal(root).is_file() {
        let _ = std::fs::remove_dir_all(place(root));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("launcher-update-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    /// A zip of these files, each deflated or stored.
    pub fn zip(l: &[(&str, &[u8])]) -> Vec<u8> {
        let (mut z, mut c) = (Vec::new(), Vec::new());
        for (i, (n, d)) in l.iter().enumerate() {
            let (how, packed) = if i % 2 == 0 { (8u16, miniz_oxide::deflate::compress_to_vec(d, 6)) } else { (0, d.to_vec()) };
            let at = z.len() as u32;
            let same = [&how.to_le_bytes()[..], &[0; 4], &crc32(d).to_le_bytes(), &(packed.len() as u32).to_le_bytes(), &(d.len() as u32).to_le_bytes(), &(n.len() as u16).to_le_bytes(), &[0, 0]].concat();
            z.extend([b"PK\x03\x04\x14\0\0\0", &same[..], n.as_bytes(), &packed].concat());
            c.extend([b"PK\x01\x02\x14\0\x14\0\0\0", &same[..], &[0; 10], &at.to_le_bytes(), n.as_bytes()].concat());
        }
        let n = (l.len() as u16).to_le_bytes();
        let end = [b"PK\x05\x06\0\0\0\0", &n[..], &n, &(c.len() as u32).to_le_bytes(), &(z.len() as u32).to_le_bytes(), &[0, 0]].concat();
        z.extend(c);
        z.extend(end);
        z
    }
    fn put(root: &Path, l: &[(&str, &str)]) {
        for (n, t) in l {
            std::fs::create_dir_all(root.join(n).parent().unwrap()).unwrap();
            std::fs::write(root.join(n), t).unwrap();
        }
    }
    fn tree(root: &Path) -> Vec<(String, String)> {
        fn walk(d: &Path, root: &Path, out: &mut Vec<(String, String)>) {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() { walk(&p, root, out) } else { out.push((p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"), std::fs::read_to_string(&p).unwrap())) }
            }
        }
        let mut v = Vec::new();
        walk(root, root, &mut v);
        v.sort();
        v
    }

    #[test]
    fn a_newer_release_is_offered_and_nothing_else() {
        let r = |tag: &str, more: &str, sig: &str| serde_json::from_str::<serde_json::Value>(&format!(
            r###"{{"tag_name":"{tag}","body":"Intro\n## Changes\n- **Faster**\n\n- `Better`\n## Requirements\nx"{more},"assets":[{{"name":"ISS-Port-0.2.0.zip","browser_download_url":"https://x/z","size":5}},{{"name":"ISS-Port-0.2.0.zip{sig}","browser_download_url":"https://x/s","size":64}}]}}"###)).unwrap();
        let o = offer(&r("v0.2.0", "", ".sig"), "0.1.9").unwrap();
        assert_eq!((o.version.as_str(), o.size, o.changes.as_str()), ("0.2.0", 5, "- Faster\n- Better"));
        assert!(offer(&r("v0.2.0", "", ".sig"), "0.2.0").is_none());
        assert!(offer(&r("v0.2.0", "", ".txt"), "0.1.0").is_none() && offer(&r("v0.2.0", r#","prerelease":true"#, ".sig"), "0.1.0").is_none());
        assert!(offer(&r("v0.2.0-test", "", ".sig"), "0.1.0").is_none() && offer(&r("v0.3.0", "", ".sig"), "0.1.0").is_none());
    }

    #[test]
    fn names_stay_in_their_folder() {
        for n in ["iss.exe", "upscalers\\x.dll", "licenses/a b.txt"] {
            assert!(plain(n).is_some(), "{n}");
        }
        for n in ["../x", "a/../b", "/x", "C:/x", "a//b", "x.", "x ", "NUL.txt", "com1", "user/settings.ini", "USER\\x", ".git/x", "a:b", "PROGRA~1/x", ""] {
            assert!(plain(n).is_none(), "{n}");
        }
    }

    #[test]
    fn a_signature_covers_every_byte() {
        let k = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new([7; 32]));
        let mut data = b"a package".to_vec();
        let s = k.sk.sign(&data, None);
        assert!(signed(&k.pk, &data, s.as_ref()));
        data[3] ^= 1;
        assert!(!signed(&k.pk, &data, s.as_ref()) && !signed(&k.pk, &data, &[0; 10]));
        assert_eq!(base64("aGVsbG8gd29ybGQ=").unwrap(), b"hello world");
    }

    #[test]
    fn a_zip_is_unpacked_whole_or_not_at_all() {
        let d = folder("zip");
        let long = "many words, ".repeat(500);
        let z = zip(&[("README.txt", b"Second Son Port 0.2.0"), ("upscalers/x.dll", long.as_bytes()), ("files.txt", b"README.txt\n")]);
        assert_eq!(unpack(&z, &d.join("a")).unwrap(), ["README.txt", "upscalers/x.dll", "files.txt"]);
        assert_eq!(std::fs::read_to_string(d.join("a/upscalers/x.dll")).unwrap(), long);
        assert_eq!(said_version(&d.join("a")), Some((0, 2, 0)));
        for i in [40, 60, z.len() / 2, z.len() - 10] {
            let mut b = z.clone();
            b[i] ^= 0x55;
            let _ = unpack(&b, &d.join("b"));
        }
        assert!(unpack(&z[..z.len() - 30], &d.join("c")).is_err() && unpack(b"PK", &d.join("c")).is_err() && unpack(&zip(&[("../out", b"x")]), &d.join("c")).is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_other_launcher_is_out_once_it_has_a_release() {
        assert!(out(br#"{"tag_name": "v1.0.0", "assets": []}"#));
        assert!([&br#"{"message": "Not Found", "status": "404"}"#[..], br#"{"tag_name": ""}"#, br#"{"tag_name": null}"#, b"<html>Sign in to the network</html>", b""].iter().all(|b| !out(b)));
    }

    #[test]
    fn files_are_swapped_and_come_back() {
        let d = folder("swap");
        put(&d, &[("iss.exe", "game 1"), ("iss-launcher.exe", "launcher 1"), ("old.dll", "gone in 2"), ("README.txt", "Port 0.1.0"), ("files.txt", "iss.exe\niss-launcher.exe\nold.dll\nREADME.txt\nfiles.txt\n"), ("user/settings.ini", "mine"), ("notes.txt", "the player's")]);
        let at_first = tree(&d);
        let new = place(&d).join("new");
        put(&new, &[("iss.exe", "game 2"), ("iss-launcher.exe", "launcher 2"), ("upscalers/new.dll", "new"), ("README.txt", "Port 99.0.0"), ("files.txt", "iss.exe\niss-launcher.exe\nupscalers/new.dll\nREADME.txt\nfiles.txt\n")]);
        let names = installed(&new);
        // One that can't be replaced (a folder lies in its place): everything as it was.
        std::fs::create_dir_all(d.join("upscalers/new.dll/x")).unwrap();
        assert!(swap(&d, &new, &names, &installed(&d), &before(&d)).is_err());
        std::fs::remove_dir_all(d.join("upscalers")).unwrap();
        assert_eq!(tree(&d).into_iter().filter(|f| !f.0.starts_with(PLACE)).collect::<Vec<_>>(), at_first);
        // Whole, and interrupted afterwards: the journal takes it back.
        swap(&d, &new, &names, &installed(&d), &before(&d)).unwrap();
        let of = |n: &str| std::fs::read_to_string(d.join(n)).ok();
        assert_eq!((of("iss.exe").as_deref(), of("old.dll"), of("upscalers/new.dll").as_deref(), of("user/settings.ini").as_deref(), of("notes.txt").as_deref()), (Some("game 2"), None, Some("new"), Some("mine"), Some("the player's")));
        assert_eq!(earlier(&d).as_deref(), Some("0.1.0"));
        // The version before again.
        back(&d).unwrap();
        assert_eq!(tree(&d).into_iter().filter(|f| !f.0.starts_with(PLACE)).collect::<Vec<_>>(), at_first);
        played(&d);
        assert_eq!(tree(&d), at_first);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn an_interrupted_swap_is_taken_back() {
        let d = folder("cut");
        put(&d, &[("a.txt", "a1"), ("b.txt", "b1"), ("files.txt", "a.txt\nb.txt\nfiles.txt\n")]);
        let at_first = tree(&d);
        let new = place(&d).join("new");
        put(&new, &[("a.txt", "a2"), ("b.txt", "b2"), ("files.txt", "a.txt\nb.txt\nfiles.txt\n")]);
        // As it stands when the power goes after the old files are out and one new one is in.
        for n in ["a.txt", "b.txt", "files.txt"] {
            mv(&d.join(n), &before(&d).join(n)).unwrap();
        }
        mv(&new.join("a.txt"), &d.join("a.txt")).unwrap();
        std::fs::write(journal(&d), "out a.txt\nout b.txt\nout files.txt\nin a.txt\nin b.txt\nin files.txt\n").unwrap();
        assert!(recover(&d) && !recover(&d));
        assert_eq!(tree(&d).into_iter().filter(|f| !f.0.starts_with(PLACE)).collect::<Vec<_>>(), at_first);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
