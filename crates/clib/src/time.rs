//! Time.

use crate::{bytes, names};
use host::for_game;
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Since 1970.
pub fn now() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}
/// Since some moment before the program started; never goes back.
pub fn running() -> Duration {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed() + Duration::from_secs(60)
}

/// A date in the program's form: seconds, minutes, hours, day, month from 0, years since 1900, weekday from Sunday, day of the year, summer time.
pub type Date = [i32; 9];
/// Days since 1970 of a date, and back (Howard Hinnant's public-domain way of counting them).
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = y - (m <= 2) as i64;
    let era = y.div_euclid(400);
    let of_era = y - era * 400;
    let of_year = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}
pub fn date(seconds: i64) -> Date {
    let (day, s) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let e = z - era * 146_097;
    let y = (e - e / 1460 + e / 36_524 - e / 146_096) / 365;
    let of_year = e - (365 * y + y / 4 - y / 100);
    let mp = (5 * of_year + 2) / 153;
    let d = of_year - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + era * 400 + (m <= 2) as i64;
    [s % 60, s / 60 % 60, s / 3600, d, m - 1, y - 1900, (day + 4).rem_euclid(7), day - days(y, 1, 1), 0].map(|v| v as i32)
}
pub fn seconds(d: &Date) -> i64 {
    let v = d.map(|v| v as i64);
    let (y, m) = (v[5] + 1900 + v[4].div_euclid(12), v[4].rem_euclid(12));
    days(y, m + 1, 1) * 86_400 + (v[3] - 1) * 86_400 + v[2] * 3600 + v[1] * 60 + v[0]
}
fn written(format: &[u8], d: &Date) -> String {
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let (mut t, mut f) = (String::new(), format.iter());
    let (day, month) = (DAYS[d[6].rem_euclid(7) as usize], MONTHS[d[4].rem_euclid(12) as usize]);
    let twelve = (d[2] + 11) % 12 + 1;
    while let Some(c) = f.next() {
        if *c != b'%' {
            t.push(*c as char);
            continue;
        }
        let s = match f.next().copied().unwrap_or(b'%') {
            b'Y' => (d[5] + 1900).to_string(),
            b'y' => format!("{:02}", d[5].rem_euclid(100)),
            b'C' => format!("{:02}", (d[5] + 1900) / 100),
            b'm' => format!("{:02}", d[4] + 1),
            b'd' => format!("{:02}", d[3]),
            b'e' => format!("{:2}", d[3]),
            b'H' => format!("{:02}", d[2]),
            b'I' => format!("{twelve:02}"),
            b'M' => format!("{:02}", d[1]),
            b'S' => format!("{:02}", d[0]),
            b'p' => if d[2] < 12 { "AM" } else { "PM" }.into(),
            b'j' => format!("{:03}", d[7] + 1),
            b'w' => d[6].to_string(),
            b'a' => day[..3].into(),
            b'A' => day.into(),
            b'b' | b'h' => month[..3].into(),
            b'B' => month.into(),
            b'D' | b'x' => written(b"%m/%d/%y", d),
            b'F' => written(b"%Y-%m-%d", d),
            b'T' | b'X' => written(b"%H:%M:%S", d),
            b'R' => written(b"%H:%M", d),
            b'r' => written(b"%I:%M:%S %p", d),
            b'c' => written(b"%a %b %e %H:%M:%S %Y", d),
            b'n' => "\n".into(),
            b't' => "\t".into(),
            b'z' => "+0000".into(),
            b'Z' => "UTC".into(),
            c => (c as char).to_string(),
        };
        t.push_str(&s);
    }
    t
}

// SAFETY, for all of these: the program's own places.
for_game! {
    fn gettimeofday(to: *mut [i64; 2], _zone: usize) -> i32 {
        let t = now();
        unsafe { to.write([t.as_secs() as i64, t.subsec_micros() as i64]) };
        0
    }
    /// The clocks by number: 0 and the like the day's time, all others (4: monotonic) time that runs on.
    fn clock_gettime(which: i32, to: *mut [i64; 2]) -> i32 {
        let t = if matches!(which, 0 | 9 | 10) { now() } else { running() };
        unsafe { to.write([t.as_secs() as i64, t.subsec_nanos() as i64]) };
        0
    }
    fn time(to: *mut i64) -> i64 {
        let t = now().as_secs() as i64;
        if !to.is_null() {
            unsafe { *to = t };
        }
        t
    }
    /// (Dates are kept in universal time throughout: the program only ever takes the difference of two.)
    fn mktime(d: *mut Date) -> i64 {
        unsafe {
            let s = seconds(&*d);
            *d = date(s);
            s
        }
    }
    fn gmtime_s(t: *const i64, to: *mut Date) -> *mut Date {
        unsafe { *to = date(*t) };
        to
    }
    fn strftime(to: *mut u8, room: usize, format: *const u8, d: *const Date) -> usize {
        unsafe {
            let t = written(bytes(format), &*d);
            if t.len() >= room {
                return 0;
            }
            std::ptr::copy_nonoverlapping(t.as_ptr(), to, t.len());
            *to.add(t.len()) = 0;
            t.len()
        }
    }
    fn sceKernelUsleep(us: u32) -> i32 {
        std::thread::sleep(Duration::from_micros(us as u64));
        0
    }
    fn sceKernelGetTscFrequency() -> u64 {
        sys::counter_frequency()
    }
}
names! { gettimeofday, sceKernelGettimeofday = gettimeofday as *const () as usize, clock_gettime, time, mktime, gmtime_s, strftime, sceKernelUsleep, sceKernelGetTscFrequency }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(date(0), [0, 0, 0, 1, 0, 70, 4, 0, 0]);
        // 29 February 2000, 23:59:59, a Tuesday.
        assert_eq!(date(951_868_799), [59, 59, 23, 29, 1, 100, 2, 59, 0]);
        for s in (-5_000_000_000i64..5_000_000_000).step_by(98_765_431) {
            assert_eq!(seconds(&date(s)), s);
        }
        // What lies outside its range is carried over.
        let mut d = [0, 0, 0, 32, 12, 113, 0, 0, 0];
        assert_eq!(mktime(&mut d), 1_391_212_800);
        assert_eq!(d, [0, 0, 0, 1, 1, 114, 6, 31, 0]);
        assert_eq!(written(b"%Y-%m-%d %H:%M:%S %a %b %I %p %j %%", &date(951_868_799)), "2000-02-29 23:59:59 Tue Feb 11 PM 060 %");
    }
}
