//! Time: integer seconds + nanoseconds since the epoch, with a per-object
//! zone mode (UTC, the system local zone through localtime_r/TZ, or a fixed
//! utc offset as from `Time.new(..., "+07:00")` / `localtime("+09:00")`).
use crate::util::*;
use crate::numeric::Rat;
use jdruby_runtime::*;
use num_bigint::BigInt;
use num_integer::Integer;
use num_traits::{Signed, ToPrimitive, Zero};

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Utc,
    Local,
    Fixed(i64),
    /// A non-integral offset in seconds, stored as the exact Rational.
    Fractional(Value),
}
#[derive(Clone)]
pub struct TimeData {
    pub sec: i64,
    pub nsec: i64,
    pub mode: Mode,
    /// Mode::Local: the local zone fields once computed, keyed by `sec` (CRuby caches
    /// the broken-down time: a Time made by Time.local / #localtime keeps its offset
    /// after ENV["TZ"] changes; Time.at / Time.now compute it on first use)
    /// (key sec, utc offset, zone name id in ZONES, dst)
    pub loc: std::cell::Cell<Option<(i64, i64, u32, bool)>>,
    /// the part below one nanosecond as num/den of a nanosecond (0 <= num < den; (0, 1) =
    /// none): Time.at(Rational) keeps it exactly like CRuby (Rails xmlschema(12))
    pub sub: (i64, i64),
}
impl Payload for TimeData {
    fn trace(&mut self, v: &mut jdruby_gc::Visitor) {
        if let Mode::Fractional(r) = &mut self.mode {
            v.visit_slot(r);
        }
    }
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        Some(Box::new(self.clone()))
    }
}
/// yj9: inline payload (no Box, no finalizer; zone names interned in ZONES).
impl InlinePayload for TimeData {
    const TAG: u8 = 1;
}
/// Interned local zone abbreviations ("UTC", "CET", ...): a handful per process.
static ZONES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
fn zone_id(z: &str) -> u32 {
    let mut t = ZONES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = t.iter().position(|x| x == z) {
        return i as u32;
    }
    t.push(z.to_string());
    (t.len() - 1) as u32
}
fn zone_name(i: u32) -> String {
    ZONES.lock().unwrap_or_else(|e| e.into_inner())[i as usize].clone()
}
fn mk(cls: Value, sec: i64, nsec: i64, mode: Mode) -> Value {
    let (sec, nsec) = (sec + nsec.div_euclid(1_000_000_000), nsec.rem_euclid(1_000_000_000));
    inline_new(cls, Kind::Time, TimeData { sec, nsec, mode, loc: Default::default(), sub: (0, 1) })
}
/// local zone fields of a Mode::Local time (cached, see TimeData::loc)
fn loc(t: &TimeData) -> (i64, String, bool) {
    if let Some((k, off, z, dst)) = t.loc.get() {
        if k == t.sec {
            return (off, zone_name(z), dst);
        }
    }
    let v = local_info(t.sec);
    t.loc.set(Some((t.sec, v.0, zone_id(&v.1), v.2)));
    v
}
/// computes the local fields now (Time.local, #localtime), so they survive a TZ change
fn fix_local(t: &TimeData) {
    if t.mode == Mode::Local {
        t.loc.set(None);
        loc(t);
    }
}
pub fn time_at(secs: f64) -> Value {
    let s = secs.floor();
    mk(vm().c.time, s as i64, ((secs - s) * 1e9).round() as i64, Mode::Local)
}
pub fn time_at_ns(sec: i64, ns: i64) -> Value {
    mk(vm().c.time, sec, ns, Mode::Local)
}
fn td(v: Value) -> &'static mut TimeData {
    typed::<TimeData>(v).expect("time")
}
fn tdo(th: &mut Thread, v: Value) -> R<&'static mut TimeData> {
    typed::<TimeData>(v).ok_or_else(|| th.type_error(format!("no implicit conversion of {} into Time", class_name(obj_class(v)))))
}

/// local zone: (utc offset, zone abbreviation, dst)
fn local_info(sec: i64) -> (i64, String, bool) {
    unsafe {
        let t: libc::time_t = sec as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return (0, "UTC".into(), false);
        }
        let z = if tm.tm_zone.is_null() { String::new() } else { std::ffi::CStr::from_ptr(tm.tm_zone).to_string_lossy().into_owned() };
        (tm.tm_gmtoff as i64, z, tm.tm_isdst > 0)
    }
}
fn offset_of(t: &TimeData) -> i64 {
    match t.mode {
        Mode::Utc => 0,
        Mode::Fixed(o) => o,
        Mode::Fractional(r) => {
            // %z rounds the offset to the nearest second, away from zero at a tie.
            let (sec, ns, sub) = offset_parts(r);
            let up = ns > 500_000_000 || (ns == 500_000_000 && (sec >= 0 || sub.0 != 0));
            sec + i64::from(up)
        }
        Mode::Local => loc(t).0,
    }
}
fn offset_value(t: &TimeData) -> Value {
    match t.mode {
        Mode::Fractional(r) => r,
        _ => fix(offset_of(t)),
    }
}
fn offset_parts(v: Value) -> TimeParts {
    let r = typed::<Rat>(v).expect("rational offset");
    // parse_off checks that absolute offsets are smaller than one day.
    split_units(r.num(), r.den(), 1_000_000_000).expect("offset in range")
}
fn zone_of(t: &TimeData) -> Option<String> {
    match t.mode {
        Mode::Utc => Some("UTC".into()),
        Mode::Fixed(_) | Mode::Fractional(_) => None,
        Mode::Local => Some(loc(t).1),
    }
}
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}
#[derive(Clone, Copy)]
struct Civil {
    y: i64,
    m: i64,
    d: i64,
    h: i64,
    mi: i64,
    s: i64,
    wday: i64,
    yday: i64,
}
fn civil_of(total: i64) -> Civil {
    let days = total.div_euclid(86400);
    let rem = total.rem_euclid(86400);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    let yday = days - days_from_civil(y, 1, 1) + 1;
    Civil { y, m, d, h: rem / 3600, mi: rem % 3600 / 60, s: rem % 60, wday: (days + 4).rem_euclid(7), yday }
}
// Some tzfiles (notably the "right" database) count inserted seconds.
// Probe the libc calendar once per timezone. Ordinary POSIX timestamps keep
// the integer-only conversion, including years outside struct tm's range.
static LEAP_ZONE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
pub(crate) fn timezone_changed() {
    LEAP_ZONE.store(0, std::sync::atomic::Ordering::Relaxed);
}
fn counts_leap_seconds() -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    match LEAP_ZONE.load(Relaxed) {
        1 => false,
        2 => true,
        _ => {
            let epoch: libc::time_t = 1_893_456_000; // 2030-01-01 00:00:00 POSIX
            let mut tm: libc::tm = unsafe { std::mem::zeroed() };
            let yes = !unsafe { libc::gmtime_r(&epoch, &mut tm) }.is_null() && tm.tm_sec != 0;
            LEAP_ZONE.store(if yes { 2 } else { 1 }, Relaxed);
            yes
        }
    }
}
fn leap_timestamp(local: i64, is_leap: bool) -> i64 {
    let c = civil_of(local.saturating_sub(i64::from(is_leap)));
    let Ok(year) = i32::try_from(c.y - 1900) else { return local };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    tm.tm_year = year;
    tm.tm_mon = (c.m - 1) as _;
    tm.tm_mday = c.d as _;
    tm.tm_hour = c.h as _;
    tm.tm_min = c.mi as _;
    tm.tm_sec = (c.s + i64::from(is_leap)) as _;
    unsafe { libc::timegm(&mut tm) as i64 }
}
fn civil(t: &TimeData) -> Civil {
    let off = if let Mode::Fractional(r) = t.mode {
        let (sec, ns, sub) = offset_parts(r);
        let (carry, _) = sub_add(t.sub, sub);
        sec + (t.nsec + ns + carry).div_euclid(1_000_000_000)
    } else {
        offset_of(t)
    };
    civil_at(t.sec, off)
}
fn civil_at(sec: i64, off: i64) -> Civil {
    if counts_leap_seconds() {
        let timer = sec as libc::time_t;
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        if !unsafe { libc::gmtime_r(&timer, &mut tm) }.is_null() {
            let days = days_from_civil(tm.tm_year as i64 + 1900, tm.tm_mon as i64 + 1, tm.tm_mday as i64);
            let seconds = tm.tm_hour * 3600 + tm.tm_min * 60 + tm.tm_sec.min(59);
            let mut c = civil_of(days * 86400 + seconds as i64 + off);
            if tm.tm_sec == 60 { c.s += 1; }
            return c;
        }
    }
    civil_of(sec.saturating_add(off))
}
fn leap(y: i64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}
/// ISO 8601 week-based (year, week)
fn iso_week(c: &Civil) -> (i64, i64) {
    let wd = if c.wday == 0 { 7 } else { c.wday };
    let w = (c.yday - wd + 10) / 7;
    if w < 1 {
        let py = c.y - 1;
        let pdays = if leap(py) { 366 } else { 365 };
        let pc = Civil { y: py, yday: c.yday + pdays, ..*c };
        return iso_week(&pc);
    }
    let days = if leap(c.y) { 366 } else { 365 };
    // a week 53 belongs to the next year when Dec 31 is before Thursday
    if w == 53 {
        // A January day of the next year may be in this year's week 53.
        // In that case days - c.yday is negative.
        let dec31_wd = (c.wday + days - c.yday).rem_euclid(7);
        let dec31_iso = if dec31_wd == 0 { 7 } else { dec31_wd };
        if dec31_iso < 4 {
            return (c.y + 1, 1);
        }
    }
    (c.y, w)
}

fn fmt_off(off: i64, colons: usize) -> String {
    let sign = if off < 0 { '-' } else { '+' };
    let a = off.abs();
    let (h, m, s) = (a / 3600, a % 3600 / 60, a % 60);
    match colons {
        0 => format!("{}{:02}{:02}", sign, h, m),
        1 => format!("{}{:02}:{:02}", sign, h, m),
        2 => format!("{}{:02}:{:02}:{:02}", sign, h, m, s),
        _ => {
            if s != 0 {
                format!("{}{:02}:{:02}:{:02}", sign, h, m, s)
            } else if m != 0 {
                format!("{}{:02}:{:02}", sign, h, m)
            } else {
                format!("{}{:02}", sign, h)
            }
        }
    }
}

const MON: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAY: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

pub fn strftime(t: &TimeData, f: &[u8]) -> Vec<u8> {
    format_time(t, f, |_| Ok(zone_of(t).unwrap_or_default().into_bytes())).unwrap_or_default()
}

enum FormatError {
    Range,
    Invalid,
    Ruby(Exc),
}

/// Parse the format before requesting a timezone abbreviation. In particular
/// %%Z is literal text, while %^Z and %10Z do request the abbreviation.
fn format_time(t: &TimeData, f: &[u8], mut zone: impl FnMut(&[u8]) -> R<Vec<u8>>) -> Result<Vec<u8>, FormatError> {
    let c = civil(t);
    let off = offset_of(t);
    let maxsize = f.len().saturating_mul(1 << 20).max(1024);
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < f.len() {
        if f[i] != b'%' {
            out.push(f[i]);
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        let (mut minus, mut under, mut zero, mut upper, mut swap) = (false, false, false, false, false);
        while i < f.len() && b"-_0^#".contains(&f[i]) {
            match f[i] {
                b'-' => (minus, under, zero) = (true, false, false),
                b'_' => (under, zero) = (true, false),
                b'0' => (under, zero) = (false, true),
                b'^' => upper = true,
                _ => swap = true,
            }
            i += 1;
        }
        let mut digits: usize = 0;
        while i < f.len() && f[i].is_ascii_digit() {
            digits = digits.saturating_mul(10).saturating_add((f[i] - b'0') as usize);
            i += 1;
        }
        // The scanner treats widths outside the range of int as an unknown
        // directive. Leave the next character for the next iteration.
        if digits > i32::MAX as usize {
            out.extend_from_slice(&f[start..i]);
            continue;
        }
        let width = (digits != 0).then_some(digits);
        if i + 1 < f.len() && ((f[i] == b'E' && b"cCxXyY".contains(&f[i + 1]))
            || (f[i] == b'O' && b"deHkIlmMSuUVwWy".contains(&f[i + 1]))) {
            i += 1;
        }
        let mut colons = 0;
        while f.get(i + colons) == Some(&b':') && colons < 3 {
            colons += 1
        }
        if f.get(i + colons) == Some(&b'z') {
            i += colons;
        } else {
            colons = 0;
        }
        let conv = *f.get(i).ok_or(FormatError::Invalid)?;
        i += 1;
        let composite = b"cDxXFrRTv".contains(&conv);
        let pad_text = !minus || composite;
        // As in rb_strftime, growth reserves room for twice the requested
        // field width. Check before allocating a string or a padding buffer.
        if (pad_text || b"zLN".contains(&conv)) && b"%aAbBcCdDeFgGhHIjklLmMnNpPrRsStTuUvVwWxXyYzZ".contains(&conv)
            && out.len().saturating_add(digits.saturating_mul(2)) > maxsize {
            return Err(FormatError::Range);
        }
        // numeric with default width / pad
        let num = |v: i64, w: usize, pad: u8| -> String {
            // cpx3: the usual case (non-negative, zero padded) with one allocation
            // (was three format! calls per directive; same text)
            if v >= 0 && !minus && !under && (zero || pad == b'0') {
                let w = width.unwrap_or(w);
                let mut buf = [0u8; 20];
                let (mut k, mut x) = (20, v as u64);
                loop {
                    k -= 1;
                    buf[k] = b'0' + (x % 10) as u8;
                    x /= 10;
                    if x == 0 {
                        break;
                    }
                }
                let mut s = String::with_capacity(w.max(20 - k));
                for _ in (20 - k)..w {
                    s.push('0');
                }
                s.push_str(std::str::from_utf8(&buf[k..]).unwrap_or(""));
                return s;
            }
            let s = v.unsigned_abs().to_string();
            let neg = v < 0;
            if minus {
                return format!("{}{}", if neg { "-" } else { "" }, s);
            }
            let pad = if under { b' ' } else if zero { b'0' } else { pad };
            let w = width.unwrap_or(w);
            let body_w = if neg { w.saturating_sub(1) } else { w };
            if pad == b'0' {
                format!("{}{:0>bw$}", if neg { "-" } else { "" }, s, bw = body_w)
            } else {
                format!("{:>w$}", format!("{}{}", if neg { "-" } else { "" }, s), w = w)
            }
        };
        let text = |s: &str| -> String {
            let mut s = s.to_string();
            if upper || (swap && b"aAbBh".contains(&conv)) {
                s.make_ascii_uppercase();
            }
            if pad_text && digits > s.len() {
                let pad = if zero { "0" } else { " " };
                s.insert_str(0, &pad.repeat(digits - s.len()));
            }
            s
        };
        let hour12 = if c.h % 12 == 0 { 12 } else { c.h % 12 };
        let piece: String = match conv {
            b'Y' => {
                if width.is_some() || minus || under {
                    num(c.y, if c.y < 0 { 5 } else { 4 }, b'0')
                } else if c.y < 0 {
                    format!("-{:04}", -c.y)
                } else {
                    format!("{:04}", c.y)
                }
            }
            b'C' => num(c.y.div_euclid(100), 2, b'0'),
            b'y' => num(c.y.rem_euclid(100), 2, b'0'),
            b'm' => num(c.m, 2, b'0'),
            b'd' => num(c.d, 2, b'0'),
            b'e' => num(c.d, 2, b' '),
            b'j' => num(c.yday, 3, b'0'),
            b'H' => num(c.h, 2, b'0'),
            b'k' => num(c.h, 2, b' '),
            b'I' => num(hour12, 2, b'0'),
            b'l' => num(hour12, 2, b' '),
            b'M' => num(c.mi, 2, b'0'),
            b'S' => num(c.s, 2, b'0'),
            b'L' | b'N' => {
                let w = width.unwrap_or(if conv == b'L' { 3 } else { 9 });
                let ns = format!("{:09}", t.nsec);
                if w <= 9 { ns[..w].to_string() } else { format!("{}{}", ns, sub_digits(t.sub, w - 9)) }
            }
            b'z' => {
                let mut s = fmt_off(off, colons);
                if minus && t.mode == Mode::Utc {
                    s.replace_range(..1, "-");
                }
                let default_width = s.len();
                if under && s.as_bytes()[1] == b'0' {
                    s.remove(1);
                }
                let width = width.or(Some(default_width));
                match width {
                    Some(w) if s.len() < w => {
                        if under {
                            format!("{:>w$}", s, w = w)
                        } else {
                            format!("{}{}{}", &s[..1], "0".repeat(w - s.len()), &s[1..])
                        }
                    }
                    _ => s,
                }
            }
            b'Z' => {
                let mut z = zone(&out).map_err(FormatError::Ruby)?;
                if z.is_empty() { continue }
                if swap { z.make_ascii_lowercase(); } else if upper { z.make_ascii_uppercase(); }
                if pad_text && digits > z.len() {
                    out.resize(out.len() + digits - z.len(), if zero { b'0' } else { b' ' });
                }
                if out.len().saturating_add(z.len()) > maxsize { return Err(FormatError::Range) }
                out.extend_from_slice(&z);
                continue
            }
            b'A' => text(DAY[c.wday as usize]),
            b'a' => text(&DAY[c.wday as usize][..3]),
            b'B' => text(MON[(c.m - 1) as usize]),
            b'b' | b'h' => text(&MON[(c.m - 1) as usize][..3]),
            b'p' | b'P' => {
                let mut ampm = text(if c.h < 12 { "AM" } else { "PM" });
                if (conv == b'p' && swap) || (conv == b'P' && !swap && !upper) {
                    ampm.make_ascii_lowercase();
                }
                ampm
            }
            b'u' => num(if c.wday == 0 { 7 } else { c.wday }, 1, b'0'),
            b'w' => num(c.wday, 1, b'0'),
            b'U' => num((c.yday + 6 - c.wday) / 7, 2, b'0'),
            b'W' => num((c.yday + 6 - (c.wday + 6) % 7) / 7, 2, b'0'),
            b'V' => num(iso_week(&c).1, 2, b'0'),
            b'G' => {
                let y = iso_week(&c).0;
                num(y, if y < 0 { 5 } else { 4 }, b'0')
            }
            b'g' => num(iso_week(&c).0.rem_euclid(100), 2, b'0'),
            b's' => num(t.sec, 1, b'0'),
            b'F' => text(&format!("{}-{:02}-{:02}", if c.y < 0 { format!("-{:04}", -c.y) } else { format!("{:04}", c.y) }, c.m, c.d)),
            b'T' | b'X' => text(&format!("{:02}:{:02}:{:02}", c.h, c.mi, c.s)),
            b'D' | b'x' => text(&format!("{:02}/{:02}/{:02}", c.m, c.d, c.y.rem_euclid(100))),
            b'R' => text(&format!("{:02}:{:02}", c.h, c.mi)),
            b'r' => text(&format!("{:02}:{:02}:{:02} {}", hour12, c.mi, c.s, if c.h < 12 { "AM" } else { "PM" })),
            b'c' => text(&format!("{} {} {:2} {:02}:{:02}:{:02} {:0w$}", &DAY[c.wday as usize][..3], &MON[(c.m - 1) as usize][..3], c.d, c.h, c.mi, c.s, c.y, w = if c.y < 0 { 5 } else { 4 })),
            b'v' => text(&format!("{:2}-{}-{:04}", c.d, MON[(c.m - 1) as usize][..3].to_uppercase(), c.y)),
            b'n' => text("\n"),
            b't' => text("\t"),
            b'%' => text("%"),
            _ => {
                out.extend_from_slice(&f[start..i]);
                continue;
            }
        };
        out.extend_from_slice(piece.as_bytes());
    }
    Ok(out)
}

fn inspect_s(t: &TimeData, inspect: bool) -> String {
    let mut s = String::from_utf8(strftime(t, b"%Y-%m-%d %H:%M:%S")).unwrap();
    if inspect && t.nsec != 0 {
        let ns = format!("{:09}", t.nsec);
        s.push('.');
        s.push_str(ns.trim_end_matches('0'));
    }
    if t.mode == Mode::Utc {
        s.push_str(" UTC");
    } else {
        s.push(' ');
        s.push_str(&fmt_off(offset_of(t), 0));
    }
    s
}

/// Calendar constructors convert a local date to UTC. Time.at, Time.now
/// and #getlocal perform the reverse conversion at an existing instant.
enum Zone {
    Standard(Mode),
    Custom(Value),
}
fn zone_arg(th: &mut Thread, cls: Value, v: Value, direction: &str) -> R<Zone> {
    if v.is_heap() && !is_string(v) && !is_integer(v) && respond_to(v, intern(direction), false) {
        return Ok(Zone::Custom(v));
    }
    if let Some(mode) = parse_off(th, v)? {
        return Ok(Zone::Standard(mode));
    }
    if let Some(z) = call_opt(th, cls, intern("find_timezone"), &[v])? {
        if z.truthy() && respond_to(z, intern(direction), false) {
            return Ok(Zone::Custom(z));
        }
    }
    let name = to_s_string(th, v)?;
    Err(th.arg_error(format!("\"+HH:MM\", \"-HH:MM\", \"UTC\" or \"A\"..\"I\",\"K\"..\"Z\" expected for utc_offset: {}", name)))
}

fn zone_offset(th: &mut Thread, local: i64, utc: i64) -> R<Mode> {
    local.checked_sub(utc).filter(|off| off.unsigned_abs() < 86400)
        .map(Mode::Fixed).ok_or_else(|| th.arg_error("utc_offset out of range"))
}

/// Read the local fields without applying the offset on the returned object.
fn wall_as_utc(th: &mut Thread, t: Value) -> R<i64> {
    if is_integer(t) {
        return expect_int(th, t);
    }
    let _g = root_scope();
    root(t);
    let mut f = [Value::NIL; 6];
    for (i, n) in ["year", "mon", "mday", "hour", "min", "sec"].iter().enumerate() {
        f[i] = root(call(th, t, intern(n), &[])?);
    }
    let u = from_civil(th, vm().c.time, &f, Mode::Utc)?;
    Ok(td(u).sec)
}

/// The original timezone object, or the zone name retained by Marshal.load.
fn tz_obj(t: Value) -> Value {
    if matches!(td(t).mode, Mode::Fixed(_)) { ivar_get(t, intern("__tz")) } else { Value::NIL }
}
fn zone_abbreviation(th: &mut Thread, zone: Value, sec: i64) -> R {
    if is_string(zone) { return Ok(zone) }
    let _guard = root_scope();
    root(zone);
    if let Some(v) = call_opt(th, zone, sym::TO_STR, &[])? {
        if !v.is_nil() {
            if is_string(v) { return Ok(v) }
            let cls = class_name(obj_class(zone));
            return Err(th.type_error(format!("can't convert {cls} to String ({cls}#to_str gives {})", class_name(obj_class(v)))));
        }
    }
    let tm = root(mk(vm().c.time, sec, 0, Mode::Utc));
    let ab = if let Some(v) = call_opt(th, zone, intern("abbr"), &[tm])? {
        v
    } else if let Some(v) = call_opt(th, zone, intern("strftime"), &[ascii_str("%Z"), tm])? {
        v
    } else {
        call_opt(th, zone, intern("name"), &[])?.unwrap_or(Value::NIL)
    };
    to_s(th, root(ab))
}
fn apply_zone(th: &mut Thread, t: Value, z: Value) -> R<()> {
    let _g = root_scope();
    root(t);
    let (mode, keep) = match zone_arg(th, obj_class(t), z, "utc_to_local")? {
        Zone::Standard(m) => (m, Value::NIL),
        Zone::Custom(z) => {
            root(z);
            let sec = td(t).sec;
            let u = root(mk(vm().c.time, sec, 0, Mode::Utc));
            let l = call(th, z, intern("utc_to_local"), &[u])?;
            let local = wall_as_utc(th, l)?;
            (zone_offset(th, local, sec)?, z)
        }
    };
    if td(t).mode == mode && keep == tz_obj(t) {
        // #localtime on a local time keeps its previously computed zone.
        if mode == Mode::Local {
            loc(td(t));
        }
        return Ok(());
    }
    if let Mode::Fractional(r) = mode {
        root(r);
    }
    frozen_check(th, t)?;
    if keep.truthy() || ivar_get(t, intern("__tz")).truthy() {
        ivar_set(th, t, intern("__tz"), keep)?;
    }
    td(t).mode = mode;
    if let Mode::Fractional(r) = mode {
        wb(t, r);
    }
    fix_local(td(t));
    Ok(())
}

/// Use the zone at the new instant when arithmetic crosses a DST boundary.
fn mk_like(th: &mut Thread, cls: Value, like: Value, sec: i64, nsec: i64) -> R {
    let v = mk(cls, sec, nsec, td(like).mode);
    let z = tz_obj(like);
    if z.truthy() {
        let _g = root_scope();
        root(v);
        if respond_to(z, intern("utc_to_local"), false) {
            apply_zone(th, v, z)?;
        } else {
            ivar_set(th, v, intern("__tz"), z)?;
        }
    }
    Ok(v)
}

fn civil_in_zone(th: &mut Thread, c: Value, a: &[Value], z: Value) -> R {
    let _g = root_scope();
    root(z);
    let zone = match zone_arg(th, c, z, "local_to_utc")? {
        Zone::Standard(m) => {
            if let Mode::Fractional(r) = m {
                root(r);
            }
            return from_civil(th, c, a, m);
        }
        Zone::Custom(zone) => root(zone),
    };
    let w = root(from_civil(th, vm().c.time, a, Mode::Utc)?);
    let (wall, ns, sub) = (td(w).sec, td(w).nsec, td(w).sub);
    // The conversion hook receives whole seconds. Its result is an instant,
    // so a Time's offset matters and a non-Time only needs to implement #to_i.
    td(w).nsec = 0;
    td(w).sub = (0, 1);
    let u = root(call(th, zone, intern("local_to_utc"), &[w])?);
    let sec = if let Some(x) = typed::<TimeData>(u) {
        x.sec
    } else {
        let val = if is_integer(u) { u } else { call(th, u, sym::TO_I, &[])? };
        expect_int(th, val)?
    };
    let mode = zone_offset(th, wall, sec)?;
    let v = root(mk(c, sec, ns, mode));
    td(v).sub = sub;
    ivar_set(th, v, intern("__tz"), zone)?;
    Ok(v)
}

/// A malformed offset string can still be a name understood by .find_timezone.
fn parse_off(th: &mut Thread, v: Value) -> R<Option<Mode>> {
    if v.is_nil() {
        return Ok(Some(Mode::Local));
    }
    if !is_string(v) {
        if v.is_heap() && !is_integer(v) && !is_float(v) {
            if let Some(s) = call_opt(th, v, sym::TO_STR, &[])?.filter(|s| !s.is_nil()) {
                if !is_string(s) {
                    return Err(th.type_error(format!("can't convert {} to String", class_name(obj_class(v)))));
                }
                return parse_off(th, s);
            }
        }
        let n = num_exact(th, v)?;
        if let Some(r) = typed::<Rat>(n) {
            let (num, den) = (r.num(), r.den());
            if num.abs() >= &den * 86_400 {
                return Err(th.arg_error("utc_offset out of range"));
            }
            return Ok(Some(if den == BigInt::from(1) {
                Mode::Fixed(num.to_i64().unwrap())
            } else {
                Mode::Fractional(n)
            }));
        }
        return int_to_i64(n).filter(|o| o.unsigned_abs() < 86_400).map(Mode::Fixed).map(Some)
            .ok_or_else(|| th.arg_error("utc_offset out of range"));
    }
    let b = str_bytes(v).as_slice();
    if b == b"UTC" || b == b"Z" {
        return Ok(Some(Mode::Utc));
    }
    if let [c] = b {
        let h = match *c {
            b'A'..=b'I' => (c - b'A' + 1) as i64,
            b'K'..=b'M' => (c - b'K' + 10) as i64,
            b'N'..=b'Y' => -((c - b'N' + 1) as i64),
            _ => return Ok(None),
        };
        return Ok(Some(Mode::Fixed(h * 3600)));
    }
    let sign = match b.first() {
        Some(b'+') => 1,
        Some(b'-') => -1,
        _ => return Ok(None),
    };
    let (hour, minute, second) = match &b[1..] {
        [h, i] => ([*h, *i], *b"00", *b"00"),
        [h, i, m, n] | [h, i, b':', m, n] => ([*h, *i], [*m, *n], *b"00"),
        [h, i, m, n, s, t] | [h, i, b':', m, n, b':', s, t] => ([*h, *i], [*m, *n], [*s, *t]),
        _ => return Ok(None),
    };
    let digits = |[a, b]: [u8; 2]| {
        if a.is_ascii_digit() && b.is_ascii_digit() {
            Some(((a - b'0') * 10 + b - b'0') as i64)
        } else {
            None
        }
    };
    let (Some(h), Some(m), Some(s)) = (digits(hour), digits(minute), digits(second)) else { return Ok(None) };
    if m > 59 || s > 59 {
        return Ok(None);
    }
    if h > 23 {
        return Err(th.arg_error("utc_offset out of range"));
    }
    let secs = h * 3600 + m * 60 + s;
    Ok(Some(if sign < 0 && secs == 0 { Mode::Utc } else { Mode::Fixed(sign * secs) }))
}

/// time.c num_exact. A #to_r conversion requires #to_int as well. In particular,
/// String and Time implement #to_r but cannot be used as numeric durations.
fn num_exact(th: &mut Thread, v: Value) -> R {
    if is_integer(v) || typed::<Rat>(v).is_some() {
        return Ok(v);
    }
    if !v.is_nil() && !is_string(v) {
        if let Some(r) = call_opt(th, v, intern("to_r"), &[])? {
            let _g = root_scope();
            root(r);
            // Include objects delegating conversions via respond_to_missing? (Duration).
            if (is_integer(r) || typed::<Rat>(r).is_some())
                && (respond_to(v, sym::TO_INT, true) || call_str(th, v, "respond_to?", &[sym::TO_INT])?.truthy())
            {
                return Ok(r);
            }
        } else if let Some(i) = call_opt(th, v, sym::TO_INT, &[])? {
            if is_integer(i) {
                return Ok(i);
            }
        }
    }
    let name = class_name(obj_class(v));
    Err(th.type_error(format!("can't convert {} into an exact number", name)))
}

type TimeParts = (i64, i64, (i64, i64));
/// Scale before flooring so negative fractions and fractions smaller than one
/// nanosecond keep their correct second, nanosecond and reduced remainder.
fn split_units(num: BigInt, den: BigInt, unit_ns: i64) -> Option<TimeParts> {
    let (whole_ns, rem) = (num * unit_ns).div_mod_floor(&den);
    let (sec, ns) = whole_ns.div_mod_floor(&BigInt::from(1_000_000_000));
    let frac = if rem.is_zero() {
        (0, 1)
    } else {
        let g = rem.gcd(&den);
        (rem / &g).to_i64().zip((den / g).to_i64()).unwrap_or((0, 1))
    };
    Some((sec.to_i64()?, ns.to_i64()?, frac))
}

fn exact_units(th: &mut Thread, v: Value, unit_ns: i64) -> R<TimeParts> {
    let v = num_exact(th, v)?;
    if let Some(n) = int_to_i64(v) {
        let per_second = 1_000_000_000 / unit_ns;
        return Ok((n.div_euclid(per_second), n.rem_euclid(per_second) * unit_ns, (0, 1)));
    }
    let (num, den) = match typed::<Rat>(v) {
        Some(x) => (x.num(), x.den()),
        None => (big_of(v), BigInt::from(1)),
    };
    split_units(num, den, unit_ns).ok_or_else(|| th.range_error("time out of range"))
}

/// String fields in calendar constructors are decimal integers.
fn civil_number(th: &mut Thread, v: Value) -> R {
    if !is_string(v) {
        return Ok(v);
    }
    call(th, vm().c.kernel, intern("Integer"), &[v, fix(10)])
}
/// a + b of two sub-nanosecond fractions: (carry in ns, fraction)
fn sub_add(a: (i64, i64), b: (i64, i64)) -> (i64, (i64, i64)) {
    let (n, d) = (a.0 as i128 * b.1 as i128 + b.0 as i128 * a.1 as i128, a.1 as i128 * b.1 as i128);
    let g = gcd_i128(n.abs(), d).max(1);
    let (n, d) = (n / g, d / g);
    let carry = n.div_euclid(d);
    let n = n.rem_euclid(d);
    match (i64::try_from(n), i64::try_from(d)) {
        (Ok(n), Ok(d)) if n != 0 => (carry as i64, (n, d)),
        _ => (carry as i64, (0, 1)),
    }
}
/// exact order of two times (sec, nsec, then the sub-nanosecond fractions)
fn tcmp(a: &TimeData, b: &TimeData) -> std::cmp::Ordering {
    (a.sec, a.nsec).cmp(&(b.sec, b.nsec)).then_with(|| (a.sub.0 as i128 * b.sub.1 as i128).cmp(&(b.sub.0 as i128 * a.sub.1 as i128)))
}
/// Time#subsec: nsec/1e9 plus the sub-nanosecond fraction (Integer 0 when none)
fn subsec_r(th: &mut Thread, s: Value) -> R {
    let (n, sub) = (td(s).nsec, td(s).sub);
    if n == 0 && sub.0 == 0 {
        return Ok(fix(0));
    }
    let r = rational(th, n, 1_000_000_000)?;
    if sub.0 == 0 {
        return Ok(r);
    }
    let _g = root_scope();
    root(r);
    let f = root(rational(th, sub.0, sub.1)?);
    let f = root(call(th, f, intern("/"), &[fix(1_000_000_000)])?);
    call(th, r, intern("+"), &[f])
}
/// `k` decimal digits below the nanosecond of a sub fraction (truncated)
pub fn sub_digits(sub: (i64, i64), k: usize) -> String {
    let mut out = String::with_capacity(k);
    let (mut n, d) = (sub.0 as i128, sub.1 as i128);
    for _ in 0..k {
        n *= 10;
        out.push((b'0' + (n / d) as u8) as char);
        n %= d;
    }
    out
}

/// Eight bytes store the usual range of years. Outside that range CRuby
/// appends a marshaled positive byte count and a little-endian distance.
const DUMP_MIN_YEAR: i64 = 1900;
const DUMP_MAX_YEAR: i64 = DUMP_MIN_YEAR + 0xffff;
fn append_year(out: &mut Vec<u8>, year: i64) {
    let distance = year.abs_diff(year.clamp(DUMP_MIN_YEAR, DUMP_MAX_YEAR));
    if distance == 0 { return }
    let count = 8 - distance.leading_zeros() as usize / 8;
    out.push(5 + count as u8);
    out.extend_from_slice(&distance.to_le_bytes()[..count]);
}

fn read_year(base: i64, extra: &[u8]) -> Option<i64> {
    let Some((&prefix, mut rest)) = extra.split_first() else { return Some(base) };
    let count = match prefix {
        0 => 0,
        1..=4 => {
            let mut buf = [0; 4];
            let n = prefix as usize;
            buf[..n].copy_from_slice(rest.get(..n)?);
            rest = &rest[n..];
            u32::from_le_bytes(buf) as usize
        }
        5..=127 => prefix as usize - 5,
        _ => return None,
    };
    let mut buf = [0; 8];
    let n = count.min(buf.len());
    let bytes = rest.get(..count)?;
    if bytes[n..].iter().any(|&b| b != 0) { return None }
    buf[..n].copy_from_slice(&bytes[..n]);
    let distance = u64::from_le_bytes(buf);
    if base == DUMP_MIN_YEAR { base.checked_sub_unsigned(distance) } else { base.checked_add_unsigned(distance) }
}

/// Ruby 1.9.1 carried the last three decimal digits as packed BCD.
fn submicro_bytes(nanos: i64) -> Vec<u8> {
    let mut packed = vec![((nanos / 100) << 4 | (nanos / 10 % 10)) as u8];
    if nanos % 10 != 0 {
        packed.push(((nanos % 10) << 4) as u8);
    }
    packed
}
fn unpack_submicro(bytes: &[u8]) -> i64 {
    let a = bytes.first().copied().unwrap_or(0);
    let b = bytes.get(1).copied().unwrap_or(0);
    let (h, t, u) = (a >> 4, a & 15, b >> 4);
    if h > 9 || t > 9 || u > 9 { return 0 }
    h as i64 * 100 + t as i64 * 10 + u as i64
}

/// Build the timestamp in a wider integer so that the first and last day
/// supported by TimeData cannot wrap to a date on the other side of 1970.
fn calendar_seconds(y: i64, m: i64, d: i64, h: i64, mi: i64, s: i64) -> Option<i64> {
    if y.unsigned_abs() > 300_000_000_000 { return None }
    let stamp = days_from_civil(y, m, d) as i128 * 86400 + (h * 3600 + mi * 60 + s) as i128;
    i64::try_from(stamp).ok()
}
fn gcd_i128(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

fn comp_int(th: &mut Thread, v: Value, i: usize) -> R<i64> {
    // time.c month_arg: rb_check_string_type first (#to_str), then obj2ubits (#to_int)
    if i == 1 && !is_string(v) && v.is_heap() && !is_integer(v) && !is_float(v) && respond_to(v, intern("to_str"), true) {
        let s = call(th, v, intern("to_str"), &[])?;
        if is_string(s) {
            return comp_int(th, s, i);
        }
    }
    if is_string(v) {
        let st = str_lossy(v).to_ascii_lowercase();
        if i == 1 {
            const M: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
            if let Some(k) = M.iter().position(|m| *m == st) {
                return Ok(k as i64 + 1);
            }
        }
        return st.trim().parse::<i64>().map_err(|_| th.arg_error(format!("can't parse: {}", str_inspect(v))));
    }
    if is_float(v) || !is_integer(v) {
        // CRuby obj2int/obj2vint: implicit conversion (#to_int), not #to_i
        let i = call(th, v, intern("to_int"), &[])?;
        return expect_int(th, i);
    }
    expect_int(th, v)
}

/// civil fields in `mode` -> Time
fn from_civil(th: &mut Thread, cls: Value, a: &[Value], mode: Mode) -> R {
    let mut p = [2000i64, 1, 1, 0, 0, 0];
    let mut ns = 0;
    let mut sub = (0i64, 1i64);
    for (i, &v) in a.iter().take(6).enumerate() {
        // the year is required (time.c obj2vint -> NUM2INT: nil is a TypeError)
        if i == 0 && v.is_nil() {
            return Err(th.type_error("no implicit conversion of nil into Integer"));
        }
        if v.is_nil() {
            continue;
        }
        if i == 5 {
            let v = civil_number(th, v)?;
            let (s, n, f) = exact_units(th, v, 1_000_000_000)?;
            sub = f;
            p[5] = s;
            ns = n;
        } else {
            p[i] = comp_int(th, v, i)?;
        }
    }
    if a.is_empty() {
        p[0] = 1970;
    }
    // CRuby obj2ubits: a field that does not fit its bit width (mon 4, mday/hour 5,
    // min/sec 6) is "argument out of range"; the range checks below come after
    for (i, bits) in [(1usize, 4u32), (2, 5), (3, 5), (4, 6), (5, 6)] {
        if p[i] < 0 || p[i] >= 1 << bits {
            return Err(th.arg_error("argument out of range"));
        }
    }
    if !(1..=12).contains(&p[1]) {
        return Err(th.arg_error("mon out of range"));
    }
    if !(1..=31).contains(&p[2]) {
        return Err(th.arg_error("mday out of range"));
    }
    if !(0..=24).contains(&p[3]) {
        return Err(th.arg_error("hour out of range"));
    }
    if !(0..=59).contains(&p[4]) {
        return Err(th.arg_error("min out of range"));
    }
    if !(0..=60).contains(&p[5]) {
        return Err(th.arg_error("sec out of range"));
    }
    if p[3] == 24 && (p[4] != 0 || p[5] != 0) {
        return Err(th.arg_error("sec out of range"));
    }
    // day overflow (Feb 30 -> Mar 2) as mktime does
    let local = calendar_seconds(p[0], p[1], p[2], p[3], p[4], p[5]).ok_or_else(|| th.range_error("time out of range"))?;
    let sec = match mode {
        Mode::Utc => local,
        Mode::Fixed(o) => local.checked_sub(o).ok_or_else(|| th.range_error("time out of range"))?,
        Mode::Fractional(r) => {
            let (sec, n, (num, den)) = offset_parts(r);
            let (carry, frac) = sub_add(sub, (-num, den));
            sub = frac;
            ns += carry - n;
            local.checked_sub(sec).ok_or_else(|| th.range_error("time out of range"))?
        }
        Mode::Local => {
            // the offsets in effect half a day before/after: a wall clock solves
            // `local_info(local - o).0 == o` for 0, 1 or 2 of them. Ambiguous (DST end):
            // the later instant, as CRuby; skipped (DST start): the pre-gap offset, so
            // 02:30 in a 02:00->03:00 gap becomes 03:30 (mktime / CRuby)
            let approx = local.saturating_sub(local_info(local).0);
            let early = local_info(approx.saturating_sub(43200)).0;
            let late = local_info(approx.saturating_add(43200)).0;
            let ok = |o: i64| local_info(local.saturating_sub(o)).0 == o;
            let chosen = match (ok(early), ok(late)) {
                (true, true) => early.min(late),
                (false, true) => late,
                _ => early,
            };
            local.checked_sub(chosen).ok_or_else(|| th.range_error("time out of range"))?
        }
    };
    let sec = if counts_leap_seconds() { leap_timestamp(sec, p[5] == 60) } else { sec };
    let t = mk(cls, sec, ns, mode);
    td(t).sub = sub; // Rational / Float seconds keep their part below 1 ns (date_core DateTime#to_time)
    fix_local(td(t));
    Ok(t)
}

/// al3 (approved 26405): Time.new is a flat-keyword builtin (call.rs
/// kwflat_builtin, like CRuby's Ruby-level `def new(..., in: nil)`): `in:`
/// alone is read in place (Rails ActiveModel time_value.rb
/// `Time.new(string, in: "UTC")`: no Hash per call); any other keyword list
/// gets its Hash as before. JDRUBY_KWFLAT_PROC=0 turns the registry off.
fn s_new_flat(th: &mut Thread, c: Value, a: &[Value], b: Value) -> R {
    use jdruby_runtime::args::{is_kwflat, kwflat_names, kwflat_npos, kwflat_to_args};
    if th.kw && is_kwflat(a) {
        let names = kwflat_names(a[a.len() - 1]).unwrap();
        if names.len() == 1 && names[0] == intern("in") {
            th.take_kw();
            let n = kwflat_npos(a);
            return s_new_in(th, c, &a[..n], Some(a[n]), None);
        }
        let _g = root_scope();
        let (v, kw) = kwflat_to_args(th, a)?;
        th.kw = kw;
        return s_new(th, c, &v, b);
    }
    s_new(th, c, a, b)
}
fn s_new(th: &mut Thread, c: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    let inz = kw_get(th, kw, "in")?;
    s_new_in(th, c, &a, inz, kw)
}
fn s_new_in(th: &mut Thread, c: Value, a: &[Value], inz: Option<Value>, kw: Option<Value>) -> R {
    if a.is_empty() {
        let v = now(c);
        if let Some(z) = inz {
            apply_zone(th, v, z)?;
        }
        return Ok(v);
    }
    if a.len() == 1 && is_string(a[0]) {
        let precision = match kw_get(th, kw, "precision")? {
            None => 9,
            Some(p) if p.is_nil() => usize::MAX,
            Some(p) => usize::try_from(expect_int(th, p)?).unwrap_or(usize::MAX),
        };
        return parse_new_string(th, c, a[0], inz, precision);
    }
    if a.len() > 7 {
        return Err(th.arg_error(format!("wrong number of arguments (given {}, expected 0..7)", a.len())));
    }
    let zone = a.get(6).copied().filter(|z| !z.is_nil());
    if zone.is_some() && inz.is_some_and(|z| !z.is_nil()) {
        return Err(th.arg_error("timezone argument given as positional and keyword arguments"));
    }
    civil_in_zone(th, c, &a[..a.len().min(6)], zone.or(inz).unwrap_or(Value::NIL))
}
/// Time.new("2001-02-03 04:05:06.5 +07:00") (Ruby 3.3)
fn parse_new_string(th: &mut Thread, c: Value, s: Value, inz: Option<Value>, precision: usize) -> R {
    if !crate::string::enc_info(str_enc(s)).ascii {
        return Err(th.arg_error("time string should have ASCII compatible encoding"));
    }
    let b = str_bytes(s).as_slice();
    let bad = |th: &mut Thread| th.arg_error(format!("can't parse: {}", str_inspect(s)));
    let start = usize::from(matches!(b.first(), Some(b'+' | b'-')));
    let mut i = start;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i == start {
        return Err(bad(th));
    }
    if i - start < 4 {
        return Err(th.arg_error(format!("year must be 4 or more digits: {}", String::from_utf8_lossy(&b[..i]))));
    }
    let y = std::str::from_utf8(&b[..i]).ok().and_then(|s| s.parse::<i64>().ok())
        .ok_or_else(|| bad(th))?;
    if i == b.len() {
        return civil_in_zone(th, c, &[fix(y)], inz.unwrap_or(Value::NIL));
    }
    let mut f = [fix(y), Value::NIL, Value::NIL, Value::NIL, Value::NIL, Value::NIL];
    for (k, &sep) in b"-- ::".iter().enumerate() {
        if i == b.len() && k <= 2 {
            return Err(th.arg_error("no time information"));
        }
        if i + 3 > b.len() || !(b[i] == sep || (k == 2 && b[i] == b'T')) {
            return Err(bad(th));
        }
        let (a, d) = (b[i + 1], b[i + 2]);
        if !a.is_ascii_digit() || !d.is_ascii_digit() || b.get(i + 3).is_some_and(u8::is_ascii_digit) {
            return Err(bad(th));
        }
        f[k + 1] = fix(((a - b'0') * 10 + d - b'0') as i64);
        i += 3;
    }
    // The default precision is nine. Explicit nil and negative precision retain
    // the digits below nanoseconds as a rational fraction.
    let (mut ns, mut sub) = (0, (0, 1));
    if b.get(i) == Some(&b'.') {
        i += 1;
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if start == i || precision == 0 {
            return Err(bad(th));
        }
        let digits = &b[start..i.min(start.saturating_add(precision))];
        for k in 0..9 {
            ns = ns * 10 + digits.get(k).map_or(0, |d| (d - b'0') as i64);
        }
        if digits.len() > 9 {
            let extra = &digits[9..digits.len().min(27)];
            let n = extra.iter().fold(0i64, |n, d| n * 10 + (d - b'0') as i64);
            let d = 10i64.pow(extra.len() as u32);
            let g = n.gcd(&d);
            sub = (n / g, d / g);
        }
    }
    let zone = if i < b.len() {
        while i < b.len() && b[i] == b' ' {
            i += 1;
        }
        if i == b.len() || b[i..].iter().any(|b| b.is_ascii_whitespace() || *b == 0x0b) {
            return Err(bad(th));
        }
        str_from_vec(b[i..].to_vec(), str_enc(s))
    } else {
        inz.unwrap_or(Value::NIL)
    };
    let t = civil_in_zone(th, c, &f, zone)?;
    let x = td(t);
    let (carry, frac) = sub_add(x.sub, sub);
    let n = x.nsec + ns + carry;
    x.sec += n / 1_000_000_000;
    x.nsec = n % 1_000_000_000;
    x.sub = frac;
    Ok(t)
}
fn now(c: Value) -> Value {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    mk(c, d.as_secs() as i64, d.subsec_nanos() as i64, Mode::Local)
}
fn s_utc(th: &mut Thread, c: Value, a: &[Value], _b: Value) -> R {
    if a.len() == 10 {
        // Time.utc(sec, min, hour, day, mon, year, wday, yday, isdst, zone)
        let r = [a[5], a[4], a[3], a[2], a[1], a[0]];
        return from_civil(th, c, &r, Mode::Utc);
    }
    if a.is_empty() || a.len() > 8 {
        return Err(th.arg_error(format!("wrong number of arguments (given {}, expected 1..8)", a.len())));
    }
    let t = from_civil(th, c, &a[..a.len().min(6)], Mode::Utc)?;
    set_usec_arg(th, t, a.get(6).copied().filter(|_| a.len() == 7))
}
fn time_invcmp(th: &mut Thread, s: Value, o: Value) -> R {
    let r = match call_opt(th, o, intern("<=>"), &[s]) {
        Ok(Some(r)) => r,
        Ok(None) => return Ok(Value::NIL),
        Err(e) => return Err(e),
    };
    if r.is_fixnum() {
        return Ok(fix(-r.as_fixnum().signum()));
    }
    // compat11: rb_invcmp / rb_cmpint: any result answering > 0 / < 0
    if r.is_nil() {
        return Ok(Value::NIL);
    }
    if call(th, r, intern(">"), &[fix(0)])?.truthy() {
        return Ok(fix(-1));
    }
    if call(th, r, intern("<"), &[fix(0)])?.truthy() {
        return Ok(fix(1));
    }
    Ok(fix(0))
}
/// Time.utc/local(y, m, d, h, mi, s, usec): the 7th argument is microseconds (Integer,
/// Float, Rational or String; stdlib time.rb's xmlschema passes a Rational).
fn set_usec_arg(th: &mut Thread, t: Value, u: Option<Value>) -> R {
    let Some(u) = u.filter(|u| !u.is_nil()) else { return Ok(t) };
    let _g = root_scope();
    root(t);
    let u = civil_number(th, u)?;
    let (whole, ns, sub) = exact_units(th, u, 1_000)?;
    if whole != 0 {
        return Err(th.arg_error("subsecx out of range"));
    }
    // Explicit microseconds replace any fractional part of the seconds field.
    td(t).nsec = ns;
    td(t).sub = sub;
    Ok(t)
}
fn s_local(th: &mut Thread, c: Value, a: &[Value], _b: Value) -> R {
    if a.len() == 10 {
        let r = [a[5], a[4], a[3], a[2], a[1], a[0]];
        let t = from_civil(th, c, &r, Mode::Local)?;
        // isdst (a[8]) picks the instant of an ambiguous wall clock (DST end), like mktime
        if !a[8].is_nil() {
            let want = a[8].truthy();
            let x = td(t);
            let wall = x.sec + local_info(x.sec).0;
            if local_info(x.sec).2 != want {
                for probe in [x.sec - 7200, x.sec + 7200] {
                    let off = local_info(probe).0;
                    let s2 = wall - off;
                    let (o2, _, d2) = local_info(s2);
                    if o2 == off && d2 == want {
                        x.sec = s2;
                        fix_local(x);
                        break;
                    }
                }
            }
        }
        return Ok(t);
    }
    if a.is_empty() || a.len() > 8 {
        return Err(th.arg_error(format!("wrong number of arguments (given {}, expected 1..8)", a.len())));
    }
    let t = from_civil(th, c, &a[..a.len().min(6)], Mode::Local)?;
    set_usec_arg(th, t, a.get(6).copied().filter(|_| a.len() == 7))
}
fn s_at(th: &mut Thread, c: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 1, 3)?;
    let inz = kw_get(th, kw, "in")?.filter(|v| !v.is_nil());
    let (mut sec, mut ns, mode, mut frac) = if let Some(t) = typed::<TimeData>(a[0]).filter(|_| a.len() == 1) { (t.sec, t.nsec, t.mode, t.sub) } else {
        let (s, n, sb) = exact_units(th, a[0], 1_000_000_000)?;
        (s, n, Mode::Local, sb)
    };
    if let Some(&sub) = a.get(1) {
        let unit = match a.get(2) {
            None => "microsecond",
            Some(&u) if is_symbol(u) => sym_str(u),
            Some(&u) => {
                let name = to_s_string(th, u)?;
                return Err(th.arg_error(format!("unexpected unit: {}", name)));
            }
        };
        let mul = match unit {
            "millisecond" => 1_000_000,
            "usec" | "microsecond" => 1000,
            "nsec" | "nanosecond" => 1,
            _ => return Err(th.arg_error(format!("unexpected unit: {}", unit))),
        };
        let (s2, n2, f2) = exact_units(th, sub, mul)?;
        let (carry, f) = sub_add(frac, f2);
        frac = f;
        ns += n2 + carry;
        sec = sec.checked_add(s2).and_then(|x| x.checked_add(ns.div_euclid(1_000_000_000)))
            .ok_or_else(|| th.range_error("time out of range"))?;
        ns = ns.rem_euclid(1_000_000_000);
    }
    let tz = typed::<TimeData>(a[0]).map(|_| tz_obj(a[0])).unwrap_or(Value::NIL);
    if inz.is_none() && tz.truthy() {
        let v = mk_like(th, c, a[0], sec, ns)?;
        td(v).sub = frac;
        return Ok(v);
    }
    let v = mk(c, sec, ns, mode);
    td(v).sub = frac;
    if let Some(z) = inz {
        let _g = root_scope();
        root(v);
        apply_zone(th, v, z)?;
    }
    Ok(v)
}

fn plus(th: &mut Thread, s: Value, d: Value, neg: bool) -> R {
    if typed::<TimeData>(d).is_some() {
        return Err(th.type_error("time + time?"));
    }
    if is_string(d) || d.is_nil() {
        // compat11: num_exact: a String (even numeric) is not an exact number
        let n = if d.is_nil() { "nil".to_string() } else { "String".to_string() };
        return Err(th.type_error(format!("can't convert {} into an exact number", n)));
    }
    let (ds, dn, dsub) = exact_units(th, d, 1_000_000_000)?;
    let t = td(s);
    // -(ds s + dn ns + n/d ns) = -ds s + (-dn - 1) ns + (d - n)/d ns
    let (ds, dn, dsub) = match (neg, dsub) {
        (false, _) => (ds as i128, dn, dsub),
        (true, (0, _)) => (-(ds as i128), -dn, (0, 1)),
        (true, (n, den)) => (-(ds as i128), -dn - 1, (den - n, den)),
    };
    let (carry, sub) = sub_add(t.sub, dsub);
    let ns = t.nsec + dn + carry;
    let sec = i64::try_from(t.sec as i128 + ds + ns.div_euclid(1_000_000_000) as i128)
        .map_err(|_| th.range_error("time out of range"))?;
    let ns = ns.rem_euclid(1_000_000_000);
    let v = mk_like(th, vm().c.time, s, sec, ns)?;
    td(v).sub = sub;
    Ok(v)
}

/// compat11: a US-ASCII String when the text is ASCII (else UTF-8)
fn ascii_str<S: AsRef<str>>(s: S) -> Value {
    let s = s.as_ref();
    str_from_vec(s.as_bytes().to_vec(), if s.is_ascii() { ENC_ASCII } else { ENC_UTF8 })
}
fn rational(th: &mut Thread, num: i64, den: i64) -> R {
    // cpx3: built directly (was a Ruby call to Kernel#Rational with BigInt gcd:
    // 0.4% of a Rails request through Time#subsec). JDRUBY_TIME_RAT=0: the call.
    static FAST: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if den != 0 && *FAST.get_or_init(|| std::env::var("JDRUBY_TIME_RAT").as_deref() != Ok("0")) {
        return Ok(crate::numeric::rat_small(num, den));
    }
    call(th, vm().c.kernel, intern("Rational"), &[fix(num), fix(den)])
}

pub fn init() {
    let c = &vm().c;
    let t = c.time;
    include_module(main_thread(), t, c.comparable).ok();
    def_s(t, "now", -1, |th, c, a, _| {
        let (a, kw) = kwargs(th, a);
        check_args(th, &a, 0, 0)?;
        let zone = kw_get(th, kw, "in")?;
        let v = now(c);
        if let Some(z) = zone {
            apply_zone(th, v, z)?;
        }
        Ok(v)
    });
    def_s(t, "at", -1, s_at);
    def_s(t, "new", -1, s_new_flat);
    jdruby_runtime::call::kwflat_builtin(s_new_flat); // al3: flat `in:` (s_new_flat)
    def_s(t, "local", -1, s_local);
    def_s(t, "mktime", -1, s_local);
    def_s(t, "utc", -1, s_utc);
    def_s(t, "gm", -1, s_utc);
    def(t, "initialize_copy", 1, |th, s, a, _| {
        if s != a[0] {
            let x = tdo(th, a[0])?.clone();
            if let Mode::Fractional(r) = x.mode {
                wb(s, r);
            }
            *tdo(th, s)? = x;
        }
        Ok(s)
    });
    def(t, "to_i", 0, |_, s, _, _| Ok(fix(td(s).sec)));
    def_alias(t, "tv_sec", "to_i");
    def(t, "to_f", 0, |_, s, _, _| Ok(float_new(td(s).sec as f64 + td(s).nsec as f64 / 1e9)));
    // always a Rational (Integer + Rational(0) would collapse to an Integer)
    def(t, "to_r", 0, |th, s, _, _| { let r = subsec_r(th, s)?; let r = if is_integer(r) { rational(th, 0, 1)? } else { r }; let _g = root_scope(); root(r); let w = rational(th, td(s).sec, 1)?; call(th, w, intern("+"), &[r]) });
    def(t, "usec", 0, |_, s, _, _| Ok(fix(td(s).nsec / 1000)));
    def_alias(t, "tv_usec", "usec");
    def(t, "nsec", 0, |_, s, _, _| Ok(fix(td(s).nsec)));
    def_alias(t, "tv_nsec", "nsec");
    def(t, "subsec", 0, |th, s, _, _| subsec_r(th, s));
    def(t, "-", 1, |th, s, a, _| {
        if let Some(o) = typed::<TimeData>(a[0]) {
            let x = td(s);
            if x.sub.0 == 0 && o.sub.0 == 0 {
                return Ok(float_new((x.sec - o.sec) as f64 + (x.nsec - o.nsec) as f64 / 1e9));
            }
            // sub-nanosecond parts: exact difference as num/den ns, then one division
            let den = x.sub.1 as i128 * o.sub.1 as i128;
            let ns = ((x.sec - o.sec) as i128 * 1_000_000_000 + (x.nsec - o.nsec) as i128) * den + x.sub.0 as i128 * o.sub.1 as i128 - o.sub.0 as i128 * x.sub.1 as i128;
            return Ok(float_new(ns as f64 / (den as f64 * 1e9)));
        }
        plus(th, s, a[0], true)
    });
    def(t, "+", 1, |th, s, a, _| plus(th, s, a[0], false));
    // no Time#succ: removed in CRuby 3.x+ ((Time..Time).each must raise "can't iterate from Time")
    // Non-Time operands: CRuby's time_cmp falls back to rb_invcmp (-(other <=> self)), and
    // Time#== is Comparable#== over it, so Time == ActiveSupport::TimeWithZone works.
    def(t, "<=>", 1, |th, s, a, _| match typed::<TimeData>(a[0]) { Some(o) => { let x = td(s); Ok(fix(tcmp(x, o) as i64)) } None => time_invcmp(th, s, a[0]) });
    def(t, "==", 1, |th, s, a, _| {
        if let Some(o) = typed::<TimeData>(a[0]) { return Ok(bool_v(tcmp(td(s), o).is_eq())); }
        // Comparable#==: dynamic `self <=> other` (ActiveSupport's Time#<=> coerces Strings
        // via String#to_datetime: message_metadata_tests JSON round trips)
        if a[0] == s { return Ok(Value::TRUE); }
        let r = call(th, s, intern("<=>"), &[a[0]])?;
        Ok(bool_v(r.is_fixnum() && r.as_fixnum() == 0))
    });
    def(t, "eql?", 1, |_, s, a, _| Ok(bool_v(typed::<TimeData>(a[0]).is_some_and(|o| tcmp(td(s), o).is_eq()))));
    def(t, "hash", 0, |_, s, _, _| { let x = td(s); Ok(fix(((x.sec.wrapping_mul(1_000_000_007) ^ x.nsec) >> 2) & FIXNUM_MAX)) });
    for (n, i) in [("year", 0), ("month", 1), ("mon", 1), ("day", 2), ("mday", 2), ("hour", 3), ("min", 4), ("sec", 5), ("wday", 6), ("yday", 7)] {
        let f: RFn = match i {
            0 => |_, s, _, _| Ok(fix(civil(td(s)).y)),
            1 => |_, s, _, _| Ok(fix(civil(td(s)).m)),
            2 => |_, s, _, _| Ok(fix(civil(td(s)).d)),
            3 => |_, s, _, _| Ok(fix(civil(td(s)).h)),
            4 => |_, s, _, _| Ok(fix(civil(td(s)).mi)),
            5 => |_, s, _, _| Ok(fix(civil(td(s)).s)),
            6 => |_, s, _, _| Ok(fix(civil(td(s)).wday)),
            _ => |_, s, _, _| Ok(fix(civil(td(s)).yday)),
        };
        def(t, n, 0, f);
    }
    for (i, n) in ["sunday?", "monday?", "tuesday?", "wednesday?", "thursday?", "friday?", "saturday?"].iter().enumerate() {
        let f: RFn = match i {
            0 => |_, s, _, _| Ok(bool_v(civil(td(s)).wday == 0)),
            1 => |_, s, _, _| Ok(bool_v(civil(td(s)).wday == 1)),
            2 => |_, s, _, _| Ok(bool_v(civil(td(s)).wday == 2)),
            3 => |_, s, _, _| Ok(bool_v(civil(td(s)).wday == 3)),
            4 => |_, s, _, _| Ok(bool_v(civil(td(s)).wday == 4)),
            5 => |_, s, _, _| Ok(bool_v(civil(td(s)).wday == 5)),
            _ => |_, s, _, _| Ok(bool_v(civil(td(s)).wday == 6)),
        };
        def(t, n, 0, f);
    }
    def(t, "strftime", 1, |th, s, a, _| {
        let fmt = expect_str(th, a[0])?;
        let enc = str_enc(fmt);
        if !crate::string::enc_info(enc).ascii {
            return Err(th.arg_error("format should have ASCII compatible encoding"));
        }
        let b = str_bytes(fmt).to_vec();
        if b.is_empty() {
            crate::kernel::warn_at_caller(th, "strftime called with empty format string", true)?;
            return Ok(str_from_vec(b, enc));
        }
        let z = tz_obj(s);
        let mut cached: Option<(Vec<u8>, u64)> = None;
        let mut output_enc = enc;
        // Run callbacks only for %Z. The zone or the format may be modified
        // from Ruby, so keep copies of the fields used during formatting.
        let time = td(s).clone();
        let result = format_time(&time, &b, |prefix| {
            if !z.truthy() {
                return Ok(zone_of(&time).unwrap_or_default().into_bytes());
            }
            let _guard = root_scope();
            if cached.is_none() {
                let ab = root(zone_abbreviation(th, z, time.sec)?);
                cached = Some((str_bytes(ab).to_vec(), str_enc(ab)));
            }
            let (bytes, src) = cached.as_ref().unwrap();
            let compat = crate::string::enc_compat_bytes(output_enc, prefix, *src, bytes);
            if let Some(e) = compat.filter(|&e| crate::string::enc_info(e).ascii) {
                output_enc = e;
                return Ok(bytes.clone());
            }
            let raw = root(str_from_vec(bytes.clone(), *src));
            let opts = root(hash_new());
            for name in ["invalid", "undef"] {
                hash_set(th, opts, intern(name), intern("replace"))?;
            }
            let value = call_kw(th, raw, intern("encode"), &[crate::string::enc_object(enc), opts], Value::NIL, true)?;
            let value = expect_str(th, value)?;
            cached = Some((str_bytes(value).to_vec(), enc));
            Ok(str_bytes(value).to_vec())
        });
        match result {
            Ok(out) => Ok(str_from_vec(out, output_enc)),
            Err(FormatError::Ruby(e)) => Err(e),
            Err(FormatError::Range) => Err(crate::io::path_error(th, libc::ERANGE, "", &b, enc)),
            Err(FormatError::Invalid) => Err(th.arg_error(format!("invalid format: {}", String::from_utf8_lossy(&b)))),
        }
    });
    // compat11: US-ASCII strings, as CRuby
    def(t, "to_s", 0, |_, s, _, _| Ok(ascii_str(inspect_s(td(s), false))));
    def(t, "inspect", 0, |_, s, _, _| Ok(ascii_str(inspect_s(td(s), true))));
    def(t, "ctime", 0, |_, s, _, _| Ok(str_from_vec(strftime(td(s), b"%a %b %e %H:%M:%S %Y"), ENC_ASCII)));
    def_alias(t, "asctime", "ctime");
    def(t, "utc", 0, |th, s, _, _| { if !matches!(td(s).mode, Mode::Utc) { frozen_check(th, s)?; td(s).mode = Mode::Utc; } Ok(s) });
    def_alias(t, "gmtime", "utc");
    def(t, "utc?", 0, |_, s, _, _| Ok(bool_v(td(s).mode == Mode::Utc)));
    def_alias(t, "gmt?", "utc?");
    def(t, "localtime", -1, |th, s, a, _| {
        check_args(th, a, 0, 1)?;
        apply_zone(th, s, arg(a, 0))?;
        Ok(s)
    });
    def(t, "getlocal", -1, |th, s, a, _| {
        check_args(th, a, 0, 1)?;
        let x = td(s);
        let v = mk(obj_class(s), x.sec, x.nsec, x.mode);
        td(v).sub = x.sub;
        td(v).loc.set(x.loc.get());
        apply_zone(th, v, arg(a, 0))?;
        Ok(v)
    });
    def(t, "getutc", 0, |_, s, _, _| { let x = td(s); let v = mk(obj_class(s), x.sec, x.nsec, Mode::Utc); td(v).sub = x.sub; Ok(v) });
    def(t, "getgm", 0, |_, s, _, _| { let x = td(s); let v = mk(obj_class(s), x.sec, x.nsec, Mode::Utc); td(v).sub = x.sub; Ok(v) });
    for n in ["utc_offset", "gmt_offset", "gmtoff"] {
        def(t, n, 0, |_, s, _, _| Ok(offset_value(td(s))));
    }
    fn zone_value(s: Value) -> Value {
        let z = tz_obj(s);
        if z.truthy() { z } else { zone_of(td(s)).map_or(Value::NIL, ascii_str) }
    }
    def(t, "zone", 0, |_, s, _, _| Ok(zone_value(s)));
    // with a timezone object CRuby asks zone.dst?(time) (false when it does not respond)
    fn dst(th: &mut Thread, s: Value) -> R {
        let z = tz_obj(s);
        if z.truthy() {
            if respond_to(z, intern("dst?"), false) {
                let r = call(th, z, intern("dst?"), &[s])?;
                return Ok(bool_v(r.truthy()));
            }
            return Ok(Value::FALSE);
        }
        Ok(bool_v(td(s).mode == Mode::Local && loc(td(s)).2))
    }
    def(t, "dst?", 0, |th, s, _, _| dst(th, s));
    def(t, "isdst", 0, |th, s, _, _| dst(th, s));
    def(t, "to_a", 0, |th, s, _, _| {
        let c = civil(td(s));
        let isdst = dst(th, s)?;
        Ok(ary_new(vec![fix(c.s), fix(c.mi), fix(c.h), fix(c.d), fix(c.m), fix(c.y), fix(c.wday), fix(c.yday), isdst, zone_value(s)]))
    });
    def(t, "round", -1, |th, s, a, _| round(th, s, a, 0));
    def(t, "floor", -1, |th, s, a, _| round(th, s, a, 1));
    def(t, "ceil", -1, |th, s, a, _| round(th, s, a, 2));
    def(t, "xmlschema", -1, xmlschema);
    def_alias(t, "iso8601", "xmlschema");
    def(t, "deconstruct_keys", 1, |th, s, a, _| {
        // compat11: an Array of keys selects (unknown keys skipped), nil = all
        let want = a[0];
        if !want.is_nil() && !is_array(want) {
            return Err(th.type_error(format!("wrong argument type {} (expected Array or nil)", class_name(obj_class(want)))));
        }
        let c = civil(td(s));
        let _g = root_scope();
        let h = root(hash_new());
        for (k, v) in [("year", fix(c.y)), ("month", fix(c.m)), ("day", fix(c.d)), ("yday", fix(c.yday)), ("wday", fix(c.wday)), ("hour", fix(c.h)), ("min", fix(c.mi)), ("sec", fix(c.s))] {
            hash_set(th, h, intern(k), v)?;
        }
        let ss = subsec_r(th, s)?;
        hash_set(th, h, intern("subsec"), ss)?;
        let isdst = dst(th, s)?;
        hash_set(th, h, intern("dst"), isdst)?;
        hash_set(th, h, intern("zone"), zone_value(s))?;
        if is_array(want) {
            let out = hash_new();
            for k in ary_ref(want).to_vec() {
                if let Some(v) = hash_get(th, h, k)? {
                    hash_set(th, out, k, v)?;
                }
            }
            return Ok(out);
        }
        Ok(h)
    });
    // CRuby's marshal format (time.c time_mdump/time_mload): 8 bytes, two
    // little-endian u32 words with the UTC civil fields and microseconds;
    // nanoseconds below the microsecond and the zone are ivars of the string.
    def_private(t, "_dump", -1, |th, s, a, _| {
        check_args(th, a, 0, 1)?;
        let _g = root_scope();
        let x = td(s).clone();
        let c = civil_at(x.sec, 0);
        let year = c.y.clamp(DUMP_MIN_YEAR, DUMP_MAX_YEAR);
        let usec = x.nsec / 1000;
        let p: u32 = (1 << 31) | (if x.mode == Mode::Utc { 1 << 30 } else { 0 }) | (((year - DUMP_MIN_YEAR) as u32) << 14) | (((c.m - 1) as u32) << 10) | ((c.d as u32) << 5) | c.h as u32;
        let w: u32 = ((c.mi as u32) << 26) | ((c.s as u32) << 20) | usec as u32;
        let mut b = p.to_le_bytes().to_vec();
        b.extend_from_slice(&w.to_le_bytes());
        append_year(&mut b, c.y);
        let out = root(str_from_vec(b, ENC_BINARY));
        for (key, value) in ivar_list(s) {
            ivar_set_raw(out, key, value);
        }
        let sub = (x.nsec % 1000) as i128 * x.sub.1 as i128 + x.sub.0 as i128;
        if sub != 0 {
            ivar_set_raw(out, intern("nano_num"), int_from_i128(sub));
            ivar_set_raw(out, intern("nano_den"), fix(x.sub.1));
        }
        if x.nsec % 1000 != 0 {
            ivar_set_raw(out, intern("submicro"), str_from_vec(submicro_bytes(x.nsec % 1000), ENC_BINARY));
        }
        // time.c time_mdump: every non-UTC Time carries its offset, a Time with a zone name
        // (local or UTC) the zone as a US-ASCII String (compat7: core/marshal/dump_spec)
        if x.mode != Mode::Utc {
            ivar_set_raw(out, intern("offset"), offset_value(&x));
        }
        let zone = zone_value(s);
        let zv = if zone.is_nil() || is_string(zone) {
            zone
        } else {
            call(th, zone, intern("name"), &[])?
        };
        ivar_set_raw(out, intern("zone"), zv);
        Ok(out)
    });
    def_private(singleton_class_of(t).expect("singleton"), "_load", 1, |th, c, a, _| {
        let _g = root_scope();
        let b = str_bytes(expect_str(th, a[0])?).to_vec();
        if b.len() < 8 {
            return Err(th.type_error("marshaled time format differ"));
        }
        let p = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let w = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
        let legacy = p & (1 << 31) == 0;
        let (sec, mut ns, utc) = if legacy {
            (p as i64, w as i64 * 1000, false)
        } else {
            let base = int_to_i64(ivar_get(a[0], intern("year"))).unwrap_or(((p >> 14) & 0xffff) as i64 + DUMP_MIN_YEAR);
            let y = read_year(base, &b[8..]).ok_or_else(|| th.type_error("marshaled time format differ"))?;
            let m = ((p >> 10) & 0xf) as i64;
            let y = y.checked_add(m / 12).ok_or_else(|| th.range_error("time out of range"))?;
            let mon = m % 12 + 1;
            let d = ((p >> 5) & 0x1f) as i64;
            let h = (p & 0x1f) as i64;
            let mi = ((w >> 26) & 0x3f) as i64;
            let s = ((w >> 20) & 0x3f) as i64;
            let us = (w & 0xfffff) as i64;
            let stamp = calendar_seconds(y, mon, d, h, mi, s).ok_or_else(|| th.range_error("time out of range"))?;
            let stamp = if counts_leap_seconds() { leap_timestamp(stamp, s == 60) } else { stamp };
            (stamp, us * 1000, (p >> 30) & 1 == 1)
        };
        let nn = ivar_get(a[0], intern("nano_num"));
        let nd = ivar_get(a[0], intern("nano_den"));
        let mut sub = (0, 1);
        if !legacy && is_integer(nn) && is_integer(nd) && !int_is_neg(nd) && !int_is_zero(nd) {
            if let Some((0, n, f)) = split_units(big_of(nn), big_of(nd), 1) {
                ns += n;
                sub = f;
            }
        } else if !legacy && nn.is_nil() {
            let packed = ivar_get(a[0], intern("submicro"));
            if !packed.is_nil() {
                ns += unpack_submicro(str_bytes(expect_str(th, packed)?));
            }
        }
        let off = if legacy { Value::NIL } else { ivar_get(a[0], intern("offset")) };
        let zone = ivar_get(a[0], intern("zone"));
        let zone = if is_string(zone) && !str_bytes(zone).contains(&0) { zone } else { Value::NIL };
        // a dumped local Time carries offset + zone (time_mdump): when they match this
        // machine's local time at that instant it loads as a local Time again
        let local_again = is_integer(off) && is_string(zone) && {
            let (lo, lz, _) = local_info(sec);
            Some(lo) == int_to_i64(off) && lz.as_bytes() == str_bytes(zone).as_slice()
        };
        let mode = if utc {
            Mode::Utc
        } else if !local_again && (is_integer(off) || typed::<Rat>(off).is_some()) {
            match parse_off(th, off) {
                Ok(mode) => mode.unwrap_or(Mode::Local),
                Err(_) if is_a(th.pending(), vm().c.standard_error) => {
                    th.clear_pending();
                    Mode::Local
                }
                Err(e) => return Err(e),
            }
        } else {
            Mode::Local
        };
        let sec = sec.checked_add(ns.div_euclid(1_000_000_000)).ok_or_else(|| th.range_error("time out of range"))?;
        let time = root(mk(c, sec, ns.rem_euclid(1_000_000_000), mode));
        td(time).sub = sub;
        for (key, value) in ivar_list(a[0]) {
            ivar_set_raw(time, key, value);
        }
        if matches!(mode, Mode::Fixed(_)) && is_string(zone) {
            let z = match call_opt(th, c, intern("find_timezone"), &[zone]) {
                Ok(Some(z)) if z.truthy() => root(z),
                Err(_) if is_a(th.pending(), vm().c.standard_error) => {
                    th.clear_pending();
                    zone
                }
                Err(e) => return Err(e),
                _ => zone,
            };
            if !is_string(z) && respond_to(z, intern("utc_to_local"), false) {
                apply_zone(th, time, z)?;
            } else {
                ivar_set(th, time, intern("__tz"), z)?;
            }
        }
        Ok(time)
    });
}

fn round(th: &mut Thread, s: Value, a: &[Value], kind: u8) -> R {
    check_args(th, a, 0, 1)?;
    let n = if arg(a, 0).is_nil() { 0 } else { expect_int(th, a[0])? };
    if n < 0 { return Err(th.arg_error("negative ndigits given")) }
    let x = td(s);
    if n >= 9 {
        // digits below 1 ns round the kept sub-nanosecond Rational part (CRuby keeps it exact)
        let (num, den) = x.sub;
        let k = n - 9;
        if num == 0 || k > 18 {
            let sub = x.sub;
            let v = mk_like(th, vm().c.time, s, x.sec, x.nsec)?;
            td(v).sub = sub;
            return Ok(v);
        }
        let unit = 10i128.pow(k as u32);
        let scaled = num as i128 * unit;
        let (q, r) = (scaled / den as i128, scaled % den as i128);
        let q = match kind {
            0 => if r * 2 >= den as i128 { q + 1 } else { q },
            1 => q,
            _ => if r > 0 { q + 1 } else { q },
        };
        let (mut sec, mut ns) = (x.sec, x.nsec);
        let sub = if q >= unit {
            ns += 1;
            if ns >= 1_000_000_000 {
                ns -= 1_000_000_000;
                sec = sec.checked_add(1).ok_or_else(|| th.range_error("time out of range"))?;
            }
            (0, 1)
        } else if q == 0 {
            (0, 1)
        } else {
            let (a, b) = (q as i64, unit as i64);
            let g = { let (mut p, mut m) = (a, b); while m != 0 { let t = p % m; p = m; m = t; } p };
            (a / g, b / g)
        };
        let v = mk_like(th, vm().c.time, s, sec, ns)?;
        td(v).sub = sub;
        return Ok(v);
    }
    let unit = 10i64.pow((9 - n) as u32);
    let rem = x.nsec % unit;
    let base = x.nsec - rem;
    let ns = match kind {
        0 => if rem * 2 >= unit { base + unit } else { base },
        1 => base,
        _ => if rem > 0 || x.sub.0 > 0 { base + unit } else { base },
    };
    let sec = x.sec.checked_add(ns.div_euclid(1_000_000_000)).ok_or_else(|| th.range_error("time out of range"))?;
    mk_like(th, vm().c.time, s, sec, ns.rem_euclid(1_000_000_000))
}

fn xmlschema(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 0, 1)?;
    let n = if a.is_empty() { 0 } else { expect_int(th, a[0])?.max(0) as usize };
    let x = td(s);
    let mut out = String::from_utf8(strftime(x, b"%Y-%m-%dT%H:%M:%S")).unwrap();
    if n > 0 {
        let ns = format!("{:09}", x.nsec);
        out.push('.');
        if n <= 9 { out.push_str(&ns[..n]); } else { out.push_str(&ns); out.push_str(&sub_digits(x.sub, n - 9)); }
    }
    if x.mode == Mode::Utc {
        out.push('Z');
    } else {
        out.push_str(&fmt_off(expect_int(th, offset_value(x))?, 1));
    }
    Ok(str_from_vec(out.into_bytes(), ENC_ASCII))
}
