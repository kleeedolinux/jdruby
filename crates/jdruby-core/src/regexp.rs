//! Regexp and MatchData on Onigmo-compatible Oniguruma (`onig` crate, Ruby syntax).
use crate::util::*;
use jdruby_runtime::*;
use onig::{EncodedBytes, Regex, RegexOptions, Region, SearchOptions, Syntax};

pub const OPT_I: i64 = 1;
pub const OPT_X: i64 = 2;
pub const OPT_M: i64 = 4;
pub const OPT_N: i64 = 32;
pub const OPT_FIXED: i64 = 16;
/// Bits 24..27 of `Re::opts`: fixed encoding of the pattern (1 UTF-8, 2 EUC-JP, 3 Windows-31J,
/// 4 BINARY); not part of `Regexp#options`.
pub const LIT_ENC_SHIFT: i64 = 24;
/// Source contains `\xHH` / octal / `\M-` escapes producing a byte >= 0x80.
fn has_high_escape(src: &[u8]) -> bool {
    let mut i = 0;
    while i + 1 < src.len() {
        if src[i] == b'\\' {
            let c = src[i + 1];
            if c == b'x' {
                let h: Vec<u8> = src[i + 2..].iter().take(2).copied().take_while(u8::is_ascii_hexdigit).collect();
                if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&h).unwrap_or("0"), 16) {
                    if !h.is_empty() && v >= 0x80 {
                        return true;
                    }
                }
            } else if (b'0'..=b'7').contains(&c) {
                let o: Vec<u8> = src[i + 1..].iter().take(3).copied().take_while(|d| (b'0'..=b'7').contains(d)).collect();
                if o.len() == 3 && u16::from_str_radix(std::str::from_utf8(&o).unwrap(), 8).unwrap_or(0) >= 0x80 {
                    return true;
                }
            } else if c == b'M' && src.get(i + 2) == Some(&b'-') {
                return true;
            }
            i += 2;
            continue;
        }
        i += 1;
    }
    false
}
/// A Unicode escape fixes the encoding only for a non-ASCII code point.
fn has_u_escape(src: &[u8]) -> bool {
    let mut i = 0;
    while i + 1 < src.len() {
        if src[i] == b'\\' {
            if src[i + 1] == b'u' {
                let tail = &src[i + 2..];
                let hex = |digits: &[u8]| std::str::from_utf8(digits).ok().and_then(|s| u32::from_str_radix(s, 16).ok()).is_some_and(|n| n > 127);
                if let Some(rest) = tail.strip_prefix(b"{") {
                    let end = rest.iter().position(|&b| b == b'}').unwrap_or(rest.len());
                    if rest[..end].split(u8::is_ascii_whitespace).any(hex) { return true; }
                } else if tail.get(..4).is_some_and(hex) {
                    return true;
                }
            }
            i += 2;
            continue;
        }
        i += 1;
    }
    false
}
/// Regexp#== (CRuby rb_reg_equal): same source, i/x/m options and encoding; /n itself is
/// not compared.
fn re_equal(a: Value, b: Value) -> bool {
    if a == b {
        return true;
    }
    let (Some(x), Some(y)) = (typed::<Re>(a), typed::<Re>(b)) else { return false };
    x.src == y.src && (x.opts & 7) == (y.opts & 7) && re_enc(x) == re_enc(y) && re_fixed(x) == re_fixed(y)
}
/// Explicit regexp encoding (Regexp.new of a String in another encoding, or with
/// FIXEDENCODING): encoding index + 1 kept in opts bits 40..56.
pub const XENC_SHIFT: i64 = 40;
pub fn xenc(opts: i64) -> Option<u64> {
    let v = (opts >> XENC_SHIFT) & 0xffff;
    (v != 0).then(|| (v - 1) as u64)
}
pub fn with_xenc(opts: i64, e: u64) -> i64 {
    (opts & !(0xffff << XENC_SHIFT)) | (((e + 1) as i64) << XENC_SHIFT) | OPT_FIXED
}
fn re_fixed(r: &Re) -> bool {
    let non_ascii = !(r.src.is_ascii() && !has_high_escape(&r.src));
    // /à/n: a non-ASCII /n regexp is fixed to ASCII-8BIT (options NOENCODING|FIXEDENCODING)
    r.opts & OPT_FIXED != 0 || (r.opts & OPT_N == 0 && (has_u_escape(&r.src) || non_ascii)) || (r.opts & OPT_N != 0 && non_ascii)
}
/// The regexp's encoding (computed once at compile: src and opts never change).
fn re_enc(r: &Re) -> u64 {
    r.enc
}
fn re_enc_of(src: &[u8], opts: i64) -> u64 {
    struct R<'a> {
        src: &'a [u8],
        opts: i64,
    }
    let r = R { src, opts };
    if let Some(e) = xenc(r.opts) {
        return e;
    }
    let ascii = r.src.is_ascii() && !has_high_escape(r.src);
    match (r.opts >> LIT_ENC_SHIFT) & 0xf {
        1 => return ENC_UTF8,
        2 => return crate::string::enc_index_by_name("EUC-JP").unwrap_or(ENC_UTF8),
        3 => return crate::string::enc_index_by_name("Windows-31J").unwrap_or(ENC_UTF8),
        4 => return ENC_BINARY,
        _ => {}
    }
    if r.opts & OPT_FIXED != 0 || (r.opts & OPT_N == 0 && has_u_escape(&r.src)) {
        ENC_UTF8
    } else if ascii {
        ENC_ASCII
    } else if r.opts & OPT_N != 0 {
        ENC_BINARY
    } else {
        ENC_UTF8
    }
}

pub struct Re {
    pub re: Regex,
    pub src: Vec<u8>,
    pub opts: i64,
    pub names: Vec<(String, usize)>,
    /// Byte-wise variant used on BINARY strings when the pattern has no fixed
    /// encoding (CRuby recompiles such a regexp for the string's encoding).
    pub bin: std::sync::OnceLock<Option<Regex>>,
    /// Variant compiled in the regexp's UTF-16/32 encoding (src is kept as UTF-8).
    pub wide: std::sync::OnceLock<Option<Regex>>,
    /// An ASCII pattern compiled for Shift_JIS (kind 3) / EUC-JP (kind 2) subjects, so it
    /// matches whole multibyte characters (faraday Utils.escape on Shift_JIS)
    pub mb: std::sync::OnceLock<Option<(Regex, i64)>>,
    /// cg28: re_enc_of(src, opts), cached (it scanned the source on every match).
    pub enc: u64,
    /// CRuby prepares a /n pattern for the current subject encoding.
    /// Keep this separately from the encoding reported by Regexp#encoding.
    prepared_enc: std::sync::atomic::AtomicU64,
    /// Per-pattern timeout in seconds. None inherits Regexp.timeout.
    timeout: Option<f64>,
}
/// enc_bytes_k code of a wide Unicode encoding: 6/7 UTF-16 LE/BE, 8/9 UTF-32 LE/BE.
fn wide_kind(enc: u64) -> Option<i64> {
    match crate::string::enc_info(enc).name {
        "UTF-16LE" => Some(6),
        "UTF-16BE" => Some(7),
        "UTF-32LE" => Some(8),
        "UTF-32BE" => Some(9),
        _ => None,
    }
}
fn compile_wide(src: &[u8], opts: i64, kind: i64) -> Option<Regex> {
    // POSIX brackets are Unicode ([[:space:]] has U+3000), as in compile()
    let pre = posix_unicode(src);
    let s = std::str::from_utf8(&pre).ok()?;
    let mut w = Vec::new();
    match kind {
        6 | 7 => {
            for u in s.encode_utf16() {
                w.extend_from_slice(&if kind == 6 { u.to_le_bytes() } else { u.to_be_bytes() });
            }
        }
        _ => {
            for c in s.chars() {
                let u = c as u32;
                w.extend_from_slice(&if kind == 8 { u.to_le_bytes() } else { u.to_be_bytes() });
            }
        }
    }
    let mut o = RegexOptions::from_bits_retain(onig_sys::ONIG_OPTION_WORD_IS_ASCII | onig_sys::ONIG_OPTION_DIGIT_IS_ASCII | onig_sys::ONIG_OPTION_SPACE_IS_ASCII);
    if opts & OPT_I != 0 {
        o |= RegexOptions::REGEX_OPTION_IGNORECASE;
    }
    if opts & OPT_X != 0 {
        o |= RegexOptions::REGEX_OPTION_EXTEND;
    }
    if opts & OPT_M != 0 {
        o |= RegexOptions::REGEX_OPTION_MULTILINE;
    }
    Regex::with_options_and_encoding(enc_bytes_k(&w, false, kind), o, Syntax::ruby()).ok()
}
/// enc_bytes_k kind of a Japanese multibyte subject encoding: 3 Shift_JIS family, 2 EUC-JP
fn mb_kind(enc: u64) -> Option<i64> {
    match crate::string::enc_info(enc).name {
        "Shift_JIS" | "Windows-31J" | "SJIS-DoCoMo" | "SJIS-KDDI" | "SJIS-SoftBank" | "MacJapanese" => Some(3),
        "EUC-JP" | "eucJP-ms" | "CP51932" | "EUC-JIS-2004" => Some(2),
        _ => None,
    }
}
fn single_byte(enc: u64) -> bool {
    let n = crate::string::enc_info(enc).name;
    ["ISO-8859-", "Windows-125", "Windows-874", "KOI8-", "IBM", "CP85", "mac", "TIS-620"].iter().any(|p| n.starts_with(p))
}
impl Re {
    /// The compiled pattern for a subject in encoding `enc`, and whether it
    /// matches bytes (binary).
    pub fn for_enc(&self, enc: u64) -> (&Regex, bool, i64) {
        let kind = self.opts >> LIT_ENC_SHIFT & 0xf;
        // cpx6: a UTF-8 / US-ASCII subject (nearly every match) is neither wide, nor
        // Japanese multibyte, nor single-byte: the answer of the code below without
        // its encoding-name comparisons (84 instructions per match)
        if enc == ENC_UTF8 || enc == ENC_ASCII {
            return (&self.re, self.opts & OPT_N != 0, kind);
        }
        if let Some(wk) = wide_kind(enc).filter(|_| xenc(self.opts) == Some(enc)) {
            // UTF-16/32 regexp on a string of that encoding: Onigmo's own wide encoding
            if let Some(r) = self.wide.get_or_init(|| compile_wide(&self.src, self.opts, wk)) {
                return (r, false, wk);
            }
        }
        if let Some(mk) = mb_kind(enc).filter(|_| self.opts & (OPT_N | OPT_FIXED) == 0 && kind == 0 && self.src.is_ascii()) {
            if let Some((r, k)) = self.mb.get_or_init(|| compile(&self.src, self.opts | (mk << LIT_ENC_SHIFT)).ok().map(|r| (r.re, mk))) {
                return (r, false, *k);
            }
        }
        let (r, b) = self.for_enc1(enc);
        (r, b, kind)
    }
    fn for_enc1(&self, enc: u64) -> (&Regex, bool) {
        let binary = self.opts & OPT_N != 0;
        // BINARY and the ASCII-compatible single-byte encodings (ISO-8859-*, Windows-125*,
        // KOI8, IBM/CP code pages...): match byte-wise; the UTF-8 decoder would swallow the
        // bytes after a high byte (mail: "Linds\xE4r <a@b>".split(/\s/) in ISO-8859-1)
        if !binary && (enc == ENC_BINARY || single_byte(enc)) && self.opts & OPT_FIXED == 0 && self.src.is_ascii() {
            if let Some(r) = self.bin.get_or_init(|| compile(&self.src, self.opts | OPT_N).ok().map(|r| r.re)) {
                return (r, true);
            }
        }
        (&self.re, binary)
    }
}
impl Payload for Re {
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        compile(&self.src, self.opts).ok().map(|mut r| {
            r.timeout = self.timeout;
            Box::new(r) as Box<dyn Payload>
        })
    }
    /// Estimate of the Onigmo program (malloc'd outside the GC heap): measured
    /// ~1.6 KB per Regexp for Rails' ~20-byte patterns (obj2 heaptrack).
    /// Depends only on `src`, which never changes after compile.
    fn external_size(&self) -> usize {
        512 + 64 * self.src.len()
    }
}
/// Regexp.allocate returns a T_REGEXP with no compiled pattern. Its payload
/// can be filled exactly once by the private Regexp#initialize method.
struct UninitializedRegexp;
impl Payload for UninitializedRegexp {
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        Some(Box::new(Self))
    }
}
/// Group spans of a match (byte offsets; None = group did not participate).
pub type MdReg = Option<(usize, usize)>;
// al1: 6 (was 3): half of the Rails MatchData have 4-6 spans (backtrace
// cleaner gem regexp: 6), each then needed a 152 B buffer object; 72 B more
// inline per MatchData nets fewer bytes and 175k fewer objects per run.
// JDRUBY_MD_INLINE6=0: spans beyond 3 go to the buffer again (A/B only).
const MD_INLINE: usize = 6;
fn md_inline_lim() -> usize {
    static V: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *V.get_or_init(|| if std::env::var("JDRUBY_MD_INLINE6").as_deref() == Ok("0") { 3 } else { MD_INLINE })
}
/// MatchData payload. yj9: an obj.rs InlinePayload (no Box, no finalizer):
/// up to MD_INLINE group spans inline, more in a hidden INT_RAW buffer
/// (`ext`, immutable after creation, so dup shares it); the group names
/// are the Regexp's (`names()`), not copied per match.
#[derive(Clone)]
pub struct Md {
    pub str: Value,
    pub re: Value,
    n: usize,
    ext: Value,
    inl: [MdReg; MD_INLINE],
}
impl Md {
    pub fn new(str: Value, re: Value, regs: &[MdReg]) -> Md {
        let mut m = Md { str, re, n: regs.len(), ext: Value::NIL, inl: [None; MD_INLINE] };
        if regs.len() <= md_inline_lim() {
            m.inl[..regs.len()].copy_from_slice(regs);
        } else {
            let (b, p) = raw_buf(regs.len() * std::mem::size_of::<MdReg>());
            unsafe { std::ptr::copy_nonoverlapping(regs.as_ptr(), p as *mut MdReg, regs.len()) };
            m.ext = b;
        }
        m
    }
    /// The group spans (valid while the MatchData lives).
    pub fn regs(&self) -> &'static [MdReg] {
        unsafe {
            if self.ext.is_heap() {
                std::slice::from_raw_parts((self.ext.as_ptr() as *const u8).add(24) as *const MdReg, self.n)
            } else {
                std::slice::from_raw_parts(self.inl.as_ptr(), self.n)
            }
        }
    }
    /// The group names (the Regexp's; none for a String pattern).
    pub fn names(&self) -> &'static [(String, usize)] {
        typed::<Re>(self.re).map_or(&[], |r| &r.names[..])
    }
}
impl Payload for Md {
    fn trace(&mut self, v: &mut jdruby_gc::Visitor) {
        v.visit_slot(&mut self.str);
        v.visit_slot(&mut self.re);
        v.visit_slot(&mut self.ext);
    }
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        Some(Box::new(self.clone()))
    }
}
impl InlinePayload for Md {
    const TAG: u8 = 6;
}

fn enc_bytes(b: &[u8], binary: bool) -> EncodedBytes<'_> {
    enc_bytes_k(b, binary, 0)
}
/// `kind` = the literal/fixed encoding code kept at LIT_ENC_SHIFT (2 EUC-JP, 3 Windows-31J):
/// those patterns compile and match with Onigmo's own EUC-JP / SJIS encodings.
fn enc_bytes_k(b: &[u8], binary: bool, kind: i64) -> EncodedBytes<'_> {
    if binary {
        EncodedBytes::ascii(b)
    } else if kind == 2 {
        unsafe { EncodedBytes::from_parts(b, &raw mut onig_sys::OnigEncodingEUC_JP) }
    } else if kind == 3 {
        unsafe { EncodedBytes::from_parts(b, &raw mut onig_sys::OnigEncodingSJIS) }
    } else if kind == 5 {
        unsafe { EncodedBytes::from_parts(b, &raw mut onig_sys::OnigEncodingISO_8859_1) }
    } else if kind == 6 {
        unsafe { EncodedBytes::from_parts(b, &raw mut onig_sys::OnigEncodingUTF16_LE) }
    } else if kind == 7 {
        unsafe { EncodedBytes::from_parts(b, &raw mut onig_sys::OnigEncodingUTF16_BE) }
    } else if kind == 8 {
        unsafe { EncodedBytes::from_parts(b, &raw mut onig_sys::OnigEncodingUTF32_LE) }
    } else if kind == 9 {
        unsafe { EncodedBytes::from_parts(b, &raw mut onig_sys::OnigEncodingUTF32_BE) }
    } else {
        unsafe { EncodedBytes::from_parts(b, &raw mut onig_sys::OnigEncodingUTF8) }
    }
}
/// Ruby's `\uHHHH` / `\u{H ...}` escapes (CRuby preprocesses them; Onigmo's
/// Ruby syntax does not): rewritten to `\x{H}`.
fn unicode_escapes(src: &[u8]) -> Result<std::borrow::Cow<'_, [u8]>, String> {
    if !src.windows(2).any(|w| w == b"\\u") {
        return Ok(std::borrow::Cow::Borrowed(src));
    }
    let mut out = Vec::with_capacity(src.len() + 8);
    let mut i = 0;
    let hex = |c: u8| (c as char).is_ascii_hexdigit();
    while i < src.len() {
        let c = src[i];
        if c != b'\\' || i + 1 >= src.len() {
            out.push(c);
            i += 1;
            continue;
        }
        if src[i + 1] != b'u' {
            out.extend_from_slice(&src[i..i + 2]);
            i += 2;
            continue;
        }
        let mut j = i + 2;
        if src.get(j) == Some(&b'{') {
            j += 1;
            let mut cps = Vec::new();
            loop {
                while src.get(j).is_some_and(|c| *c == b' ' || *c == b'\t') {
                    j += 1;
                }
                if src.get(j) == Some(&b'}') {
                    j += 1;
                    break;
                }
                let st = j;
                while src.get(j).is_some_and(|c| hex(*c)) {
                    j += 1;
                }
                if j == st || j - st > 6 && src[st..j].iter().skip_while(|c| **c == b'0').count() > 6 {
                    return Err(if j - st > 6 { "invalid Unicode range".into() } else { "invalid Unicode list".into() });
                }
                if !src.get(j).is_some_and(|c| *c == b' ' || *c == b'\t' || *c == b'}') {
                    return Err("invalid Unicode list".into());
                }
                let v = u32::from_str_radix(std::str::from_utf8(&src[st..j]).unwrap(), 16).unwrap_or(u32::MAX);
                if v > 0x10ffff || (0xd800..0xe000).contains(&v) {
                    return Err("invalid Unicode range".into());
                }
                cps.push(v);
            }
            if cps.is_empty() {
                return Err("invalid Unicode list".into());
            }
            for v in cps {
                out.extend_from_slice(format!("\\x{{{:x}}}", v).as_bytes());
            }
        } else {
            if !(j + 4 <= src.len() && src[j..j + 4].iter().all(|c| hex(*c))) {
                return Err("invalid Unicode escape".into());
            }
            out.extend_from_slice(b"\\x{");
            out.extend_from_slice(&src[j..j + 4]);
            out.push(b'}');
            j += 4;
        }
        i = j;
    }
    Ok(std::borrow::Cow::Owned(out))
}
/// The *_IS_ASCII options (needed for Ruby's ASCII \d \w \s) also make POSIX
/// [[:digit:]] [[:space:]] [[:word:]] ASCII in Oniguruma; Onigmo keeps those
/// Unicode: rewrite them inside bracket expressions to property classes.
fn posix_unicode(src: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    const MAP: [(&[u8], &[u8]); 6] = [
        (b"[:digit:]", b"\\p{Nd}"),
        (b"[:^digit:]", b"\\P{Nd}"),
        (b"[:space:]", b"\\p{White_Space}"),
        (b"[:^space:]", b"\\P{White_Space}"),
        (b"[:word:]", b"\\p{L}\\p{M}\\p{Nd}\\p{Nl}\\p{Pc}\\x{200c}\\x{200d}"),
        (b"[:^word:]", b"[^\\p{L}\\p{M}\\p{Nd}\\p{Nl}\\p{Pc}\\x{200c}\\x{200d}]"),
    ];
    if !src.windows(2).any(|w| w == b"[:") {
        return std::borrow::Cow::Borrowed(src);
    }
    let mut out = Vec::with_capacity(src.len() + 16);
    let (mut i, mut depth) = (0usize, 0usize);
    'outer: while i < src.len() {
        let c = src[i];
        if c == b'\\' && i + 1 < src.len() {
            out.extend_from_slice(&src[i..i + 2]);
            i += 2;
            continue;
        }
        if depth > 0 && c == b'[' {
            for (k, v) in MAP {
                if src[i..].starts_with(k) {
                    out.extend_from_slice(v);
                    i += k.len();
                    continue 'outer;
                }
            }
        }
        if c == b'[' {
            depth += 1;
        } else if c == b']' && depth > 0 {
            depth -= 1;
        }
        out.push(c);
        i += 1;
    }
    std::borrow::Cow::Owned(out)
}
/// `\b` / `\B` outside bracket expressions rewritten with a Unicode word class; None when
/// the pattern has none.
fn word_bound_unicode(src: &[u8]) -> Option<Vec<u8>> {
    const W: &[u8] = b"[\\p{Alphabetic}\\p{M}\\p{Nd}\\p{Pc}\\x{200c}\\x{200d}]";
    if !src.windows(2).any(|w| w == b"\\b" || w == b"\\B") {
        return None;
    }
    let mut out = Vec::with_capacity(src.len() + 64);
    let (mut i, mut depth, mut changed) = (0usize, 0usize, false);
    while i < src.len() {
        let c = src[i];
        if c == b'\\' && i + 1 < src.len() {
            let n = src[i + 1];
            if depth == 0 && (n == b'b' || n == b'B') {
                let w = std::str::from_utf8(W).unwrap();
                let s = if n == b'b' { format!("(?:(?<={w})(?!{w})|(?<!{w})(?={w}))") } else { format!("(?:(?<={w})(?={w})|(?<!{w})(?!{w}))") };
                out.extend_from_slice(s.as_bytes());
                changed = true;
            } else {
                out.extend_from_slice(&src[i..i + 2]);
            }
            i += 2;
            continue;
        }
        if c == b'[' {
            depth += 1;
        } else if c == b']' && depth > 0 {
            depth -= 1;
        }
        out.push(c);
        i += 1;
    }
    changed.then_some(out)
}
/// The Ruby and Oniguruma syntaxes have diverged. Keep the original source
/// for #inspect/#source and translate only tokens outside character classes.
fn ruby_tokens(src: &[u8], extended: bool, wrap_assertions: bool) -> Result<(std::borrow::Cow<'_, [u8]>, bool), String> {
    use std::borrow::Cow;
    if !wrap_assertions && !src.windows(2).any(|w| matches!(w, b"\\y" | b"\\Y" | b"(?" | b"}+")) {
        return Ok((Cow::Borrowed(src), false));
    }
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    let mut bracket = false;
    let mut repeat = false;
    let mut groups = Vec::new();
    while i < src.len() {
        let rest = &src[i..];
        if rest[0] == b'\\' && rest.len() > 1 {
            if !bracket && matches!(rest[1], b'y' | b'Y') {
                // \X exists in Ruby. \y and \Y quote ordinary characters.
                out.extend_from_slice(&src[start..i]);
                start = i + 1;
            } else if wrap_assertions && !bracket && matches!(rest[1], b'A' | b'Z' | b'z' | b'G' | b'b' | b'B') {
                out.extend_from_slice(&src[start..i]);
                out.extend_from_slice(b"(?:");
                out.extend_from_slice(&rest[..2]);
                out.extend_from_slice(b"(?=))");
                start = i + 2;
            }
            i += 2;
            continue;
        }
        if bracket {
            if rest[0] == b']' {
                bracket = false;
            }
            i += 1;
            continue;
        }
        match rest[0] {
            b'[' => bracket = true,
            b'#' if extended => {
                i += rest.iter().position(|&c| c == b'\n').unwrap_or(rest.len());
                continue;
            }
            b'(' if rest.starts_with(b"(?#") => {
                i += rest.iter().position(|&c| c == b')').map_or(rest.len(), |n| n + 1);
                continue;
            }
            b'(' if rest.starts_with(b"(?(") && rest.get(3).is_some_and(|c| !matches!(c, b'<' | b'\'' | b'+' | b'-' | b'0'..=b'9')) => {
                return Err("invalid conditional pattern".into());
            }
            b'(' if rest.starts_with(b"(?~") => {
                // Ruby's absent operator consumes through the penultimate
                // character of the first forbidden sequence. Oniguruma's
                // absent repeater stops before the sequence instead.
                if let Some(end) = rest.iter().position(|&c| c == b')') {
                    let literal = &rest[3..end];
                    if literal.len() > 1 && literal.iter().all(u8::is_ascii_alphanumeric) {
                        out.extend_from_slice(&src[start..i]);
                        out.extend_from_slice(b"(?:(?:(?!");
                        out.extend_from_slice(literal);
                        out.extend_from_slice(b")(?m:.))*(?:(?=");
                        out.extend_from_slice(literal);
                        out.push(b')');
                        out.extend_from_slice(&literal[..literal.len() - 1]);
                        out.extend_from_slice(b")?)");
                        i += end + 1;
                        start = i;
                        continue;
                    }
                }
                if wrap_assertions {
                    groups.push(false);
                }
            }
            b'{' if rest.get(1).is_some_and(|c| c.is_ascii_digit() || *c == b',') => {
                let digits = rest[1..].iter().take_while(|c| c.is_ascii_digit() || **c == b',').count();
                if rest[digits + 1..].starts_with(b"}+") && rest[1..=digits].iter().any(u8::is_ascii_digit) {
                    repeat = true;
                }
            }
            // Oniguruma rejects a quantified bare assertion. An additional
            // empty lookahead forms a sequence with the same matches and
            // captures, including in quantified alternations.
            b'^' | b'$' if wrap_assertions => {
                out.extend_from_slice(&src[start..i]);
                out.extend_from_slice(b"(?:");
                out.push(rest[0]);
                out.extend_from_slice(b"(?=))");
                start = i + 1;
            }
            b'(' if wrap_assertions => {
                let assertion = rest.starts_with(b"(?=") || rest.starts_with(b"(?!") || rest.starts_with(b"(?<=") || rest.starts_with(b"(?<!");
                if assertion {
                    out.extend_from_slice(&src[start..i]);
                    out.extend_from_slice(b"(?:");
                    start = i;
                }
                groups.push(assertion);
            }
            b')' if wrap_assertions => {
                if groups.pop() == Some(true) {
                    out.extend_from_slice(&src[start..=i]);
                    out.extend_from_slice(b"(?=))");
                    start = i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    if start == 0 {
        Ok((Cow::Borrowed(src), repeat))
    } else {
        out.extend_from_slice(&src[start..]);
        Ok((Cow::Owned(out), repeat))
    }
}
pub fn compile(src: &[u8], opts: i64) -> Result<Re, String> {
    // Ruby: \w \d \s (and ) are ASCII-only; POSIX brackets and \p{} are Unicode.
    let mut o = RegexOptions::from_bits_retain(onig_sys::ONIG_OPTION_WORD_IS_ASCII | onig_sys::ONIG_OPTION_DIGIT_IS_ASCII | onig_sys::ONIG_OPTION_SPACE_IS_ASCII);
    if opts & OPT_I != 0 {
        o |= RegexOptions::REGEX_OPTION_IGNORECASE;
    }
    if opts & OPT_X != 0 {
        o |= RegexOptions::REGEX_OPTION_EXTEND;
    }
    if opts & OPT_M != 0 {
        o |= RegexOptions::REGEX_OPTION_MULTILINE;
    }
    let mut pattern = src;
    let mut ascii_posix = false;
    while pattern.len() >= 4 && pattern.starts_with(b"(?") && pattern[3] == b')' {
        let classes = RegexOptions::from_bits_retain(onig_sys::ONIG_OPTION_WORD_IS_ASCII | onig_sys::ONIG_OPTION_DIGIT_IS_ASCII | onig_sys::ONIG_OPTION_SPACE_IS_ASCII);
        let posix = RegexOptions::from_bits_retain(onig_sys::ONIG_OPTION_POSIX_IS_ASCII);
        match pattern[2] {
            b'a' => { o |= classes | posix; ascii_posix = true; }
            b'd' => { o |= classes; o.remove(posix); ascii_posix = false; }
            b'u' => { o.remove(classes | posix); ascii_posix = false; }
            _ => break,
        }
        pattern = &pattern[4..];
    }
    let (pattern, _) = ruby_tokens(pattern, opts & OPT_X != 0, false)?;
    let pre = unicode_escapes(&pattern)?;
    let pre = if opts & OPT_N == 0 && !ascii_posix { std::borrow::Cow::Owned(posix_unicode(&pre).into_owned()) } else { pre };
    // Onigmo's \b \B use Unicode word characters (WORD_BOUND_ALL_RANGE) although \w is
    // ASCII: rewrite them to lookarounds; keep the original if that does not compile
    let wb = if opts & OPT_N == 0 && !ascii_posix { word_bound_unicode(&pre) } else { None };
    let build = |s: &[u8]| {
        let compile = |s: &[u8]| Regex::with_options_and_encoding(enc_bytes_k(s, opts & OPT_N != 0, (opts >> LIT_ENC_SHIFT) & 0xf), o, Syntax::ruby()).map_err(|e| e.description().to_string());
        match compile(s) {
            Err(e) if e == "target of repeat operator is invalid" => {
                let (seq, _) = ruby_tokens(s, opts & OPT_X != 0, true)?;
                compile(&seq)
            }
            other => other,
        }
    };
    let re = match wb.and_then(|w| build(&w).ok()) {
        Some(r) => r,
        None => build(&pre)?,
    };
    let mut names = Vec::new();
    re.foreach_name(|n, g| {
        for &i in g {
            names.push((n.to_string(), i as usize));
        }
        true
    });
    names.sort_by_key(|x| x.1);
    let enc = re_enc_of(src, opts);
    Ok(Re {
        re, src: src.to_vec(), opts, names, enc, timeout: None,
        bin: std::sync::OnceLock::new(),
        wide: std::sync::OnceLock::new(),
        mb: std::sync::OnceLock::new(),
        prepared_enc: std::sync::atomic::AtomicU64::new(enc),
    })
}
pub fn is_regexp(v: Value) -> bool {
    is_kind(v, Kind::Regexp)
}
fn checked_re(th: &mut Thread, v: Value) -> R<&'static Re> {
    typed::<Re>(v).map(|r| &*r).ok_or_else(|| th.type_error("uninitialized Regexp"))
}

/// Ruby-visible source bytes. The engine compiles wide encodings via UTF-8.
pub(crate) fn source_bytes(th: &mut Thread, r: &Re) -> R<Vec<u8>> {
    if crate::string::enc_info(r.enc).ascii {
        Ok(r.src.clone())
    } else {
        crate::string::transcode(th, &r.src, ENC_UTF8, r.enc, None)
    }
}

pub(crate) fn public_options(r: &Re) -> i64 {
    let mut opts = r.opts & !(0xf << LIT_ENC_SHIFT) & 0xffff_ffff;
    // A union of fixed ASCII-8BIT pieces is compiled byte-wise, reported FIXED only.
    if (r.opts >> LIT_ENC_SHIFT) & 0xf == 4 && r.opts & OPT_FIXED != 0 {
        opts &= !OPT_N;
    }
    if re_fixed(r) { opts | OPT_FIXED } else { opts }
}
/// compat12: Onigmo rejects `\x` without a hex digit (Oniguruma reads it as `x`).
fn bad_hex_escape(src: &[u8]) -> bool {
    let mut i = 0;
    while i + 1 < src.len() {
        if src[i] == b'\\' {
            if src[i + 1] == b'x' && !src.get(i + 2).is_some_and(|c| c.is_ascii_hexdigit()) {
                return true;
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    false
}
pub fn regexp_new(th: &mut Thread, src: &[u8], opts: i64) -> R {
    let pattern = compile_ruby(th, src, opts)?;
    Ok(typed_new(vm().c.regexp, Kind::Regexp, Box::new(pattern)))
}
fn compile_ruby(th: &mut Thread, src: &[u8], opts: i64) -> R<Re> {
    if src.windows(2).any(|w| w == b"}+") && ruby_tokens(src, opts & OPT_X != 0, false).is_ok_and(|(_, repeat)| repeat) {
        crate::kernel::warn_at_caller(th, "nested repeat operator", false)?;
    }
    let res = if bad_hex_escape(src) { Err("invalid hex escape".to_string()) } else { compile(src, opts) };
    match res {
        Ok(r) => Ok(r),
        Err(e) => {
            // Onigmo's wording for a trailing backslash
            let e = if e == "end pattern at escape" { "too short escape sequence".to_string() } else { e };
            let msg = format!("{}: /{}/", e, String::from_utf8_lossy(src));
            Err(th.raise(vm().c.regexp_error, msg))
        }
    }
}
pub fn escape(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for &c in b {
        match c {
            b'.' | b'*' | b'?' | b'+' | b'^' | b'$' | b'|' | b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'\\' | b'/' | b'-' | b'#' => {
                if c != b'/' {
                    out.push(b'\\');
                }
                out.push(c);
            }
            b' ' => out.extend_from_slice(b"\\ "),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\t' => out.extend_from_slice(b"\\t"),
            b'\r' => out.extend_from_slice(b"\\r"),
            0x0c => out.extend_from_slice(b"\\f"),
            0x0b => out.extend_from_slice(b"\\v"),
            _ => out.push(c),
        }
    }
    out
}
/// Pattern argument → Regexp (strings are matched literally).
pub fn to_regexp(th: &mut Thread, v: Value) -> R {
    if is_regexp(v) {
        return Ok(v);
    }
    let s = expect_str(th, v)?;
    regexp_new(th, &escape(&rstr(s).s), 0)
}
/// string.c get_pat: a String pattern is compiled as a regexp source (no escaping).
pub fn get_pat(th: &mut Thread, v: Value) -> R {
    if is_regexp(v) {
        return Ok(v);
    }
    let s = expect_str(th, v)?;
    let src = rstr(s).s.clone();
    regexp_new(th, &src, 0)
}
fn make_md(s: Value, r: Value, region: &Region) -> Value {
    // (yj9: spans collected on the stack for the usual few groups, no Vec)
    let n = region.len();
    let mut small = [None; 8];
    let big: Vec<MdReg>;
    let regs: &[MdReg] = if n <= small.len() {
        for (i, r) in small.iter_mut().enumerate().take(n) {
            *r = region.pos(i);
        }
        &small[..n]
    } else {
        big = (0..n).map(|i| region.pos(i)).collect();
        &big
    };
    // rb_str_new_frozen: an already frozen subject is shared, not copied (String#split
    // and #gsub match a private frozen copy once instead of copying it per match);
    // yj9: a long subject's copy shares its buffer (copy-on-write)
    let frozen = if is_frozen(s) { s } else { freeze(str_sub_shared_class(s, 0, rstr(s).s.len(), str_enc(s), vm().c.string)) };
    inline_new(vm().c.match_data, Kind::MatchData, Md::new(frozen, r, regs))
}
/// rb_reg_prepare_enc: an EUC-JP / Windows-31J regexp only matches strings of its own
/// encoding (or ASCII-only ones).
fn checked_match_re(th: &mut Thread, r: Value, s: Value, validate: bool) -> R<&'static Re> {
    let mut rr = checked_re(th, r)?;
    if !validate {
        return Ok(rr);
    }
    let mut warned = false;
    let se = loop {
        let se = str_enc(s);
        if se == ENC_UTF8 && std::str::from_utf8(&rstr(s).s).is_err() || se == ENC_ASCII && !rstr(s).s.is_ascii() {
            return Err(th.arg_error(format!("invalid byte sequence in {}", crate::string::enc_msg_name(se))));
        }
        if warned || rr.opts & OPT_N == 0 || re_enc(rr) != ENC_ASCII {
            break se;
        }
        use std::sync::atomic::Ordering::Relaxed;
        let previous = rr.prepared_enc.load(Relaxed);
        if previous == se || !crate::string::enc_info(se).ascii {
            break se;
        }
        let ascii = rstr(s).s.is_ascii();
        // A US-ASCII pattern already handles a 7-bit subject. A previous
        // non-ASCII preparation changes encoding even for 7-bit input.
        if previous == ENC_ASCII && ascii {
            break se;
        }
        if se == ENC_BINARY || ascii {
            rr.prepared_enc.store(se, Relaxed);
            break se;
        }
        // Warning.warn can match with this Regexp, run GC or mutate the
        // subject. Reacquire the payload and validate the current bytes.
        let msg = format!("historical binary regexp match /.../n against {} string", crate::string::enc_msg_name(se));
        crate::kernel::warn_at_caller(th, &msg, false)?;
        rr = checked_re(th, r)?;
        rr.prepared_enc.store(se, Relaxed);
        warned = true;
    };
    let ree = re_enc(rr);
    if se == ree {
        return Ok(rr);
    }
    // cpx6: UTF-8 / US-ASCII subject (ASCII-compatible, not dummy) and a US-ASCII
    // regexp (never fixed): Ok below, decided here without the table lookups.
    // (cpx7: was any regexp without the OPT_FIXED bit: missed /é/ and /\xE3/n)
    if ree == ENC_ASCII && rr.opts & OPT_FIXED == 0 && (se == ENC_UTF8 || se == ENC_ASCII) {
        return Ok(rr);
    }
    let n = |e: u64| crate::string::enc_msg_name(e);
    let err = |th: &mut Thread| -> Exc { th.raise(crate::string::compat_error_class(), format!("incompatible encoding regexp match ({} regexp with {} string)", n(ree), n(se))) };
    let si = crate::string::enc_info(se);
    // cpx3: same decisions in an order that scans the subject for non-ASCII bytes
    // only when the answer depends on it (a fixed-encoding regexp); a US-ASCII
    // regexp literal against a UTF-8 String scanned it on every match
    if !si.ascii && !si.dummy {
        return Err(err(th));
    }
    // cpx7: fixed as #fixed_encoding? says (/é/, /\xE3/n carry no OPT_FIXED bit)
    if !re_fixed(rr) {
        return Ok(rr);
    }
    let ascii7 = si.ascii && rstr(s).s.is_ascii();
    if ascii7 && ree == ENC_ASCII {
        return Ok(rr);
    }
    if !crate::string::enc_info(ree).ascii || !ascii7 {
        // a fixed UTF-8 / BINARY regexp still matches strings of compatible content
        // (jdruby keeps no coderange: only clear encoding conflicts raise)
        let k = (rr.opts >> LIT_ENC_SHIFT) & 0xf;
        // cpx7: a fixed regexp against non-ASCII content of another encoding
        // raises too (rb_reg_prepare_enc: enc != reg enc and cr != 7BIT)
        if xenc(rr.opts).is_some() || k == 2 || k == 3 || !ascii7 {
            return Err(err(th));
        }
    }
    Ok(rr)
}
/// cg28 `JDRUBY_RE_FAST=0`: the old per-match path (new Region and onig MatchParam
/// malloc/free on every search).
fn re_fast() -> bool {
    static F: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *F.get_or_init(|| {
        // cpx3: vendor/onig_sys regexec.c STACK_SAVE keeps the alloca'd match stack
        // off the heap; JDRUBY_ONIG_STACK_SAVE=1 restores upstream (malloc + copy +
        // free per search). Set here, before this process' first search.
        if std::env::var("JDRUBY_ONIG_STACK_SAVE").as_deref() == Ok("1") {
            unsafe { JdOnigStackSave = 1 };
        }
        std::env::var("JDRUBY_RE_FAST").as_deref() != Ok("0")
    })
}
extern "C" {
    static mut JdOnigStackSave: std::ffi::c_int;
}
const _: () = assert!(std::mem::size_of::<Regex>() == std::mem::size_of::<onig_sys::OnigRegex>());
const _: () = assert!(std::mem::size_of::<Region>() == std::mem::size_of::<onig_sys::OnigRegion>());
thread_local! {
    static REGION: std::cell::RefCell<Region> = std::cell::RefCell::new(Region::new());
    static TIMED_PARAMS: std::cell::RefCell<Option<TimedParams>> = const { std::cell::RefCell::new(None) };
}
fn with_region<T>(run: impl FnOnce(&mut Region) -> T) -> T {
    REGION.with(|c| match c.try_borrow_mut() {
        Ok(mut g) => run(&mut g),
        Err(_) => run(&mut Region::new()),
    })
}
// Timeout state is read on every search including match?, so the common
// untimed path avoids both clock reads and a Ruby ivar lookup.
static GLOBAL_TIMEOUT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
fn match_timeout(rr: &Re) -> f64 {
    rr.timeout.unwrap_or_else(|| f64::from_bits(GLOBAL_TIMEOUT.load(std::sync::atomic::Ordering::Relaxed)))
}
#[cold]
fn timeout_error(th: &mut Thread) -> Exc {
    let klass = const_get_own(vm().c.regexp, intern("TimeoutError")).unwrap_or(vm().c.regexp_error);
    th.raise(klass, "regexp match timeout")
}
#[derive(Clone, Copy)]
struct MatchDeadline {
    start: std::time::Instant,
    seconds: f64,
}
impl MatchDeadline {
    fn new(seconds: f64) -> Self {
        Self { start: std::time::Instant::now(), seconds }
    }
    fn expired(self) -> bool {
        self.start.elapsed().as_secs_f64() >= self.seconds
    }
}
enum MatchFailure {
    Timeout,
    Allocation,
    RetryLimits,
}
impl MatchFailure {
    #[cold]
    fn exception(self, th: &mut Thread) -> Exc {
        match self {
            Self::Timeout => timeout_error(th),
            Self::Allocation => th.raise(vm().c.no_memory_error, "failed to allocate regexp match buffers"),
            Self::RetryLimits => th.runtime_error("failed to set regexp retry limits"),
        }
    }
}
// Oniguruma resets the counters for each *_with_param call. Only its
// configuration and native scratch space persist, never a Ruby object.
struct TimedParams {
    ptr: std::ptr::NonNull<onig_sys::OnigMatchParam>,
    limit: std::os::raw::c_ulong,
}
impl TimedParams {
    fn new() -> Result<Self, MatchFailure> {
        let ptr = std::ptr::NonNull::new(unsafe { onig_sys::onig_new_match_param() }).ok_or(MatchFailure::Allocation)?;
        Ok(Self { ptr, limit: 0 })
    }
    fn set_limit(&mut self, limit: std::os::raw::c_ulong) -> Result<(), MatchFailure> {
        if self.limit != limit {
            let mp = self.ptr.as_ptr();
            unsafe {
                if onig_sys::onig_set_retry_limit_in_match_of_match_param(mp, limit) != 0
                    || onig_sys::onig_set_retry_limit_in_search_of_match_param(mp, limit) != 0
                {
                    self.limit = 0;
                    return Err(MatchFailure::RetryLimits);
                }
            }
            self.limit = limit;
        }
        Ok(())
    }
}
impl Drop for TimedParams {
    fn drop(&mut self) {
        unsafe { onig_sys::onig_free_match_param(self.ptr.as_ptr()) }
    }
}
fn with_timed_params(run: impl FnOnce(&mut TimedParams) -> Result<bool, MatchFailure>) -> Result<bool, MatchFailure> {
    if !re_fast() {
        return run(&mut TimedParams::new()?);
    }
    TIMED_PARAMS.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else {
            return run(&mut TimedParams::new()?);
        };
        let params = match slot.as_mut() {
            Some(params) => params,
            None => slot.insert(TimedParams::new()?),
        };
        run(params)
    })
}
/// Oniguruma exposes retry limits per match, but no clock callback in its
/// Ruby syntax. Probe with bounded, geometrically growing retry limits. Only
/// elapsed time can turn a retry-limit status into a Ruby timeout.
fn timed_search(deadline: MatchDeadline, rx: &Regex, eb: EncodedBytes<'_>, range: std::ops::Range<usize>, anchored: bool, mut region: Option<&mut Region>) -> Result<bool, MatchFailure> {
    use onig::EncodedChars;
    let raw = unsafe { *(rx as *const Regex as *const onig_sys::OnigRegex) };
    if eb.encoding() != unsafe { onig_sys::onig_get_encoding(raw) } {
        return Ok(false);
    }
    let (beg, end) = (eb.start_ptr(), eb.limit_ptr());
    let (pos, to) = (range.start, range.end);
    if pos > to || to > end as usize - beg as usize {
        return Ok(false);
    }
    with_timed_params(|params| {
        let rg = region.as_deref_mut().map_or(std::ptr::null_mut(), |r| r as *mut Region as *mut onig_sys::OnigRegion);
        // Start afresh even if the previous search on this thread needed retries.
        let mut limit = 16_384;
        loop {
            params.set_limit(limit)?;
            let mp = params.ptr.as_ptr();
            let status = unsafe {
                if anchored {
                    onig_sys::onig_match_with_param(raw, beg, end, beg.add(pos), rg, 0, mp)
                } else {
                    onig_sys::onig_search_with_param(raw, beg, end, beg.add(pos), beg.add(to), rg, 0, mp)
                }
            };
            if status == onig_sys::ONIGERR_MEMORY {
                // A failed onig_region_resize can leave partially resized buffers.
                if let Some(r) = region {
                    *r = Region::new();
                }
                return Err(MatchFailure::Allocation);
            }
            if deadline.expired() {
                return Err(MatchFailure::Timeout);
            }
            if !matches!(status, onig_sys::ONIGERR_RETRY_LIMIT_IN_MATCH_OVER | onig_sys::ONIGERR_RETRY_LIMIT_IN_SEARCH_OVER) {
                return Ok(status >= 0);
            }
            limit = limit.saturating_mul(2);
        }
    })
}
fn timed_find<T>(th: &mut Thread, deadline: MatchDeadline, rx: &Regex, eb: EncodedBytes<'_>, range: std::ops::Range<usize>, anchored: bool, f: impl FnOnce(&Region) -> T) -> R<Option<T>> {
    let run = |region: &mut Region| {
        // Release the parameters and all pointers into the subject before
        // building MatchData. Nested matches borrow a separate region.
        let matched = timed_search(deadline, rx, eb, range, anchored, Some(region));
        let result = matched.map(|found| found.then(|| f(region)));
        // A one-off large pattern should not pin its two offset arrays for
        // the life of the worker. Retain up to 8 KiB of capture positions.
        if region.len() > 1024 {
            *region = Region::new();
        }
        result
    };
    let result = if re_fast() { with_region(run) } else { run(&mut Region::new()) };
    result.map_err(|e| e.exception(th))
}
#[test]
fn timed_search_isolates_nested_buffers_and_resets_its_limit() {
    let rx = Regex::new("(a)").unwrap();
    let search = |bytes: &[u8], region: &mut Region| {
        timed_search(MatchDeadline::new(60.0), &rx, enc_bytes(bytes, false), 0..bytes.len(), false, Some(region))
    };
    with_region(|outer| {
        assert!(matches!(search(b"a", outer), Ok(true)));
        with_region(|inner| {
            assert!(matches!(search(b"_a", inner), Ok(true)));
            assert_eq!(inner.pos(1), Some((1, 2)));
        });
        assert_eq!(outer.pos(1), Some((0, 1)));
    });
    let nested = with_timed_params(|outer| {
        outer.set_limit(65_536)?;
        with_timed_params(|inner| Ok(outer.ptr != inner.ptr))
    });
    assert!(matches!(nested, Ok(true)));
    let expired = timed_search(MatchDeadline::new(0.0), &rx, enc_bytes(b"a", false), 0..1, false, None);
    assert!(matches!(expired, Err(MatchFailure::Timeout)));
    if re_fast() {
        assert!(matches!(with_timed_params(|p| Ok(p.limit == 16_384)), Ok(true)));
    }
}
/// Search (or anchored match when `anchored`) of `rx` in `eb` from byte `pos`, with a
/// per-thread reused Region and onig_search/onig_match (stack MatchParam, no malloc);
/// `f` builds the result from the region while it is borrowed.
fn onig_find<T>(rx: &Regex, eb: EncodedBytes<'_>, pos: usize, to: usize, anchored: bool, f: impl FnOnce(&Region) -> T) -> Option<T> {
    use onig::EncodedChars;
    let run = |region: &mut Region| -> Option<T> {
        if !re_fast() {
            let found = if anchored {
                rx.match_with_encoding(eb, pos, SearchOptions::SEARCH_OPTION_NONE, Some(region)).map(|_| 0)
            } else {
                rx.search_with_encoding(eb, pos, to, SearchOptions::SEARCH_OPTION_NONE, Some(region))
            };
            return found.map(|_| f(region));
        }
        // the onig crate's Regex is a single OnigRegex pointer (asserted above)
        let raw = unsafe { *(rx as *const Regex as *const onig_sys::OnigRegex) };
        if eb.encoding() != unsafe { onig_sys::onig_get_encoding(raw) } {
            return None; // what search_with_param reports as an error
        }
        let (beg, end) = (eb.start_ptr(), eb.limit_ptr());
        if pos > to || to > end as usize - beg as usize {
            return None;
        }
        let rg = region as *mut Region as *mut onig_sys::OnigRegion;
        let r = unsafe {
            if anchored {
                onig_sys::onig_match(raw, beg, end, beg.add(pos), rg, 0)
            } else {
                onig_sys::onig_search(raw, beg, end, beg.add(pos), beg.add(to), rg, 0)
            }
        };
        (r >= 0).then(|| f(region))
    };
    with_region(run)
}
/// Search from byte `pos`; sets `$~` when `set` is true.
pub fn re_search(th: &mut Thread, r: Value, s: Value, pos: usize, set: bool) -> R<Option<Value>> {
    let s = expect_str(th, s)?;
    re_search_inner(th, r, s, pos, set, true)
}
/// Successive searches of a private, immutable snapshot (scan, gsub,
/// split). Validate its encoding only once, before the first match.
pub(crate) fn re_search_loop(th: &mut Thread, r: Value, s: Value, pos: usize, set: bool) -> R<Option<Value>> {
    re_search_inner(th, r, s, pos, set, pos == 0)
}
fn re_search_inner(th: &mut Thread, r: Value, s: Value, pos: usize, set: bool, validate: bool) -> R<Option<Value>> {
    // Ruby takes the search range before preparing the pattern. Warning
    // callbacks can resize or replace the string. Re-read the buffer and
    // bound both offsets by its current size before forming any pointer.
    let len = rstr(s).s.len();
    let rr = checked_match_re(th, r, s, validate && pos <= len)?;
    let b = &rstr(s).s;
    let to = len.min(b.len());
    if pos > to {
        if set {
            set_last_match(th, Value::NIL);
        }
        return Ok(None);
    }
    let (rx, binary, kind) = rr.for_enc(str_enc(s));
    let timeout = match_timeout(rr);
    let m = if timeout > 0.0 {
        timed_find(th, MatchDeadline::new(timeout), rx, enc_bytes_k(b, binary, kind), pos..to, false, |region| make_md(s, r, region))?
    } else {
        onig_find(rx, enc_bytes_k(b, binary, kind), pos, to, false, |region| make_md(s, r, region))
    };
    if set {
        set_last_match(th, m.unwrap_or(Value::NIL));
    }
    Ok(m)
}
/// cg28: does `r` match `s` from byte `pos` (match?: no MatchData, no subject copy,
/// $~ untouched). Same checks as re_search.
pub fn re_test(th: &mut Thread, r: Value, s: Value, pos: usize) -> R<bool> {
    if !re_fast() {
        return Ok(re_search(th, r, s, pos, false)?.is_some());
    }
    let s = expect_str(th, s)?;
    let len = rstr(s).s.len();
    let rr = checked_match_re(th, r, s, pos <= len)?;
    let b = &rstr(s).s;
    let to = len.min(b.len());
    if pos > to {
        return Ok(false);
    }
    let (rx, binary, kind) = rr.for_enc(str_enc(s));
    let timeout = match_timeout(rr);
    let eb = enc_bytes_k(b, binary, kind);
    // cpx6: a test needs no group spans: search with a NULL region (no
    // onig_region_clear / resize per call). JDRUBY_RE_TEST_NOREGION=0: old.
    static NR: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let no_region = *NR.get_or_init(|| std::env::var("JDRUBY_RE_TEST_NOREGION").as_deref() != Ok("0"));
    if timeout > 0.0 {
        let deadline = MatchDeadline::new(timeout);
        if no_region {
            return timed_search(deadline, rx, eb, pos..to, false, None).map_err(|e| e.exception(th));
        }
        return Ok(timed_find(th, deadline, rx, eb, pos..to, false, |_| ())?.is_some());
    }
    if no_region {
        use onig::EncodedChars;
        // the onig crate's Regex is a single OnigRegex pointer (asserted at onig_find)
        let raw = unsafe { *(rx as *const Regex as *const onig_sys::OnigRegex) };
        if eb.encoding() != unsafe { onig_sys::onig_get_encoding(raw) } {
            return Ok(false);
        }
        let (beg, end) = (eb.start_ptr(), eb.limit_ptr());
        let r = unsafe { onig_sys::onig_search(raw, beg, end, beg.add(pos), beg.add(to), std::ptr::null_mut(), 0) };
        return Ok(r >= 0);
    }
    Ok(onig_find(rx, eb, pos, to, false, |_| ()).is_some())
}
/// Anchored match at byte `pos`.
pub fn re_match_at(th: &mut Thread, r: Value, s: Value, pos: usize) -> R<Option<Value>> {
    let s = expect_str(th, s)?;
    let rr = checked_match_re(th, r, s, pos <= rstr(s).s.len())?;
    let b = &rstr(s).s;
    if pos > b.len() {
        return Ok(None);
    }
    let (rx, binary, kind) = rr.for_enc(str_enc(s));
    let timeout = match_timeout(rr);
    if timeout > 0.0 {
        return timed_find(th, MatchDeadline::new(timeout), rx, enc_bytes_k(b, binary, kind), pos..b.len(), true, |region| make_md(s, r, region));
    }
    Ok(onig_find(rx, enc_bytes_k(b, binary, kind), pos, b.len(), true, |region| make_md(s, r, region)))
}
/// Ruby's reverse search permits the match to extend beyond the given
/// starting position. Keep \G fixed at that position across all attempts.
pub fn re_rsearch(th: &mut Thread, r: Value, s: Value, start: usize) -> R<Option<Value>> {
    let rr = checked_match_re(th, r, s, true)?;
    let enc = str_enc(s);
    let b = &rstr(s).s;
    let start = start.min(b.len());
    let (rx, binary, kind) = rr.for_enc(enc);
    let offsets = if binary || enc == ENC_BINARY || b.is_ascii() && crate::string::enc_info(enc).ascii {
        None
    } else {
        Some(crate::string::char_offsets_enc(b, enc))
    };
    let anchor;
    let rx = if rr.src.windows(2).any(|p| p == b"\\G") {
        // An anchored onig_match resets its own search start. An exact
        // suffix length to \z expresses the original position without
        // adding any capture groups to the pattern.
        let count = offsets.as_ref().map_or(b.len() - start, |o| o.len() - o.partition_point(|&p| p <= start));
        let assertion = format!("(?=(?m:.{{{count}}})\\z)");
        let mut pattern = Vec::new();
        let mut i = 0;
        let mut bracket = false;
        while i < rr.src.len() {
            match rr.src[i] {
                b'\\' if i + 1 < rr.src.len() => {
                    if !bracket && rr.src[i + 1] == b'G' {
                        pattern.extend_from_slice(assertion.as_bytes());
                    } else {
                        pattern.extend_from_slice(&rr.src[i..i + 2]);
                    }
                    i += 2;
                    continue;
                }
                b'[' => bracket = true,
                b']' => bracket = false,
                _ => {}
            }
            pattern.push(rr.src[i]);
            i += 1;
        }
        anchor = compile(&pattern, rr.opts).map_err(|m| th.raise(vm().c.regexp_error, m))?;
        anchor.for_enc(enc).0
    } else {
        rx
    };
    let timeout = match_timeout(rr);
    let deadline = (timeout > 0.0).then(|| MatchDeadline::new(timeout));
    let at = |p| {
        if let Some(deadline) = deadline {
            if deadline.expired() {
                return Some(Err(timeout_error(th)));
            }
            timed_find(th, deadline, rx, enc_bytes_k(b, binary, kind), p..b.len(), true, |region| make_md(s, r, region)).transpose()
        } else {
            onig_find(rx, enc_bytes_k(b, binary, kind), p, b.len(), true, |region| make_md(s, r, region)).map(Ok)
        }
    };
    let m = match offsets {
        Some(o) => o[..o.partition_point(|&p| p <= start)].iter().rev().copied().find_map(at),
        None => (0..=start).rev().find_map(at),
    }.transpose()?;
    set_last_match(th, m.unwrap_or(Value::NIL));
    Ok(m)
}
/// cg28: MatchData for a String pattern `pat` found at byte `at` of frozen `s`
/// (String#sub/gsub with a String pattern): no Regexp is compiled; MatchData#regexp
/// builds the escaped Regexp on first use (CRuby match_regexp does the same).
pub fn md_for_str(s: Value, at: usize, pat: &[u8]) -> Value {
    // al3: the pattern is the matched text itself (s[at, len] == pat): `re`
    // = true marks it, MatchData#regexp reads it from the subject (no String
    // per sub/gsub call). JDRUBY_MD_STR_SPAN=0: a frozen copy of the pattern.
    static SPAN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *SPAN.get_or_init(|| std::env::var("JDRUBY_MD_STR_SPAN").as_deref() != Ok("0")) {
        return inline_new(vm().c.match_data, Kind::MatchData, Md::new(s, Value::TRUE, &[Some((at, at + pat.len()))]));
    }
    let p = freeze(str_new_class(pat, str_enc(s), vm().c.string));
    inline_new(vm().c.match_data, Kind::MatchData, Md::new(s, p, &[Some((at, at + pat.len()))]))
}
/// StringScanner searches the remaining bytes unless fixed_anchor is set.
/// Keep absolute offsets even for lookbehind captures before the cursor.
pub(crate) fn re_scan_regs(
    th: &mut Thread, r: Value, s: Value, pos: usize, fixed: bool, anchored: bool,
) -> R<(Option<Vec<MdReg>>, Vec<(String, usize)>)> {
    let rr = checked_match_re(th, r, s, true)?;
    let b = &rstr(s).s;
    if pos > b.len() {
        return Ok((None, rr.names.clone()));
    }
    let base = if fixed { 0 } else { pos };
    let (rx, binary, kind) = rr.for_enc(str_enc(s));
    let eb = enc_bytes_k(&b[base..], binary, kind);
    let capture = |region: &Region| {
        (0..region.len())
            .map(|i| region.pos(i).map(|(p, q)| (base + p, base + q)))
            .collect()
    };
    let timeout = match_timeout(rr);
    let spans = if timeout > 0.0 {
        timed_find(th, MatchDeadline::new(timeout), rx, eb, pos - base..b.len() - base, anchored, capture)?
    } else {
        onig_find(rx, eb, pos - base, b.len() - base, anchored, capture)
    };
    Ok((spans, rr.names.clone()))
}
/// The group spans of MatchData `m` (valid while `m` is alive).
pub fn md_regs(m: Value) -> &'static [MdReg] {
    typed::<Md>(m).unwrap().regs()
}
/// The group names of MatchData `m`, borrowed (valid while `m` is alive).
pub fn md_names_ref(m: Value) -> &'static [(String, usize)] {
    typed::<Md>(m).unwrap().names()
}
pub fn md_names(m: Value) -> Vec<(String, usize)> {
    typed::<Md>(m).unwrap().names().to_vec()
}
fn md(m: Value) -> &'static mut Md {
    typed::<Md>(m).expect("matchdata")
}
fn md_group(m: Value, i: usize) -> Value {
    let d = md(m);
    match d.regs().get(i) {
        Some(Some((x, y))) => str_new_class(&rstr(d.str).s[*x..*y], str_enc(d.str), vm().c.string),
        _ => Value::NIL,
    }
}
fn byte_to_char(s: Value, b: usize) -> usize {
    if wide_kind(str_enc(s)).is_some() {
        let mut i = 0;
        let mut n = 0;
        let bs = &rstr(s).s[..b];
        while i < bs.len() {
            i += crate::string::enc_char_len(str_enc(s), bs, i);
            n += 1;
        }
        return n;
    }
    String::from_utf8_lossy(&rstr(s).s[..b]).chars().count()
}

pub fn opts_str(o: i64) -> String {
    let mut s = String::new();
    if o & OPT_M != 0 {
        s.push('m');
    }
    if o & OPT_I != 0 {
        s.push('i');
    }
    if o & OPT_X != 0 {
        s.push('x');
    }
    s
}
fn r_inspect(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let Some(r) = typed::<Re>(s) else { return Ok(str_from(any_to_s(s))) };
    let mut out = b"/".to_vec();
    let mut i = 0;
    while i < r.src.len() {
        let c = r.src[i];
        if c == b'\\' && i + 1 < r.src.len() {
            out.push(c);
            out.push(r.src[i + 1]);
            i += 2;
            continue;
        }
        if c == b'/' {
            out.push(b'\\');
        }
        if c == b'\n' {
            out.extend_from_slice(b"\\n");
            i += 1;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out.push(b'/');
    out.extend_from_slice(opts_str(r.opts).as_bytes());
    if r.opts & OPT_N != 0 {
        out.push(b'n');
    }
    Ok(str_from_vec(out, ENC_UTF8))
}
/// Parentheses of `s` balance (ignoring escapes and character classes).
fn balanced_group(s: &[u8]) -> bool {
    let (mut depth, mut i, mut class) = (0i32, 0, 0i32);
    while i < s.len() {
        match s[i] {
            b'\\' => i += 1,
            b'[' => class += 1,
            b']' if class > 0 => class -= 1,
            b'(' if class == 0 => depth += 1,
            b')' if class == 0 => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
        i += 1;
    }
    depth == 0 && class == 0
}
fn r_to_s(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let r = checked_re(th, s)?;
    // CRuby rb_reg_to_s: absorb a leading (?flags) or a whole-source (?flags:...) group
    let mut opts = r.opts;
    let mut src: &[u8] = &r.src;
    loop {
        if src.len() < 3 || src[0] != b'(' || src[1] != b'?' {
            break;
        }
        let mut o = opts;
        let mut i = 2;
        let flag = |c: u8| match c {
            b'm' => OPT_M,
            b'i' => OPT_I,
            b'x' => OPT_X,
            _ => 0,
        };
        while i < src.len() && flag(src[i]) != 0 {
            o |= flag(src[i]);
            i += 1;
        }
        if i < src.len() && src[i] == b'-' {
            i += 1;
            while i < src.len() && flag(src[i]) != 0 {
                o &= !flag(src[i]);
                i += 1;
            }
        }
        if i >= src.len() {
            break;
        }
        if src[i] == b')' {
            opts = o;
            src = &src[i + 1..];
            continue;
        }
        if src[i] != b':' || *src.last().unwrap() != b')' {
            break;
        }
        let inner = &src[i + 1..src.len() - 1];
        if !balanced_group(inner) {
            break;
        }
        opts = o;
        src = inner;
    }
    let on = opts_str(opts);
    let off: String = "mix".chars().filter(|c| !on.contains(*c)).collect();
    let mut out = format!("(?{}{}{}:", on, if off.is_empty() { "" } else { "-" }, off).into_bytes();
    let mut esc = false;
    for &c in src.iter() {
        if c == b'/' && !esc {
            out.push(b'\\');
        }
        esc = c == b'\\' && !esc;
        out.push(c);
    }
    out.push(b')');
    // a fixed ASCII-8BIT regexp (/\xE0/n) gives a BINARY string, so interpolating it
    // into another regexp keeps the bytes binary (net/imap RFC3629 patterns)
    let e = if re_fixed(r) && re_enc(r) == ENC_BINARY { ENC_BINARY } else { ENC_UTF8 };
    Ok(str_from_vec(out, e))
}
fn timeout_seconds(th: &mut Thread, v: Value) -> R<Option<f64>> {
    if v.is_nil() {
        return Ok(None);
    }
    let seconds = expect_f64(th, v)?;
    if !seconds.is_finite() || seconds <= 0.0 {
        let i = inspect_str(th, v)?;
        return Err(th.arg_error(format!("invalid timeout: {}", i)));
    }
    Ok(Some(seconds))
}
fn r_new(th: &mut Thread, c: Value, a: &[Value], b: Value) -> R {
    let kw = th.take_kw();
    if c != vm().c.regexp {
        // A subclass may transform its arguments (including keywords)
        // before passing a different source to super.
        return new_instance(th, c, a, b, kw);
    }
    let r = compile_with_keywords(th, a, kw)?;
    Ok(typed_new(c, Kind::Regexp, Box::new(r)))
}
fn check_uninitialized(th: &mut Thread, s: Value) -> R<()> {
    if is_frozen(s) {
        let ins = inspect_str(th, s)?;
        return Err(th.raise(vm().c.frozen_error, format!("can't modify frozen Regexp: {}", ins)));
    }
    if typed::<UninitializedRegexp>(s).is_none() {
        return Err(th.type_error("already initialized regexp"));
    }
    Ok(())
}
fn r_init(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let kw = th.take_kw();
    check_uninitialized(th, s)?;
    let pattern = compile_with_keywords(th, a, kw)?;
    // Conversions and warnings may re-enter Ruby and initialize or freeze
    // the receiver. Commit the boxed, reference-free payload only once.
    check_uninitialized(th, s)?;
    jdruby_gc::adjust_external(pattern.external_size() as isize);
    rtyped(s).p = Some(Box::new(pattern));
    Ok(s)
}
fn compile_with_keywords(th: &mut Thread, a: &[Value], kw: bool) -> R<Re> {
    let (pos, kwargs) = match a.split_last() {
        Some((&h, pos)) if kw && is_hash(h) => (pos, Some(h)),
        _ => (a, None),
    };
    let timeout = kw_get(th, kwargs, "timeout")?;
    if let Some(h) = kwargs {
        if let Some((key, _)) = hash_pairs(h).into_iter().find(|&(k, _)| k != intern("timeout")) {
            let name = inspect_str(th, key)?;
            return Err(th.arg_error(format!("unknown keyword: {name}")));
        }
    }
    let timeout = timeout_seconds(th, timeout.unwrap_or(Value::NIL))?;
    let mut r = compile_args(th, pos)?;
    r.timeout = timeout;
    Ok(r)
}
pub(crate) fn r_new_plain(th: &mut Thread, a: &[Value]) -> R {
    let r = compile_args(th, a)?;
    Ok(typed_new(vm().c.regexp, Kind::Regexp, Box::new(r)))
}
fn compile_args(th: &mut Thread, a: &[Value]) -> R<Re> {
    check_args(th, a, 1, 2)?;
    if is_regexp(a[0]) {
        if a.len() > 1 {
            crate::kernel::warn_at_caller(th, "flags ignored", false)?;
        }
        let r = checked_re(th, a[0])?;
        let (src, o) = (r.src.clone(), r.opts);
        return compile_ruby(th, &src, o);
    }
    let src = expect_str(th, a[0])?;
    let opts = match a.get(1) {
        None | Some(&Value::NIL) | Some(&Value::FALSE) => 0,
        Some(&v) if v.is_fixnum() => v.as_fixnum(),
        Some(&v) if is_string(v) => {
            let mut o = 0;
            for &c in rstr(v).s.iter() {
                o |= match c {
                    b'i' => OPT_I,
                    b'x' => OPT_X,
                    b'm' => OPT_M,
                    _ => {
                        let sv = str_lossy(v);
                        return Err(th.arg_error(format!("unknown regexp option: {}", sv)));
                    }
                };
            }
            o
        }
        Some(&v) => {
            if v != Value::TRUE {
                let ins = inspect_str(th, v)?;
                crate::kernel::warn_at_caller(th, &format!("expected true or false as ignorecase: {}", ins), false)?;
            }
            OPT_I
        }
    };
    let b = rstr(src).s.clone();
    let opts = if str_enc(src) == ENC_BINARY && (!b.is_ascii() || has_high_escape(&b)) { opts | OPT_N } else { opts };
    // compat9: a BINARY source that is non-ASCII or asked FIXEDENCODING gives a fixed
    // ASCII-8BIT regexp reported as FIXEDENCODING only (CRuby: options 16, not 48)
    let opts = if str_enc(src) == ENC_BINARY && (opts >> LIT_ENC_SHIFT) & 0xf == 0 && (opts & OPT_N != 0 || opts & OPT_FIXED != 0) {
        opts | OPT_N | (4 << LIT_ENC_SHIFT)
    } else {
        opts
    };
    // a non-ASCII EUC-JP / Windows-31J (Shift_JIS) source fixes the regexp's encoding
    let opts = if !b.is_ascii() && (opts >> LIT_ENC_SHIFT) & 0xf == 0 {
        match crate::string::enc_info(str_enc(src)).name {
            "EUC-JP" => opts | (2 << LIT_ENC_SHIFT),
            "Windows-31J" | "Shift_JIS" => opts | (3 << LIT_ENC_SHIFT),
            _ => opts,
        }
    } else {
        opts
    };
    // encoding hint of a regexp literal (jdruby-lower re_opts_of!): kept in the high bits
    let kind = (opts >> LIT_ENC_SHIFT) & 0xf;
    let mut opts = opts & !(0xf << LIT_ENC_SHIFT) & 0xffff_ffff;
    match kind {
        1..=3 => opts |= OPT_FIXED | (kind << LIT_ENC_SHIFT),
        4 if str_enc(src) == ENC_BINARY && !b.is_ascii() || has_high_escape(&b) || opts & OPT_FIXED != 0 => opts |= OPT_N | OPT_FIXED | (4 << LIT_ENC_SHIFT),
        _ => {}
    }
    // rb_reg_initialize_str: the regexp takes the source String's encoding when it is
    // ASCII-incompatible, FIXEDENCODING is asked for, or the source is non-ASCII
    let se = str_enc(src);
    let info = crate::string::enc_info(se);
    let mut b = b;
    let single = !b.is_ascii() && kind == 0 && (opts >> LIT_ENC_SHIFT) & 0xf == 0 && se != ENC_UTF8 && se != ENC_BINARY && info.ascii && !info.dummy;
    if single && crate::string::mb_kind(se) == crate::string::MbKind::Single {
        // single-byte ASCII-compatible source (ISO-8859-*, Windows-125x, IBM*, ...): keep
        // the source bytes and compile/match byte-per-character (Onigmo ISO-8859-1 tables)
        opts = with_xenc(opts, se) | (5 << LIT_ENC_SHIFT);
    } else if (!info.ascii && !info.dummy) || single {
        // compiled from the UTF-8 form (onig here only knows UTF-8 / EUC-JP / SJIS / bytes)
        b = crate::string::transcode(th, &b, se, ENC_UTF8, None)?;
        opts = with_xenc(opts, se);
    } else if se != ENC_UTF8 && se != ENC_BINARY && (opts & OPT_FIXED != 0 || !b.is_ascii()) {
        opts = with_xenc(opts, se);
    }
    compile_ruby(th, &b, opts)
}
fn r_match_op(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    checked_re(th, s)?;
    if a[0].is_nil() {
        set_last_match(th, Value::NIL);
        return Ok(Value::NIL);
    }
    let st = if a[0].is_static_sym() { str_from(sym_str(a[0])) } else { expect_str(th, a[0])? };
    broken_check(th, st)?;
    Ok(match re_search(th, s, st, 0, true)? {
        Some(m) => usz(byte_to_char(st, md(m).regs()[0].unwrap().0)),
        None => Value::NIL,
    })
}
fn r_eqq(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    checked_re(th, s)?;
    let v = a[0];
    let st = if v.is_static_sym() { str_from(sym_str(v)) } else if is_string(v) { v } else {
        match call_opt(th, v, sym::TO_STR, &[])? {
            Some(x) if is_string(x) => x,
            _ => { set_last_match(th, Value::NIL); return Ok(Value::FALSE) } // rb_reg_eqq: $~ = nil
        }
    };
    Ok(bool_v(re_search(th, s, st, 0, true)?.is_some()))
}
fn r_match(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    check_args(th, a, 1, 2)?;
    if a[0].is_nil() {
        set_last_match(th, Value::NIL);
        return Ok(Value::NIL);
    }
    checked_re(th, s)?;
    let st = if a[0].is_static_sym() { str_from(sym_str(a[0])) } else { expect_str(th, a[0])? };
    broken_check(th, st)?;
    let pos = match match_pos(th, st, a.get(1).copied())? {
        Some(p) => p,
        None => {
            set_last_match(th, Value::NIL);
            return Ok(Value::NIL);
        }
    };
    match re_search(th, s, st, pos, true)? {
        Some(m) if b.truthy() => yield1(th, b, m),
        Some(m) => Ok(m),
        None => Ok(Value::NIL),
    }
}
/// rb_reg_prepare_enc: searching a string with a broken UTF-8 byte sequence raises.
pub(crate) fn broken_check(th: &mut Thread, st: Value) -> R<()> {
    let b = &rstr(st).s;
    if str_enc(st) == ENC_UTF8 && !b.is_ascii() && std::str::from_utf8(b).is_err() {
        return Err(th.arg_error("invalid byte sequence in UTF-8"));
    }
    Ok(())
}
/// Regexp#match / String#match position: a character index, negative from the end;
/// None when it is before the start.
pub(crate) fn match_pos(th: &mut Thread, st: Value, p: Option<Value>) -> R<Option<usize>> {
    let Some(p) = p else { return Ok(Some(0)) };
    let mut i = expect_int(th, p)?;
    if i < 0 {
        i += crate::string::char_count(st) as i64;
        if i < 0 {
            return Ok(None);
        }
    }
    let offs = crate::string::char_offsets_enc(&rstr(st).s, str_enc(st));
    Ok(Some(offs.get(i as usize).copied().unwrap_or(rstr(st).s.len() + 1)))
}
fn r_match_p(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 2)?;
    checked_re(th, s)?;
    if a[0].is_nil() {
        return Ok(Value::FALSE);
    }
    let st = if a[0].is_static_sym() { str_from(sym_str(a[0])) } else { expect_str(th, a[0])? };
    broken_check(th, st)?;
    let Some(pos) = match_pos(th, st, a.get(1).copied())? else { return Ok(Value::FALSE) };
    Ok(bool_v(re_test(th, s, st, pos)?))
}
/// `v` as a Regexp (itself or its #to_regexp), else None.
fn try_regexp(th: &mut Thread, v: Value) -> R<Option<Value>> {
    if is_regexp(v) {
        return Ok(Some(v));
    }
    if v.is_heap() && !is_string(v) && respond_to(v, intern("to_regexp"), true) {
        let r = call_str(th, v, "to_regexp", &[])?;
        if is_regexp(r) {
            return Ok(Some(r));
        }
    }
    Ok(None)
}
/// Regexp.union (CRuby rb_reg_s_union, incl. its encoding negotiation).
fn r_union(th: &mut Thread, c: Value, a: &[Value], _b: Value) -> R {
    let items = if a.len() == 1 {
        match check_ary(th, a[0])? {
            Some(x) => ary_ref(x).to_vec(),
            None => a.to_vec(),
        }
    } else {
        a.to_vec()
    };
    let _g = root_scope();
    root_all(&items);
    if items.is_empty() {
        return regexp_new(th, b"(?!)", 0);
    }
    if items.len() == 1 {
        if let Some(r) = try_regexp(th, items[0])? {
            return Ok(r);
        }
        let v = if items[0].is_static_sym() { str_from(sym_str(items[0])) } else { expect_str(th, items[0])? };
        let q = call_str(th, c, "escape", &[v])?;
        return call_str(th, c, "new", &[q]);
    }
    let enc_name = |th: &mut Thread, e: Value| -> R<String> { Ok(str_lossy(call_str(th, e, "to_s", &[])?)) };
    let mut incompat: Option<Value> = None; // ASCII-incompatible encoding seen
    let mut fixed: Option<Value> = None; // ASCII-compatible fixed (non-ASCII) encoding seen
    let mut ascii_seen = false;
    let mut out = Vec::new();
    for (i, &v0) in items.iter().enumerate() {
        if i > 0 {
            out.push(b'|');
        }
        let (enc, piece, is_fixed, ascii_only) = if let Some(r) = try_regexp(th, v0)? {
            let enc = call_str(th, r, "encoding", &[])?;
            let fx = call_str(th, r, "fixed_encoding?", &[])?.truthy();
            let s = r_to_s(th, r, &[], Value::NIL)?;
            (enc, rstr(s).s.clone(), fx, !fx)
        } else {
            let v = if v0.is_static_sym() { str_from(sym_str(v0)) } else { expect_str(th, v0)? };
            let enc = call_str(th, v, "encoding", &[])?;
            let ei = crate::string::enc_info(str_enc(v));
            let ao = ei.ascii && rstr(v).s.is_ascii();
            // an ASCII-incompatible piece is compiled from its UTF-8 form
            let src = if !ei.ascii && !ei.dummy { rstr(call_str(th, v, "encode", &[str_from("UTF-8")])?).s.clone() } else { rstr(v).s.clone() };
            (enc, escape(&src), !ao, ao)
        };
        let compat = call_str(th, enc, "ascii_compatible?", &[])?.truthy();
        if !compat {
            if let Some(p) = incompat {
                if p != enc {
                    let (x, y) = (enc_name(th, p)?, enc_name(th, enc)?);
                    return Err(th.arg_error(format!("incompatible encodings: {} and {}", x, y)));
                }
            }
            incompat = Some(enc);
        } else if is_fixed {
            if let Some(p) = fixed {
                if p != enc {
                    let (x, y) = (enc_name(th, p)?, enc_name(th, enc)?);
                    return Err(th.arg_error(format!("incompatible encodings: {} and {}", x, y)));
                }
            }
            fixed = Some(enc);
        } else if ascii_only {
            ascii_seen = true;
        }
        if let Some(p) = incompat {
            if let Some(f) = fixed {
                let (x, y) = (enc_name(th, p)?, enc_name(th, f)?);
                return Err(th.arg_error(format!("incompatible encodings: {} and {}", x, y)));
            }
            if ascii_seen {
                let x = enc_name(th, p)?;
                return Err(th.arg_error(format!("ASCII incompatible encoding: {}", x)));
            }
        }
        out.extend_from_slice(&piece);
    }
    let mut opts = 0;
    // Encoding conflicts have already been checked. An ASCII-only union
    // can still be a non-fixed US-ASCII regexp even with /e, /s or /u.
    let ascii = out.is_ascii() && !has_high_escape(&out) && !has_u_escape(&out);
    if let Some(e) = incompat.or(fixed.filter(|_| !ascii)) {
        let e = crate::string::enc_from_value(th, e)?;
        if e == ENC_BINARY {
            opts |= OPT_N | OPT_FIXED | (4 << LIT_ENC_SHIFT);
        } else if e != ENC_UTF8 {
            opts = with_xenc(opts, e);
            // EUC-JP / Shift_JIS pieces: compile with Onigmo's own encoding (their bytes
            // are not UTF-8: "invalid code point value", activerecord base_test)
            if let Some(k) = mb_kind(e) {
                opts |= k << LIT_ENC_SHIFT;
            } else if single_byte(e) {
                opts |= 5 << LIT_ENC_SHIFT;
            }
        } else {
            opts |= OPT_FIXED;
        }
    }
    let r = regexp_new(th, &out, opts)?;
    Ok(r)
}

// ---- MatchData --------------------------------------------------------------------------
pub(crate) fn name_index(th: &mut Thread, m: Value, k: Value) -> R<Option<usize>> {
    let n = if k.is_static_sym() { sym_str(k).to_string() } else { str_lossy(k) };
    let d = md(m);
    let mut found = None;
    for (name, i) in d.names().iter() {
        if *name == n && (found.is_none() || d.regs().get(*i).is_some_and(|r| r.is_some())) {
            found = Some(*i);
        }
    }
    match found {
        Some(i) => Ok(Some(i)),
        None => Err(th.index_error(format!("undefined group name reference: {}", n))),
    }
}
fn m_aref(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 2)?;
    if a.len() == 2 || is_range(a[0]) {
        let all = m_to_a(th, s, &[], Value::NIL)?;
        return call(th, all, sym::AREF, a);
    }
    let k = a[0];
    if k.is_static_sym() || is_string(k) {
        let i = name_index(th, s, k)?;
        return Ok(i.map_or(Value::NIL, |i| md_group(s, i)));
    }
    let i = expect_int(th, k)?;
    let n = md(s).regs().len() as i64;
    let i = if i < 0 { i + n } else { i };
    if i < 0 {
        return Ok(Value::NIL);
    }
    Ok(md_group(s, i as usize))
}
fn m_to_a(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let n = md(s).regs().len();
    Ok(ary_collect((0..n).map(|i| md_group(s, i))))
}
fn m_captures(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let n = md(s).regs().len();
    Ok(ary_collect((1..n).map(|i| md_group(s, i))))
}
fn m_named_captures(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    // compat11: named_captures(symbolize_names: true)
    let (_, kw) = kwargs(th, a);
    let symk = kw_get(th, kw, "symbolize_names")?.is_some_and(|v| v.truthy());
    let h = hash_new();
    for (n, i) in md(s).names().to_vec() {
        let v = md_group(s, i);
        let k = if symk { intern(&n) } else { str_from(&n) };
        if v.truthy() || hash_get(th, h, k)?.is_none() {
            hash_set(th, h, k, v)?;
        }
    }
    Ok(h)
}
fn m_pre(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let d = md(s);
    let (x, _) = d.regs()[0].unwrap();
    Ok(str_new_class(&rstr(d.str).s[..x], str_enc(d.str), vm().c.string))
}
fn m_post(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let d = md(s);
    let (_, y) = d.regs()[0].unwrap();
    Ok(str_new_class(&rstr(d.str).s[y..], str_enc(d.str), vm().c.string))
}
fn group_arg(th: &mut Thread, s: Value, k: Value) -> R<usize> {
    if k.is_static_sym() || is_string(k) {
        return Ok(name_index(th, s, k)?.unwrap_or(0));
    }
    let i = expect_int(th, k)?;
    if i < 0 || i as usize >= md(s).regs().len() {
        return Err(th.index_error(format!("index {} out of matches", i)));
    }
    Ok(i as usize)
}
fn m_begin(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let i = group_arg(th, s, a[0])?;
    let d = md(s);
    Ok(d.regs()[i].map_or(Value::NIL, |(x, _)| usz(byte_to_char(d.str, x))))
}
fn m_end(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let i = group_arg(th, s, a[0])?;
    let d = md(s);
    Ok(d.regs()[i].map_or(Value::NIL, |(_, y)| usz(byte_to_char(d.str, y))))
}
fn m_offset(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let x = m_begin(th, s, a, b)?;
    let y = m_end(th, s, a, b)?;
    Ok(ary_new(vec![x, y]))
}
fn m_inspect(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let d = md(s);
    if !is_regexp(d.re) {
        // CRuby match_inspect for a String pattern (no Regexp made yet): the raw match
        let g0 = md_group(s, 0);
        return Ok(str_from(&format!("#<MatchData: {}>", str_lossy(g0))));
    }
    let mut out = String::from("#<MatchData ");
    let g0 = md_group(s, 0);
    out.push_str(&inspect_str(th, g0)?);
    for i in 1..d.regs().len() {
        let name = d.names().iter().find(|(_, k)| *k == i).map(|(n, _)| n.clone()).unwrap_or_else(|| i.to_string());
        let g = md_group(s, i);
        out.push_str(&format!(" {}:{}", name, inspect_str(th, g)?));
    }
    out.push('>');
    Ok(str_from(out))
}
fn m_values_at(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let out = ary_new(vec![]);
    let n = md_regs(s).len() as i64;
    for &k in a {
        // an integer Range expands like Array#values_at (nil past the last group)
        if is_range(k) {
            let rr = rrange(k);
            let b0 = if rr.beg.is_nil() { 0 } else { expect_int(th, rr.beg)? };
            let e0 = if rr.end.is_nil() { n } else { expect_int(th, rr.end)? };
            let excl = rr.excl || rr.end.is_nil();
            let beg = if b0 < 0 { b0 + n } else { b0 };
            if beg < 0 || beg > n {
                let i = inspect_str(th, k)?;
                return Err(th.range_error(format!("{} out of range", i)));
            }
            let mut end = if e0 < 0 { e0 + n } else { e0 };
            if !excl {
                end += 1;
            }
            for i in beg..end.max(beg) {
                let v = if i < n { m_aref(th, s, &[Value::fixnum(i)], b)? } else { Value::NIL };
                ary_push(out, v);
            }
            continue;
        }
        let v = m_aref(th, s, &[k], b)?;
        ary_push(out, v);
    }
    Ok(out)
}

pub fn init() {
    vm().hooks.regexp_literal = Some(r_new_plain);
    let c = &vm().c;
    let (r, m) = (c.regexp, c.match_data);
    // Regexp::TimeoutError < RegexpError (raised by a match past Regexp.timeout)
    if const_get_own(r, intern("TimeoutError")).is_none() {
        define_class_under(r, "TimeoutError", c.regexp_error);
    }
    undef_method(singleton_class_of(m).unwrap(), intern("allocate"));
    undef_method(singleton_class_of(m).unwrap(), sym::NEW);
    cdata(r).alloc = Some(|_, cls| Ok(typed_new(cls, Kind::Regexp, Box::new(UninitializedRegexp))));
    def_s(r, "new", -1, r_new);
    def_private(r, "initialize", -1, r_init);
    def_private(r, "initialize_copy", 1, |th, s, a, _| {
        // typed_dup has already cloned an initialized pattern.
        let src = checked_re(th, a[0])?;
        if typed::<UninitializedRegexp>(s).is_some() {
            check_uninitialized(th, s)?;
            let copy = src.clone_payload().ok_or_else(|| th.type_error("can't dup Regexp"))?;
            jdruby_gc::adjust_external(copy.external_size() as isize);
            rtyped(s).p = Some(copy);
        }
        Ok(s)
    });
    def_s(r, "compile", -1, r_new);
    def_s(r, "quote", 1, |th, _, a, _| { let s = if a[0].is_static_sym() { str_from(sym_str(a[0])) } else { expect_str(th, a[0])? }; let e = escape(&rstr(s).s); let enc = if e.is_ascii() && crate::string::enc_info(str_enc(s)).ascii { ENC_ASCII } else { str_enc(s) }; Ok(str_from_vec(e, enc)) });
    def_alias(singleton_class_of(r).unwrap(), "escape", "quote"); // compat11: an alias, as CRuby
    def_s(r, "union", -1, r_union);
    def_s(r, "last_match", -1, |th, _, a, _| {
        check_args(th, a, 0, 1)?;
        let m = last_match(th);
        if a.is_empty() {
            return Ok(m);
        }
        // CRuby 4.0 rb_reg_s_last_match: no match -> nil before any argument check
        if m.is_nil() {
            return Ok(Value::NIL);
        }
        if !(is_symbol(a[0]) || is_string(a[0])) {
            let i = expect_int(th, a[0])?;
            return call(th, m, sym::AREF, &[fix(i)]);
        }
        // a name that is not a group of the match: IndexError (match_backref_number)
        let names = call_str(th, m, "names", &[])?;
        let nm = if is_symbol(a[0]) { sym_str(a[0]).to_string() } else { str_lossy(a[0]) };
        if is_array(names) && !ary_ref(names).iter().any(|&x| is_string(x) && str_lossy(x) == nm) {
            return Err(th.index_error(format!("undefined group name reference: {}", nm)));
        }
        call(th, m, sym::AREF, a)
    });
    for (n, v) in [("IGNORECASE", OPT_I), ("EXTENDED", OPT_X), ("MULTILINE", OPT_M), ("FIXEDENCODING", OPT_FIXED), ("NOENCODING", OPT_N)] {
        const_set(r, intern(n), Value::fixnum(v));
    }
    def(r, "=~", 1, r_match_op);
    def(r, "===", 1, r_eqq);
    def(r, "match", -1, r_match);
    def(r, "match?", -1, r_match_p);
    def(r, "source", 0, |th, s, _, _| {
        let r = checked_re(th, s)?;
        let e = re_enc(r);
        Ok(freeze(str_from_vec(source_bytes(th, r)?, if e == ENC_BINARY && r.src.is_ascii() && !re_fixed(r) { ENC_ASCII } else { e })))
    });
    def(r, "to_s", 0, r_to_s);
    def(r, "inspect", 0, r_inspect);
    // FIXEDENCODING (16) is part of #options whenever #fixed_encoding? is true (/あ/ -> 16)
    def(r, "options", 0, |th, s, _, _| {
        Ok(Value::fixnum(public_options(checked_re(th, s)?)))
    });
    def(r, "encoding", 0, |_, s, _, _| Ok(crate::string::enc_object(typed::<Re>(s).map_or(ENC_BINARY, |r| re_enc(r)))));
    def(r, "fixed_encoding?", 0, |_, s, _, _| Ok(bool_v(typed::<Re>(s).is_some_and(|r| re_fixed(r)))));
    def_s(r, "linear_time?", -1, |th, _, a, _| {
        let (a, _) = kwargs(th, a);
        check_args(th, &a, 1, 2)?;
        let v = a[0];
        if is_regexp(v) && a.len() > 1 {
            crate::kernel::warn_at_caller(th, "flags ignored", false)?;
        }
        let src = if is_regexp(v) { checked_re(th, v)?.src.clone() } else { rstr(expect_str(th, v)?).s.clone() };
        let s = String::from_utf8_lossy(&src);
        // Onigmo (CRuby 3.3+) memoizes lookarounds, atomic groups, possessive
        // quantifiers and subexpression calls; back-references and absence
        // operators stay non-linear
        let bad = ["(?~", "\\k<", "\\k'"];
        let backref = src.windows(2).any(|w| w[0] == b'\\' && (b'1'..=b'9').contains(&w[1]));
        Ok(bool_v(!backref && !bad.iter().any(|b| s.contains(b))))
    });
    def(r, "casefold?", 0, |th, s, _, _| Ok(bool_v(checked_re(th, s)?.opts & OPT_I != 0)));
    def(r, "names", 0, |th, s, _, _| {
        let mut v = Vec::new();
        for (name, _) in &checked_re(th, s)?.names {
            if !v.contains(name) {
                v.push(name.clone());
            }
        }
        Ok(ary_collect(v.into_iter().map(str_from)))
    });
    def(r, "==", 1, |th, s, a, _| {
        if s != a[0] && is_regexp(a[0]) {
            checked_re(th, s)?;
            checked_re(th, a[0])?;
        }
        Ok(bool_v(re_equal(s, a[0])))
    });
    if let Some(me) = find_method(r, intern("==")) {
        let m = me_dup(me);
        rme(m).name = intern("eql?");
        add_method(r, intern("eql?"), m);
    }
    def(r, "named_captures", 0, |th, s, _, _| {
        let h = hash_new();
        for (n, i) in checked_re(th, s)?.names.clone() {
            let k = str_from(&n);
            let cur = hash_get(th, h, k)?;
            let l = match cur { None => { let l = ary_new(vec![]); hash_set(th, h, k, l)?; l } Some(c) => c };
            ary_push(l, usz(i));
        }
        Ok(h)
    });
    def(r, "~", 0, |th, s, _, _| {
        let l = last_line(th);
        if !is_string(l) {
            set_last_match(th, Value::NIL);
            return Ok(Value::NIL);
        }
        r_match_op(th, s, &[l], Value::NIL)
    });
    def(r, "timeout", 0, |th, s, _, _| Ok(checked_re(th, s)?.timeout.map_or(Value::NIL, float_new)));
    def_s(r, "timeout", 0, |_, _, _, _| {
        let t = f64::from_bits(GLOBAL_TIMEOUT.load(std::sync::atomic::Ordering::Relaxed));
        Ok(if t > 0.0 { float_new(t) } else { Value::NIL })
    });
    def_s(r, "timeout=", 1, |th, _, a, _| {
        let v = a[0];
        let timeout = timeout_seconds(th, v)?.unwrap_or(0.0);
        GLOBAL_TIMEOUT.store(timeout.to_bits(), std::sync::atomic::Ordering::Relaxed);
        Ok(v)
    });
    def_s(r, "try_convert", 1, |th, _, a, _| {
        let v = a[0];
        if is_regexp(v) {
            return Ok(v);
        }
        if !respond_to(v, intern("to_regexp"), true) {
            return Ok(Value::NIL);
        }
        let x = call_str(th, v, "to_regexp", &[])?;
        if x.is_nil() || is_regexp(x) {
            return Ok(x);
        }
        let cn = class_name(obj_class(v));
        Err(th.type_error(format!("can't convert {} to Regexp ({}#to_regexp gives {})", cn, cn, class_name(obj_class(x)))))
    });
    // compat12 (rb_reg_hash): source and the i/x/m options
    def(r, "hash", 0, |th, s, _, _| {
        let r = checked_re(th, s)?;
        Ok(Value::fixnum(((jdruby_runtime::fx::hash_bytes(&r.src) ^ ((r.opts as u64 & 7) << 9)) >> 2) as i64))
    });
    def(r, "freeze", 0, |_, s, _, _| Ok(freeze(s)));
    undef_method(singleton_class_of(m).unwrap(), sym::NEW);
    def(m, "[]", -1, m_aref);
    def(m, "to_a", 0, m_to_a);
    def(m, "captures", 0, m_captures);
    def(m, "deconstruct", 0, m_captures);
    def(m, "named_captures", -1, m_named_captures);
    def(m, "deconstruct_keys", 1, |th, s, a, _| {
        let h = hash_new();
        let names = md(s).names().to_vec();
        if a[0].is_nil() {
            for (n, _) in names {
                let i = name_index(th, s, str_from(&n))?.unwrap_or(0);
                hash_set(th, h, intern(&n), md_group(s, i))?;
            }
            return Ok(h);
        }
        if !is_array(a[0]) {
            return Err(th.type_error(format!("wrong argument type {} (expected Array)", class_name(obj_class(a[0])))));
        }
        let keys = ary(a[0]).clone();
        if keys.len() > names.len() {
            return Ok(h);
        }
        for k in keys {
            if !k.is_static_sym() {
                if is_symbol(k) { break; }
                return Err(th.type_error(format!("wrong argument type {} (expected Symbol)", class_name(obj_class(k)))));
            }
            if !names.iter().any(|(n, _)| n.as_str() == sym_str(k)) {
                break;
            }
            let i = name_index(th, s, k)?.unwrap_or(0);
            hash_set(th, h, k, md_group(s, i))?;
        }
        Ok(h)
    });
    def(m, "match", 1, |th, s, a, _| {
        let i = group_arg(th, s, a[0])?;
        Ok(md_group(s, i))
    });
    def(m, "match_length", 1, |th, s, a, _| {
        let i = group_arg(th, s, a[0])?;
        let g = md_group(s, i);
        if g.is_nil() { return Ok(Value::NIL); }
        Ok(usz(String::from_utf8_lossy(&rstr(g).s).chars().count()))
    });
    // compat11: each name once (duplicate group names)
    def(m, "names", 0, |_, s, _, _| { let mut v: Vec<String> = Vec::new(); for (n, _) in md(s).names().iter() { if !v.contains(n) { v.push(n.clone()); } } Ok(ary_collect(v.into_iter().map(str_from))) });
    def(m, "pre_match", 0, m_pre);
    def(m, "post_match", 0, m_post);
    def(m, "begin", 1, m_begin);
    def(m, "end", 1, m_end);
    def(m, "offset", 1, m_offset);
    def(m, "byteoffset", 1, |th, s, a, _| { let i = group_arg(th, s, a[0])?; let d = md(s); Ok(match d.regs()[i] { Some((x, y)) => ary_new(vec![usz(x), usz(y)]), None => ary_new(vec![Value::NIL, Value::NIL]) }) });
    def(m, "bytebegin", 1, |th, s, a, _| { let i = group_arg(th, s, a[0])?; let d = md(s); Ok(d.regs()[i].map_or(Value::NIL, |(x, _)| usz(x))) });
    def(m, "byteend", 1, |th, s, a, _| { let i = group_arg(th, s, a[0])?; let d = md(s); Ok(d.regs()[i].map_or(Value::NIL, |(_, y)| usz(y))) });
    def(m, "to_s", 0, |_, s, _, _| Ok(md_group(s, 0)));
    def(m, "inspect", 0, m_inspect);
    def(m, "size", 0, |_, s, _, _| Ok(usz(md(s).regs().len())));
    def(m, "length", 0, |_, s, _, _| Ok(usz(md(s).regs().len())));
    def(m, "string", 0, |_, s, _, _| Ok(md(s).str));
    def(m, "regexp", 0, |th, s, _, _| {
        // md_for_str keeps the String pattern: its escaped Regexp is built on first use
        let d = md(s);
        if d.re == Value::TRUE {
            // al3 md_for_str: the pattern is the text of group 0
            let (a, b) = d.regs()[0].unwrap_or((0, 0));
            let src = rstr(d.str).s[a..b].to_vec();
            let r = regexp_new(th, &escape(&src), 0)?;
            let d = md(s);
            d.re = r;
            wb(s, r);
        } else if is_string(d.re) {
            let r = regexp_new(th, &escape(&rstr(d.re).s), 0)?;
            let d = md(s);
            d.re = r;
            wb(s, r);
        }
        Ok(md(s).re)
    });
    // compat9: CRuby match_equal: same string (String#==), same regexp (Regexp#==), same spans
    for n in ["==", "eql?"] {
        def(m, n, 1, |th, s, a, _| {
            let o = a[0];
            if o == s {
                return Ok(Value::TRUE);
            }
            if typed::<Md>(o).is_none() || typed::<Md>(s).is_none() {
                return Ok(Value::FALSE);
            }
            if !call_str(th, md(s).str, "==", &[md(o).str])?.truthy() {
                return Ok(Value::FALSE);
            }
            let (x, y) = (call_str(th, s, "regexp", &[])?, call_str(th, o, "regexp", &[])?);
            Ok(bool_v(re_equal(x, y) && md(s).regs() == md(o).regs()))
        });
    }
    // equal MatchData hash equal (CRuby match_hash): regexp source, string bytes, spans
    def(m, "hash", 0, |th, s, _, _| {
        let r = call_str(th, s, "regexp", &[])?;
        let re = checked_re(th, r)?;
        let mut b = re.src.clone();
        b.push((re.opts & 7) as u8);
        b.extend_from_slice(&rstr(md(s).str).s);
        for g in md(s).regs() {
            let (x, y) = g.map(|(x, y)| (x as i64, y as i64)).unwrap_or((-1, -1));
            b.extend_from_slice(&x.to_le_bytes());
            b.extend_from_slice(&y.to_le_bytes());
        }
        Ok(Value::fixnum((jdruby_runtime::fx::hash_bytes(&b) >> 2) as i64))
    });
    def(m, "values_at", -1, m_values_at);
}
