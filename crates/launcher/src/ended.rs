//! How the game ended, written into its log by the launcher, which outlives it. A game that is ended from outside, by its own graphics driver, or that has used up a stack, writes no last word itself: the log of a player
//! of the owner's Demon's Souls port simply stopped. The number it gave back is always there, and Windows writes down which part of it failed (the event log, `Application Error`), and when it had to set the graphics
//! driver back.
//!
//! Only the names of parts and places in them are taken over, never the folders they lie in.
//!
//! (From the owner's First Light port, `crates/launcher/src/ended.rs`, of 2026-12-31, there from that port, c5e0c4a1.)

use config::exit;
use std::path::Path;
use std::time::{Duration, Instant};

/// Windows writes it down some seconds after the end.
const PATIENCE: Duration = Duration::from_secs(15);

/// Notes the end of the game with number `pid`, which gave back `code`, in its log. (Takes its time: on a thread of its own.)
pub fn note(log: &Path, pid: u32, code: u32) {
    if code == exit::FINE as u32 {
        return;
    }
    // (One whose reason the game itself has told needs nothing more.)
    let told = u8::try_from(code).is_ok_and(|c| exit::ALL.contains(&c) && c != exit::ENDED);
    let until = Instant::now() + if told { Duration::ZERO } else { PATIENCE };
    let said = loop {
        let said = windows_said(pid);
        if !said.is_empty() || Instant::now() >= until {
            break said;
        }
        std::thread::sleep(Duration::from_millis(500));
    };
    let mut t = format!("after its end, from the launcher: the game gave back {code:#x}\n");
    said.iter().for_each(|s| t += &format!("after its end, from the launcher: Windows says {s}\n"));
    if said.is_empty() && !told && cfg!(windows) {
        t += "after its end, from the launcher: Windows has written nothing down about it\n";
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(log) {
        let _ = std::io::Write::write_all(&mut f, t.as_bytes());
    }
}

/// The values of an event, in their order. (Windows 10 gives them without their names.)
fn values(event: &str) -> Vec<String> {
    event.split("<Data").skip(1).filter_map(|x| { let x = &x[x.find('>')? + 1..]; Some(x[..x.find('<')?].to_string()) }).collect()
}
/// A failed program's event in words, if it is `pid`'s.
fn failed(event: &str, pid: u32) -> Option<String> {
    let v = values(event);
    let number = |t: &str| u64::from_str_radix(t.trim().trim_start_matches("0x"), 16).ok();
    if number(v.get(8)?)? != pid as u64 {
        return None;
    }
    // (A name alone: whatever stood before the last stroke isn't ours to tell.)
    let name = v[3].rsplit(['\\', '/']).next().unwrap_or_default();
    Some(format!("it failed in {name} {} at {:#x}, with {:#x}", v[4], number(&v[7])?, number(&v[6])?))
}

#[cfg(not(windows))]
fn windows_said(_: u32) -> Vec<String> {
    Vec::new()
}
/// What Windows has written down about it in the last minutes.
#[cfg(windows)]
fn windows_said(pid: u32) -> Vec<String> {
    let recent = |log: &str, who: &str, id: u32, most: usize| sys::events(log, &format!("*[System[Provider[@Name='{who}'] and EventID={id} and TimeCreated[timediff(@SystemTime) <= 180000]]]"), most);
    let mut l: Vec<String> = recent("Application", "Application Error", 1000, 8).iter().filter_map(|e| failed(e, pid)).take(1).collect();
    l.extend(recent("System", "Display", 4101, 1).iter().map(|e| format!("it set the graphics driver {} back", values(e).first().map_or("", |x| x.as_str()))));
    l
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_program_is_told_without_its_folders() {
        let named = r#"<Event><EventData><Data Name="AppName">iss.exe</Data><Data Name="AppVersion">0.1.1.0</Data><Data Name="AppTimeStamp">6b27</Data><Data Name="ModuleName">amdvlk64.dll</Data><Data Name="ModuleVersion">26.20.31.5</Data><Data Name="ModuleTimeStamp">69</Data><Data Name="ExceptionCode">c0000409</Data><Data Name="FaultingOffset">00000000007e4613</Data><Data Name="ProcessId">0x426c</Data><Data Name="ProcessCreationTime">0x1</Data><Data Name="AppPath">D:\Games\iss.exe</Data><Data Name="ModulePath">C:\WINDOWS\amdvlk64.dll</Data></EventData></Event>"#;
        // (As Windows 10 has it: the number of the program without its sign.)
        let bare = named.replace("<Data Name=\"AppName\">", "<Data>").replace("Name=\"ProcessId\">0x", ">");
        for e in [named, &bare] {
            assert_eq!(failed(e, 0x426c).as_deref(), Some("it failed in amdvlk64.dll 26.20.31.5 at 0x7e4613, with 0xc0000409"));
            assert_eq!(failed(e, 0x426d), None);
        }
        assert_eq!(failed("<Event/>", 1), None);
    }

    /// What Windows really writes down, by a program that ends as a driver or a used-up stack ends the game: this one, once more. (Some seconds, and it takes a Windows that keeps such a list: `cargo test ... -- --ignored`.)
    #[test]
    #[ignore]
    #[cfg(windows)]
    fn windows_tells_of_a_program_that_failed() {
        if std::env::var_os("ISS_ENDS_ITSELF").is_some() {
            std::process::abort();
        }
        let mut c = std::process::Command::new(std::env::current_exe().unwrap()).args(["--ignored", "windows_tells"]).env("ISS_ENDS_ITSELF", "1").spawn().unwrap();
        let (pid, code) = (c.id(), c.wait().unwrap().code().unwrap() as u32);
        let log = std::env::temp_dir().join(format!("iss-ended-{pid}.log"));
        std::fs::write(&log, "the last line\n").unwrap();
        note(&log, pid, code);
        let said = std::fs::read_to_string(&log).unwrap();
        println!("{said}");
        std::fs::remove_file(&log).unwrap();
        assert!(code == 0xc000_0409 && said.starts_with("the last line\nafter its end, from the launcher: the game gave back 0xc0000409\n") && said.contains("with 0xc0000409"));
    }

    #[test]
    fn the_end_goes_into_the_log() {
        let log = std::env::temp_dir().join(format!("iss-ended-told-{}.log", std::process::id()));
        std::fs::write(&log, "the last line\n").unwrap();
        note(&log, 0, exit::FINE as u32);
        note(&log, 0, exit::CARD_LOST as u32);
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "the last line\nafter its end, from the launcher: the game gave back 0x3\n");
        std::fs::remove_file(&log).unwrap();
    }
}
