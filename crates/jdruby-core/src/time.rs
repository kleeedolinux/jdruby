//! Time: integer seconds + nanoseconds since the epoch, with a per-object
//! zone mode (UTC, the system local zone through localtime_r/TZ, or a fixed
//! utc offset as from `Time.new(..., "+07:00")` / `localtime("+09:00")`).
use crate::util::*;
use jdruby_runtime::*;

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Utc,
    Local,
    Fixed(i64),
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
        Mode::Local => loc(t).0,
    }
}
fn zone_of(t: &TimeData) -> Option<String> {
    match t.mode {
        Mode::Utc => Some("UTC".into()),
        Mode::Fixed(_) => None,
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
fn civil(t: &TimeData) -> Civil {
    civil_of(t.sec + offset_of(t))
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
        let dec31_wd = (c.wday + (days - c.yday)) % 7;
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
    let c = civil(t);
    let off = offset_of(t);
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < f.len() {
        if f[i] != b'%' || i + 1 >= f.len() {
            out.push(f[i]);
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        let (mut minus, mut under, mut zero, mut upper, mut swap) = (false, false, false, false, false);
        while i < f.len() && b"-_0^#".contains(&f[i]) {
            match f[i] {
                b'-' => minus = true,
                b'_' => under = true,
                b'0' => zero = true,
                b'^' => upper = true,
                _ => swap = true,
            }
            i += 1;
        }
        let mut width: Option<usize> = None;
        while i < f.len() && f[i].is_ascii_digit() {
            width = Some(width.unwrap_or(0) * 10 + (f[i] - b'0') as usize);
            i += 1;
        }
        let mut colons = 0;
        while i < f.len() && f[i] == b':' {
            colons += 1;
            i += 1;
        }
        if i >= f.len() {
            out.extend_from_slice(&f[start..]);
            break;
        }
        let conv = f[i];
        i += 1;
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
            let s = v.abs().to_string();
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
            if upper {
                s = s.to_uppercase();
            }
            if swap {
                s = if s.chars().all(|c| !c.is_lowercase()) { s.to_lowercase() } else { s.to_uppercase() };
            }
            match width {
                Some(w) if s.chars().count() < w => {
                    let pad = if zero { '0' } else { ' ' };
                    let n = w - s.chars().count();
                    format!("{}{}", pad.to_string().repeat(n), s)
                }
                _ => s,
            }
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
                let s = fmt_off(off, colons);
                match width {
                    Some(w) if s.len() < w => {
                        if under || minus {
                            format!("{:>w$}", s, w = w)
                        } else {
                            format!("{}{}{}", &s[..1], "0".repeat(w - s.len()), &s[1..])
                        }
                    }
                    _ => s,
                }
            }
            b'Z' => text(&zone_of(t).unwrap_or_default()),
            b'A' => text(DAY[c.wday as usize]),
            b'a' => text(&DAY[c.wday as usize][..3]),
            b'B' => text(MON[(c.m - 1) as usize]),
            b'b' | b'h' => text(&MON[(c.m - 1) as usize][..3]),
            b'p' => {
                let s = if c.h < 12 { "AM" } else { "PM" };
                if swap { text(&s.to_lowercase()).to_lowercase() } else { text(s) }
            }
            b'P' => text(if c.h < 12 { "am" } else { "pm" }),
            b'u' => num(if c.wday == 0 { 7 } else { c.wday }, 1, b'0'),
            b'w' => num(c.wday, 1, b'0'),
            b'U' => num((c.yday + 6 - c.wday) / 7, 2, b'0'),
            b'W' => num((c.yday + 6 - (c.wday + 6) % 7) / 7, 2, b'0'),
            b'V' => num(iso_week(&c).1, 2, b'0'),
            b'G' => {
                let y = iso_week(&c).0;
                if width.is_some() || minus { num(y, 4, b'0') } else { format!("{:04}", y) }
            }
            b'g' => num(iso_week(&c).0.rem_euclid(100), 2, b'0'),
            b's' => num(t.sec, 1, b'0'),
            b'F' => text(&format!("{}-{:02}-{:02}", if c.y < 0 { format!("-{:04}", -c.y) } else { format!("{:04}", c.y) }, c.m, c.d)),
            b'T' | b'X' => text(&format!("{:02}:{:02}:{:02}", c.h, c.mi, c.s)),
            b'D' | b'x' => text(&format!("{:02}/{:02}/{:02}", c.m, c.d, c.y.rem_euclid(100))),
            b'R' => text(&format!("{:02}:{:02}", c.h, c.mi)),
            b'r' => text(&format!("{:02}:{:02}:{:02} {}", hour12, c.mi, c.s, if c.h < 12 { "AM" } else { "PM" })),
            b'c' => text(&format!("{} {} {:2} {:02}:{:02}:{:02} {:04}", &DAY[c.wday as usize][..3], &MON[(c.m - 1) as usize][..3], c.d, c.h, c.mi, c.s, c.y)),
            b'v' => text(&format!("{:2}-{}-{:04}", c.d, MON[(c.m - 1) as usize][..3].to_uppercase(), c.y)),
            b'+' => text(&format!("{} {} {:2} {:02}:{:02}:{:02} {} {:04}", &DAY[c.wday as usize][..3], &MON[(c.m - 1) as usize][..3], c.d, c.h, c.mi, c.s, zone_of(t).unwrap_or_default(), c.y)),
            b'n' => "\n".into(),
            b't' => "\t".into(),
            b'%' => "%".into(),
            _ => {
                out.extend_from_slice(&f[start..i]);
                continue;
            }
        };
        out.extend_from_slice(piece.as_bytes());
    }
    out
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

/// Timezone object (CRuby "timezone argument": responds to utc_to_local / local_to_utc,
/// e.g. TZInfo::Timezone, ActiveSupport::TimeZone). Approximation: the Time gets the fixed
/// offset the zone has at that instant (Time#zone does not return the object; arithmetic
/// across a DST change keeps the old offset).
fn is_zone_obj(v: Value) -> bool {
    v.is_heap() && !is_string(v) && !is_integer(v) && respond_to(v, intern("utc_to_local"), false)
}
/// wall clock of a Time-like value read as UTC seconds (CRuby reads the fields, not to_i)
fn wall_as_utc(th: &mut Thread, t: Value) -> R<i64> {
    if is_integer(t) {
        return expect_int(th, t);
    }
    let _g = root_scope();
    root(t);
    let mut f = [Value::NIL; 6];
    for (i, n) in ["year", "mon", "day", "hour", "min", "sec"].iter().enumerate() {
        f[i] = root(call(th, t, intern(n), &[])?);
    }
    let u = from_civil(th, vm().c.time, &f, Mode::Utc)?;
    Ok(td(u).sec)
}
/// offset of zone object `z` at the UTC instant `sec`
fn zone_mode_at(th: &mut Thread, z: Value, sec: i64) -> R<Mode> {
    let u = mk(vm().c.time, sec, 0, Mode::Utc);
    let l = call(th, z, intern("utc_to_local"), &[u])?;
    let off = wall_as_utc(th, l)? - sec;
    Ok(Mode::Fixed(off))
}
/// mode for a zone argument at instant `sec` (strings/integers as before, zone objects too)
fn mode_at(th: &mut Thread, z: Value, sec: i64) -> R<Mode> {
    if is_zone_obj(z) { zone_mode_at(th, z, sec) } else { parse_off(th, z) }
}
/// The zone object a Time was made with (kept in a hidden ivar; Mode holds its offset at
/// that instant): Time#zone returns it, arithmetic recomputes the offset through it.
fn tz_obj(t: Value) -> Value {
    ivar_get(t, intern("__tz"))
}
/// sets `t`'s zone from argument `z` (zone object remembered, otherwise forgotten)
fn apply_zone(th: &mut Thread, t: Value, z: Value) -> R<()> {
    let sec = td(t).sec;
    td(t).mode = mode_at(th, z, sec)?;
    fix_local(td(t));
    let keep = if is_zone_obj(z) { z } else { Value::NIL };
    if keep.truthy() || tz_obj(t).truthy() {
        ivar_set(th, t, intern("__tz"), keep)?;
    }
    Ok(())
}
/// new Time at (sec, nsec) in the zone of `like` (zone object: offset recomputed)
fn mk_like(th: &mut Thread, cls: Value, like: Value, sec: i64, nsec: i64) -> R {
    let x = td(like);
    let v = mk(cls, sec, nsec, x.mode);
    let z = tz_obj(like);
    // (an in-place #utc / #localtime turned the mode away from the zone's Fixed offset)
    if z.truthy() && matches!(x.mode, Mode::Fixed(_)) {
        let _g = root_scope();
        root(v);
        apply_zone(th, v, z)?;
    }
    Ok(v)
}
/// Time.new(fields, in: zone_obj): local wall clock -> instant via zone.local_to_utc
fn civil_in_zone(th: &mut Thread, c: Value, a: &[Value], z: Value) -> R {
    let _g = root_scope();
    let w = root(from_civil(th, vm().c.time, a, Mode::Utc)?);
    let ns = td(w).nsec;
    let u = call(th, z, intern("local_to_utc"), &[w])?;
    let sec = wall_as_utc(th, u)?;
    let v = root(mk(c, sec, ns, Mode::Utc));
    apply_zone(th, v, z)?;
    Ok(v)
}

/// utc offset argument: "+HH:MM", "-HHMM", "UTC", "Z", "A".."Z", Integer seconds
fn parse_off(th: &mut Thread, v: Value) -> R<Mode> {
    if v.is_nil() {
        return Ok(Mode::Local);
    }
    if is_integer(v) {
        let o = expect_int(th, v)?;
        if o.abs() >= 86400 {
            return Err(th.arg_error("utc_offset out of range"));
        }
        return Ok(Mode::Fixed(o));
    }
    if is_zone_obj(v) {
        return Err(th.arg_error("timezone objects are not supported yet"));
    }
    // time.c utc_offset_arg: rb_check_string_type (#to_str) first, then num_exact
    // (#to_int for a non-Numeric object)
    if !is_string(v) && v.is_heap() {
        if respond_to(v, intern("to_str"), true) {
            let s = call(th, v, intern("to_str"), &[])?;
            return parse_off(th, s);
        }
        if !is_float(v) && respond_to(v, intern("to_int"), true) && !respond_to(v, intern("to_r"), true) {
            let i = call(th, v, intern("to_int"), &[])?;
            if is_integer(i) {
                return parse_off(th, i);
            }
        }
    }
    // compat11: an exact number (Float, Rational, #to_r) is an offset in seconds (num_exact);
    // whole seconds are kept (a sub-second offset is floored)
    if !is_string(v) && (is_float(v) || (v.is_heap() && respond_to(v, intern("to_r"), true))) {
        let r = call(th, v, intern("to_r"), &[])?;
        let f = call(th, r, intern("floor"), &[])?;
        if is_integer(f) {
            return parse_off(th, f);
        }
    }
    let s = if is_string(v) { str_lossy(v) } else { return Err(th.type_error(format!("can't convert {} into an exact number", class_name(obj_class(v))))) };
    let b = s.as_bytes();
    match s.as_str() {
        "UTC" | "Z" | "-00:00" => return Ok(Mode::Utc),
        _ => {}
    }
    if b.len() == 1 && b[0].is_ascii_uppercase() && b[0] != b'J' {
        let c = b[0];
        let h: i64 = match c {
            b'A'..=b'I' => (c - b'A' + 1) as i64,
            b'K'..=b'M' => (c - b'K' + 10) as i64,
            b'N'..=b'Y' => -((c - b'N' + 1) as i64),
            _ => 0,
        };
        return Ok(if h == 0 { Mode::Utc } else { Mode::Fixed(h * 3600) });
    }
    let bad = |th: &mut Thread| th.arg_error(format!("\"+HH:MM\", \"-HH:MM\", \"UTC\" or \"A\"..\"I\",\"K\"..\"Z\" expected for utc_offset: {}", s));
    if b.len() < 3 || (b[0] != b'+' && b[0] != b'-') {
        return Err(bad(th));
    }
    let sign = if b[0] == b'-' { -1 } else { 1 };
    let rest = &s[1..];
    let parts: Vec<&str> = if rest.contains(':') { rest.split(':').collect() } else if rest.len() == 2 { vec![rest] } else if rest.len() == 4 { vec![&rest[..2], &rest[2..]] } else if rest.len() == 6 { vec![&rest[..2], &rest[2..4], &rest[4..]] } else { return Err(bad(th)) };
    if parts.iter().any(|p| p.len() != 2 || !p.bytes().all(|c| c.is_ascii_digit())) || parts.len() > 3 {
        return Err(bad(th));
    }
    let n: Vec<i64> = parts.iter().map(|p| p.parse().unwrap()).collect();
    // compat11: minutes/seconds above 59 are a format error, hours above 23 out of range
    if n.get(1).is_some_and(|&m| m > 59) || n.get(2).is_some_and(|&x| x > 59) {
        return Err(bad(th));
    }
    if n[0] > 23 {
        return Err(th.arg_error("utc_offset out of range"));
    }
    Ok(Mode::Fixed(sign * (n[0] * 3600 + n.get(1).copied().unwrap_or(0) * 60 + n.get(2).copied().unwrap_or(0))))
}

/// seconds value (Integer/Float/Rational/String) -> (whole, nanoseconds)
fn sec_ns(th: &mut Thread, v: Value) -> R<(i64, i64)> {
    if is_integer(v) {
        return Ok((expect_int(th, v)?, 0));
    }
    if is_float(v) {
        let f = float_val(v);
        if !f.is_finite() {
            return Err(th.raise(vm().c.float_domain_error, &float_to_s(f)));
        }
        let w = f.floor();
        return Ok((w as i64, ((f - w) * 1e9).round() as i64));
    }
    if is_string(v) {
        let s = str_lossy(v);
        let st = s.trim();
        if let Ok(i) = st.parse::<i64>() {
            return Ok((i, 0));
        }
        // CRuby obj2subsecx: a String second is rb_str_to_inum(str, 10, TRUE) - "1.5" raises
        return Err(th.arg_error(format!("invalid value for Integer(): {}", str_inspect(v))));
    }
    // Rational and others: floor + fraction * 1e9; a non-Numeric (and nil) is a TypeError
    // like CRuby's num_exact ("can't convert Object into an exact number")
    // (CRuby num_exact: anything that responds to #to_r is accepted, e.g.
    // ActiveSupport::Duration through respond_to_missing?)
    // compat12: a Numeric without #to_r (ActiveSupport::Duration::Scalar) goes through
    // rb_check_to_int (Numeric#to_int) like CRuby, not through a missing #to_r
    let to_r = v.truthy() && (is_a(v, vm().c.rational) || is_float(v) || call_str(th, v, "respond_to?", &[intern("to_r")])?.truthy());
    // num_exact: an object without #to_r but with #to_int (rb_check_to_int)
    if !to_r && v.is_heap() && respond_to(v, intern("to_int"), true) {
        let i = call(th, v, intern("to_int"), &[])?;
        if is_integer(i) {
            return Ok((expect_int(th, i)?, 0));
        }
    }
    if !to_r {
        let n = if v.is_nil() { "nil".to_string() } else { class_name(obj_class(v)) };
        return Err(th.type_error(format!("can't convert {} into an exact number", n)));
    }
    // compat11: the exact value through #to_r (a mock answering only #to_r)
    let v = if is_a(v, vm().c.rational) || is_float(v) { v } else { call(th, v, intern("to_r"), &[])? };
    let (wi, ns, _) = rational_sec_ns(th, v)?;
    Ok((wi, ns))
}
/// An exact (#to_r) seconds value -> whole seconds, nanoseconds (floored, as CRuby) and the
/// part below a nanosecond as (num, den) of a nanosecond ((0, 1) when none or too wide).
fn rational_sec_ns(th: &mut Thread, v: Value) -> R<(i64, i64, (i64, i64))> {
    let _g = root_scope();
    let w = root(call(th, v, intern("floor"), &[])?);
    let wi = expect_int(th, w)?;
    let fr = root(call(th, v, intern("-"), &[w])?);
    let nsr = root(call(th, fr, intern("*"), &[fix(1_000_000_000)])?);
    let nsf = root(call(th, nsr, intern("floor"), &[])?);
    let ns = expect_int(th, nsf)?;
    let rem = root(call(th, nsr, intern("-"), &[nsf])?);
    let mut sub = (0, 1);
    if rem.is_heap() && class_name(obj_class(rem)) == "Rational" {
        let (n, d) = (call(th, rem, intern("numerator"), &[])?, call(th, rem, intern("denominator"), &[])?);
        if n.is_fixnum() && d.is_fixnum() && n.as_fixnum() > 0 && d.as_fixnum() > 0 {
            sub = (n.as_fixnum(), d.as_fixnum());
        }
    }
    Ok((wi, ns, sub))
}
/// sec_ns plus the sub-nanosecond part of a Rational (only Rationals carry one).
fn sec_ns_sub(th: &mut Thread, v: Value) -> R<(i64, i64, (i64, i64))> {
    if v.is_heap() && class_name(obj_class(v)) == "Rational" {
        return rational_sec_ns(th, v);
    }
    // a Float with a fraction is converted exactly (CRuby: Time.at(1.9).nsec == 899999999,
    // Time + 0.1234560001 keeps its digits below the nanosecond)
    if is_float(v) && float_val(v).is_finite() && float_val(v).fract() != 0.0 {
        let r = call(th, v, intern("to_r"), &[])?;
        return rational_sec_ns(th, r);
    }
    let (s, n) = sec_ns(th, v)?;
    Ok((s, n, (0, 1)))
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
            let (s, n, f) = sec_ns_sub(th, v)?;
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
    let local = days_from_civil(p[0], p[1], p[2]) * 86400 + p[3] * 3600 + p[4] * 60 + p[5];
    let sec = match mode {
        Mode::Utc => local,
        Mode::Fixed(o) => local - o,
        Mode::Local => {
            // the offsets in effect half a day before/after: a wall clock solves
            // `local_info(local - o).0 == o` for 0, 1 or 2 of them. Ambiguous (DST end):
            // the later instant, as CRuby; skipped (DST start): the pre-gap offset, so
            // 02:30 in a 02:00->03:00 gap becomes 03:30 (mktime / CRuby)
            let early = local_info(local - 43200 - local_info(local).0).0;
            let late = local_info(local + 43200 - local_info(local).0).0;
            let ok = |o: i64| local_info(local - o).0 == o;
            match (ok(early), ok(late)) {
                (true, true) => (local - early).max(local - late),
                (true, false) => local - early,
                (false, true) => local - late,
                (false, false) => local - early,
            }
        }
    };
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
            Some(p) if !p.is_nil() => expect_int(th, p)?.max(0) as usize,
            _ => 9,
        };
        return parse_new_string(th, c, a[0], inz, precision);
    }
    if a.len() > 7 {
        return Err(th.arg_error(format!("wrong number of arguments (given {}, expected 0..7)", a.len())));
    }
    let zarg = match (a.get(6), inz) {
        (Some(&z), _) if !z.is_nil() => Some(z),
        (_, z) => z,
    };
    if let Some(z) = zarg.filter(|&z| is_zone_obj(z)) {
        return civil_in_zone(th, c, &a[..a.len().min(6)], z);
    }
    let mode = match (a.get(6), inz) {
        (Some(&z), _) if !z.is_nil() => parse_off(th, z)?,
        (_, Some(z)) => parse_off(th, z)?,
        _ => Mode::Local,
    };
    from_civil(th, c, &a[..a.len().min(6)], mode)
}
/// Time.new("2001-02-03 04:05:06.5 +07:00") (Ruby 3.3)
fn parse_new_string(th: &mut Thread, c: Value, s: Value, inz: Option<Value>, precision: usize) -> R {
    let st = str_lossy(s);
    let b = st.trim().as_bytes().to_vec();
    let bad = |th: &mut Thread| th.arg_error(format!("can't parse: {}", str_inspect(s)));
    let mut i = 0;
    let rd = |i: &mut usize, n: usize| -> Option<i64> {
        let st = *i;
        while *i < b.len() && b[*i].is_ascii_digit() && *i - st < n {
            *i += 1;
        }
        if *i == st { None } else { std::str::from_utf8(&b[st..*i]).ok()?.parse().ok() }
    };
    let y = rd(&mut i, 10).ok_or_else(|| bad(th))?;
    // a String of just the year: Jan 1 of that year (time.c time_init_parse)
    if i >= b.len() && i >= 4 {
        let mode = match inz {
            Some(z) => parse_off(th, z)?,
            None => Mode::Local,
        };
        return from_civil(th, c, &[fix(y)], mode);
    }
    if i >= b.len() || i < 4 {
        return Err(if i < 4 { th.arg_error(format!("year must be 4 or more digits: {}", &st[..i.min(st.len())])) } else { th.arg_error("no time information") });
    }
    let mut f = [fix(y), Value::NIL, Value::NIL, Value::NIL, Value::NIL, Value::NIL];
    let seps = [b'-', b'-', b' ', b':', b':'];
    for k in 0..5 {
        if i >= b.len() {
            break;
        }
        let ok = b[i] == seps[k] || (k == 2 && b[i] == b'T');
        if !ok {
            break;
        }
        i += 1;
        let v = rd(&mut i, 2).ok_or_else(|| bad(th))?;
        f[k + 1] = fix(v);
    }
    if f[3].is_nil() {
        return Err(th.arg_error("no time information"));
    }
    // fraction: kept to `precision:` digits (default 9, nanoseconds), as time.c
    let mut ns = 0i64;
    if i < b.len() && b[i] == b'.' {
        let st2 = i + 1;
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let digs = &b[st2..i];
        let keep = digs.len().min(precision.min(9));
        for k in 0..9 {
            ns = ns * 10 + if k < keep { (digs[k] - b'0') as i64 } else { 0 };
        }
    }
    while i < b.len() && b[i] == b' ' {
        i += 1;
    }
    let mode = if i < b.len() {
        let z = str_from(std::str::from_utf8(&b[i..]).unwrap());
        parse_off(th, z)?
    } else if let Some(z) = inz {
        parse_off(th, z)?
    } else {
        Mode::Local
    };
    let t = from_civil(th, c, &f, mode)?;
    td(t).nsec = ns;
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
    add_usec_arg(th, t, a.get(6).copied())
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
fn add_usec_arg(th: &mut Thread, t: Value, u: Option<Value>) -> R {
    let Some(u) = u.filter(|u| !u.is_nil()) else { return Ok(t) };
    let u = if is_string(u) { call(th, u, intern("to_r"), &[])? } else { u };
    if u.is_heap() && class_name(obj_class(u)) == "Rational" {
        // exact: usec/1e6 seconds, the part below 1 ns kept (time.rb Time.parse of
        // "...00.123456789123456789Z" passes a Rational usec; compat5, oj odd_xml_time)
        let secs = call(th, u, intern("quo"), &[Value::fixnum(1_000_000)])?;
        let (s, ns, sub) = sec_ns_sub(th, secs)?;
        let d = td(t);
        let (carry, sub) = sub_add(d.sub, sub);
        let n = d.nsec + ns + carry;
        d.sec += s + n.div_euclid(1_000_000_000);
        d.nsec = n.rem_euclid(1_000_000_000);
        d.sub = sub;
        return Ok(t);
    }
    let (whole, frac_ns) = sec_ns(th, u)?; // whole microseconds + fraction (as ns of a second-unit)
    let add = whole * 1000 + frac_ns / 1_000_000;
    let d = td(t);
    let n = d.nsec + add;
    d.sec += n.div_euclid(1_000_000_000);
    d.nsec = n.rem_euclid(1_000_000_000);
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
    add_usec_arg(th, t, a.get(6).copied())
}
fn s_at(th: &mut Thread, c: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 1, 3)?;
    let inz = kw_get(th, kw, "in")?;
    let (mut sec, mut ns, mode, mut frac) = if let Some(t) = typed::<TimeData>(a[0]) { (t.sec, t.nsec, t.mode, t.sub) } else {
        let (s, n, sb) = sec_ns_sub(th, a[0])?;
        (s, n, Mode::Local, sb)
    };
    if let Some(&sub) = a.get(1) {
        let unit = a.get(2).map(|u| sym_str(*u)).unwrap_or_else(|| "microsecond".into());
        let mul: i64 = match &*unit {
            "millisecond" => 1_000_000,
            "usec" | "microsecond" => 1000,
            "nsec" | "nanosecond" => 1,
            _ => return Err(th.arg_error(format!("unexpected unit: {}", unit))),
        };
        if is_integer(sub) {
            ns += expect_int(th, sub)? * mul;
        } else if sub.is_heap() && class_name(obj_class(sub)) == "Rational" {
            // exact: sub * unit nanoseconds, the part below 1 ns kept in `frac`
            let x = call(th, sub, intern("*"), &[fix(mul)])?;
            let x = call(th, x, intern("/"), &[fix(1_000_000_000)])?;
            let (s2, n2, f2) = rational_sec_ns(th, x)?;
            let (carry, f) = sub_add(frac, f2);
            frac = f;
            sec += s2;
            ns += n2 + carry;
        } else {
            let f = expect_f64(th, sub)?;
            ns += (f * mul as f64).round() as i64;
        }
        sec += ns.div_euclid(1_000_000_000);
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
    let (ds, dn, dsub) = sec_ns_sub(th, d)?;
    let t = td(s);
    // -(ds s + dn ns + n/d ns) = -ds s + (-dn - 1) ns + (d - n)/d ns
    let (ds, dn, dsub) = match (neg, dsub) {
        (false, _) => (ds, dn, dsub),
        (true, (0, _)) => (-ds, -dn, (0, 1)),
        (true, (n, den)) => (-ds, -dn - 1, (den - n, den)),
    };
    let (carry, sub) = sub_add(t.sub, dsub);
    let (sec, ns) = (t.sec + ds, t.nsec + dn + carry);
    let (sec, ns) = (sec + ns.div_euclid(1_000_000_000), ns.rem_euclid(1_000_000_000));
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
    def_s(t, "now", -1, |th, c, a, _| { let (_, kw) = kwargs(th, a); let v = now(c); if let Some(z) = kw_get(th, kw, "in")? { apply_zone(th, v, z)?; } Ok(v) });
    def_s(t, "at", -1, s_at);
    def_s(t, "new", -1, s_new_flat);
    jdruby_runtime::call::kwflat_builtin(s_new_flat); // al3: flat `in:` (s_new_flat)
    def_s(t, "local", -1, s_local);
    def_s(t, "mktime", -1, s_local);
    def_s(t, "utc", -1, s_utc);
    def_s(t, "gm", -1, s_utc);
    def(t, "initialize_copy", 1, |_, s, a, _| { let o = td(a[0]); let n = td(s); n.sec = o.sec; n.nsec = o.nsec; n.mode = o.mode; n.loc = o.loc.clone(); n.sub = o.sub; Ok(s) });
    def(t, "to_i", 0, |_, s, _, _| Ok(fix(td(s).sec)));
    def(t, "tv_sec", 0, |_, s, _, _| Ok(fix(td(s).sec)));
    def(t, "to_f", 0, |_, s, _, _| Ok(float_new(td(s).sec as f64 + td(s).nsec as f64 / 1e9)));
    // always a Rational (Integer + Rational(0) would collapse to an Integer)
    def(t, "to_r", 0, |th, s, _, _| { let r = subsec_r(th, s)?; let r = if is_integer(r) { rational(th, 0, 1)? } else { r }; let _g = root_scope(); root(r); let w = rational(th, td(s).sec, 1)?; call(th, w, intern("+"), &[r]) });
    def(t, "usec", 0, |_, s, _, _| Ok(fix(td(s).nsec / 1000)));
    def(t, "tv_usec", 0, |_, s, _, _| Ok(fix(td(s).nsec / 1000)));
    def(t, "nsec", 0, |_, s, _, _| Ok(fix(td(s).nsec)));
    def(t, "tv_nsec", 0, |_, s, _, _| Ok(fix(td(s).nsec)));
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
        if !is_string(a[0]) {
            let _ = expect_string(th, a[0])?;
        }
        let enc = str_enc(a[0]);
        let mut b = str_bytes(a[0]).to_vec();
        // timezone object (Time.new(..., in: zone)): %Z is zone.abbr(time), else zone.name,
        // else zone.to_s (CRuby rb_time_zone_abbreviation); substituted before formatting
        let z = tz_obj(s);
        if z.truthy() && matches!(td(s).mode, Mode::Fixed(_)) && b.windows(2).any(|w| w == b"%Z") {
            let ab = if respond_to(z, intern("abbr"), false) {
                call(th, z, intern("abbr"), &[s])?
            } else if respond_to(z, intern("name"), false) {
                call(th, z, intern("name"), &[])?
            } else {
                call(th, z, intern("to_s"), &[])?
            };
            let ab = if is_string(ab) { str_lossy(ab).replace('%', "%%") } else { String::new() };
            let mut o = Vec::with_capacity(b.len());
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'%' && i + 1 < b.len() {
                    if b[i + 1] == b'Z' {
                        o.extend_from_slice(ab.as_bytes());
                    } else {
                        o.extend_from_slice(&b[i..i + 2]);
                    }
                    i += 2;
                } else {
                    o.push(b[i]);
                    i += 1;
                }
            }
            b = o;
        }
        Ok(str_from_vec(strftime(td(s), &b), if enc == ENC_BINARY { ENC_UTF8 } else { enc }))
    });
    // compat11: US-ASCII strings, as CRuby
    def(t, "to_s", 0, |_, s, _, _| Ok(ascii_str(inspect_s(td(s), false))));
    def(t, "inspect", 0, |_, s, _, _| Ok(ascii_str(inspect_s(td(s), true))));
    def(t, "ctime", 0, |_, s, _, _| Ok(str_from_vec(strftime(td(s), b"%a %b %e %H:%M:%S %Y"), ENC_UTF8)));
    def(t, "asctime", 0, |_, s, _, _| Ok(str_from_vec(strftime(td(s), b"%a %b %e %H:%M:%S %Y"), ENC_UTF8)));
    def(t, "utc", 0, |th, s, _, _| { if !matches!(td(s).mode, Mode::Utc) { frozen_check(th, s)?; td(s).mode = Mode::Utc; } Ok(s) });
    def(t, "gmtime", 0, |th, s, _, _| { if !matches!(td(s).mode, Mode::Utc) { frozen_check(th, s)?; td(s).mode = Mode::Utc; } Ok(s) });
    def(t, "utc?", 0, |_, s, _, _| Ok(bool_v(td(s).mode == Mode::Utc)));
    def(t, "gmt?", 0, |_, s, _, _| Ok(bool_v(td(s).mode == Mode::Utc)));
    def(t, "localtime", -1, |th, s, a, _| { apply_zone(th, s, a.first().copied().unwrap_or(Value::NIL))?; Ok(s) });
    def(t, "getlocal", -1, |th, s, a, _| { let x = td(s); let v = mk(obj_class(s), x.sec, x.nsec, x.mode); td(v).sub = x.sub; let _g = root_scope(); root(v); apply_zone(th, v, a.first().copied().unwrap_or(Value::NIL))?; Ok(v) });
    def(t, "getutc", 0, |_, s, _, _| { let x = td(s); let v = mk(obj_class(s), x.sec, x.nsec, Mode::Utc); td(v).sub = x.sub; Ok(v) });
    def(t, "getgm", 0, |_, s, _, _| { let x = td(s); let v = mk(obj_class(s), x.sec, x.nsec, Mode::Utc); td(v).sub = x.sub; Ok(v) });
    for n in ["utc_offset", "gmt_offset", "gmtoff"] {
        def(t, n, 0, |_, s, _, _| Ok(fix(offset_of(td(s)))));
    }
    def(t, "zone", 0, |_, s, _, _| { let z = tz_obj(s); if z.truthy() && matches!(td(s).mode, Mode::Fixed(_)) { return Ok(z); } Ok(zone_of(td(s)).map_or(Value::NIL, ascii_str)) });
    // with a timezone object CRuby asks zone.dst?(time) (false when it does not respond)
    fn dst(th: &mut Thread, s: Value) -> R {
        let z = tz_obj(s);
        if z.truthy() && matches!(td(s).mode, Mode::Fixed(_)) {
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
    def(t, "to_a", 0, |_, s, _, _| {
        let x = td(s);
        let c = civil(x);
        let isdst = x.mode == Mode::Local && loc(x).2;
        let out = ary_new(vec![fix(c.s), fix(c.mi), fix(c.h), fix(c.d), fix(c.m), fix(c.y), fix(c.wday), fix(c.yday), bool_v(isdst)]);
        ary_push(out, zone_of(x).map_or(Value::NIL, str_from));
        Ok(out)
    });
    def(t, "round", -1, |th, s, a, _| round(th, s, a, 0));
    def(t, "floor", -1, |th, s, a, _| round(th, s, a, 1));
    def(t, "ceil", -1, |th, s, a, _| round(th, s, a, 2));
    def(t, "xmlschema", -1, xmlschema);
    def(t, "iso8601", -1, xmlschema);
    def(t, "deconstruct_keys", 1, |th, s, a, _| {
        // compat11: an Array of keys selects (unknown keys skipped), nil = all
        let want = a[0];
        if !want.is_nil() && !is_array(want) {
            return Err(th.type_error(format!("wrong argument type {} (expected Array or nil)", class_name(obj_class(want)))));
        }
        let x = td(s);
        let c = civil(x);
        let h = hash_new();
        for (k, v) in [("year", fix(c.y)), ("month", fix(c.m)), ("day", fix(c.d)), ("yday", fix(c.yday)), ("wday", fix(c.wday)), ("hour", fix(c.h)), ("min", fix(c.mi)), ("sec", fix(c.s))] {
            hash_set(th, h, intern(k), v)?;
        }
        let ss = if x.nsec == 0 { fix(0) } else { rational(th, x.nsec, 1_000_000_000)? };
        hash_set(th, h, intern("subsec"), ss)?;
        hash_set(th, h, intern("dst"), bool_v(x.mode == Mode::Local && loc(x).2))?;
        let z = zone_of(x).map_or(Value::NIL, str_from);
        hash_set(th, h, intern("zone"), z)?;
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
    def_private(t, "_dump", -1, |_, s, _, _| {
        let x = td(s);
        let c = civil_of(x.sec);
        let usec = x.nsec / 1000;
        let p: u32 = (1 << 31) | (if x.mode == Mode::Utc { 1 << 30 } else { 0 }) | (((c.y - 1900) as u32 & 0xffff) << 14) | (((c.m - 1) as u32) << 10) | ((c.d as u32) << 5) | c.h as u32;
        let w: u32 = ((c.mi as u32) << 26) | ((c.s as u32) << 20) | usec as u32;
        let mut b = p.to_le_bytes().to_vec();
        b.extend_from_slice(&w.to_le_bytes());
        let out = str_from_vec(b, ENC_BINARY);
        let sub = x.nsec % 1000;
        if sub != 0 {
            ivar_set_raw(out, intern("nano_num"), fix(sub));
            ivar_set_raw(out, intern("nano_den"), fix(1));
        }
        // time.c time_mdump: every non-UTC Time carries its offset, a Time with a zone name
        // (local or UTC) the zone as a US-ASCII String (compat7: core/marshal/dump_spec)
        if x.mode != Mode::Utc {
            ivar_set_raw(out, intern("offset"), fix(offset_of(x)));
        }
        let zv = match zone_of(x) {
            Some(z) => {
                let zs = str_from(z);
                set_kbits(zs, (kbits(zs) & !0xff) | ENC_ASCII);
                zs
            }
            None => Value::NIL,
        };
        ivar_set_raw(out, intern("zone"), zv);
        Ok(out)
    });
    def_private(singleton_class_of(t).expect("singleton"), "_load", 1, |th, c, a, _| {
        if !is_string(a[0]) {
            return Err(th.type_error("marshaled time format differ"));
        }
        let b = str_bytes(a[0]).to_vec();
        if b.len() != 8 {
            return Err(th.type_error("marshaled time format differ"));
        }
        let p = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let w = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
        let (sec, mut ns, utc) = if p & (1 << 31) == 0 {
            (p as i64, w as i64 * 1000, false)
        } else {
            let y = ((p >> 14) & 0xffff) as i64 + 1900;
            let mon = ((p >> 10) & 0xf) as i64 + 1;
            let d = ((p >> 5) & 0x1f) as i64;
            let h = (p & 0x1f) as i64;
            let mi = ((w >> 26) & 0x3f) as i64;
            let s = ((w >> 20) & 0x3f) as i64;
            let us = (w & 0xfffff) as i64;
            (days_from_civil(y, mon, d) * 86400 + h * 3600 + mi * 60 + s, us * 1000, (p >> 30) & 1 == 1)
        };
        let nn = ivar_get(a[0], intern("nano_num"));
        let nd = ivar_get(a[0], intern("nano_den"));
        if is_integer(nn) && is_integer(nd) && nd.as_fixnum() != 0 {
            ns += nn.as_fixnum() / nd.as_fixnum();
        }
        let off = ivar_get(a[0], intern("offset"));
        let zone = ivar_get(a[0], intern("zone"));
        // a dumped local Time carries offset + zone (time_mdump): when they match this
        // machine's local time at that instant it loads as a local Time again
        let local_again = is_integer(off) && is_string(zone) && {
            let (lo, lz, _) = local_info(sec);
            lo == off.as_fixnum() && lz.as_bytes() == str_bytes(zone).as_slice()
        };
        let mode = if utc { Mode::Utc } else if local_again { Mode::Local } else if is_integer(off) { Mode::Fixed(off.as_fixnum()) } else { Mode::Local };
        Ok(mk(c, sec, ns, mode))
    });
}

fn round(th: &mut Thread, s: Value, a: &[Value], kind: u8) -> R {
    let n = if a.is_empty() { 0 } else { expect_int(th, a[0])? };
    let x = td(s);
    if n >= 9 {
        // digits below 1 ns round the kept sub-nanosecond Rational part (CRuby keeps it exact)
        let (num, den) = x.sub;
        let k = (n - 9) as u32;
        if num == 0 || k >= 18 {
            let v = mk(vm().c.time, x.sec, x.nsec, x.mode);
            td(v).sub = x.sub;
            return Ok(v);
        }
        let unit = 10i128.pow(k);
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
            if ns >= 1_000_000_000 { ns -= 1_000_000_000; sec += 1; }
            (0, 1)
        } else if q == 0 {
            (0, 1)
        } else {
            let (a, b) = (q as i64, unit as i64);
            let g = { let (mut p, mut m) = (a, b); while m != 0 { let t = p % m; p = m; m = t; } p };
            (a / g, b / g)
        };
        let v = mk(vm().c.time, sec, ns, x.mode);
        td(v).sub = sub;
        return Ok(v);
    }
    let unit = 10i64.pow((9 - n.max(0)) as u32);
    let rem = x.nsec % unit;
    let base = x.nsec - rem;
    let ns = match kind {
        0 => if rem * 2 >= unit { base + unit } else { base },
        1 => base,
        _ => if rem > 0 || x.sub.0 > 0 { base + unit } else { base },
    };
    let (sec, ns) = if ns >= 1_000_000_000 { (x.sec + 1, ns - 1_000_000_000) } else { (x.sec, ns) };
    Ok(mk(vm().c.time, sec, ns, x.mode))
}

fn xmlschema(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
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
        out.push_str(&fmt_off(offset_of(x), 1));
    }
    Ok(str_from(out))
}
