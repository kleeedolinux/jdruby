//! String (mutable byte strings; UTF-8 / ASCII-8BIT / US-ASCII) and Encoding.
use crate::regexp::{is_regexp, md_regs, re_search, to_regexp};
use crate::util::*;
use jdruby_runtime::*;

pub fn bytes(v: Value) -> &'static mut StrBuf {
    str_bytes(v)
}
fn utf8(v: Value) -> bool {
    str_enc(v) == ENC_UTF8
}
pub(crate) fn modify(th: &mut Thread, v: Value) -> R<()> {
    check_frozen(th, v)?;
    if hdr(v).flags & FL_EXIVAR != 0 && ivar_get(v, intern("__io_buffer_lock")) == v {
        return Err(th.runtime_error("can't modify string; temporarily locked"));
    }
    unchill(th, v)
}
/// First mutation of a chilled String: it becomes a plain String; a deprecation
/// warning (CRuby rb_str_modify -> chilled_string_warn).
pub fn unchill(th: &mut Thread, v: Value) -> R<()> {
    use jdruby_runtime::entry::{FL_CHILLED, FL_CHILLED_SYM};
    if !v.is_heap() || hdr(v).flags & (FL_CHILLED | FL_CHILLED_SYM) == 0 {
        return Ok(());
    }
    let sym = hdr(v).flags & FL_CHILLED_SYM != 0;
    jdruby_gc::fl_clear(v, FL_CHILLED | FL_CHILLED_SYM);
    // the caller may not have taken its keyword-argument flag yet (encode!(**opts))
    let kw = th.kw;
    let r = if sym {
        let name = String::from_utf8_lossy(bytes(v)).into_owned();
        crate::kernel::warn_deprecated(th, &format!("string returned by :{}.to_s will be frozen in the future", name))
    } else {
        crate::kernel::warn_deprecated(th, "literal string will be frozen in the future (run with --debug-frozen-string-literal for more information)")
    };
    th.kw = kw;
    r
}
/// The String is chilled (unfrozen literal / Symbol#to_s result).
pub fn is_chilled(v: Value) -> bool {
    v.is_heap() && hdr(v).flags & (jdruby_runtime::entry::FL_CHILLED | jdruby_runtime::entry::FL_CHILLED_SYM) != 0
}
fn new_like(v: Value, b: Vec<u8>) -> Value {
    str_from_vec(b, str_enc(v))
}
/// Character structure of an encoding (CRuby's mbc_enc_len per encoding family).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MbKind {
    Single,
    Utf8,
    Cesu8,
    EucJp,
    Sjis,
    Gbk,
    Gb18030,
    Big5,
    /// EUC-KR / GB2312 / EUC-TW / CP949: 0xA1..0xFE (0x81.. for CP949) lead + 1 byte
    Euc2,
    Utf16Le,
    Utf16Be,
    Utf32Le,
    Utf32Be,
    /// compat11: Emacs-Mule (Onigmo emacs_mule.c): 0x81..0x8F lead + 1, 0x90..0x9B + 2,
    /// 0x9C..0x9D + 3 trailing bytes 0xA0..0xFF; 0x80 and 0x9E..0xFF alone are invalid
    EmacsMule,
}
pub fn mb_kind(enc: u64) -> MbKind {
    if enc == ENC_UTF8 {
        return MbKind::Utf8;
    }
    if enc == ENC_BINARY || enc == ENC_ASCII {
        return MbKind::Single;
    }
    match enc_info(enc).name {
        "UTF8-MAC" | "UTF8-DoCoMo" | "UTF8-KDDI" | "UTF8-SoftBank" => MbKind::Utf8,
        "CESU-8" => MbKind::Cesu8,
        "EUC-JP" | "eucJP-ms" | "CP51932" | "EUC-JIS-2004" | "CP20932" => MbKind::EucJp,
        "Shift_JIS" | "Windows-31J" | "MacJapanese" | "SJIS-DoCoMo" | "SJIS-KDDI" | "SJIS-SoftBank" => MbKind::Sjis,
        "GBK" | "CP936" => MbKind::Gbk,
        "GB18030" => MbKind::Gb18030,
        "Big5" | "Big5-HKSCS" | "Big5-UAO" | "CP950" | "CP951" => MbKind::Big5,
        "EUC-KR" | "CP949" | "GB2312" | "EUC-TW" | "GB12345" => MbKind::Euc2,
        "UTF-16LE" => MbKind::Utf16Le,
        "UTF-16BE" | "UCS-2BE" => MbKind::Utf16Be,
        "UTF-32LE" | "UCS-4LE" => MbKind::Utf32Le,
        "UTF-32BE" => MbKind::Utf32Be,
        "Emacs-Mule" | "stateless-ISO-2022-JP" | "stateless-ISO-2022-JP-KDDI" => MbKind::EmacsMule,
        _ => MbKind::Single,
    }
}
/// CESU-8 represents a supplementary character as two UTF-8-encoded
/// surrogate code units. Err(n) gives the length of a malformed or
/// incomplete prefix, excluding any byte that must be read again.
fn cesu_char(b: &[u8]) -> Result<(usize, u32), usize> {
    let n = match b[0] {
        0..=0x7f => return Ok((1, b[0] as u32)),
        0xc2..=0xdf => 2,
        0xed if matches!(b.get(1), Some(0xa0..=0xaf)) => 6,
        0xe0..=0xef => 3,
        _ => return Err(1),
    };
    for i in 1..n {
        let Some(&byte) = b.get(i) else { return Err(i) };
        let valid = match i {
            1 if b[0] == 0xe0 => (0xa0..=0xbf).contains(&byte),
            1 if b[0] == 0xed => (0x80..=0xaf).contains(&byte),
            3 => byte == 0xed,
            4 => (0xb0..=0xbf).contains(&byte),
            _ => (0x80..=0xbf).contains(&byte),
        };
        if !valid { return Err(i); }
    }
    let low = |i: usize| ((b[i] & 0x3f) as u32) << 6 | (b[i + 1] & 0x3f) as u32;
    let cp = match n {
        2 => ((b[0] & 0x1f) as u32) << 6 | (b[1] & 0x3f) as u32,
        3 => ((b[0] & 0x0f) as u32) << 12 | low(1),
        _ => 0x10000 + ((low(1) & 0x3ff) << 10) + (low(4) & 0x3ff),
    };
    Ok((n, cp))
}
/// Byte length of the character at `i` (1 for a broken/truncated one).
pub fn kind_char_len(k: MbKind, b: &[u8], i: usize) -> usize {
    let c = b[i];
    let rest = b.len() - i;
    let trail = |n: usize, ok: &dyn Fn(u8) -> bool| -> usize { if rest >= n && b[i + 1..i + n].iter().all(|&t| ok(t)) { n } else { 1 } };
    match k {
        MbKind::Single => 1,
        MbKind::Utf8 => char_len_at(b, i),
        MbKind::Cesu8 => cesu_char(&b[i..]).map_or(1, |(n, _)| n),
        MbKind::EucJp => match c {
            0x8e => trail(2, &|t| (0xa1..=0xfe).contains(&t)),
            0x8f => trail(3, &|t| (0xa1..=0xfe).contains(&t)),
            0xa1..=0xfe => trail(2, &|t| (0xa1..=0xfe).contains(&t)),
            _ => 1,
        },
        MbKind::Sjis => match c {
            0x81..=0x9f | 0xe0..=0xfc => trail(2, &|t| (0x40..=0x7e).contains(&t) || (0x80..=0xfc).contains(&t)),
            _ => 1,
        },
        MbKind::Gbk | MbKind::Big5 => match c {
            0x81..=0xfe => trail(2, &|t| (0x40..=0x7e).contains(&t) || (0x80..=0xfe).contains(&t) || (k == MbKind::Big5 && (0xa1..=0xfe).contains(&t))),
            _ => 1,
        },
        MbKind::Gb18030 => match c {
            0x81..=0xfe if rest >= 4 && (0x30..=0x39).contains(&b[i + 1]) && (0x81..=0xfe).contains(&b[i + 2]) && (0x30..=0x39).contains(&b[i + 3]) => 4,
            0x81..=0xfe => trail(2, &|t| (0x40..=0x7e).contains(&t) || (0x80..=0xfe).contains(&t)),
            _ => 1,
        },
        MbKind::Euc2 => match c {
            0xa1..=0xfe => trail(2, &|t| (0xa1..=0xfe).contains(&t)),
            _ => 1,
        },
        MbKind::Utf16Le | MbKind::Utf16Be => {
            if rest < 2 {
                return rest;
            }
            let hi = if k == MbKind::Utf16Le { b[i + 1] } else { c };
            if (0xd8..=0xdb).contains(&hi) && rest >= 4 {
                let hi2 = if k == MbKind::Utf16Le { b[i + 3] } else { b[i + 2] };
                if (0xdc..=0xdf).contains(&hi2) {
                    return 4;
                }
            }
            2
        }
        MbKind::Utf32Le | MbKind::Utf32Be => rest.min(4),
        MbKind::EmacsMule => match c {
            0x81..=0x8f => trail(2, &|t| t >= 0xa0),
            0x90..=0x9b => trail(3, &|t| t >= 0xa0),
            0x9c..=0x9d => trail(4, &|t| t >= 0xa0),
            _ => 1,
        },
    }
}
pub fn enc_char_len(enc: u64, b: &[u8], i: usize) -> usize {
    kind_char_len(mb_kind(enc), b, i)
}
/// True for a possible prefix of a character that needs more input.
/// A complete character and a malformed prefix must both let IO#getc
/// return immediately, even if a pipe's writer is still open.
pub(crate) fn char_incomplete(k: MbKind, b: &[u8]) -> bool {
    use MbKind::*;
    let Some(&lead) = b.first() else { return false };
    if k == Cesu8 {
        return b.len() < 6 && matches!(lead, 0xc2..=0xef) && cesu_char(b) == Err(b.len());
    }
    if b.len() >= 4 { return false; }
    match k {
        Single | Cesu8 => false,
        Utf8 => {
            if lead < 0xc2 || lead > 0xf4 || b.len() >= utf8_len(lead) { return false; }
            std::str::from_utf8(b).is_err_and(|e| e.error_len().is_none())
        }
        Utf16Le | Utf16Be => {
            if b.len() < 2 { return true; }
            let hi = if k == Utf16Le { b[1] } else { b[0] };
            (0xd8..=0xdb).contains(&hi) && (b.len() == 2 || k == Utf16Le || (0xdc..=0xdf).contains(&b[2]))
        }
        Utf32Le | Utf32Be => true,
        EucJp => match lead {
            0x8e | 0xa1..=0xfe => b.len() == 1,
            0x8f => b.len() == 1 || b.len() == 2 && (0xa1..=0xfe).contains(&b[1]),
            _ => false,
        },
        Sjis => b.len() == 1 && matches!(lead, 0x81..=0x9f | 0xe0..=0xfc),
        Gbk | Big5 => b.len() == 1 && (0x81..=0xfe).contains(&lead),
        Euc2 => b.len() == 1 && (0xa1..=0xfe).contains(&lead),
        Gb18030 => (0x81..=0xfe).contains(&lead)
            && (b.len() == 1 || b[1].is_ascii_digit() && (b.len() == 2 || (0x81..=0xfe).contains(&b[2]))),
        EmacsMule => {
            let len = match lead { 0x81..=0x8f => 2, 0x90..=0x9b => 3, 0x9c..=0x9d => 4, _ => 1 };
            b.len() < len && b[1..].iter().all(|&v| v >= 0xa0)
        }
    }
}
/// One character per byte for this string (single-byte encoding, or ASCII-only content
/// in an ASCII-compatible one).
fn bytewise(v: Value) -> bool {
    let k = mb_kind(str_enc(v));
    k == MbKind::Single || (!matches!(k, MbKind::Utf16Le | MbKind::Utf16Be | MbKind::Utf32Le | MbKind::Utf32Be) && rstr(v).s.is_ascii())
}
/// Byte offsets of each character start (plus the end).
pub fn char_offsets(b: &[u8], utf8: bool) -> Vec<usize> {
    char_offsets_enc(b, if utf8 { ENC_UTF8 } else { ENC_BINARY })
}
pub fn char_offsets_enc(b: &[u8], enc: u64) -> Vec<usize> {
    let k = mb_kind(enc);
    let mut out = Vec::with_capacity(b.len() + 1);
    let mut i = 0;
    while i < b.len() {
        out.push(i);
        i += kind_char_len(k, b, i);
    }
    out.push(b.len());
    out
}
pub fn char_len_at(b: &[u8], i: usize) -> usize {
    let n = utf8_len(b[i]);
    if n == 1 || i + n > b.len() || !b[i + 1..i + n].iter().all(|&c| c & 0xc0 == 0x80) {
        return 1;
    }
    // compat11: overlongs, surrogates and code points above U+10FFFF are one invalid byte each
    let c1 = b[i + 1];
    let ok = match b[i] {
        0xc0 | 0xc1 | 0xf5..=0xff => false,
        0xe0 => c1 >= 0xa0,
        0xed => c1 < 0xa0,
        0xf0 => c1 >= 0x90,
        0xf4 => c1 < 0x90,
        _ => true,
    };
    if ok { n } else { 1 }
}
pub fn char_count(v: Value) -> usize {
    let b = &rstr(v).s;
    if bytewise(v) {
        return b.len();
    }
    let k = mb_kind(str_enc(v));
    let mut n = 0;
    let mut i = 0;
    while i < b.len() {
        i += kind_char_len(k, b, i);
        n += 1;
    }
    n
}
/// Characters as byte slices.
pub fn chars_vec(v: Value) -> Vec<Vec<u8>> {
    let b = &rstr(v).s;
    let offs = char_offsets_enc(b, str_enc(v));
    offs.windows(2).map(|w| b[w[0]..w[1]].to_vec()).collect()
}
fn char_code(c: &[u8]) -> u32 {
    std::str::from_utf8(c).ok().and_then(|s| s.chars().next()).map(|c| c as u32).unwrap_or(c[0] as u32)
}
/// Code point of one character in `enc` (multibyte legacy encodings: the bytes big-endian).
fn char_code_enc(c: &[u8], enc: u64) -> u32 {
    match mb_kind(enc) {
        MbKind::Utf8 => char_code(c),
        MbKind::Cesu8 => cesu_char(c).map_or(c[0] as u32, |(_, cp)| cp),
        MbKind::Single => c[0] as u32,
        MbKind::Utf16Le | MbKind::Utf16Be => {
            let le = mb_kind(enc) == MbKind::Utf16Le;
            let u = |j: usize| -> u32 { if j + 1 >= c.len() { return 0; } (if le { u16::from_le_bytes([c[j], c[j + 1]]) } else { u16::from_be_bytes([c[j], c[j + 1]]) }) as u32 };
            let w = u(0);
            if c.len() == 4 { 0x10000 + ((w - 0xD800) << 10) + (u(2).wrapping_sub(0xDC00)) } else { w }
        }
        MbKind::Utf32Le => c.iter().rev().fold(0u32, |a, &x| (a << 8) | x as u32),
        _ => c.iter().fold(0u32, |a, &x| (a << 8) | x as u32),
    }
}
/// Substring by character `start`/`len` (`None` when out of range).
pub fn substr(v: Value, start: i64, len: i64) -> Option<Value> {
    let b = &rstr(v).s;
    let ascii = bytewise(v);
    let n = if ascii { b.len() } else { char_count(v) } as i64;
    let start = if start < 0 { start + n } else { start };
    if start < 0 || start > n || len < 0 {
        return None;
    }
    let len = len.min(n - start);
    // yj9: copy-on-write substring (shares the buffer of a long source)
    if ascii {
        return Some(str_sub_shared(v, start as usize, len as usize, str_enc(v)));
    }
    let offs = char_offsets_enc(b, str_enc(v));
    let (from, to) = (offs[start as usize], offs[(start + len) as usize]);
    Some(str_sub_shared(v, from, to - from, str_enc(v)))
}
fn byte_to_char_index(v: Value, byte: usize) -> usize {
    let b = &rstr(v).s;
    if bytewise(v) {
        return byte;
    }
    char_offsets_enc(b, str_enc(v)).iter().position(|&o| o >= byte).unwrap_or(0)
}
fn char_to_byte_index(v: Value, ch: usize) -> Option<usize> {
    let b = &rstr(v).s;
    if bytewise(v) {
        return if ch <= b.len() { Some(ch) } else { None };
    }
    char_offsets_enc(b, str_enc(v)).get(ch).copied()
}
fn find_bytes(h: &[u8], n: &[u8], from: usize) -> Option<usize> {
    if n.is_empty() {
        return if from <= h.len() { Some(from) } else { None };
    }
    if from >= h.len() {
        return None;
    }
    h[from..].windows(n.len()).position(|w| w == n).map(|p| p + from)
}
fn rfind_bytes(h: &[u8], n: &[u8], upto: usize) -> Option<usize> {
    let upto = upto.min(h.len().saturating_sub(n.len()));
    if n.len() > h.len() {
        return None;
    }
    (0..=upto).rev().find(|&i| &h[i..i + n.len()] == n)
}

// ---- construction / basics --------------------------------------------------------
fn s_alloc(_th: &mut Thread, c: Value) -> R {
    // compat11: String.allocate is BINARY (CRuby str_alloc_embed)
    Ok(str_new_class(b"", ENC_BINARY, c))
}
fn s_init(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    if let Some(&src) = a.first() {
        let src = expect_str(th, src)?;
        modify(th, s)?;
        // al1: String.new(long) / SafeBuffer.new(long) on a fresh String
        // shares src's buffer copy-on-write (ActionView: 4 KB per call)
        let (n, d) = (rstr(src).s.len(), &rstr(s).s);
        let fresh = d.is_empty() && d.is_inline() && d.capacity() >= 8;
        if !(fresh && n > str_inline_max() && cow_on() && src != s && rstr(src).s.share_into(&mut rstr(s).s, 0, n)) {
            let b = rstr(src).s.clone();
            str_replace_bytes(s, &b);
        }
        set_kbits(s, str_enc(src));
    }
    if let Some(e) = kw_get(th, kw, "encoding")? {
        let enc = enc_from_value(th, e)?;
        set_kbits(s, enc);
    }
    Ok(s)
}
fn s_new_s(th: &mut Thread, c: Value, a: &[Value], b: Value) -> R {
    let kw = th.take_kw();
    let o = str_new_class(b"", if a.is_empty() || kw && a.len() == 1 { ENC_BINARY } else { ENC_UTF8 }, c);
    if a.is_empty() {
        set_kbits(o, ENC_BINARY);
    }
    call_kw(th, o, sym::INITIALIZE, a, b, kw)?;
    Ok(o)
}
fn s_to_s(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    if class_of(s) == vm().c.string {
        Ok(s)
    } else {
        Ok(new_like(s, bytes(s).clone()))
    }
}
fn s_inspect(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(str_from_vec(str_inspect(s).into_bytes(), inspect_encoding()))
}
pub fn compat_error_class() -> Value {
    let ec = vm().c.encoding;
    const_get_own(ec, intern("CompatibilityError")).unwrap_or(vm().c.encoding_error)
}
/// String#undump: inverse of #dump (CRuby str_undump).
fn s_undump(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let enc = str_enc(s);
    if !enc_info(enc).ascii {
        return Err(th.raise(compat_error_class(), format!("ASCII incompatible encoding: {}", enc_info(enc).name)));
    }
    let b = bytes(s).clone();
    let invalid = "invalid dumped string; not wrapped with '\"' nor '\"...\".force_encoding(\"...\")' form";
    if b.contains(&0) {
        return Err(th.runtime_error("string contains null byte"));
    }
    if b.first() != Some(&b'"') {
        return Err(th.runtime_error(invalid));
    }
    let mut out: Vec<u8> = Vec::new();
    let mut res_enc = enc;
    let (mut utf8, mut binary) = (false, false);
    let hexv = |c: u8| (c as char).to_digit(16);
    let mut i = 1;
    loop {
        if i >= b.len() {
            return Err(th.runtime_error("unterminated dumped string"));
        }
        let c = b[i];
        if c >= 0x80 {
            return Err(th.runtime_error("non-ASCII character detected"));
        }
        if c == b'"' {
            i += 1;
            break;
        }
        if c != b'\\' {
            out.push(c);
            i += 1;
            continue;
        }
        i += 1;
        let Some(&e) = b.get(i) else { return Err(th.runtime_error("invalid escape")) };
        i += 1;
        match e {
            b'\\' | b'"' | b'#' => out.push(e),
            b'n' => out.push(b'\n'),
            b't' => out.push(b'\t'),
            b'r' => out.push(b'\r'),
            b'f' => out.push(0x0c),
            b'v' => out.push(0x0b),
            b'b' => out.push(0x08),
            b'a' => out.push(0x07),
            b'e' => out.push(0x1b),
            b'x' => {
                let (h1, h2) = (b.get(i).and_then(|&c| hexv(c)), b.get(i + 1).and_then(|&c| hexv(c)));
                let (Some(h1), Some(h2)) = (h1, h2) else { return Err(th.runtime_error("invalid hex escape")) };
                let byte = (h1 * 16 + h2) as u8;
                if byte >= 0x80 {
                    if utf8 {
                        return Err(th.runtime_error("hex escape and Unicode escape are mixed"));
                    }
                    binary = true;
                }
                out.push(byte);
                i += 2;
            }
            b'u' => {
                if binary {
                    return Err(th.runtime_error("hex escape and Unicode escape are mixed"));
                }
                utf8 = true;
                let mut cps = Vec::new();
                if b.get(i) == Some(&b'{') {
                    i += 1;
                    loop {
                        while b.get(i) == Some(&b' ') {
                            i += 1;
                        }
                        if b.get(i) == Some(&b'}') {
                            i += 1;
                            break;
                        }
                        let st = i;
                        let mut v: u32 = 0;
                        while let Some(d) = b.get(i).and_then(|&c| hexv(c)) {
                            v = v.saturating_mul(16).saturating_add(d);
                            i += 1;
                        }
                        if i == st || i - st > 6 {
                            return Err(th.runtime_error("invalid Unicode escape"));
                        }
                        cps.push(v);
                    }
                } else {
                    let mut v: u32 = 0;
                    for k in 0..4 {
                        match b.get(i + k).and_then(|&c| hexv(c)) {
                            Some(d) => v = v * 16 + d,
                            None => return Err(th.runtime_error("invalid Unicode escape")),
                        }
                    }
                    i += 4;
                    cps.push(v);
                }
                for v in cps {
                    match char::from_u32(v) {
                        Some(ch) => out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes()),
                        None => return Err(th.runtime_error("invalid Unicode codepoint")),
                    }
                }
                res_enc = ENC_UTF8;
            }
            _ => {
                out.push(b'\\');
                out.push(e);
            }
        }
    }
    let mut rest = &b[i..];
    // CRuby 3.4+ dumps "...".dup.force_encoding("...")
    if rest.starts_with(b".dup.force_encoding(\"") {
        rest = &rest[4..];
    }
    if !rest.is_empty() {
        let pre: &[u8] = b".force_encoding(\"";
        if !rest.starts_with(pre) || !rest.ends_with(b"\")") || rest.len() < pre.len() + 2 {
            return Err(th.runtime_error(invalid));
        }
        let name = &rest[pre.len()..rest.len() - 2];
        if name.is_empty() || name.contains(&b'"') {
            return Err(th.runtime_error(invalid));
        }
        let name = String::from_utf8_lossy(name).into_owned();
        match enc_index_by_name(&name) {
            Some(e) => res_enc = e,
            None => return Err(th.runtime_error(format!("dumped string has unknown encoding name: {}", name))),
        }
    }
    Ok(str_from_vec(out, res_enc))
}
fn s_dump(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    // rb_str_dump: ASCII-only result; "#{", "#$", "#@" escaped; \u for UTF-8
    // characters, \xHH for other bytes
    let b = bytes(s).clone();
    let utf8 = str_enc(s) == ENC_UTF8;
    let mut out = String::from("\"");
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\t' => out.push_str("\\t"),
            b'\r' => out.push_str("\\r"),
            0x0c => out.push_str("\\f"),
            0x0b => out.push_str("\\v"),
            0x08 => out.push_str("\\b"),
            0x07 => out.push_str("\\a"),
            0x1b => out.push_str("\\e"),
            b'#' => {
                if matches!(b.get(i + 1), Some(b'$') | Some(b'@') | Some(b'{')) {
                    out.push_str("\\#");
                } else {
                    out.push('#');
                }
            }
            c if c < 0x20 || c == 0x7f => out.push_str(&format!("\\x{:02X}", c)),
            c if c < 0x80 => out.push(c as char),
            _ => {
                let l = if utf8 { utf8_char_len(&b[i..]) } else { 0 };
                if l > 1 {
                    let ch = std::str::from_utf8(&b[i..i + l]).unwrap().chars().next().unwrap() as u32;
                    if ch < 0x10000 {
                        out.push_str(&format!("\\u{:04X}", ch));
                    } else {
                        out.push_str(&format!("\\u{{{:X}}}", ch));
                    }
                    i += l;
                    continue;
                }
                out.push_str(&format!("\\x{:02X}", c));
            }
        }
        i += 1;
    }
    out.push('"');
    // compat12 (rb_str_dump): the result keeps self's encoding when it is ASCII
    // compatible; otherwise ".force_encoding(name)" is appended and it is BINARY
    let e = str_enc(s);
    if !enc_info(e).ascii {
        out.push_str(&format!(".dup.force_encoding(\"{}\")", enc_info(e).name));
        return Ok(str_from_vec(out.into_bytes(), ENC_BINARY));
    }
    if e != ENC_UTF8 {
        return Ok(str_from_vec(out.into_bytes(), e));
    }
    Ok(str_from(out))
}
/// Length of the valid UTF-8 character at the start of `b` (0 if invalid).
fn utf8_char_len(b: &[u8]) -> usize {
    let n = match b[0] {
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => return 0,
    };
    if b.len() < n || std::str::from_utf8(&b[..n]).is_err() {
        return 0;
    }
    n
}
fn s_eq(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let o = a[0];
    if !is_string(o) {
        if o.is_heap() && rb_respond_to(th, o, sym::TO_STR)? {
            return Ok(bool_v(call(th, o, sym::EQ, &[s])?.truthy()));
        }
        return Ok(Value::FALSE);
    }
    Ok(bool_v(bytes(s) == bytes(o) && str_comparable(s, o)))
}
/// CRuby rb_respond_to (public only): the method table, unless the object
/// redefines respond_to? / respond_to_missing? in Ruby, which is then asked
/// (ActiveSupport DeprecatedConstantProxy delegates respond_to?).
fn rb_respond_to(th: &mut Thread, o: Value, name: Value) -> R<bool> {
    if respond_to(o, name, false) {
        return Ok(true);
    }
    let custom = |m: &str| find_method(class_of(o), intern(m)).map_or(false, |me| rme(me).kind != MeKind::Builtin);
    if custom("respond_to?") || custom("respond_to_missing?") {
        return Ok(call(th, o, intern("respond_to?"), &[name])?.truthy());
    }
    Ok(false)
}
fn s_eql(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(bool_v(is_string(a[0]) && bytes(s) == bytes(a[0]) && str_comparable(s, a[0])))
}
fn s_hash(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(Value::fixnum((jdruby_runtime::fx::hash_bytes(bytes(s)) >> 2) as i64))
}
fn s_cmp(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let o = a[0];
    let o = if is_string(o) {
        o
    } else {
        // rb_str_cmp_m: #to_str if it gives a String, else rb_invcmp (other <=> self, negated)
        let t = if o.is_heap() { call_opt(th, o, sym::TO_STR, &[])? } else { None };
        match t {
            Some(t) if is_string(t) => t,
            _ => {
                let r = if o.is_heap() { call_opt(th, o, sym::CMP, &[s])? } else { None };
                return match r {
                    None => Ok(Value::NIL),
                    Some(r) if r.is_nil() => Ok(Value::NIL),
                    Some(r) if r.is_fixnum() => Ok(Value::fixnum(-r.as_fixnum().signum())),
                    Some(r) => {
                        let gt = call(th, r, intern(">"), &[Value::fixnum(0)])?.truthy();
                        let lt = call(th, r, intern("<"), &[Value::fixnum(0)])?.truthy();
                        Ok(Value::fixnum(if gt { -1 } else if lt { 1 } else { 0 }))
                    }
                };
            }
        }
    };
    let c = rstr(s).s.cmp(&rstr(o).s) as i64;
    if c == 0 && str_enc(s) != str_enc(o) && str_compat(s, o).is_none() {
        return Ok(Value::fixnum(if str_enc(s) > str_enc(o) { 1 } else { -1 }));
    }
    Ok(Value::fixnum(c))
}
/// Encoding of the concatenation of two strings (CRuby enc_compatible_latter), None if
/// they are incompatible.
pub fn str_compat(a: Value, b: Value) -> Option<u64> {
    enc_compat_bytes(str_enc(a), &rstr(a).s, str_enc(b), &rstr(b).s)
}
/// rb_enc_compatible for two byte strings with encodings `e1`, `e2`.
pub fn enc_compat_bytes(e1: u64, ba: &[u8], e2: u64, bb: &[u8]) -> Option<u64> {
    if e1 == e2 {
        return Some(e1);
    }
    if bb.is_empty() {
        return Some(e1);
    }
    let (c1, c2) = (enc_info(e1).ascii, enc_info(e2).ascii);
    if ba.is_empty() {
        // is_ascii_string(str2) is never true in a non-ASCII-compatible encoding (UTF-16/32,
        // ISO-2022-JP): "".gsub-style builds take e2 (mail value_decode of =?UTF-16?B?...?=)
        return Some(if c1 && c2 && bb.is_ascii() { e1 } else { e2 });
    }
    if !c1 || !c2 {
        return None;
    }
    if bb.is_ascii() {
        return Some(e1);
    }
    if ba.is_ascii() {
        return Some(e2);
    }
    None
}
/// Name of an encoding in error messages ("BINARY (ASCII-8BIT)" for the binary one).
pub fn enc_msg_name(e: u64) -> String {
    if e == ENC_BINARY { "BINARY (ASCII-8BIT)".to_string() } else { enc_info(e).name.to_string() }
}
/// String interpolation ("a#{b}c"): parts joined with CRuby's encoding negotiation
/// (installed as jdruby_runtime::STR_CONCAT_IMPL).
fn interp_sym_on() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("JDRUBY_INTERP_SYM").as_deref() != Ok("0"))
}
/// Symbol#to_s is still the builtin (not redefined / overridden by a module).
fn sym_to_s_builtin() -> bool {
    match find_method(vm().c.symbol, sym::TO_S) {
        Some(me) => matches!(rme(me).kind, MeKind::Builtin) && rme(me).owner == vm().c.symbol,
        None => false,
    }
}
pub fn interp_concat(th: &mut Thread, parts: &[Value]) -> R {
    // cpx6: every part already a String: no #to_s can run, so the result String is
    // allocated once at its final size and filled in place (was: a Rust Vec, grown,
    // then copied into the String and freed). Same encoding negotiation as below.
    // JDRUBY_INTERP_DIRECT=0: old path.
    static DIRECT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *DIRECT.get_or_init(|| std::env::var("JDRUBY_INTERP_DIRECT").as_deref() != Ok("0")) && parts.iter().all(|&p| is_string(p)) {
        let total: usize = parts.iter().map(|&p| rstr(p).s.len()).sum();
        let v = jdruby_runtime::obj::str_with_capacity(total, ENC_UTF8, vm().c.string);
        let mut enc: Option<u64> = None;
        for &p in parts {
            let (sb, se): (&[u8], u64) = (&rstr(p).s[..], str_enc(p));
            let e = match enc {
                None => se,
                Some(e) => match enc_compat_bytes(e, &rstr(v).s[..], se, sb) {
                    Some(x) => x,
                    None => return Err(compat_error(th, e, se)),
                },
            };
            let e = if e == ENC_ASCII && se != ENC_ASCII && enc.is_some() && enc_info(se).ascii { se } else { e };
            enc = Some(e);
            rstr(v).s.extend_from_slice(sb);
        }
        set_kbits(v, enc.unwrap_or(ENC_UTF8));
        return Ok(v);
    }
    let mut out: Vec<u8> = Vec::new();
    let mut enc: Option<u64> = None;
    // al1: up-front size (String parts exactly, others estimated)
    out.reserve(parts.iter().map(|&p| if is_string(p) { rstr(p).s.len() } else { 8 }).sum());
    for &p in parts {
        // al1: a Symbol part reads its name in place (CRuby rb_sym2str: no
        // String per part) while Symbol#to_s is the builtin. JDRUBY_INTERP_SYM=0: old.
        let (sb, se): (&[u8], u64) = if p.is_static_sym() && interp_sym_on() && sym_to_s_builtin() {
            let b = sym_bytes(p);
            (b, if b.is_ascii() { ENC_ASCII } else { sym_enc(p).unwrap_or(ENC_UTF8) })
        } else {
            let s = to_s(th, p)?;
            (&rstr(s).s[..], str_enc(s))
        };
        let e = match enc {
            None => se,
            Some(e) => match enc_compat_bytes(e, &out, se, sb) {
                Some(x) => x,
                None => return Err(compat_error(th, e, se)),
            },
        };
        // rb_str_concat_literals: a US-ASCII result takes the next part's encoding
        let e = if e == ENC_ASCII && se != ENC_ASCII && enc.is_some() && enc_info(se).ascii { se } else { e };
        enc = Some(e);
        out.extend_from_slice(sb);
    }
    Ok(str_from_vec(out, enc.unwrap_or(ENC_UTF8)))
}
/// rb_enc_check: the encoding two strings combine to, or Encoding::CompatibilityError.
pub fn enc_check(th: &mut Thread, a: Value, b: Value) -> R<u64> {
    match str_compat(a, b) {
        Some(e) => Ok(e),
        None => Err(compat_error(th, str_enc(a), str_enc(b))),
    }
}
/// enc_check of `s` against every String among `args` (character-selector methods).
fn enc_check_all(th: &mut Thread, s: Value, args: &[Value]) -> R<()> {
    for &o in args {
        if is_string(o) {
            enc_check(th, s, o)?;
        }
    }
    Ok(())
}
pub fn compat_error(th: &mut Thread, e1: u64, e2: u64) -> Exc {
    th.raise(compat_error_class(), format!("incompatible character encodings: {} and {}", enc_msg_name(e1), enc_msg_name(e2)))
}
/// Strings can be equal (CRuby rb_str_comparable).
fn str_comparable(a: Value, b: Value) -> bool {
    let (e1, e2) = (str_enc(a), str_enc(b));
    if e1 == e2 {
        return true;
    }
    let (a1, a2) = (rstr(a).s.is_ascii(), rstr(b).s.is_ascii());
    if a1 && a2 {
        return enc_info(e1).ascii && enc_info(e2).ascii || rstr(a).s.is_empty() && rstr(b).s.is_empty();
    }
    (a1 && enc_info(e2).ascii && enc_info(e1).ascii) || (a2 && enc_info(e1).ascii && enc_info(e2).ascii)
}
fn s_plus(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let o = expect_str(th, a[0])?;
    let Some(enc) = str_compat(s, o) else { return Err(compat_error(th, str_enc(s), str_enc(o))) };
    let mut b = bytes(s).clone();
    b.extend_from_slice(bytes(o));
    Ok(str_from_vec(b, enc))
}
fn s_mul(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = expect_int(th, a[0])?;
    if n < 0 {
        return Err(th.arg_error("negative argument"));
    }
    if (bytes(s).len() as u128) * (n as u128) > (1u128 << 34) {
        return Err(th.arg_error("argument too big"));
    }
    Ok(new_like(s, bytes(s).repeat(n as usize)))
}
fn s_mod(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    // an Array (or #to_ary result) spreads into the arguments
    let v = a[0];
    let args = if is_array(v) {
        ary(v).clone()
    } else if v.is_heap() && !is_string(v) && !is_hash(v) && respond_to(v, intern("to_ary"), true) {
        let r = call(th, v, intern("to_ary"), &[])?;
        if is_array(r) {
            ary(r).clone()
        } else if r.is_nil() {
            vec![v]
        } else {
            let (c, rc) = (class_name(obj_class(v)), class_name(obj_class(r)));
            return Err(th.type_error(format!("can't convert {} to Array ({}#to_ary gives {})", c, c, rc)));
        }
    } else {
        vec![v]
    };
    let f = bytes(s).clone();
    let (r, e) = crate::format::sprintf_enc(th, &f, str_enc(s), &args)?;
    Ok(str_from_vec(r, e))
}
/// String#append_as_bytes(*objs) (3.4): raw bytes of Strings / low bytes of Integers,
/// no conversion, the receiver's encoding never changes.
fn s_append_as_bytes(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    let mut add: Vec<u8> = Vec::new();
    for &x in a {
        if is_string(x) {
            add.extend_from_slice(bytes(x));
        } else if x.is_fixnum() {
            add.push(x.as_fixnum() as u8);
        } else if is_integer(x) {
            let (_, le) = big_of(x).to_bytes_le();
            let neg = big_of(x).sign() == num_bigint::Sign::Minus;
            let lo = le.first().copied().unwrap_or(0);
            add.push(if neg { lo.wrapping_neg() } else { lo });
        } else {
            return Err(th.type_error(format!("wrong argument type {} (expected String or Integer)", class_name(obj_class(x)))));
        }
    }
    bytes(s).extend_from_slice(&add);
    Ok(s)
}
fn s_concat(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    // rb_str_concat_multi: arguments that are self use its initial value
    let init = if a.len() > 1 && a.iter().any(|&o| o == s) { Some(str_from_vec(bytes(s).clone(), str_enc(s))) } else { None };
    let _g = root_scope();
    if let Some(i) = init {
        root(i);
    }
    for &o in a {
        let o = if o == s { init.unwrap_or(o) } else { o };
        if is_integer(o) {
            let n = expect_int(th, o)?;
            if utf8(s) {
                match char::from_u32(n as u32) {
                    Some(c) if n >= 0 => {
                        let mut buf = [0u8; 4];
                        bytes(s).extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                    }
                    _ => return Err(th.range_error(format!("{} out of char range", n))),
                }
            } else {
                let e = str_enc(s);
                // compat12: other encodings encode the codepoint as Integer#chr(enc) does
                // (EUC-JP 0x81 -> RangeError; 0xA4A2 -> two bytes)
                if n >= 0x80 && e != ENC_ASCII && e != ENC_BINARY && enc_info(e).ascii {
                    let c = call_str(th, Value::fixnum(n), "chr", &[enc_object(e)])?;
                    let cb = bytes(c).clone();
                    bytes(s).extend_from_slice(&cb);
                    continue;
                }
                if !(0..256).contains(&n) {
                    return Err(th.range_error(format!("{} out of char range", n)));
                }
                bytes(s).push(n as u8);
                // a US-ASCII string given a byte 128..255 becomes BINARY
                if n >= 128 && str_enc(s) == ENC_ASCII {
                    set_kbits(s, ENC_BINARY);
                }
            }
            continue;
        }
        let o = expect_str(th, o)?;
        let Some(enc) = str_compat(s, o) else { return Err(compat_error(th, str_enc(s), str_enc(o))) };
        // cpx5: no copy of the argument's bytes unless it is the receiver
        // (GcVec::extend_from_slice copies its source before it grows)
        if o == s {
            let ob = bytes(o).clone();
            bytes(s).extend_from_slice(&ob);
        } else {
            let ob: &[u8] = &bytes(o)[..];
            bytes(s).extend_from_slice(ob);
        }
        if enc != str_enc(s) {
            set_kbits(s, enc);
        }
    }
    Ok(s)
}
fn s_length(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(usz(char_count(s)))
}
fn s_bytesize(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(usz(bytes(s).len()))
}
fn s_empty(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(bool_v(bytes(s).is_empty()))
}

// ---- indexing ----------------------------------------------------------------------
fn aref(th: &mut Thread, s: Value, a: &[Value]) -> R {
    check_args(th, a, 1, 2)?;
    if a.len() == 2 {
        if is_regexp(a[0]) {
            let m = re_search(th, a[0], s, 0, true)?;
            return match m {
                // rb_reg_nth_match: a negative capture index never reaches group 0
                Some(m) if a[1].is_fixnum() && a[1].as_fixnum() < 0 && a[1].as_fixnum() + md_regs(m).len() as i64 <= 0 => Ok(Value::NIL),
                Some(m) => call(th, m, sym::AREF, &[a[1]]),
                None => Ok(Value::NIL),
            };
        }
        let (st, len) = (expect_int(th, a[0])?, expect_int(th, a[1])?);
        return Ok(substr(s, st, len).unwrap_or(Value::NIL));
    }
    let i = a[0];
    if i.is_fixnum() {
        let r = substr(s, i.as_fixnum(), 1);
        return Ok(match r {
            Some(x) if !bytes(x).is_empty() => x,
            _ => Value::NIL,
        });
    }
    if is_range(i) {
        let n = char_count(s);
        return Ok(match range_beg_len(th, i, n)? {
            Some((b, l)) => substr(s, b as i64, l as i64).unwrap_or(Value::NIL),
            None => Value::NIL,
        });
    }
    if is_string(i) {
        return Ok(if find_bytes(bytes(s), bytes(i), 0).is_some() { new_like(i, bytes(i).clone()) } else { Value::NIL });
    }
    if is_regexp(i) {
        let m = re_search(th, i, s, 0, true)?;
        return match m {
            Some(m) => call(th, m, sym::AREF, &[Value::fixnum(0)]),
            None => Ok(Value::NIL),
        };
    }
    let n = expect_int(th, i)?;
    Ok(substr(s, n, 1).filter(|x| !bytes(*x).is_empty()).unwrap_or(Value::NIL))
}
fn s_aref(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    aref(th, s, a)
}
/// Replaces chars [start, start+len) with `rep`.
fn splice_chars(th: &mut Thread, s: Value, start: i64, len: i64, rep: Value) -> R<()> {
    let n = char_count(s) as i64;
    let st = if start < 0 { start + n } else { start };
    if st < 0 || st > n {
        return Err(th.index_error(format!("index {} out of string", start)));
    }
    let len = len.min(n - st).max(0);
    let bs = char_to_byte_index(s, st as usize).unwrap();
    let be = char_to_byte_index(s, (st + len) as usize).unwrap();
    let r = bytes(rep).clone();
    bytes(s).splice(bs..be, r);
    Ok(())
}
fn s_aset(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 2, 3)?;
    modify(th, s)?;
    // CRuby rb_str_aset_m: the target is located (and every IndexError/RangeError
    // raised) before the replacement is converted with #to_str
    let (b, e) = s_aset_target(th, s, a)?;
    let val = expect_str(th, *a.last().unwrap())?;
    let Some(enc) = str_compat(s, val) else { return Err(compat_error(th, str_enc(s), str_enc(val))) };
    let r = bytes(val).clone();
    bytes(s).splice(b..e, r);
    if str_enc(s) != enc {
        set_kbits(s, enc);
    }
    Ok(val)
}
/// Byte range of `s` replaced by `s[*a[..-1]] = v`.
fn s_aset_target(th: &mut Thread, s: Value, a: &[Value]) -> R<(usize, usize)> {
    let chars = |th: &mut Thread, start: i64, len: i64| -> R<(usize, usize)> {
        let n = char_count(s) as i64;
        if len < 0 {
            return Err(th.index_error(format!("negative length {}", len)));
        }
        let st = if start < 0 { start + n } else { start };
        if st < 0 || st > n {
            return Err(th.index_error(format!("index {} out of string", start)));
        }
        let len = len.min(n - st);
        Ok((char_to_byte_index(s, st as usize).unwrap(), char_to_byte_index(s, (st + len) as usize).unwrap()))
    };
    let i = a[0];
    if is_regexp(i) {
        let nth = if a.len() == 3 { Some(a[1]) } else { None };
        let Some(m) = re_search(th, i, s, 0, true)? else { return Err(th.index_error("regexp not matched")) };
        let regs = md_regs(m).len() as i64;
        let k = match nth {
            None => 0,
            Some(k) if is_string(k) || k.is_static_sym() || is_symbol(k) => crate::regexp::name_index(th, m, k)?.unwrap_or(0) as i64,
            Some(k) => {
                let k = expect_int(th, k)?;
                if k >= regs || k <= -regs {
                    return Err(th.index_error(format!("index {} out of regexp", k)));
                }
                if k < 0 { k + regs } else { k }
            }
        };
        return match md_regs(m)[k as usize] {
            Some(r) => Ok(r),
            None => Err(th.index_error(format!("regexp group {} not matched", k))),
        };
    }
    if a.len() == 3 {
        let (st, len) = (expect_int(th, a[0])?, expect_int(th, a[1])?);
        return chars(th, st, len);
    }
    if is_range(i) {
        let n = char_count(s);
        return match range_beg_len(th, i, n)? {
            Some((b, l)) => chars(th, b as i64, l as i64),
            None => {
                let rr = rrange(i);
                let d = |th: &mut Thread, v: Value| -> R<String> { Ok(if v.is_nil() { String::new() } else { expect_int(th, v)?.to_string() }) };
                let (x, y) = (d(th, rr.beg)?, d(th, rr.end)?);
                Err(th.range_error(format!("{}{}{} out of range", x, if rr.excl { "..." } else { ".." }, y)))
            }
        };
    }
    if is_string(i) {
        return match find_bytes(bytes(s), bytes(i), 0) {
            Some(p) => Ok((p, p + bytes(i).len())),
            None => Err(th.index_error("string not matched")),
        };
    }
    let n = expect_int(th, i)?;
    let cnt = char_count(s) as i64;
    if n > cnt || n < -cnt {
        return Err(th.index_error(format!("index {} out of string", n)));
    }
    chars(th, n, 1)
}
fn s_slice_bang(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    // CRuby str_modify_keep_cr first: a frozen receiver raises even without a match
    modify(th, s)?;
    if a.len() == 2 && is_regexp(a[0]) {
        // slice!(re, capture): remove exactly that capture's span
        let r = aref(th, s, a)?;
        if r.is_nil() {
            return Ok(r);
        }
        let m = last_match(th);
        if m.truthy() {
            let k = if is_string(a[1]) || is_symbol(a[1]) { crate::regexp::name_index(th, m, a[1])?.unwrap_or(0) as i64 } else { expect_int(th, a[1])? };
            let regs = md_regs(m);
            let n = regs.len() as i64;
            let k = if k < 0 { k + n } else { k };
            if let Some(Some((b0, e0))) = regs.get(k as usize).copied() {
                bytes(s).drain(b0..e0);
            }
        }
        return Ok(r);
    }
    let r = aref(th, s, a)?;
    if r.is_nil() {
        return Ok(r);
    }
    if a.len() == 2 && !is_regexp(a[0]) {
        let (st, len) = (expect_int(th, a[0])?, expect_int(th, a[1])?);
        splice_chars(th, s, st, len, str_from(""))?;
    } else if a[0].is_fixnum() {
        splice_chars(th, s, a[0].as_fixnum(), 1, str_from(""))?;
    } else if is_range(a[0]) {
        let n = char_count(s);
        if let Some((b, l)) = range_beg_len(th, a[0], n)? {
            splice_chars(th, s, b as i64, l as i64, str_from(""))?;
        }
    } else if let Some(p) = find_bytes(bytes(s), bytes(r), 0) {
        let l = bytes(r).len();
        bytes(s).drain(p..p + l);
    }
    Ok(r)
}
/// String#crypt: the system crypt(3) (libcrypt.so.1, dlopen'ed once like zlib.rs's libz)
fn s_crypt(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    type CryptFn = unsafe extern "C" fn(*const libc::c_char, *const libc::c_char) -> *mut libc::c_char;
    static F: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let salt = if !is_string(a[0]) && a[0].is_heap() && respond_to(a[0], sym::TO_STR, true) { let v = call(th, a[0], sym::TO_STR, &[])?; expect_str(th, v)? } else { expect_str(th, a[0])? };
    let key = bytes(s).clone();
    let sb = bytes(salt).clone();
    if key.contains(&0) {
        return Err(th.arg_error("string contains null byte"));
    }
    let sl = sb.iter().position(|&c| c == 0).unwrap_or(sb.len());
    if sl < 2 {
        return Err(th.arg_error("salt too short (need >=2 bytes)"));
    }
    let f = *F.get_or_init(|| unsafe {
        for lib in [c"libcrypt.so.1", c"libcrypt.so", c"libc.so.6"] {
            let h = libc::dlopen(lib.as_ptr(), libc::RTLD_NOW);
            if !h.is_null() {
                let p = libc::dlsym(h, c"crypt".as_ptr());
                if !p.is_null() {
                    return p as usize;
                }
            }
        }
        0
    });
    if f == 0 {
        return Err(th.raise(vm().c.not_implemented_error, "crypt() function is unimplemented on this machine"));
    }
    let (k, sc) = (std::ffi::CString::new(key).unwrap_or_default(), std::ffi::CString::new(sb[..sl].to_vec()).unwrap_or_default());
    let r = unsafe { std::mem::transmute::<usize, CryptFn>(f)(k.as_ptr(), sc.as_ptr()) };
    if r.is_null() {
        return Err(crate::exception::raise_errno_code(th, libc::EINVAL, "crypt"));
    }
    let out = unsafe { std::ffi::CStr::from_ptr(r) }.to_bytes().to_vec();
    Ok(str_from_vec(out, ENC_BINARY))
}
fn s_byteslice(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    // (CRuby str_byte_substr: the length after the argument conversions)
    let (st, len) = if a.len() == 2 {
        (expect_int(th, a[0])?, expect_int(th, a[1])?)
    } else if is_range(a[0]) {
        match range_beg_len(th, a[0], bytes(s).len())? {
            Some((x, l)) => (x as i64, l as i64),
            None => return Ok(Value::NIL),
        }
    } else {
        (expect_int(th, a[0])?, 1)
    };
    let n = bytes(s).len() as i64;
    let st = if st < 0 { st + n } else { st };
    let single = a.len() == 1 && !is_range(a[0]);
    if st < 0 || st > n || len < 0 || single && st == n {
        return Ok(Value::NIL);
    }
    let e = (st + len).min(n);
    Ok(str_sub_shared(s, st as usize, (e - st) as usize, str_enc(s)))
}
fn s_getbyte(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let i = expect_int(th, a[0])?;
    Ok(norm_index(i, bytes(s).len()).and_then(|i| bytes(s).get(i)).map_or(Value::NIL, |&b| Value::fixnum(b as i64)))
}
fn s_setbyte(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    let i = expect_int(th, a[0])?;
    let v = expect_int(th, a[1])?;
    let n = bytes(s).len();
    match norm_index(i, n).filter(|&i| i < n) {
        Some(i) => {
            bytes(s)[i] = v as u8;
            Ok(a[1])
        }
        None => Err(th.index_error(format!("index {} out of string", i))),
    }
}

// ---- searching -----------------------------------------------------------------------
fn s_byteindex(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 2)?;
    let n = bytes(s).len() as i64;
    let start = if a.len() > 1 { expect_int(th, a[1])? } else { 0 };
    let start = if start < 0 { start + n } else { start };
    if start < 0 || start > n {
        return Ok(Value::NIL);
    }
    let st = start as usize;
    if st < bytes(s).len() && utf8(s) && (bytes(s)[st] & 0xc0) == 0x80 {
        return Err(th.raise(vm().c.index_error, format!("offset {} does not land on character boundary", start)));
    }
    if is_regexp(a[0]) {
        return Ok(match re_search(th, a[0], s, st, true)? {
            Some(m) => usz(md_regs(m)[0].unwrap().0),
            None => Value::NIL,
        });
    }
    let pat = expect_str(th, a[0])?;
    enc_check(th, s, pat)?;
    Ok(find_bytes(bytes(s), bytes(pat), st).map_or(Value::NIL, usz))
}
fn s_byterindex(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 2)?;
    let n = bytes(s).len() as i64;
    let start = if a.len() > 1 { let x = expect_int(th, a[1])?; if x < 0 { x + n } else { x } } else { n };
    if start < 0 {
        if is_regexp(a[0]) {
            set_last_match(th, Value::NIL);
        }
        return Ok(Value::NIL);
    }
    let start = start.min(n);
    let st = start as usize;
    if st < bytes(s).len() && utf8(s) && (bytes(s)[st] & 0xc0) == 0x80 {
        return Err(th.raise(vm().c.index_error, format!("offset {} does not land on character boundary", start)));
    }
    if is_regexp(a[0]) {
        return Ok(crate::regexp::re_rsearch(th, a[0], s, st)?.map_or(Value::NIL, |m| usz(md_regs(m)[0].unwrap().0)));
    }
    let pat = expect_str(th, a[0])?;
    enc_check(th, s, pat)?;
    let (hb, pb) = (bytes(s).clone(), bytes(pat).clone());
    let mut i = (start as usize).min(hb.len().saturating_sub(pb.len()));
    if pb.len() > hb.len() {
        return Ok(Value::NIL);
    }
    loop {
        if hb[i..].starts_with(&pb) {
            return Ok(usz(i));
        }
        if i == 0 {
            return Ok(Value::NIL);
        }
        i -= 1;
    }
}
fn s_index(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let start = if a.len() > 1 { expect_int(th, a[1])? } else { 0 };
    let n = char_count(s) as i64;
    let start = if start < 0 { start + n } else { start };
    if start < 0 || start > n {
        if is_regexp(a[0]) {
            set_last_match(th, Value::NIL); // compat11: always clears $~
        }
        return Ok(Value::NIL);
    }
    let bstart = char_to_byte_index(s, start as usize).unwrap_or(bytes(s).len());
    if is_regexp(a[0]) {
        return Ok(match re_search(th, a[0], s, bstart, true)? {
            Some(m) => usz(byte_to_char_index(s, md_regs(m)[0].unwrap().0)),
            None => Value::NIL,
        });
    }
    let pat = expect_str(th, a[0])?;
    if str_compat(s, pat).is_none() {
        return Err(compat_error(th, str_enc(s), str_enc(pat)));
    }
    Ok(find_bytes(bytes(s), bytes(pat), bstart).map_or(Value::NIL, |p| usz(byte_to_char_index(s, p))))
}
fn s_rindex(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = char_count(s) as i64;
    let start = if a.len() > 1 { let x = expect_int(th, a[1])?; if x < 0 { x + n } else { x } } else { n };
    if start < 0 {
        if is_regexp(a[0]) {
            set_last_match(th, Value::NIL);
        }
        return Ok(Value::NIL);
    }
    let bstart = char_to_byte_index(s, start.min(n) as usize).unwrap_or(bytes(s).len());
    if is_regexp(a[0]) {
        return Ok(crate::regexp::re_rsearch(th, a[0], s, bstart)?.map_or(Value::NIL, |m| usz(byte_to_char_index(s, md_regs(m)[0].unwrap().0))));
    }
    let pat = expect_str(th, a[0])?;
    if str_compat(s, pat).is_none() {
        return Err(compat_error(th, str_enc(s), str_enc(pat)));
    }
    Ok(rfind_bytes(bytes(s), bytes(pat), bstart).map_or(Value::NIL, |p| usz(byte_to_char_index(s, p))))
}
fn s_include(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let p = expect_str(th, a[0])?;
    enc_check(th, s, p)?;
    Ok(bool_v(find_bytes(bytes(s), bytes(p), 0).is_some()))
}
fn s_start_with(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    for &p in a {
        if is_regexp(p) {
            // rb_reg_start_with_p sets $~
            let m = crate::regexp::re_match_at(th, p, s, 0)?;
            set_last_match(th, m.unwrap_or(Value::NIL));
            if m.is_some() {
                return Ok(Value::TRUE);
            }
            continue;
        }
        let p = expect_str(th, p)?;
        if bytes(s).starts_with(bytes(p)) {
            // the prefix must end on a character boundary of self
            let n = bytes(p).len();
            if n < bytes(s).len() && !bytewise(s) && !char_offsets_enc(bytes(s), str_enc(s)).contains(&n) {
                continue;
            }
            return Ok(Value::TRUE);
        }
    }
    Ok(Value::FALSE)
}
/// Is byte `off` of UTF-8 `b` inside a multibyte character that starts before it?
fn utf8_mid_char(b: &[u8], off: usize) -> bool {
    if b[off] & 0xC0 != 0x80 {
        return false;
    }
    let mut j = off;
    while j > 0 && off - j < 3 {
        j -= 1;
        let c = b[j];
        if c & 0xC0 != 0x80 {
            let n = if c >= 0xF0 { 4 } else if c >= 0xE0 { 3 } else if c >= 0xC2 { 2 } else { 1 };
            return n > off - j;
        }
    }
    false
}
fn s_end_with(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    for &p in a {
        let p = expect_str(th, p)?;
        enc_check(th, s, p)?;
        if bytes(s).ends_with(bytes(p)) {
            // compat12: the suffix must start on a character boundary (rb_enc_left_char_head)
            let off = bytes(s).len() - bytes(p).len();
            if off > 0 && off < bytes(s).len() {
                let enc = str_enc(s);
                if enc == ENC_UTF8 {
                    if utf8_mid_char(bytes(s), off) { continue; }
                } else if !bytewise(s) {
                    let mut i = 0;
                    while i < off {
                        i += enc_char_len(enc, bytes(s), i);
                    }
                    if i != off { continue; }
                }
            }
            return Ok(Value::TRUE);
        }
    }
    Ok(Value::FALSE)
}
fn s_match_op(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if is_string(a[0]) {
        return Err(th.type_error("wrong argument type String (expected Regexp)"));
    }
    if !is_regexp(a[0]) {
        return call(th, a[0], sym::MATCH, &[s]);
    }
    Ok(match re_search(th, a[0], s, 0, true)? {
        Some(m) => usz(byte_to_char_index(s, md_regs(m)[0].unwrap().0)),
        None => Value::NIL,
    })
}
fn s_match(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    // rb_str_match_m: Regexp#match is dispatched (subclasses may override it)
    check_args(th, a, 1, 2)?;
    let re = crate::regexp::get_pat(th, a[0])?;
    let mut args = vec![s];
    args.extend_from_slice(&a[1..]);
    let m = call(th, re, intern("match"), &args)?;
    if m.truthy() && b.truthy() {
        return yield1(th, b, m);
    }
    Ok(m)
}
fn s_match_p(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 2)?;
    let re = crate::regexp::get_pat(th, a[0])?;
    crate::regexp::broken_check(th, s)?;
    let Some(pos) = crate::regexp::match_pos(th, s, a.get(1).copied())? else { return Ok(Value::FALSE) };
    Ok(bool_v(crate::regexp::re_test(th, re, s, pos)?))
}
fn s_scan(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let re = to_regexp(th, a[0])?;
    let out = ary_new(vec![]);
    let mut pos = 0;
    let src = freeze(new_like(s, bytes(s).clone()));
    let mut last = Value::NIL;
    while pos <= bytes(src).len() {
        let m = match crate::regexp::re_search_loop(th, re, src, pos, true)? {
            Some(m) => m,
            None => break,
        };
        let regs = md_regs(m).to_vec();
        let (ms, me) = regs[0].unwrap();
        // a String pattern: $~ is a pattern-less MatchData ('#<MatchData: x>' like CRuby)
        let m = if is_string(a[0]) && regs.len() == 1 { crate::regexp::md_for_str(freeze(src), ms, &bytes(a[0]).clone()) } else { m };
        last = m;
        let item = if regs.len() == 1 {
            new_like(s, bytes(src)[ms..me].to_vec())
        } else {
            ary_collect(regs[1..].iter().map(|r| r.map_or(Value::NIL, |(x, y)| new_like(s, bytes(src)[x..y].to_vec()))))
        };
        pos = if me == ms { me + if me < bytes(src).len() { char_len_at(bytes(src), me) } else { 1 } } else { me };
        if b.truthy() {
            set_last_match(th, m);
            yield1(th, b, item)?;
            set_last_match(th, m);
        } else {
            ary_push(out, item);
        }
    }
    // $~ is the last match afterwards (nil when there was none)
    set_last_match(th, last);
    Ok(if b.truthy() { s } else { out })
}

// ---- sub / gsub ---------------------------------------------------------------------------
fn expand_repl(rep: &[u8], src: &[u8], regs: &[Option<(usize, usize)>], names: &[(String, usize)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < rep.len() {
        let c = rep[i];
        if c == b'\\' && i + 1 < rep.len() {
            let d = rep[i + 1];
            let grp = |k: usize, out: &mut Vec<u8>| {
                if let Some(Some((x, y))) = regs.get(k) {
                    out.extend_from_slice(&src[*x..*y]);
                }
            };
            match d {
                b'0'..=b'9' => {
                    grp((d - b'0') as usize, &mut out);
                    i += 2;
                    continue;
                }
                b'&' => {
                    grp(0, &mut out);
                    i += 2;
                    continue;
                }
                b'`' => {
                    out.extend_from_slice(&src[..regs[0].unwrap().0]);
                    i += 2;
                    continue;
                }
                b'\'' => {
                    out.extend_from_slice(&src[regs[0].unwrap().1..]);
                    i += 2;
                    continue;
                }
                b'\\' => {
                    out.push(b'\\');
                    i += 2;
                    continue;
                }
                b'+' => {
                    // last group that matched (re.c rb_reg_regsub)
                    let mut no = regs.len().saturating_sub(1);
                    while no > 0 && !matches!(regs.get(no), Some(Some(_))) {
                        no -= 1;
                    }
                    if no > 0 {
                        grp(no, &mut out);
                    }
                    i += 2;
                    continue;
                }
                b'k' if rep.get(i + 2) == Some(&b'<') => {
                    if let Some(end) = rep[i + 3..].iter().position(|&x| x == b'>') {
                        let name = String::from_utf8_lossy(&rep[i + 3..i + 3 + end]).into_owned();
                        if let Some((_, k)) = names.iter().find(|(n, _)| *n == name) {
                            grp(*k, &mut out);
                        }
                        i += 4 + end;
                        continue;
                    }
                }
                _ => {}
            }
        }
        out.push(c);
        i += 1;
    }
    out
}
enum Pat {
    Str(Vec<u8>),
    Re(Value),
}
/// rb_str_buf_append: appends `src` (encoding `e`) to `out` whose encoding is `enc`.
pub fn buf_append_enc(th: &mut Thread, out: &mut Vec<u8>, enc: &mut u64, src: &[u8], e: u64) -> R<()> {
    match enc_compat_bytes(*enc, out, e, src) {
        Some(x) => *enc = x,
        None => return Err(compat_error(th, *enc, e)),
    }
    out.extend_from_slice(src);
    Ok(())
}
/// cg28 `JDRUBY_SUB_STR_MD=0`: sub/gsub as before (a Regexp compiled per call for a
/// String pattern's $~, subject copied twice, matched String and names built per match).
fn md_direct_on() -> bool {
    static F: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *F.get_or_init(|| std::env::var("JDRUBY_SUB_STR_MD").as_deref() != Ok("0"))
}
fn sub_impl(th: &mut Thread, s: Value, a: &[Value], b: Value, global: bool, bang: bool) -> R<Option<(Vec<u8>, u64)>> {
    if a.is_empty() || a.len() > 2 {
        return Err(raise_argc(th, a.len(), 1, 2));
    }
    let pat = if is_regexp(a[0]) { Pat::Re(a[0]) } else { Pat::Str(bytes(expect_str(th, a[0])?).clone()) };
    let rep = if a.len() > 1 {
        if is_hash(a[1]) { Some(a[1]) } else { Some(expect_str(th, a[1])?) }
    } else {
        if b.is_nil() {
            return Err(raise_argc(th, 1, 2, 2));
        }
        None
    };
    // rb_reg_prepare_enc: a Regexp never matches a broken string
    {
        let b: &[u8] = &bytes(s)[..];
        if matches!(pat, Pat::Re(_)) && str_enc(s) == ENC_UTF8 && !b.is_ascii() && std::str::from_utf8(b).is_err() {
            return Err(th.arg_error("invalid byte sequence in UTF-8"));
        }
    }
    // cg28: the subject is copied once into a frozen string (CRuby: $~.string is a
    // new frozen copy even for a frozen receiver) and read through its buffer
    // al1: a Regexp pattern searches the receiver first: no match = no copy
    // (CRuby allocates nothing but the dup); a match reads the MatchData's
    // frozen subject (make_md's copy-on-write share), so no second copy.
    // A frozen receiver keeps the private copy ($~.string is a new object).
    // JDRUBY_SUB_LAZY_SRC=0: old.
    let mut first_m: Option<Value> = None;
    let srcv = match &pat {
        Pat::Re(re) if sub_lazy_src() && !is_frozen(s) => match re_search(th, *re, s, 0, true)? {
            None => return Ok(None),
            Some(m) => {
                first_m = Some(m);
                typed::<crate::regexp::Md>(m).unwrap().str
            }
        },
        // al3: a frozen receiver is searched first too (no match: no copy;
        // Rails journey escape on clean segments). With a block or a Hash
        // CRuby's $~ reads the receiver itself; a String replacement gets
        // the private copy (as before). JDRUBY_SUB_FROZEN_LAZY=0: old.
        Pat::Re(re) if sub_lazy_src() && sub_frozen_lazy() => match re_search(th, *re, s, 0, true)? {
            None => return Ok(None),
            Some(m) if rep.map_or(true, is_hash) => {
                first_m = Some(m);
                s
            }
            Some(_) => freeze(new_like(s, bytes(s).clone())),
        },
        // al3: a String pattern that does not occur: no subject copy ($~ = nil)
        Pat::Str(p) if sub_frozen_lazy() && find_bytes(&bytes(s)[..], p, 0).is_none() => {
            set_last_match(th, Value::NIL);
            return Ok(None);
        }
        _ => freeze(new_like(s, bytes(s).clone())),
    };
    let src: &[u8] = &bytes(srcv)[..];
    let original = bytes(s).as_ptr();
    let mut out = Vec::new();
    let se = str_enc(s);
    let mut enc = se;
    let mut pos = 0usize;
    let mut last = 0usize;
    let mut changed = false;
    // a String pattern with a block: the block sees $~ (CRuby builds a MatchData);
    // matched through an escaped Regexp at the found position
    // cg28: the MatchData of a String pattern is built directly (md_for_str), no
    // Regexp compiled per call (JDRUBY_SUB_STR_MD=0: old)
    let md_direct = md_direct_on();
    let str_md_ok = match &pat {
        Pat::Str(p) => p.is_ascii() || utf8(s) && std::str::from_utf8(p).is_ok(),
        _ => false,
    };
    let str_re = match (&pat, rep) {
        (Pat::Str(p), None) if str_md_ok && !md_direct => Some(crate::regexp::regexp_new(th, &crate::regexp::escape(p), 0)?),
        _ => None,
    };
    let mut last_md = Value::NIL;
    let mut last_ms = 0usize;
    loop {
        if pos > src.len() {
            break;
        }
        let (regs, names, md): (Vec<Option<(usize, usize)>>, &[(String, usize)], Value) = match &pat {
            Pat::Str(p) => match find_bytes(&src, p, pos) {
                Some(x) => {
                    let md = match str_re {
                        Some(r) => crate::regexp::re_match_at(th, r, srcv, x)?.unwrap_or(Value::NIL),
                        None if md_direct && str_md_ok && rep.is_none() => crate::regexp::md_for_str(srcv, x, p),
                        None => Value::NIL,
                    };
                    (vec![Some((x, x + p.len()))], &[], md)
                }
                None => break,
            },
            Pat::Re(re) => match if let Some(m) = first_m.take() { Some(m) } else { crate::regexp::re_search_loop(th, *re, srcv, pos, true)? } {
                Some(m) => (md_regs(m).to_vec(), crate::regexp::md_names_ref(m), m),
                None => break,
            },
        };
        let (ms, me) = regs[0].unwrap();
        changed = true;
        last_md = md;
        last_ms = ms;
        buf_append_enc(th, &mut out, &mut enc, &src[last..ms], se)?;
        // the matched String only for a Hash or block replacement
        let matched = || new_like(s, src[ms..me].to_vec());
        match rep {
            Some(h) if is_hash(h) => {
                let v = hash_aref(th, h, matched())?;
                let v = to_s(th, v)?;
                let vb = bytes(v).clone();
                buf_append_enc(th, &mut out, &mut enc, &vb, str_enc(v))?;
            }
            Some(r) => {
                let x = expand_repl(bytes(r), &src, &regs, &names);
                buf_append_enc(th, &mut out, &mut enc, &x, str_enc(r))?;
            }
            None => {
                if md.truthy() {
                    set_last_match(th, md);
                }
                let v = yield1(th, b, matched())?;
                let v = to_s(th, v)?;
                let vb = bytes(v).clone();
                buf_append_enc(th, &mut out, &mut enc, &vb, str_enc(v))?;
                if md.truthy() {
                    set_last_match(th, md);
                }
            }
        }
        if bang && rep.is_none_or(is_hash) {
            if bytes(s).len() != src.len() || bytes(s).as_ptr() != original && bytes(s).as_slice() != src {
                return Err(th.raise(vm().c.runtime_error, "string modified"));
            }
            check_frozen(th, s)?;
        }
        last = me;
        if !global {
            break;
        }
        if me == ms {
            if me < src.len() {
                let l = char_len_at(&src, me).clamp(1, src.len() - me); // an invalid lead byte near the end
                out.extend_from_slice(&src[me..me + l]);
                last = me + l;
            }
            pos = me + 1;
            if me >= src.len() {
                break;
            }
            pos = last;
        } else {
            pos = me;
        }
    }
    // $~ afterwards: the last match (nil when none); a String pattern without a block
    // gets its MatchData built once here
    if let (Pat::Str(p), None, true) = (&pat, str_re, changed) {
        if md_direct && str_md_ok {
            if rep.is_some() {
                last_md = crate::regexp::md_for_str(srcv, last_ms, p);
            }
        } else if str_md_ok {
            let r = crate::regexp::regexp_new(th, &crate::regexp::escape(p), 0)?;
            last_md = crate::regexp::re_match_at(th, r, srcv, last_ms)?.unwrap_or(Value::NIL);
        }
    }
    set_last_match(th, last_md);
    if !changed {
        return Ok(None);
    }
    if last < src.len() {
        buf_append_enc(th, &mut out, &mut enc, &src[last..], se)?;
    }
    Ok(Some((out, enc)))
}
fn sub_frozen_lazy() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("JDRUBY_SUB_FROZEN_LAZY").as_deref() != Ok("0"))
}
fn sub_lazy_src() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("JDRUBY_SUB_LAZY_SRC").as_deref() != Ok("0"))
}
fn s_sub(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    Ok(match sub_impl(th, s, a, b, false, false)? {
        Some((r, e)) => str_from_vec(r, e),
        None => new_like(s, bytes(s).clone()),
    })
}
fn s_gsub(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    if a.len() == 1 && b.is_nil() {
        return enum_for(th, s, "gsub", a);
    }
    Ok(match sub_impl(th, s, a, b, true, false)? {
        Some((r, e)) => str_from_vec(r, e),
        None => new_like(s, bytes(s).clone()),
    })
}
fn s_sub_bang(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    modify(th, s)?;
    Ok(match sub_impl(th, s, a, b, false, true)? {
        Some((r, e)) => {
            str_replace_bytes(s, &r);
            if str_enc(s) != e {
                set_kbits(s, e);
            }
            s
        }
        None => Value::NIL,
    })
}
fn s_gsub_bang(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    if a.len() == 1 && b.is_nil() {
        return enum_for(th, s, "gsub!", a);
    }
    modify(th, s)?;
    Ok(match sub_impl(th, s, a, b, true, true)? {
        Some((r, e)) => {
            str_replace_bytes(s, &r);
            if str_enc(s) != e {
                set_kbits(s, e);
            }
            s
        }
        None => Value::NIL,
    })
}

// ---- split / lines --------------------------------------------------------------------
fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c | 0)
}
/// awk-mode split separators (ascii_isspace: no NUL).
fn awk_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}
fn s_split(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let limit = if a.len() > 1 { expect_int(th, a[1])? } else { 0 };
    if limit > i32::MAX as i64 || limit < i32::MIN as i64 {
        return Err(th.range_error(format!("integer {} too big to convert to 'int'", limit)));
    }
    let src = bytes(s).clone();
    let mut parts: Vec<Vec<u8>> = Vec::new();
    let pat = arg(a, 0);
    let pat = if pat.is_nil() {
        let fs = gvar_raw("$;");
        if !fs.is_nil() {
            crate::kernel::warn_deprecated(th, "$; is set to non-nil value")?;
        }
        fs
    } else {
        pat
    };
    let awk = pat.is_nil() || is_string(pat) && bytes(pat).as_slice() == b" ";
    // CRuby str_split: searching a broken string (or with a broken pattern) fails
    let bad = |v: Value| !enc_valid(bytes(v), str_enc(v));
    if (!src.is_empty() && bad(s)) || (is_string(pat) && bad(pat)) {
        let e = if bad(s) { s } else { pat };
        return Err(th.arg_error(format!("invalid byte sequence in {}", enc_info(str_enc(e)).name)));
    }
    // rb_str_split_m: a String separator must be encoding-compatible (UTF-16 vs "/")
    if is_string(pat) && !awk && !src.is_empty() && str_enc(pat) != str_enc(s) {
        enc_check(th, s, pat)?;
    }
    // a non-zero limit keeps the (possibly empty) remainder after the last separator
    let keep_tail = limit != 0 && !src.is_empty();
    if src.is_empty() {
        return Ok(if b.truthy() { s } else { ary_new(vec![]) });
    }
    if awk {
        let mut i = 0;
        while i < src.len() && awk_space(src[i]) {
            i += 1;
        }
        while i < src.len() {
            if limit > 0 && parts.len() as i64 == limit - 1 {
                parts.push(src[i..].to_vec());
                i = src.len();
                break;
            }
            let st = i;
            while i < src.len() && !awk_space(src[i]) {
                i += 1;
            }
            parts.push(src[st..i].to_vec());
            while i < src.len() && awk_space(src[i]) {
                i += 1;
            }
            if i == src.len() && keep_tail && awk_space(src[src.len() - 1]) {
                parts.push(vec![]);
            }
        }
        if parts.is_empty() && keep_tail {
            // only whitespace: CRuby pushes the empty remainder
            parts.push(vec![]);
        }
        let _ = i;
    } else if is_string(pat) {
        let p = bytes(pat).clone();
        if p.is_empty() {
            for c in chars_vec(s) {
                if limit > 0 && parts.len() as i64 == limit - 1 {
                    break;
                }
                parts.push(c);
            }
            let used: usize = parts.iter().map(|x| x.len()).sum();
            if used < src.len() || keep_tail {
                parts.push(src[used..].to_vec());
            }
        } else {
            let mut pos = 0;
            loop {
                if limit > 0 && parts.len() as i64 == limit - 1 {
                    parts.push(src[pos..].to_vec());
                    break;
                }
                match find_bytes(&src, &p, pos) {
                    Some(x) => {
                        parts.push(src[pos..x].to_vec());
                        pos = x + p.len();
                    }
                    None => {
                        parts.push(src[pos..].to_vec());
                        break;
                    }
                }
            }
        }
    } else {
        let re = to_regexp(th, pat)?;
        let srcv = freeze(new_like(s, src.clone()));
        let mut pos = 0;
        let mut start = 0;
        // the limit counts split pieces, not captures
        let mut pieces = 0i64;
        loop {
            if limit > 0 && pieces == limit - 1 {
                parts.push(src[start..].to_vec());
                break;
            }
            pieces += 1;
            let m = match crate::regexp::re_search_loop(th, re, srcv, pos, false)? {
                Some(m) => m,
                None => {
                    parts.push(src[start..].to_vec());
                    break;
                }
            };
            let regs = md_regs(m).to_vec();
            let (ms, me) = regs[0].unwrap();
            if me == ms {
                if ms >= src.len() {
                    parts.push(src[start..].to_vec());
                    if start < src.len() {
                        for (x, y) in regs.iter().skip(1).flatten() {
                            parts.push(src[*x..*y].to_vec());
                        }
                    }
                    if keep_tail && start < src.len() {
                        parts.push(vec![]);
                    }
                    break;
                }
                if ms == start {
                    pos = ms + enc_char_len(str_enc(s), &src, ms);
                    if ms == 0 {
                        pieces -= 1;
                        continue;
                    }
                    parts.push(src[start..pos].to_vec());
                    start = pos;
                    continue;
                }
            }
            parts.push(src[start..ms].to_vec());
            for r in regs.iter().skip(1) {
                if let Some((x, y)) = r {
                    parts.push(src[*x..*y].to_vec());
                }
            }
            start = me;
            pos = if me == ms { me + enc_char_len(str_enc(s), &src, me) } else { me };
        }
    }
    if limit == 0 {
        while parts.last().is_some_and(|p| p.is_empty()) {
            parts.pop();
        }
    }
    let out = ary_new(vec![]);
    for p in parts {
        let v = new_like(s, p);
        if b.truthy() {
            yield1(th, b, v)?;
        } else {
            ary_push(out, v);
        }
    }
    Ok(if b.truthy() { s } else { out })
}
fn lines_of(th: &mut Thread, s: Value, a: &[Value]) -> R<Vec<Value>> {
    let (a, kw) = kwargs(th, a);
    let chomp = kw_get(th, kw, "chomp")?.is_some_and(|v| v.truthy());
    let sep: Option<Vec<u8>> = match a.first() {
        Some(v) if v.is_nil() => None,
        Some(&v) => Some(bytes(expect_str(th, v)?).clone()),
        None => {
            let rs = gvar_get(th, intern("$/"))?;
            if is_string(rs) { Some(bytes(rs).clone()) } else { None }
        }
    };
    let src = bytes(s).clone();
    let mut out = Vec::new();
    let ei = enc_info(str_enc(s));
    if sep.is_some() && ei.dummy && !ei.ascii {
        if ei.name == "UTF-7" {
            return Err(th.raise(enc_err_class("ConverterNotFoundError"), "code converter not found (US-ASCII to UTF-7)"));
        }
        return Ok(vec![new_like(s, src)]);
    }
    match sep {
        None => out.push(new_like(s, src)),
        Some(sep) if sep.is_empty() => {
            // string.c rb_str_enumerate_lines, paragraph mode
            let n = src.len();
            let mut subend = 0;
            let mut first = n > 0;
            loop {
                // the first paragraph starts at the string start (leading newlines kept)
                let mut subptr: Option<usize> = if first { Some(0) } else { None };
                first = false;
                let mut eol: Option<usize> = None;
                let mut rslen = 0;
                let mut chomp_rslen: isize = 0;
                while subend < n {
                    let cr = if src[subend] == b'\r' && subend + 1 < n && src[subend + 1] == b'\n' { 1 } else { 0 };
                    let c = src[subend + cr];
                    rslen = cr + if c == b'\n' { 1 } else { char_len_at(&src, subend + cr).max(1) };
                    if c == b'\n' {
                        if eol == Some(subend) {
                            break;
                        }
                        subend += rslen;
                        if subptr.is_some() {
                            eol = Some(subend);
                            chomp_rslen = -(rslen as isize);
                        }
                    } else {
                        if subptr.is_none() {
                            subptr = Some(subend);
                        }
                        subend += rslen;
                    }
                    rslen = 0;
                }
                let Some(sp) = subptr else { break };
                if rslen == 0 {
                    chomp_rslen = 0;
                }
                let e = subend as isize + if chomp { chomp_rslen } else { rslen as isize };
                let e = (e.max(sp as isize) as usize).min(n);
                out.push(new_like(s, src[sp..e].to_vec()));
                if subend >= n {
                    break;
                }
            }
        }
        Some(sep) => {
            let rsnewline = sep == b"\n";
            let mut pos = 0;
            while pos < src.len() {
                match find_bytes(&src, &sep, pos) {
                    Some(x) => {
                        let end = x + sep.len();
                        let cut = if !chomp { end } else if rsnewline && x > pos && src[x - 1] == b'\r' { x - 1 } else { x };
                        out.push(new_like(s, src[pos..cut].to_vec()));
                        pos = end;
                    }
                    None => {
                        out.push(new_like(s, src[pos..].to_vec()));
                        break;
                    }
                }
            }
        }
    }
    Ok(out)
}
fn s_lines(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let l = lines_of(th, s, a)?;
    if b.truthy() {
        for x in l {
            yield1(th, b, x)?;
        }
        return Ok(s);
    }
    Ok(ary_new(l))
}
fn s_each_line(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "each_line", a);
    s_lines(th, s, a, b)
}
fn is_extend(c: char) -> bool {
    let u = c as u32;
    matches!(u, 0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05BD | 0x0610..=0x061A | 0x064B..=0x065F | 0x0E31 | 0x0E34..=0x0E3A | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x200C | 0x200D | 0x20D0..=0x20FF | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F | 0xE0100..=0xE01EF)
}
/// Indic_Conjunct_Break=Linker (Unicode 15.1 viramas).
fn incb_linker(c: char) -> bool {
    matches!(c as u32, 0x094D | 0x09CD | 0x0ACD | 0x0B4D | 0x0C4D | 0x0D4D)
}
/// Indic_Conjunct_Break=Consonant (Unicode 15.1).
fn incb_consonant(c: char) -> bool {
    matches!(c as u32, 0x0915..=0x0939 | 0x0958..=0x095F | 0x0978..=0x097F
        | 0x0995..=0x09A8 | 0x09AA..=0x09B0 | 0x09B2 | 0x09B6..=0x09B9 | 0x09DC..=0x09DD | 0x09DF | 0x09F0..=0x09F1
        | 0x0A95..=0x0AA8 | 0x0AAA..=0x0AB0 | 0x0AB2..=0x0AB3 | 0x0AB5..=0x0AB9 | 0x0AF9
        | 0x0B15..=0x0B28 | 0x0B2A..=0x0B30 | 0x0B32..=0x0B33 | 0x0B35..=0x0B39 | 0x0B5C..=0x0B5D | 0x0B5F | 0x0B71
        | 0x0C15..=0x0C28 | 0x0C2A..=0x0C39 | 0x0C58..=0x0C5A
        | 0x0D15..=0x0D3A)
}
/// GB9c left side: the cluster starts with an InCB consonant and ends in
/// Linker [Extend|Linker]* (marks after the virama; InCB=Extend approximated by
/// combining marks and ZWJ).
fn incb_linked(g: &str) -> bool {
    if !g.chars().next().map_or(false, incb_consonant) { return false; }
    for c in g.chars().rev() {
        if incb_linker(c) { return true; }
        if !(c == '\u{200D}' || is_extend(c) || matches!(c as u32, 0x093C | 0x09BC | 0x0ABC | 0x0B3C | 0x0C3C | 0x0D3B..=0x0D3C)) { return false; }
    }
    false
}
fn ei_min_len(name: &str) -> usize {
    if name.starts_with("UTF-32") { 4 } else if name.starts_with("UTF-16") { 2 } else { 1 }
}
fn s_graphemes(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let out = ary_new(vec![]);
    let enc = str_enc(s);
    let ei = enc_info(enc);
    if !ei.name.starts_with("UTF-") || ei.dummy {
        return Ok(ary_collect(chars_vec(s).into_iter().map(|c| new_like(s, c))));
    }
    // valid UTF-8: Oniguruma's \X (full UAX #29 tables, as CRuby's /\X/-based
    // rb_str_each_grapheme_cluster) plus the Unicode 15.1 GB9c conjunct rule it predates
    if enc == ENC_UTF8 {
        let src = bytes(s).clone();
        if let Ok(text) = std::str::from_utf8(&src) {
            thread_local! { static GX: onig::Regex = onig::Regex::new(r"\X").unwrap(); }
            let mut parts: Vec<(usize, usize)> = Vec::new();
            GX.with(|re| {
                for (a, b) in re.find_iter(text) {
                    let glue = parts.last().map_or(false, |&(pa, pb)| {
                        incb_linked(&text[pa..pb]) && text[a..b].chars().next().map_or(false, incb_consonant)
                    });
                    if glue { parts.last_mut().unwrap().1 = b; } else { parts.push((a, b)); }
                }
            });
            for (a, b) in parts {
                ary_push(out, new_like(s, src[a..b].to_vec()));
            }
            return Ok(out);
        }
    }
    let mut cur: Vec<u8> = Vec::new();
    let mut prev_zwj = false;
    let mut prev_cr = false;
    let mut prev_bad = false;
    let mut ri = 0;
    for chunk in chars_vec(s) {
        // an invalid byte sequence is a cluster of its own
        let valid = if enc == ENC_UTF8 { std::str::from_utf8(&chunk).is_ok() } else { chunk.len() >= ei_min_len(ei.name) };
        let c = if valid { char::from_u32(char_code_enc(&chunk, enc) as u32).unwrap_or('\u{FFFD}') } else { '\u{FFFD}' };
        let is_ri = valid && (0x1F1E6..=0x1F1FF).contains(&(c as u32));
        let join = valid && !prev_bad && !cur.is_empty() && (is_extend(c) || prev_zwj || prev_cr && c == '\n' || is_ri && ri % 2 == 1);
        if !join && !cur.is_empty() {
            ary_push(out, new_like(s, std::mem::take(&mut cur)));
            ri = 0;
        }
        if is_ri { ri += 1; } else { ri = 0; }
        prev_zwj = valid && c == '\u{200D}';
        prev_cr = valid && c == '\r';
        prev_bad = !valid;
        cur.extend_from_slice(&chunk);
    }
    if !cur.is_empty() {
        ary_push(out, new_like(s, cur));
    }
    Ok(out)
}
fn s_chars(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    let arr = ary_collect(chars_vec(s).into_iter().map(|c| new_like(s, c)));
    if b.truthy() {
        for c in ary_ref(arr).clone() {
            yield1(th, b, c)?;
        }
        return Ok(s);
    }
    Ok(arr)
}
fn s_each_char(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "each_char", a);
    s_chars(th, s, a, b)
}
fn s_bytes(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    let bs: Vec<Value> = bytes(s).iter().map(|&x| Value::fixnum(x as i64)).collect();
    if b.truthy() {
        for x in bs {
            yield1(th, b, x)?;
        }
        return Ok(s);
    }
    Ok(ary_new(bs))
}
fn s_each_byte(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "each_byte", a);
    // compat12: rb_str_each_byte reads self live (changes during the loop are seen)
    let mut i = 0;
    while i < bytes(s).len() {
        let x = bytes(s)[i];
        yield1(th, b, Value::fixnum(x as i64))?;
        i += 1;
    }
    Ok(s)
}
fn s_each_codepoint(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    if b.is_nil() {
        return enum_for(th, s, "each_codepoint", a);
    }
    s_codepoints(th, s, a, b)
}
fn s_codepoints(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    if !bytes(s).is_ascii() && !call_str(th, s, "valid_encoding?", &[])?.truthy() {
        let n = enc_msg_name(str_enc(s));
        return Err(th.arg_error(format!("invalid byte sequence in {}", n)));
    }
    let cs: Vec<Value> = chars_vec(s).iter().map(|c| Value::fixnum(char_code_enc(c, str_enc(s)) as i64)).collect();
    if b.truthy() {
        for c in cs {
            yield1(th, b, c)?;
        }
        return Ok(s);
    }
    Ok(ary_new(cs))
}

// ---- case / whitespace ------------------------------------------------------------------
fn wide_unicode(enc: u64) -> bool {
    matches!(mb_kind(enc), MbKind::Utf16Le | MbKind::Utf16Be | MbKind::Utf32Le | MbKind::Utf32Be)
}
fn map_str(s: Value, f: impl Fn(&str) -> String) -> Vec<u8> {
    let enc = str_enc(s);
    if wide_unicode(enc) {
        let mut text = String::new();
        each_char_slice(bytes(s), enc, |c| {
            if let Some(ch) = char::from_u32(char_code_enc(c, enc)) {
                text.push(ch);
            }
        });
        let mut out = Vec::with_capacity(bytes(s).len());
        for ch in f(&text).chars() {
            encode_cp(ch as u32, enc, &mut out);
        }
        return out;
    }
    match std::str::from_utf8(bytes(s)) {
        Ok(st) if utf8(s) => f(st).into_bytes(),
        _ => {
            let st: String = bytes(s).iter().map(|&b| b as char).collect();
            f(&st).chars().map(|c| c as u32 as u8).collect()
        }
    }
}
fn ascii_only(s: Value) -> bool {
    !wide_unicode(str_enc(s)) && (!utf8(s) || bytes(s).is_ascii())
}
fn upcase(s: Value) -> Vec<u8> {
    if ascii_only(s) { bytes(s).to_ascii_uppercase() } else { map_str(s, |x| x.to_uppercase()) }
}
fn downcase(s: Value) -> Vec<u8> {
    if ascii_only(s) { bytes(s).to_ascii_lowercase() } else { map_str(s, |x| x.to_lowercase()) }
}
fn titlecase(f: char) -> String {
    match f {
        'Ǆ' | 'ǅ' | 'ǆ' => "ǅ".into(),
        'Ǉ' | 'ǈ' | 'ǉ' => "ǈ".into(),
        'Ǌ' | 'ǋ' | 'ǌ' => "ǋ".into(),
        'Ǳ' | 'ǲ' | 'ǳ' => "ǲ".into(),
        'ß' => "Ss".into(),
        'ﬁ' => "Fi".into(),
        'ﬂ' => "Fl".into(),
        'ﬀ' => "Ff".into(),
        _ => f.to_uppercase().collect(),
    }
}
fn capitalize(s: Value) -> Vec<u8> {
    map_str(s, |x| {
        let mut c = x.chars();
        match c.next() {
            Some(f) => titlecase(f) + &c.as_str().to_lowercase(),
            None => String::new(),
        }
    })
}
fn swapcase(s: Value) -> Vec<u8> {
    map_str(s, |x| x.chars().flat_map(|c| if c.is_uppercase() { c.to_lowercase().collect::<Vec<_>>() } else { c.to_uppercase().collect() }).collect())
}
fn strip_range(b: &[u8], left: bool, right: bool) -> (usize, usize) {
    let mut st = 0;
    let mut en = b.len();
    if left {
        while st < en && is_space(b[st]) {
            st += 1;
        }
    }
    if right {
        while en > st && is_space(b[en - 1]) {
            en -= 1;
        }
    }
    (st, en)
}
fn chomp_bytes(b: &[u8], arg: Option<&[u8]>) -> Vec<u8> {
    match arg {
        None => {
            if b.ends_with(b"\r\n") {
                b[..b.len() - 2].to_vec()
            } else if b.ends_with(b"\n") || b.ends_with(b"\r") {
                b[..b.len() - 1].to_vec()
            } else {
                b.to_vec()
            }
        }
        Some(sep) if sep.is_empty() => {
            let mut e = b.len();
            while e > 0 && b[e - 1] == b'\n' {
                e -= 1;
                if e > 0 && b[e - 1] == b'\r' {
                    e -= 1;
                }
            }
            b[..e].to_vec()
        }
        Some(sep) => {
            if b.ends_with(sep) { b[..b.len() - sep.len()].to_vec() } else { b.to_vec() }
        }
    }
}
macro_rules! bang_pair {
    ($plain:ident, $bang:ident, $f:expr) => {
        fn $plain(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
            let f: fn(&mut Thread, Value, &[Value]) -> R<Vec<u8>> = $f;
            let r = f(th, s, a)?;
            Ok(new_like(s, r))
        }
        fn $bang(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
            modify(th, s)?;
            let f: fn(&mut Thread, Value, &[Value]) -> R<Vec<u8>> = $f;
            let r = f(th, s, a)?;
            if &r == bytes(s) {
                return Ok(Value::NIL);
            }
            str_replace_bytes(s, &r);
            Ok(s)
        }
    };
}
/// CRuby check_case_options: (ascii, turkic) after validating the options.
fn case_flags(th: &mut Thread, a: &[Value], fold_ok: bool) -> R<(bool, bool)> {
    if a.len() > 2 {
        return Err(th.arg_error("too many options"));
    }
    let names: Vec<String> = a.iter().map(|v| if v.is_static_sym() { sym_str(*v).to_string() } else { String::new() }).collect();
    for (i, n) in names.iter().enumerate() {
        match n.as_str() {
            "ascii" | "turkic" | "lithuanian" => {}
            "fold" if fold_ok => {}
            "fold" => return Err(th.arg_error("option :fold only allowed for downcasing")),
            _ => {
                let s = inspect_str(th, a[i])?;
                return Err(th.arg_error(format!("invalid option: {}", s)));
            }
        }
    }
    if names.len() == 2 {
        let ok = |x: &str, y: &str| matches!((x, y), ("turkic", "lithuanian") | ("lithuanian", "turkic"));
        if !ok(&names[0], &names[1]) {
            return Err(th.arg_error("too many options"));
        }
    }
    let ascii = names.iter().any(|n| n == "ascii");
    let turkic = names.iter().any(|n| n == "turkic" || n == "lithuanian") && names.iter().any(|n| n == "turkic");
    Ok((ascii, turkic))
}
fn turkic_up(c: char) -> String {
    if c == 'i' { "İ".to_string() } else { c.to_uppercase().collect() }
}
fn turkic_down(c: char) -> String {
    match c {
        'I' => "ı".to_string(),
        'İ' => "i".to_string(),
        _ => c.to_lowercase().collect(),
    }
}
/// rb_str_casemap: a non-ASCII String whose bytes are invalid in its multibyte
/// encoding raises ArgumentError (the :ascii option skips the check).
fn casemap_check(th: &mut Thread, s: Value, ascii: bool) -> R<()> {
    let b = bytes(s);
    if (wide_unicode(str_enc(s)) || !ascii && mb_kind(str_enc(s)) != MbKind::Single && !b.is_ascii()) && !enc_valid(b, str_enc(s)) {
        return Err(th.arg_error("input string invalid"));
    }
    Ok(())
}
bang_pair!(s_upcase, s_upcase_b, |th, s, a| {
    let (ascii, turkic) = case_flags(th, a, false)?;
    casemap_check(th, s, ascii)?;
    if ascii {
        return Ok(if wide_unicode(str_enc(s)) { map_str(s, str::to_ascii_uppercase) } else { bytes(s).to_ascii_uppercase() });
    }
    if turkic { return Ok(map_str(s, |x| x.chars().map(turkic_up).collect())); }
    Ok(upcase(s))
});
bang_pair!(s_downcase, s_downcase_b, |th, s, a| {
    let (ascii, turkic) = case_flags(th, a, true)?;
    casemap_check(th, s, ascii)?;
    if ascii {
        return Ok(if wide_unicode(str_enc(s)) { map_str(s, str::to_ascii_lowercase) } else { bytes(s).to_ascii_lowercase() });
    }
    if turkic { return Ok(map_str(s, |x| x.chars().map(turkic_down).collect())); }
    if a.iter().any(|v| v.is_static_sym() && sym_str(*v) == "fold") {
        return Ok(map_str(s, |x| x.chars().map(|c| match c { 'ß' | 'ẞ' => "ss".to_string(), 'ſ' => "s".to_string(), _ => c.to_lowercase().collect() }).collect()));
    }
    Ok(downcase(s))
});
bang_pair!(s_capitalize, s_capitalize_b, |th, s, a| {
    let (ascii, turkic) = case_flags(th, a, false)?;
    casemap_check(th, s, ascii)?;
    if ascii {
        if wide_unicode(str_enc(s)) {
            return Ok(map_str(s, |x| x.chars().enumerate().map(|(i, c)| if i == 0 { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() }).collect()));
        }
        let mut b = bytes(s).to_ascii_lowercase();
        if let Some(c) = b.first_mut() {
            c.make_ascii_uppercase();
        }
        return Ok(b);
    }
    if turkic {
        return Ok(map_str(s, |x| x.chars().enumerate().map(|(i, c)| if i == 0 { turkic_up(c) } else { turkic_down(c) }).collect()));
    }
    Ok(capitalize(s))
});
bang_pair!(s_swapcase, s_swapcase_b, |th, s, a| {
    let (ascii, turkic) = case_flags(th, a, false)?;
    casemap_check(th, s, ascii)?;
    if ascii {
        if wide_unicode(str_enc(s)) {
            return Ok(map_str(s, |x| x.chars().map(|c| if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c.to_ascii_uppercase() }).collect()));
        }
        return Ok(bytes(s).iter().map(|&c| if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c.to_ascii_uppercase() }).collect());
    }
    if turkic {
        return Ok(map_str(s, |x| x.chars().map(|c| if c.is_uppercase() { turkic_down(c) } else if c.is_lowercase() { turkic_up(c) } else { c.to_string() }).collect()));
    }
    Ok(swapcase(s))
});
/// strip/lstrip/rstrip; with selector arguments (Ruby 4.0) strip characters in the
/// intersection of the tr-style sets instead of whitespace.
fn strip_sel(th: &mut Thread, s: Value, a: &[Value], left: bool, right: bool) -> R<Vec<u8>> {
    enc_check_all(th, s, a)?;
    let b = bytes(s).clone();
    if a.is_empty() && bytewise(s) && (str_enc(s) != ENC_ASCII || b.is_ascii()) {
        let (x, y) = strip_range(&b, left, right);
        return Ok(b[x..y].to_vec());
    }
    let set = if a.is_empty() { None } else { Some(CharSet::build(th, a)?) };
    let enc = str_enc(s);
    let strip = |th: &mut Thread, c: &[u8], from_left: bool| -> R<bool> {
        if !enc_valid(c, enc) {
            let msg = format!("invalid byte sequence in {}", enc_info(enc).name);
            return Err(if from_left { th.arg_error(msg) } else { th.raise(compat_error_class(), msg) });
        }
        if let Some(set) = &set {
            return Ok(set.contains_bytes(c));
        }
        let cp = char_code_enc(c, enc);
        Ok(cp < 0x80 && is_space(cp as u8))
    };
    let offs = char_offsets_enc(&b, str_enc(s));
    let n = offs.len() - 1;
    let (mut i, mut j) = (0, n);
    if left {
        while i < j && strip(th, &b[offs[i]..offs[i + 1]], true)? {
            i += 1;
        }
    }
    if right {
        while j > i && strip(th, &b[offs[j - 1]..offs[j]], false)? {
            j -= 1;
        }
    }
    Ok(b[offs[i]..offs[j]].to_vec())
}
bang_pair!(s_strip, s_strip_b, |th, s, a| strip_sel(th, s, a, true, true));
bang_pair!(s_lstrip, s_lstrip_b, |th, s, a| strip_sel(th, s, a, true, false));
bang_pair!(s_rstrip, s_rstrip_b, |th, s, a| strip_sel(th, s, a, false, true));
bang_pair!(s_chomp, s_chomp_b, |th, s, a| {
    // no argument: $/ ; "\n" (either way) is the smart \r\n / \n / \r chomp
    let sv = match a.first() {
        Some(&v) => v,
        None => gvar_get(th, intern("$/"))?,
    };
    if sv.is_nil() {
        return Ok(bytes(s).clone());
    }
    let sep = bytes(expect_str(th, sv)?).clone();
    // UTF-16/32 receiver: the smart chomp works on code units ("abc\r\n" in UTF-32BE)
    let wide = match mb_kind(str_enc(s)) {
        MbKind::Utf16Le => Some((2usize, false)),
        MbKind::Utf16Be => Some((2, true)),
        MbKind::Utf32Le => Some((4, false)),
        MbKind::Utf32Be => Some((4, true)),
        _ => None,
    };
    if let (Some((w, be)), true) = (wide, sep == b"\n") {
        let unit = |c: u8| -> Vec<u8> {
            let mut u = vec![0u8; w];
            if be { u[w - 1] = c } else { u[0] = c }
            u
        };
        let (cr, lf) = (unit(b'\r'), unit(b'\n'));
        let b = bytes(s);
        let mut e = b.len() - b.len() % w;
        if e >= w && b[e - w..e] == lf[..] {
            e -= w;
            if e >= w && b[e - w..e] == cr[..] {
                e -= w;
            }
        } else if e >= w && b[e - w..e] == cr[..] {
            e -= w;
        }
        if e == b.len() - b.len() % w {
            return Ok(b.clone());
        }
        return Ok(b[..e].to_vec());
    }
    if sep == b"\n" {
        return Ok(chomp_bytes(bytes(s), None));
    }
    Ok(chomp_bytes(bytes(s), Some(&sep)))
});
bang_pair!(s_chop, s_chop_b, |_, s, _| {
    let b = bytes(s);
    let enc = str_enc(s);
    let offs = char_offsets_enc(b, enc);
    let n = offs.len() - 1;
    if n == 0 {
        return Ok(vec![]);
    }
    let code = |i: usize| char_code_enc(&b[offs[i]..offs[i + 1]], enc);
    let end = if n >= 2 && code(n - 1) == 10 && code(n - 2) == 13 { n - 2 } else { n - 1 };
    Ok(b[..offs[end]].to_vec())
});
bang_pair!(s_reverse, s_reverse_b, |_, s, _| Ok(chars_vec(s).into_iter().rev().flatten().collect()));
bang_pair!(s_squeeze, s_squeeze_b, |th, s, a| {
    enc_check_all(th, s, a)?;
    let set = if a.is_empty() { None } else { Some(CharSet::build(th, a)?) };
    let mut out: Vec<u8> = Vec::with_capacity(bytes(s).len());
    let mut last: (usize, usize) = (0, 0);
    let mut have = false;
    each_char_slice(bytes(s), str_enc(s), |c| {
        let n = out.len();
        if have && &out[last.0..last.1] == c && set.as_ref().is_none_or(|st| st.contains_bytes(c)) {
            return;
        }
        out.extend_from_slice(c);
        last = (n, out.len());
        have = true;
    });
    Ok(out)
});
bang_pair!(s_delete, s_delete_b, |th, s, a| {
    if a.is_empty() {
        return Err(raise_argc(th, 0, 1, -1));
    }
    enc_check_all(th, s, a)?;
    let set = CharSet::build(th, a)?;
    let mut out = Vec::with_capacity(bytes(s).len());
    each_char_slice(bytes(s), str_enc(s), |c| if !set.contains_bytes(c) { out.extend_from_slice(c) });
    Ok(out)
});
bang_pair!(s_tr, s_tr_b, |th, s, a| tr_impl(th, s, a, false));
bang_pair!(s_tr_s, s_tr_s_b, |th, s, a| tr_impl(th, s, a, true));
bang_pair!(s_succ, s_succ_b0, |_, s, _| Ok(succ_bytes(bytes(s))));
/// String#unicode_normalize & co: like CRuby, delegated to the stdlib
/// `unicode_normalize/normalize.rb` (UnicodeNormalize.normalize / normalized?).
fn unicode_norm(th: &mut Thread, s: Value, a: &[Value], m: &str) -> R {
    if a.len() > 1 {
        return Err(raise_argc(th, a.len(), 0, 1isize));
    }
    require(th, "unicode_normalize/normalize")?;
    let un = call(th, vm().c.object, intern("const_get"), &[intern("UnicodeNormalize")])?;
    let mut args = vec![s];
    args.extend_from_slice(a);
    call(th, un, intern(m), &args)
}
/// `succ!` / `next!` always return self (also for "").
fn s_succ_b(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    s_succ_b0(th, s, a, b)?;
    Ok(s)
}
// (only whole characters: the cut must fall on a character boundary of self)
bang_pair!(s_delete_prefix, s_delete_prefix_b, |th, s, a| { let p = expect_str(th, a[0])?; let b = bytes(s); let n = bytes(p).len(); Ok(if b.starts_with(bytes(p)) && (n == b.len() || b.is_ascii() || char_offsets_enc(b, str_enc(s)).contains(&n)) { b[n..].to_vec() } else { b.clone() }) });
bang_pair!(s_delete_suffix, s_delete_suffix_b, |th, s, a| { let p = expect_str(th, a[0])?; let b = bytes(s); let n = bytes(p).len(); Ok(if b.ends_with(bytes(p)) && (n == b.len() || b.is_ascii() || char_offsets_enc(b, str_enc(s)).contains(&(b.len() - n))) { b[..b.len() - n].to_vec() } else { b.clone() }) });

/// `tr`-style character set ("a-z", "^aeiou", escapes); several args intersect.
struct CharSet {
    sets: Vec<(bool, Vec<(u32, u32)>)>,
    ascii: [bool; 128],
}
/// Calls `f` with each character's bytes, without allocating.
fn each_char_slice(b: &[u8], enc: u64, mut f: impl FnMut(&[u8])) {
    let k = mb_kind(enc);
    if k == MbKind::Single || (!matches!(k, MbKind::Utf16Le | MbKind::Utf16Be | MbKind::Utf32Le | MbKind::Utf32Be) && b.is_ascii()) {
        for i in 0..b.len() {
            f(&b[i..i + 1]);
        }
        return;
    }
    let mut i = 0;
    while i < b.len() {
        let n = kind_char_len(k, b, i);
        f(&b[i..i + n]);
        i += n;
    }
}
fn parse_ranges(b: &[u8]) -> (bool, Vec<(u32, u32)>) {
    let st = String::from_utf8_lossy(b);
    let cs: Vec<char> = st.chars().collect();
    let neg = cs.len() > 1 && cs[0] == '^';
    let mut i = if neg { 1 } else { 0 };
    let mut out = Vec::new();
    while i < cs.len() {
        let mut c = cs[i];
        if c == '\\' && i + 1 < cs.len() {
            i += 1;
            c = cs[i];
        }
        if i + 2 < cs.len() && cs[i + 1] == '-' {
            out.push((c as u32, cs[i + 2] as u32));
            i += 3;
        } else {
            out.push((c as u32, c as u32));
            i += 1;
        }
    }
    (neg, out)
}
impl CharSet {
    fn build(th: &mut Thread, a: &[Value]) -> R<CharSet> {
        let mut sets = Vec::new();
        for &v in a {
            let v = expect_str(th, v)?;
            if !enc_valid(bytes(v), str_enc(v)) {
                return Err(th.arg_error(format!("invalid byte sequence in {}", enc_info(str_enc(v)).name)));
            }
            let r = parse_ranges(bytes(v));
            // CRuby tr_setup_table: a descending range is an error (count/delete/squeeze/strip selectors)
            if let Some(&(x, y)) = r.1.iter().find(|(x, y)| y < x) {
                let (cx, cy) = (char::from_u32(x).unwrap_or('?'), char::from_u32(y).unwrap_or('?'));
                return Err(th.arg_error(format!("invalid range \"{}-{}\" in string transliteration", cx, cy)));
            }
            sets.push(r);
        }
        let mut cs = CharSet { sets, ascii: [false; 128] };
        for i in 0..128u32 {
            cs.ascii[i as usize] = cs.contains_slow(i);
        }
        Ok(cs)
    }
    fn contains_slow(&self, c: u32) -> bool {
        self.sets.iter().all(|(neg, rs)| rs.iter().any(|&(x, y)| x <= c && c <= y) != *neg)
    }
    #[inline]
    fn contains(&self, c: u32) -> bool {
        if c < 128 { self.ascii[c as usize] } else { self.contains_slow(c) }
    }
    #[inline]
    fn contains_bytes(&self, c: &[u8]) -> bool {
        if c.len() == 1 && c[0] < 128 { self.ascii[c[0] as usize] } else { self.contains(char_code(c)) }
    }
}
fn expand_list(b: &[u8]) -> (bool, Vec<u32>) {
    let (neg, rs) = parse_ranges(b);
    let mut out = Vec::new();
    for (x, y) in rs {
        if y >= x {
            out.extend(x..=y);
        }
    }
    (neg, out)
}
fn tr_impl(th: &mut Thread, s: Value, a: &[Value], squeeze: bool) -> R<Vec<u8>> {
    check_args(th, a, 2, 2)?;
    let (from, to) = (expect_str(th, a[0])?, expect_str(th, a[1])?);
    enc_check(th, s, from)?;
    enc_check(th, s, to)?;
    // tr_setup_table / trnext: descending ranges and a broken receiver raise
    for v in [from, to] {
        for (x, y) in parse_ranges(bytes(v)).1 {
            if y < x {
                let (cx, cy) = (char::from_u32(x).unwrap_or('?'), char::from_u32(y).unwrap_or('?'));
                return Err(th.arg_error(format!("invalid range \"{}-{}\" in string transliteration", cx, cy)));
            }
        }
    }
    if utf8(s) && !bytes(s).is_ascii() && std::str::from_utf8(bytes(s)).is_err() {
        return Err(th.arg_error("invalid byte sequence in UTF-8"));
    }
    let (neg, fl) = expand_list(bytes(from));
    let (_, tl) = expand_list(bytes(to));
    let mut out = String::with_capacity(bytes(s).len());
    let mut last: Option<u32> = None;
    let src = bytes(s).clone();
    let offs = char_offsets_enc(&src, str_enc(s));
    for w in offs.windows(2) {
        let c = &src[w[0]..w[1]];
        let code = char_code(c);
        let mapped = if neg {
            if fl.contains(&code) { None } else { tl.last().copied() }
        } else {
            fl.iter().position(|&x| x == code).map(|i| tl.get(i).or(tl.last()).copied().unwrap_or(u32::MAX))
        };
        match mapped {
            Some(m) => {
                if squeeze && last == Some(m) {
                    continue;
                }
                last = Some(m);
                if m != u32::MAX {
                    out.push(char::from_u32(m).unwrap_or('?'));
                }
            }
            None => {
                last = None;
                out.push_str(&String::from_utf8_lossy(c));
            }
        }
    }
    Ok(out.into_bytes())
}
pub fn succ_bytes(b: &[u8]) -> Vec<u8> {
    if b.is_empty() {
        return vec![];
    }
    let mut v = b.to_vec();
    let has_alnum = v.iter().any(|c| c.is_ascii_alphanumeric());
    if !has_alnum {
        let mut i = v.len();
        while i > 0 {
            i -= 1;
            if v[i] < 255 {
                v[i] += 1;
                return v;
            }
            v[i] = 0;
        }
        v.insert(0, 1);
        return v;
    }
    // CRuby str_succ: the carry crosses non-alnum separators only into an alnum of the
    // same kind (digit into digit, letter into letter): "1.9.9" -> "2.0.0", "a_z" -> "b_a",
    // but "a_9" -> "a_10", "1.z" -> "1.aa" (rspec-core "Collision_9".next == "Collision_10")
    let mut i = v.len();
    let mut last: Option<usize> = None;
    let mut sep = false;
    while i > 0 {
        i -= 1;
        let c = v[i];
        if !c.is_ascii_alphanumeric() {
            if last.is_some() {
                sep = true;
            }
            continue;
        }
        if sep {
            if let Some(l) = last {
                let lc = v[l];
                if (lc.is_ascii_alphabetic() && c.is_ascii_digit()) || (lc.is_ascii_digit() && c.is_ascii_alphabetic()) {
                    break;
                }
            }
        }
        sep = false;
        match c {
            b'z' => v[i] = b'a',
            b'Z' => v[i] = b'A',
            b'9' => v[i] = b'0',
            _ => {
                v[i] += 1;
                return v;
            }
        }
        last = Some(i);
    }
    // the carry is left over: a new most significant "digit" before the last wrapped one
    if let Some(l) = last {
        let ins = match v[l] {
            b'a' => b'a',
            b'A' => b'A',
            _ => b'1',
        };
        v.insert(l, ins);
    }
    v
}
fn s_count(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if a.is_empty() {
        return Err(raise_argc(th, 0, 1, -1));
    }
    enc_check_all(th, s, a)?;
    let set = CharSet::build(th, a)?;
    let b = bytes(s);
    if bytewise(s) {
        return Ok(usz(b.iter().filter(|&&c| if c < 128 { set.ascii[c as usize] } else { set.contains(c as u32) }).count()));
    }
    let mut n = 0usize;
    each_char_slice(b, str_enc(s), |c| if set.contains_bytes(c) { n += 1 });
    Ok(usz(n))
}
fn pad(th: &mut Thread, s: Value, a: &[Value], mode: char) -> R {
    if a.is_empty() || a.len() > 2 {
        return Err(raise_argc(th, a.len(), 1, 2isize));
    }
    let w = expect_int(th, a[0])?;
    // rb_str_justify: the result is in the encoding compatible with both (pad chars by its own)
    let (p, penc, renc) = if a.len() > 1 { let ps = expect_str(th, a[1])?; let e = enc_check(th, s, ps)?; (bytes(ps).clone(), str_enc(ps), e) } else { (b" ".to_vec(), ENC_UTF8, str_enc(s)) };
    if p.is_empty() {
        return Err(th.arg_error("zero width padding"));
    }
    let n = char_count(s) as i64;
    if w <= n {
        return Ok(new_like(s, bytes(s).clone()));
    }
    let total = (w - n) as usize;
    let pc = chars_vec(str_from_vec(p.clone(), penc));
    let mk = |k: usize| -> Vec<u8> { (0..k).flat_map(|i| pc[i % pc.len()].clone()).collect() };
    let (l, r) = match mode {
        'l' => (0, total),
        'r' => (total, 0),
        _ => (total / 2, total - total / 2),
    };
    let mut out = mk(l);
    out.extend_from_slice(bytes(s));
    out.extend(mk(r));
    Ok(str_from_vec(out, renc))
}
fn s_to_i(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let base = if a.is_empty() { 10 } else { expect_int(th, a[0])? };
    if base == 1 || !(0..=36).contains(&base) {
        return Err(th.arg_error(format!("invalid radix {}", base)));
    }
    let mut base = base as u32;
    let st = String::from_utf8_lossy(bytes(s)).into_owned();
    let t = st.trim_start();
    let (neg, mut t) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let l = t.to_ascii_lowercase();
    if base == 0 {
        base = if l.starts_with("0x") { 16 } else if l.starts_with("0b") { 2 } else if l.starts_with("0o") { 8 } else if l.starts_with("0d") { t = &t[2..]; 10 } else if l.starts_with('0') && l.len() > 1 { 8 } else { 10 };
    }
    if base == 10 && l.starts_with("0d") && t.len() == l.len() {
        t = &t[2..];
    }
    if base == 16 && l.starts_with("0x") || base == 2 && l.starts_with("0b") || base == 8 && l.starts_with("0o") {
        t = &t[2..];
    }
    let mut digits = String::new();
    let mut prev_us = true;
    for ch in t.chars() {
        if ch == '_' {
            if prev_us {
                break;
            }
            prev_us = true;
            continue;
        }
        if ch.to_digit(base).is_some() {
            digits.push(ch);
            prev_us = false;
        } else {
            break;
        }
    }
    if digits.is_empty() {
        return Ok(Value::fixnum(0));
    }
    let n = num_bigint::BigInt::parse_bytes(digits.as_bytes(), base).unwrap_or_default();
    Ok(int_from_big(if neg { -n } else { n }))
}
pub fn str_to_f(b: &[u8]) -> f64 {
    let st = String::from_utf8_lossy(b);
    let t = st.trim_start();
    let mut end = 0;
    let cs: Vec<char> = t.chars().collect();
    let mut i = 0;
    let mut out = String::new();
    if i < cs.len() && (cs[i] == '-' || cs[i] == '+') {
        out.push(cs[i]);
        i += 1;
    }
    let mut seen_digit = false;
    let mut seen_dot = false;
    let mut seen_e = false;
    while i < cs.len() {
        let c = cs[i];
        if c.is_ascii_digit() {
            out.push(c);
            seen_digit = true;
            end = out.len();
        } else if c == '_' && seen_digit && i + 1 < cs.len() && cs[i + 1].is_ascii_digit() {
        } else if c == '.' && !seen_dot && !seen_e && i + 1 < cs.len() && cs[i + 1].is_ascii_digit() {
            if !seen_digit {
                out.push('0');
            }
            out.push(c);
            seen_dot = true;
        } else if c == '.' && seen_digit && !seen_dot && !seen_e && i + 1 < cs.len() && (cs[i + 1] == 'e' || cs[i + 1] == 'E') {
            // "1.e-2": an exponent right after the dot (Ruby 3.4+, bug #20705)
            seen_dot = true;
        } else if (c == 'e' || c == 'E') && seen_digit && !seen_e {
            let mut j = i + 1;
            let mut tmp = String::from("e");
            if j < cs.len() && (cs[j] == '-' || cs[j] == '+') {
                tmp.push(cs[j]);
                j += 1;
            }
            if j < cs.len() && cs[j].is_ascii_digit() {
                out.push_str(&tmp);
                seen_e = true;
                i = j;
                continue;
            }
            break;
        } else {
            break;
        }
        i += 1;
    }
    let _ = end;
    out.parse::<f64>().unwrap_or(0.0)
}
fn s_upto(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    check_args(th, a, 1, 2)?;
    need_block!(th, b, s, "upto", a);
    let e = expect_str(th, a[0])?;
    enc_check(th, s, e)?;
    let excl = arg(a, 1).truthy();
    let eb = bytes(e).clone();
    let mut cur = bytes(s).clone();
    // single ASCII characters iterate by code ("A".."z" includes the punctuation between)
    if cur.len() == 1 && eb.len() == 1 && cur[0] < 0x80 && eb[0] < 0x80 {
        let (c0, c1) = (cur[0], eb[0]);
        if c0 > c1 || (excl && c0 == c1) {
            return Ok(s);
        }
        let last = if excl { c1 - 1 } else { c1 };
        for c in c0..=last {
            yield1(th, b, new_like(s, vec![c]))?;
        }
        return Ok(s);
    }
    // all-digit strings iterate numerically, keeping the width of the start
    if !cur.is_empty() && !eb.is_empty() && cur.iter().all(u8::is_ascii_digit) && eb.iter().all(u8::is_ascii_digit) && cur.len() <= 18 && eb.len() <= 18 {
        let w = cur.len();
        let (x, y): (i64, i64) = (std::str::from_utf8(&cur).unwrap().parse().unwrap(), std::str::from_utf8(&eb).unwrap().parse().unwrap());
        let last = if excl { y - 1 } else { y };
        let mut i = x;
        while i <= last {
            yield1(th, b, new_like(s, format!("{:0w$}", i, w = w).into_bytes()))?;
            i += 1;
        }
        return Ok(s);
    }
    if cur.len() > eb.len() || cur > eb || (excl && cur == eb) {
        return Ok(s);
    }
    loop {
        if cur == eb {
            if !excl {
                yield1(th, b, new_like(s, cur.clone()))?;
            }
            break;
        }
        yield1(th, b, new_like(s, cur.clone()))?;
        cur = succ_bytes(&cur);
        if cur.len() > eb.len() {
            break;
        }
    }
    Ok(s)
}
fn s_partition(th: &mut Thread, s: Value, a: &[Value], _b: Value, right: bool) -> R {
    let src = bytes(s).clone();
    // String separator: the middle part is the separator itself (its encoding)
    let sep = if is_regexp(a[0]) { Value::NIL } else { expect_str(th, a[0])? };
    let found = if is_regexp(a[0]) {
        let m = if right {
            crate::regexp::re_rsearch(th, a[0], s, src.len())?
        } else {
            re_search(th, a[0], s, 0, true)?
        };
        m.map(|m| md_regs(m)[0].unwrap())
    } else {
        let pb = bytes(sep).clone(); // (compat11: to_str once)
        let f = if right { rfind_bytes(&src, &pb, src.len()) } else { find_bytes(&src, &pb, 0) };
        f.map(|x| (x, x + pb.len()))
    };
    Ok(match found {
        Some((x, y)) => {
            let mid = if sep.is_nil() { new_like(s, src[x..y].to_vec()) } else { str_from_vec(src[x..y].to_vec(), str_enc(sep)) };
            ary_new(vec![new_like(s, src[..x].to_vec()), mid, new_like(s, src[y..].to_vec())])
        }
        None if right => ary_new(vec![new_like(s, vec![]), new_like(s, vec![]), new_like(s, src)]),
        None => ary_new(vec![new_like(s, src), new_like(s, vec![]), new_like(s, vec![])]),
    })
}
fn s_insert(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    let i = expect_int(th, a[0])?;
    let o = expect_str(th, a[1])?;
    let e = enc_check(th, s, o)?;
    let n = char_count(s) as i64;
    let pos = if i < 0 { i + n + 1 } else { i };
    if pos < 0 || pos > n {
        return Err(th.index_error(format!("index {} out of string", i)));
    }
    splice_chars(th, s, pos, 0, o)?;
    // compat12: the result takes the compatible encoding (US-ASCII + UTF-8 -> UTF-8)
    if str_enc(s) != e {
        set_kbits(s, e);
    }
    Ok(s)
}
/// casecmp's argument (rb_check_string_type): a String, a #to_str result, or None
/// (no conversion or incompatible encodings: the methods return nil).
fn casecmp_arg(th: &mut Thread, s: Value, o: Value) -> R<Option<Value>> {
    let o = if is_string(o) {
        o
    } else if respond_to(o, intern("to_str"), true) {
        expect_str(th, o)?
    } else {
        return Ok(None);
    };
    Ok(if str_compat(s, o).is_some() { Some(o) } else { None })
}
fn s_casecmp(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let Some(o) = casecmp_arg(th, s, a[0])? else { return Ok(Value::NIL) };
    Ok(Value::fixnum(bytes(s).to_ascii_lowercase().cmp(&bytes(o).to_ascii_lowercase()) as i64))
}
fn s_casecmp_p(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let Some(o) = casecmp_arg(th, s, a[0])? else { return Ok(Value::NIL) };
    // compat11: full case folding of the sharp s ("ß".casecmp?("ss"))
    let fold = |v: Value| -> Vec<u8> {
        if ascii_only(v) { bytes(v).to_ascii_lowercase() } else { map_str(v, |x| x.to_lowercase().replace(['ß', 'ẞ'], "ss")) }
    };
    Ok(bool_v(fold(s) == fold(o)))
}
fn s_ord(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let b = bytes(s);
    if b.is_empty() {
        return Err(th.arg_error("empty string"));
    }
    // compat11: a broken first character (US-ASCII / UTF-8) raises, as rb_enc_codepoint_len
    let e = str_enc(s);
    let cl = enc_char_len(e, b, 0);
    if b[0] >= 0x80 && (e == ENC_ASCII || matches!(mb_kind(e), MbKind::Utf8 | MbKind::Cesu8) && cl == 1) {
        return Err(th.arg_error(format!("invalid byte sequence in {}", enc_info(e).name)));
    }
    Ok(Value::fixnum(char_code_enc(&b[..cl], e) as i64))
}
/// String#sum(bits = 16): byte sum modulo 2**bits (no mask for bits <= 0), bits via #to_int.
fn s_sum(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 0, 1)?;
    let bits = if a.is_empty() { 16 } else { expect_int(th, a[0])? };
    let total = bytes(s).iter().map(|&x| x as i64).sum::<i64>();
    if bits <= 0 || bits >= 63 {
        return Ok(Value::fixnum(total));
    }
    Ok(Value::fixnum(total & ((1i64 << bits) - 1)))
}
/// String#hex: rb_str_to_inum(str, 16, FALSE), the same digit rules as #to_i(16).
fn s_hex(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    s_to_i(th, s, &[Value::fixnum(16)], Value::NIL)
}
/// String#oct: rb_str_to_inum(str, -8, FALSE): a 0x/0b/0o/0d prefix picks the
/// base, otherwise octal; same lenient digit rules as #to_i.
fn s_oct(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let st = String::from_utf8_lossy(bytes(s)).into_owned();
    let t = st.trim_start();
    let t = t.strip_prefix(['-', '+']).unwrap_or(t).to_ascii_lowercase();
    let prefixed = ["0x", "0b", "0o", "0d"].iter().any(|p| t.starts_with(p));
    s_to_i(th, s, &[Value::fixnum(if prefixed { 0 } else { 8 })], Value::NIL)
}
fn s_replace(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    let o = expect_str(th, a[0])?;
    let b = bytes(o).clone();
    str_replace_bytes(s, &b);
    set_kbits(s, str_enc(o));
    Ok(s)
}
fn s_prepend(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    let mut pre = Vec::new();
    for &o in a {
        let o = expect_str(th, o)?;
        pre.extend_from_slice(bytes(o));
    }
    bytes(s).splice(0..0, pre);
    Ok(s)
}
fn s_each_with_index_dummy(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(s)
}
/// String#-@ (rb_str_uminus -> rb_fstring): equal plain Strings deduplicate to one
/// frozen object, kept in a hidden Hash on String (bounded, unlike CRuby's weak table).
fn s_unary_minus(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let bare = obj_class(s) == vm().c.string && ivar_list(s).is_empty();
    if !bare {
        if is_frozen(s) {
            return Ok(s);
        }
        return Ok(freeze(new_like(s, bytes(s).clone())));
    }
    // al3: the frozen-literal fstring table (keyed by bytes + encoding), so
    // -dynamic is the very object of an equal frozen literal ('lit'.freeze,
    // frozen_string_literal files) like CRuby. JDRUBY_FSTR_UNIFY=0: the
    // separate per-encoding Hash below (old).
    static UNIFY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *UNIFY.get_or_init(|| std::env::var("JDRUBY_FSTR_UNIFY").as_deref() != Ok("0")) {
        if let Some(f) = jdruby_runtime::entry::fstring_intern(s, 200_000) {
            return Ok(f);
        }
    }
    // one table per encoding: Hash#eql? equates 7-bit strings of different encodings, but
    // -"id".encode("EUC-JP") must stay EUC-JP (compat4: ActiveRecord column names)
    let enc = str_enc(s);
    let key = if enc == ENC_UTF8 { intern("__fstrings") } else { intern(&format!("__fstrings{enc}")) };
    let mut tab = ivar_get(vm().c.string, key);
    if !is_hash(tab) {
        tab = hash_new();
        ivar_set_raw(vm().c.string, key, tab);
        jdruby_runtime::hash::hash_watch(tab);
    }
    if let Some(v) = hash_get(th, tab, s)? {
        return Ok(v);
    }
    let f = if is_frozen(s) && !is_chilled(s) { s } else { freeze(new_like(s, bytes(s).clone())) };
    if hash_len(tab) < 200_000 {
        hash_set(th, tab, f, f)?;
    }
    Ok(f)
}
fn s_unary_plus(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    if is_frozen(s) || is_chilled(s) { Ok(new_like(s, bytes(s).clone())) } else { Ok(s) }
}
fn s_clear(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    bytes(s).clear();
    Ok(s)
}
/// Longest prefix of `b` (after leading whitespace) of the form
/// `[+-]digits[.digits][e[+-]digits][/digits]` (underscores between digits).
fn rational_prefix(b: &[u8]) -> String {
    let mut i = 0;
    while i < b.len() && (b[i] == b' ' || (b'\t'..=b'\r').contains(&b[i])) {
        i += 1;
    }
    let start = i;
    let digits = |i: &mut usize| -> bool {
        let s = *i;
        while *i < b.len() && (b[*i].is_ascii_digit() || (b[*i] == b'_' && *i > s && *i + 1 < b.len() && b[*i + 1].is_ascii_digit())) {
            *i += 1;
        }
        *i > s
    };
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let int_part = digits(&mut i);
    if !int_part && !(i + 1 < b.len() && b[i] == b'.' && b[i + 1].is_ascii_digit()) {
        return String::new();
    }
    let mut end = i;
    if i + 1 < b.len() && b[i] == b'.' && b[i + 1].is_ascii_digit() {
        i += 1;
        digits(&mut i);
        end = i;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        if digits(&mut j) {
            i = j;
            end = i;
        }
    }
    if i + 1 < b.len() && b[i] == b'/' && b[i + 1].is_ascii_digit() {
        let mut j = i + 1;
        digits(&mut j);
        end = j;
    }
    String::from_utf8_lossy(&b[start..end]).into_owned()
}
fn s_unpack1(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let r = crate::pack::unpack(th, s, a, Value::NIL)?;
    Ok(ary(r).first().copied().unwrap_or(Value::NIL))
}

// ---- Encoding --------------------------------------------------------------------------
/// A String stores its encoding index in its flags. Keep existing indices
/// stable for cached code, even when the public registration order changes.
pub struct EncInfo {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub ascii: bool,
    pub dummy: bool,
}
const fn e(name: &'static str, aliases: &'static [&'static str]) -> EncInfo {
    EncInfo { name, aliases, ascii: true, dummy: false }
}
const fn wide(name: &'static str, aliases: &'static [&'static str]) -> EncInfo {
    EncInfo { name, aliases, ascii: false, dummy: false }
}
const fn dummy(name: &'static str, aliases: &'static [&'static str], ascii: bool) -> EncInfo {
    EncInfo { name, aliases, ascii, dummy: true }
}
pub static ENCODINGS: &[EncInfo] = &[
    e("UTF-8", &["CP65001"]),
    e("ASCII-8BIT", &["BINARY"]),
    e("US-ASCII", &["ASCII", "ANSI_X3.4-1968", "646"]),
    e("ISO-8859-1", &["ISO8859-1"]),
    e("ISO-8859-2", &["ISO8859-2"]),
    e("ISO-8859-3", &["ISO8859-3"]),
    e("ISO-8859-4", &["ISO8859-4"]),
    e("ISO-8859-5", &["ISO8859-5"]),
    e("ISO-8859-6", &["ISO8859-6"]),
    e("ISO-8859-7", &["ISO8859-7"]),
    e("ISO-8859-8", &["ISO8859-8"]),
    e("ISO-8859-9", &["ISO8859-9"]),
    e("ISO-8859-10", &["ISO8859-10"]),
    e("ISO-8859-11", &["ISO8859-11"]),
    e("ISO-8859-13", &["ISO8859-13"]),
    e("ISO-8859-14", &["ISO8859-14"]),
    e("ISO-8859-15", &["ISO8859-15"]),
    e("ISO-8859-16", &["ISO8859-16"]),
    e("Windows-1250", &["CP1250"]),
    e("Windows-1251", &["CP1251"]),
    e("Windows-1252", &["CP1252"]),
    e("Windows-1253", &["CP1253"]),
    e("Windows-1254", &["CP1254"]),
    e("Windows-1255", &["CP1255"]),
    e("Windows-1256", &["CP1256"]),
    e("Windows-1257", &["CP1257"]),
    e("Windows-1258", &["CP1258"]),
    e("Windows-874", &["CP874"]),
    e("IBM437", &["CP437"]),
    e("IBM737", &["CP737"]),
    e("IBM775", &["CP775"]),
    e("CP850", &["IBM850"]),
    e("IBM852", &[]),
    e("IBM855", &[]),
    e("IBM857", &["CP857"]),
    e("IBM860", &["CP860"]),
    e("IBM861", &["CP861"]),
    e("IBM862", &["CP862"]),
    e("IBM863", &["CP863"]),
    e("IBM864", &["CP864"]),
    e("IBM865", &["CP865"]),
    e("IBM866", &["CP866"]),
    e("IBM869", &["CP869"]),
    e("KOI8-R", &["CP878"]),
    e("KOI8-U", &[]),
    e("macRoman", &[]),
    e("TIS-620", &[]),
    e("EUC-JP", &["eucJP"]),
    e("Shift_JIS", &[]),
    e("Windows-31J", &["CP932", "csWindows31J", "SJIS", "PCK"]),
    e("EUC-KR", &["eucKR"]),
    e("EUC-TW", &["eucTW"]),
    e("Big5", &[]),
    e("GBK", &["CP936"]),
    e("GB18030", &[]),
    e("GB2312", &["EUC-CN", "eucCN"]),
    e("CP949", &[]),
    e("CP51932", &[]),
    e("eucJP-ms", &["euc-jp-ms"]),
    e("EUC-JIS-2004", &["EUC-JISX0213"]),
    e("CESU-8", &[]),
    e("UTF8-MAC", &["UTF-8-MAC", "UTF-8-HFS"]),
    wide("UTF-16BE", &["UCS-2BE"]),
    wide("UTF-16LE", &[]),
    wide("UTF-32BE", &["UCS-4BE"]),
    wide("UTF-32LE", &["UCS-4LE"]),
    dummy("UTF-16", &[], false),
    dummy("UTF-32", &[], false),
    dummy("UTF-7", &["CP65000"], false),
    dummy("ISO-2022-JP", &["ISO2022-JP"], false),
    dummy("ISO-2022-JP-2", &["ISO2022-JP2"], false),
    dummy("CP50220", &[], false),
    dummy("CP50221", &[], false),
    dummy("IBM037", &["ebcdic-cp-us"], false),
    // the rest of CRuby 4.0's Encoding.list (appended: indexes above are fixed)
    e("Big5-HKSCS", &["Big5-HKSCS:2008"]),
    e("Big5-UAO", &[]),
    e("Emacs-Mule", &[]),
    e("IBM720", &["CP720"]),
    e("GB1988", &[]),
    e("macCentEuro", &[]),
    e("macCroatian", &[]),
    e("macCyrillic", &[]),
    e("macGreek", &[]),
    e("macIceland", &[]),
    e("macRomania", &[]),
    e("macThai", &[]),
    e("macTurkish", &[]),
    e("macUkraine", &[]),
    e("CP951", &[]),
    e("stateless-ISO-2022-JP", &[]),
    e("GB12345", &[]),
    e("MacJapanese", &["MacJapan"]),
    e("UTF8-DoCoMo", &[]),
    e("SJIS-DoCoMo", &[]),
    e("UTF8-KDDI", &[]),
    e("SJIS-KDDI", &[]),
    dummy("ISO-2022-JP-KDDI", &[], false),
    e("stateless-ISO-2022-JP-KDDI", &[]),
    e("UTF8-SoftBank", &[]),
    e("SJIS-SoftBank", &[]),
    e("CP852", &[]),
    e("CP855", &[]),
    e("CP950", &[]),
];
pub fn enc_info(enc: u64) -> &'static EncInfo {
    ENCODINGS.get(enc as usize).unwrap_or(&ENCODINGS[1])
}
pub fn enc_index_by_name(name: &str) -> Option<u64> {
    if name.eq_ignore_ascii_case("external") || name.eq_ignore_ascii_case("filesystem") {
        return Some(DEF_EXT.load(std::sync::atomic::Ordering::Relaxed));
    }
    if name.eq_ignore_ascii_case("locale") {
        return Some(locale_encoding());
    }
    if name.eq_ignore_ascii_case("internal") {
        let i = DEF_INT.load(std::sync::atomic::Ordering::Relaxed);
        return (i != u64::MAX).then_some(i);
    }
    encoding_id(name)
}
fn encoding_id(name: &str) -> Option<u64> {
    ENCODINGS
        .iter()
        .position(|e| e.name.eq_ignore_ascii_case(name) || e.aliases.iter().any(|a| a.eq_ignore_ascii_case(name)))
        .map(|i| i as u64)
}
/// Encoding.name_list follows CRuby's registration order, including aliases
/// registered after their targets. Encoding.list and .aliases are subsets
/// of that same sequence. Resolve to the VM's stable ids once.
fn registration_order() -> &'static [(&'static str, u64)] {
    const NAMES: &[&str] = &[
        "ASCII-8BIT", "UTF-8", "US-ASCII", "UTF-16BE", "UTF-16LE", "UTF-32BE", "UTF-32LE", "UTF-16",
        "UTF-32", "UTF8-MAC", "EUC-JP", "Windows-31J", "Big5", "Big5-HKSCS", "Big5-UAO", "CESU-8", "CP949",
        "Emacs-Mule", "EUC-KR", "EUC-TW", "GB18030", "GBK", "ISO-8859-1", "ISO-8859-2", "ISO-8859-3",
        "ISO-8859-4", "ISO-8859-5", "ISO-8859-6", "ISO-8859-7", "ISO-8859-8", "ISO-8859-9", "ISO-8859-10",
        "ISO-8859-11", "ISO-8859-13", "ISO-8859-14", "ISO-8859-15", "ISO-8859-16", "KOI8-R", "KOI8-U",
        "Shift_JIS", "Windows-1250", "Windows-1251", "Windows-1252", "Windows-1253", "Windows-1254",
        "Windows-1257", "BINARY", "IBM437", "CP437", "IBM720", "CP720", "IBM737", "CP737", "IBM775",
        "CP775", "CP850", "IBM850", "IBM852", "CP852", "IBM855", "CP855", "IBM857", "CP857", "IBM860",
        "CP860", "IBM861", "CP861", "IBM862", "CP862", "IBM863", "CP863", "IBM864", "CP864", "IBM865",
        "CP865", "IBM866", "CP866", "IBM869", "CP869", "Windows-1258", "CP1258", "GB1988", "macCentEuro",
        "macCroatian", "macCyrillic", "macGreek", "macIceland", "macRoman", "macRomania", "macThai",
        "macTurkish", "macUkraine", "CP950", "Big5-HKSCS:2008", "CP951", "IBM037", "ebcdic-cp-us",
        "stateless-ISO-2022-JP", "eucJP", "eucJP-ms", "euc-jp-ms", "CP51932", "EUC-JIS-2004",
        "EUC-JISX0213", "eucKR", "eucTW", "GB2312", "EUC-CN", "eucCN", "GB12345", "CP936", "ISO-2022-JP",
        "ISO2022-JP", "ISO-2022-JP-2", "ISO2022-JP2", "CP50220", "CP50221", "ISO8859-1", "ISO8859-2",
        "ISO8859-3", "ISO8859-4", "ISO8859-5", "ISO8859-6", "Windows-1256", "CP1256", "ISO8859-7",
        "ISO8859-8", "Windows-1255", "CP1255", "ISO8859-9", "ISO8859-10", "ISO8859-11", "TIS-620",
        "Windows-874", "CP874", "ISO8859-13", "ISO8859-14", "ISO8859-15", "ISO8859-16", "CP878",
        "MacJapanese", "MacJapan", "ASCII", "ANSI_X3.4-1968", "646", "UTF-7", "CP65000", "CP65001",
        "UTF-8-MAC", "UTF-8-HFS", "UCS-2BE", "UCS-4BE", "UCS-4LE", "CP932", "csWindows31J", "SJIS", "PCK",
        "CP1250", "CP1251", "CP1252", "CP1253", "CP1254", "CP1257", "UTF8-DoCoMo", "SJIS-DoCoMo",
        "UTF8-KDDI", "SJIS-KDDI", "ISO-2022-JP-KDDI", "stateless-ISO-2022-JP-KDDI", "UTF8-SoftBank",
        "SJIS-SoftBank",
    ];
    static ORDER: std::sync::OnceLock<Vec<(&str, u64)>> = std::sync::OnceLock::new();
    ORDER.get_or_init(|| NAMES.iter().map(|&n| (n, encoding_id(n).expect("registered encoding"))).collect())
}
/// Constant names CRuby defines for an encoding name ("Shift_JIS" -> Shift_JIS, SHIFT_JIS).
fn enc_const_names(name: &str) -> Vec<String> {
    let mut base: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let mixed_case = base.starts_with(|c: char| c.is_ascii_uppercase()) || base.bytes().any(|c| c.is_ascii_uppercase());
    if base.starts_with(|c: char| c.is_ascii_lowercase()) {
        base = base[..1].to_ascii_uppercase() + &base[1..];
    }
    let mut out = vec![];
    if base.starts_with(|c: char| c.is_ascii_uppercase()) {
        if mixed_case { out.push(base.clone()); }
        let up = base.to_ascii_uppercase();
        if !mixed_case || up != base {
            out.push(up);
        }
    }
    out
}
pub fn enc_object(enc: u64) -> Value {
    let c = vm().c.encoding;
    let name = if enc == ENC_BINARY { "BINARY".to_string() } else { enc_const_names(enc_info(enc).name).into_iter().next().unwrap_or_default() };
    const_get_own(c, intern(&name)).unwrap_or(Value::NIL)
}
fn ei(s: Value) -> &'static EncInfo {
    enc_info(enc_obj_index(s).unwrap_or(ENC_BINARY))
}
pub fn enc_obj_index(v: Value) -> Option<u64> {
    if is_kind(v, Kind::Object) && is_a(v, vm().c.encoding) {
        let i = ivar_get(v, intern("@index"));
        if i.is_fixnum() {
            return Some(i.as_fixnum() as u64);
        }
    }
    None
}
pub fn enc_from_value(th: &mut Thread, v: Value) -> R<u64> {
    if let Some(i) = enc_obj_index(v) {
        return Ok(i);
    }
    let s = expect_str(th, v)?;
    if !enc_info(str_enc(s)).ascii {
        return Err(th.arg_error("invalid encoding name (non ASCII)"));
    }
    if str_bytes(s).contains(&0) {
        return Err(th.arg_error("invalid encoding name (NUL byte)"));
    }
    let name = str_lossy(s);
    if name.eq_ignore_ascii_case("internal") {
        // compat11: the special name; BINARY when no default internal is set
        return Ok(match DEF_INT.load(std::sync::atomic::Ordering::Relaxed) { u64::MAX => ENC_BINARY, e => e });
    }
    enc_index_by_name(&name).ok_or_else(|| th.arg_error(format!("unknown encoding name - {}", name)))
}
pub fn force_enc(s: Value, e: u64) {
    set_kbits(s, e);
}
fn s_encoding(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(enc_object(str_enc(s)))
}
fn s_force_encoding(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    let e = enc_from_value(th, a[0])?;
    set_kbits(s, e);
    Ok(s)
}
/// String#to_sym / #intern: the symbol keeps a non-UTF-8 encoding; broken strings raise.
pub fn str_to_sym(th: &mut Thread, s: Value) -> R {
    let (b, enc) = (bytes(s), str_enc(s));
    let ascii_compatible = enc_info(enc).ascii;
    if (!ascii_compatible || !b.is_ascii()) && !enc_valid(b, enc) {
        let msg = format!("invalid symbol in encoding {} :{}", enc_info(enc).name, str_inspect(s));
        return Err(th.raise(vm().c.encoding_error, msg));
    }
    Ok(if ascii_compatible { intern_bytes_enc(b, enc) } else { intern_encoded_symbol(b, enc) })
}
pub fn enc_valid(b: &[u8], enc: u64) -> bool {
    match enc_info(enc).name {
        "UTF-8" | "UTF8-MAC" | "UTF8-DoCoMo" | "UTF8-KDDI" | "UTF8-SoftBank" => std::str::from_utf8(b).is_ok(),
        "CESU-8" => {
            let mut i = 0;
            while i < b.len() {
                let Ok((n, _)) = cesu_char(&b[i..]) else { return false };
                i += n;
            }
            true
        }
        "US-ASCII" => b.is_ascii(),
        "UTF-16LE" | "UTF-16BE" => decode_unicode(b, enc).is_ok(),
        "UTF-32LE" | "UTF-32BE" => decode_unicode(b, enc).is_ok(),
        _ => mb_struct_valid(mb_kind(enc), b),
    }
}
/// Onigmo structural validity for the Shift_JIS and EUC families: every byte >= 0x80
/// must start a complete multibyte character (Shift_JIS also has the 0xA1..0xDF kana).
fn mb_struct_valid(k: MbKind, b: &[u8]) -> bool {
    if !matches!(k, MbKind::Sjis | MbKind::EucJp | MbKind::Euc2 | MbKind::EmacsMule | MbKind::Gbk | MbKind::Big5 | MbKind::Gb18030) {
        return true;
    }
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let n = kind_char_len(k, b, i);
        if n == 1 && c >= 0x80 && !(k == MbKind::Sjis && (0xa1..=0xdf).contains(&c)) {
            return false;
        }
        i += n;
    }
    true
}
fn s_valid_encoding(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(bool_v(enc_valid(bytes(s), str_enc(s))))
}
/// Keep byte offsets on errors. Encoding::InvalidByteSequenceError exposes
/// the exact bytes rejected and any following bytes inspected by the decoder.
enum Unit {
    Cp(u32),
    Bad(std::ops::Range<usize>),
}
fn decode_unicode(b: &[u8], enc: u64) -> Result<Vec<Unit>, ()> {
    let v = decode_units(b, enc).ok_or(())?;
    if v.iter().any(|u| matches!(u, Unit::Bad(_))) { Err(()) } else { Ok(v) }
}
#[path = "string/codepage.rs"]
mod codepage;

/// The WHATWG labels for ISO-8859-9 and ISO-8859-11 select Windows
/// supersets. Other Windows code pages map unassigned bytes to C1
/// controls in web content. Ruby reports those bytes as undefined.
fn byte_override(name: &str, byte: u8, cp: u32) -> Option<u32> {
    match name {
        "ISO-8859-9" | "ISO-8859-11" if (0x80..=0x9f).contains(&byte) => Some(byte as u32),
        "TIS-620" if (0x80..=0xa0).contains(&byte) => None,
        "KOI8-U" if byte == 0xae => Some(0x255d),
        "KOI8-U" if byte == 0xbe => Some(0x256c),
        n if n.starts_with("Windows-") && matches!(cp, 0x80..=0x9f) => None,
        _ => Some(cp),
    }
}
/// encoding_rs (WHATWG) codec for a Ruby encoding without a hand-written transcoder:
/// the CJK multibyte families and the ISO-8859 / Windows / KOI8 / IBM single-byte tables.
/// Labels the WHATWG standard maps to a *different* codec (US-ASCII, ISO-8859-1 ->
/// windows-1252) and stateful/dummy encodings (ISO-2022-*, UTF-7) are excluded.
fn whatwg_enc(enc: u64) -> Option<&'static encoding_rs::Encoding> {
    let info = enc_info(enc);
    if info.dummy {
        return None;
    }
    let label = match info.name {
        // Windows-1258: CRuby has no transcoder (ConverterNotFoundError; its combining
        // sequences are not round-trippable through WHATWG's table either)
        "US-ASCII" | "ASCII-8BIT" | "ISO-8859-1" | "UTF-7" | "UTF-16" | "UTF-32" | "Windows-1258" => return None,
        n if n.starts_with("ISO-2022") || n.starts_with("UTF-") => return None,
        "Windows-31J" | "Shift_JIS" | "SJIS-DoCoMo" | "SJIS-KDDI" | "SJIS-SoftBank" => "shift_jis",
        "EUC-JP" | "eucJP-ms" | "CP51932" | "EUC-JIS-2004" => "euc-jp",
        "CP949" | "EUC-KR" => "euc-kr",
        "CP936" | "GBK" | "GB2312" => "gbk",
        "CP950" | "CP951" | "Big5" | "Big5-HKSCS" | "Big5-UAO" => "big5",
        "IBM866" | "CP866" => "ibm866",
        "TIS-620" | "Windows-874" => "windows-874",
        n => n,
    };
    let e = encoding_rs::Encoding::for_label(label.as_bytes())?;
    // the label must name this codec itself, not a WHATWG fallback alias
    if e == encoding_rs::REPLACEMENT || e == encoding_rs::UTF_8 || e == encoding_rs::UTF_16LE || e == encoding_rs::UTF_16BE {
        return None;
    }
    Some(e)
}
/// None: no decoder for this encoding.
fn decode_units(b: &[u8], enc: u64) -> Option<Vec<Unit>> {
    let mut out = vec![];
    match enc_info(enc).name {
        "stateless-ISO-2022-JP" => {
            let mut i = 0;
            while i < b.len() {
                if b[i].is_ascii() {
                    out.push(Unit::Cp(b[i] as u32));
                    i += 1;
                    continue;
                }
                let start = i;
                i += 1;
                if matches!(b[start], 0x90 | 0x92) {
                    while i - start < 3 && matches!(b.get(i), Some(0xa1..=0xfe)) { i += 1; }
                }
                if i == start + 3 {
                    let euc = &b[start + 1..i];
                    if let Some(decoded) = encoding_rs::EUC_JP.decode_without_bom_handling_and_without_replacement(euc) {
                        out.extend(decoded.chars().map(|c| Unit::Cp(c as u32)));
                        continue;
                    }
                }
                out.push(Unit::Bad(start..i));
            }
        }
        "CESU-8" => {
            let mut i = 0;
            while i < b.len() {
                match cesu_char(&b[i..]) {
                    Ok((len, cp)) => { out.push(Unit::Cp(cp)); i += len; }
                    Err(len) => { out.push(Unit::Bad(i..i+len)); i += len; }
                }
            }
        }
        "UTF-8" | "UTF8-MAC" => {
            let mut offset = 0;
            for ch in b.utf8_chunks() {
                out.extend(ch.valid().chars().map(|c| Unit::Cp(c as u32)));
                offset += ch.valid().len();
                if !ch.invalid().is_empty() {
                    out.push(Unit::Bad(offset..offset + ch.invalid().len()));
                    offset += ch.invalid().len();
                }
            }
        }
        "US-ASCII" | "ASCII-8BIT" => out.extend(b.iter().enumerate().map(|(i, &c)| if c < 0x80 { Unit::Cp(c as u32) } else { Unit::Bad(i..i + 1) })),
        "ISO-8859-1" => out.extend(b.iter().map(|&c| Unit::Cp(c as u32))),
        n @ ("UTF-16LE" | "UTF-16BE") => {
            let le = n.ends_with("LE");
            let mut i = 0;
            while i < b.len() {
                if i + 2 > b.len() {
                    out.push(Unit::Bad(i..b.len()));
                    break;
                }
                let u = |j: usize| if le { u16::from_le_bytes([b[j], b[j + 1]]) } else { u16::from_be_bytes([b[j], b[j + 1]]) } as u32;
                let w = u(i);
                if (0xD800..0xDC00).contains(&w) {
                    if i + 4 <= b.len() && (0xDC00..0xE000).contains(&u(i + 2)) {
                        out.push(Unit::Cp(0x10000 + ((w - 0xD800) << 10) + (u(i + 2) - 0xDC00)));
                        i += 4;
                        continue;
                    }
                    if i + 4 > b.len() {
                        out.push(Unit::Bad(i..b.len()));
                        break;
                    }
                    out.push(Unit::Bad(i..i + 2));
                } else if (0xDC00..0xE000).contains(&w) {
                    out.push(Unit::Bad(i..i + 2));
                } else {
                    out.push(Unit::Cp(w));
                }
                i += 2;
            }
        }
        n @ ("UTF-32LE" | "UTF-32BE") => {
            let le = n.ends_with("LE");
            for (j, c) in b.chunks(4).enumerate() {
                let i = j * 4;
                if c.len() < 4 {
                    out.push(Unit::Bad(i..b.len()));
                    break;
                }
                let w = if le { u32::from_le_bytes([c[0], c[1], c[2], c[3]]) } else { u32::from_be_bytes([c[0], c[1], c[2], c[3]]) };
                out.push(if w > 0x10FFFF || (0xD800..0xE000).contains(&w) { Unit::Bad(i..i + 4) } else { Unit::Cp(w) });
            }
        }
        _ => {
            let name = enc_info(enc).name;
            if let Some(page) = codepage::page(name) {
                let base = 256 - page.len();
                out.extend(b.iter().enumerate().map(|(i, &c)| {
                    let cp = if (c as usize) < base { c as u16 } else { page[c as usize - base] };
                    if cp == u16::MAX { Unit::Bad(i..i + 1) } else { Unit::Cp(cp as u32) }
                }));
                return Some(out);
            }
            let e = whatwg_enc(enc)?;
            let k = mb_kind(enc);
            let mut i = 0;
            while i < b.len() {
                let n = kind_char_len(k, b, i);
                if n == 1 && k == MbKind::EucJp && b[i] == 0x8f && matches!(b.get(i + 1), Some(0xa1..=0xfe)) {
                    out.push(Unit::Bad(i..i + 2));
                    i += 2;
                    continue;
                }
                let ch = &b[i..i + n];
                match e.decode_without_bom_handling_and_without_replacement(ch) {
                    Some(s) if s.chars().count() == 1 => {
                        let cp = s.chars().next().unwrap() as u32;
                        let mapped = if k == MbKind::Single { byte_override(name, b[i], cp) } else { Some(cp) };
                        out.push(mapped.map(Unit::Cp).unwrap_or_else(|| Unit::Bad(i..i+n)));
                    }
                    _ => out.push(Unit::Bad(i..i + n)),
                }
                i += n;
            }
        }
    }
    Some(out)
}
/// Some(None): encoder exists but the code point is undefined in it.
fn encode_cp(cp: u32, enc: u64, out: &mut Vec<u8>) -> Option<bool> {
    match enc_info(enc).name {
        "stateless-ISO-2022-JP" => {
            if cp < 0x80 {
                out.push(cp as u8);
            } else {
                let c = char::from_u32(cp)?;
                let mut tmp = [0; 4];
                let (euc, _, unmappable) = encoding_rs::EUC_JP.encode(c.encode_utf8(&mut tmp));
                if unmappable || !matches!(&euc[..], [0xa1..=0xfe, 0xa1..=0xfe]) { return Some(false); }
                out.push(0x92);
                out.extend_from_slice(&euc);
            }
        }
        "CESU-8" if (0x10000..=0x10ffff).contains(&cp) => {
            let v = cp - 0x10000;
            for unit in [0xd800 + (v >> 10), 0xdc00 + (v & 0x3ff)] {
                out.extend_from_slice(&[0xed, 0x80 | ((unit >> 6) & 0x3f) as u8, 0x80 | (unit & 0x3f) as u8]);
            }
        }
        "UTF-8" | "UTF8-MAC" | "CESU-8" => {
            let c = char::from_u32(cp)?;
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        }
        "US-ASCII" => {
            if cp >= 0x80 {
                return Some(false);
            }
            out.push(cp as u8);
        }
        "ASCII-8BIT" => {
            if cp >= 0x80 {
                return Some(false);
            }
            out.push(cp as u8);
        }
        "ISO-8859-1" => {
            if cp > 0xff {
                return Some(false);
            }
            out.push(cp as u8);
        }
        n @ ("UTF-16LE" | "UTF-16BE") => {
            let c = char::from_u32(cp)?;
            let mut buf = [0u16; 2];
            for w in c.encode_utf16(&mut buf) {
                out.extend_from_slice(&if n.ends_with("LE") { w.to_le_bytes() } else { w.to_be_bytes() });
            }
        }
        n @ ("UTF-32LE" | "UTF-32BE") => out.extend_from_slice(&if n.ends_with("LE") { cp.to_le_bytes() } else { cp.to_be_bytes() }),
        _ => {
            let name = enc_info(enc).name;
            if let Some(page) = codepage::page(name) {
                let base = 256 - page.len();
                if (cp as usize) < base {
                    out.push(cp as u8);
                } else if cp < u16::MAX as u32 {
                    let Some(i) = page.iter().position(|&n| n as u32 == cp) else { return Some(false) };
                    out.push((base + i) as u8);
                } else {
                    return Some(false);
                }
                return Some(true);
            }
            match name {
                "ISO-8859-9" | "ISO-8859-11" if matches!(cp, 0x80..=0x9f) => {
                    out.push(cp as u8);
                    return Some(true);
                }
                "KOI8-U" if cp == 0x255d || cp == 0x256c => {
                    out.push(if cp == 0x255d { 0xae } else { 0xbe });
                    return Some(true);
                }
                _ => {}
            }
            let e = whatwg_enc(enc)?;
            // WHATWG's Shift_JIS / EUC-JP encoders fold U+00A5 YEN SIGN and U+203E OVERLINE
            // onto 0x5C / 0x7E; CRuby's tables have no mapping for them (nokogiri html5
            // encoding round trips turned "¥" into "\\")
            if (cp == 0xA5 || cp == 0x203E) && (e == encoding_rs::SHIFT_JIS || e == encoding_rs::EUC_JP) {
                return Some(false);
            }
            let c = char::from_u32(cp)?;
            let mut buf = [0u8; 4];
            let (r, _, unmappable) = e.encode(c.encode_utf8(&mut buf));
            if unmappable {
                // WHATWG's EUC-JP encoder has no JIS X 0212 (0x8F lead); CRuby's EUC-JP does
                // ("é" -> 8F AB B1): reverse table built once from the decoder
                if e == encoding_rs::EUC_JP && matches!(enc_info(enc).name, "EUC-JP" | "eucJP-ms" | "EUC-JIS-2004") {
                    if let Some(b3) = jis0212_rev().get(&cp) {
                        out.extend_from_slice(b3);
                        return Some(true);
                    }
                }
                return Some(false);
            }
            if r.len() == 1 && mb_kind(enc) == MbKind::Single && byte_override(name, r[0], cp) != Some(cp) {
                return Some(false);
            }
            out.extend_from_slice(&r);
        }
    }
    Some(true)
}
/// code point -> EUC-JP bytes 8F xx yy for the JIS X 0212 rows (decoded with encoding_rs)
fn jis0212_rev() -> &'static std::collections::HashMap<u32, [u8; 3]> {
    static T: std::sync::OnceLock<std::collections::HashMap<u32, [u8; 3]>> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut m = std::collections::HashMap::new();
        for a in 0xA1u8..=0xFE {
            for b in 0xA1u8..=0xFE {
                let bs = [0x8F, a, b];
                if let Some(s) = encoding_rs::EUC_JP.decode_without_bom_handling_and_without_replacement(&bs) {
                    let mut it = s.chars();
                    if let (Some(c), None) = (it.next(), it.next()) {
                        m.entry(c as u32).or_insert(bs);
                    }
                }
            }
        }
        m
    })
}
fn has_encoder(enc: u64) -> bool {
    encode_cp(0x41, enc, &mut vec![]).is_some()
}
fn enc_err_class(name: &str) -> Value {
    const_get_own(vm().c.encoding, intern(name)).unwrap_or(vm().c.encoding_error)
}
fn error_encoding(err: Value, field: &str) -> Value {
    let name = ivar_get(err, intern(field));
    if is_string(name) {
        return enc_index_by_name(&str_lossy(name)).map_or(Value::NIL, enc_object);
    }
    Value::NIL
}
// CRuby records the transcoder table name in the exception. The Encoding
// object itself retains its registered spelling, e.g. Windows-1252.
fn transcoder_name(id: u64) -> std::borrow::Cow<'static, str> {
    let name = enc_info(id).name;
    if name.starts_with("Windows-125") || name.starts_with("mac") {
        name.to_ascii_uppercase().into()
    } else {
        name.into()
    }
}
fn transcode_error(kind: &str, msg: &str, src: u64, dst: u64) -> Value {
    let err = root(exc_new(enc_err_class(kind), msg));
    ivar_set_raw(err, intern("@source_encoding_name"), str_from_vec(transcoder_name(src).as_bytes().to_vec(), ENC_BINARY));
    ivar_set_raw(err, intern("@destination_encoding_name"), str_from_vec(transcoder_name(dst).as_bytes().to_vec(), ENC_BINARY));
    err
}
/// Errors identify the converter step that failed. Most non-Unicode pairs
/// decode to UTF-8 before encoding to the requested destination.
fn direct_converter(src: u64, dst: u64) -> bool {
    src == ENC_UTF8 || dst == ENC_UTF8 || matches!((enc_info(src).name, enc_info(dst).name),
        ("EUC-JP", "Shift_JIS" | "Windows-31J") | ("Shift_JIS" | "Windows-31J", "EUC-JP"))
}
fn invalid_bytes(th: &mut Thread, src: u64, dst: u64, bytes: &[u8], again: &[u8], incomplete: bool) -> Exc {
    let _g = root_scope();
    let dumped = str_inspect_bytes(bytes, ENC_BINARY);
    let name = enc_info(src).name;
    let msg = if incomplete {
        format!("incomplete {dumped} on {name}")
    } else if !again.is_empty() {
        format!("{dumped} followed by {} on {name}", str_inspect_bytes(again, ENC_BINARY))
    } else {
        format!("{dumped} on {name}")
    };
    let err = transcode_error("InvalidByteSequenceError", &msg, src, dst);
    ivar_set_raw(err, intern("@incomplete_input"), bool_v(incomplete));
    ivar_set_raw(err, intern("@error_bytes"), str_from_vec(bytes.to_vec(), ENC_BINARY));
    if !again.is_empty() {
        ivar_set_raw(err, intern("@readagain_bytes"), str_from_vec(again.to_vec(), ENC_BINARY));
    }
    raise_value(th, err)
}
fn invalid_unit(th: &mut Thread, src: u64, dst: u64, bad: &[u8], rest: &[u8]) -> Exc {
    // A lead byte (or high surrogate) followed by an invalid continuation
    // leaves that continuation for the next read. With no continuation the
    // converter reports incomplete input instead.
    let n = match mb_kind(src) {
        MbKind::Utf8 if matches!(bad[0], 0xc2..=0xf4) => 1,
        MbKind::Cesu8 if matches!(bad[0], 0xc2..=0xef) => 1,
        MbKind::Utf16Le | MbKind::Utf16Be if bad.len() != 2 => 2,
        MbKind::Utf16Le if matches!(bad[1], 0xd8..=0xdb) => 2,
        MbKind::Utf16Be if matches!(bad[0], 0xd8..=0xdb) => 1,
        MbKind::Utf32Le | MbKind::Utf32Be if bad.len() < 4 => 4,
        MbKind::EucJp if (bad.len() == 1 && matches!(bad[0], 0x8e | 0xa1..=0xfe)) || (bad.len() < 3 && bad[0] == 0x8f) => 1,
        MbKind::Sjis if bad.len() == 1 && matches!(bad[0], 0x81..=0x9f | 0xe0..=0xfc) => 1,
        MbKind::EmacsMule if bad.len() < 3 && matches!(bad[0], 0x90 | 0x92) => 1,
        MbKind::Euc2 | MbKind::Gbk | MbKind::Gb18030 | MbKind::Big5 if bad.len() == 1 && matches!(bad[0], 0x81..=0xfe) => 1,
        _ => 0,
    };
    let to = if enc_info(src).name == "stateless-ISO-2022-JP" { encoding_id("EUC-JP").unwrap() }
        else if direct_converter(src, dst) { dst } else { ENC_UTF8 };
    invalid_bytes(th, src, to, bad, &rest[..rest.len().min(n)], n > 0 && rest.is_empty())
}
fn undefined_char(th: &mut Thread, msg: &str, src: u64, dst: u64, bytes: Vec<u8>) -> Exc {
    let _g = root_scope();
    let err = transcode_error("UndefinedConversionError", msg, src, dst);
    ivar_set_raw(err, intern("@error_char"), str_from_vec(bytes, src));
    raise_value(th, err)
}
/// Transcode `b` from `src` to `dst` (CRuby String#encode semantics for the supported
/// encodings): errors or replacements per the invalid:/undef:/replace:/xml:/newline options.
pub(crate) fn transcode(th: &mut Thread, b: &[u8], src: u64, dst: u64, kw: Option<Value>) -> R<Vec<u8>> {
    transcode_step(th, b, src, dst, kw, dst)
}
fn transcode_step(th: &mut Thread, b: &[u8], src: u64, dst: u64, kw: Option<Value>, requested: u64) -> R<Vec<u8>> {
    // the BOM'd dummies (CRuby's UTF-16 / UTF-32 transcoders): big-endian with a BOM out,
    // either byte order by BOM in
    let (sn, dn) = (enc_info(src).name, enc_info(dst).name);
    if src != dst && (dn == "UTF-16" || dn == "UTF-32") {
        let (be, bom): (&str, &[u8]) = if dn == "UTF-16" { ("UTF-16BE", b"\xFE\xFF") } else { ("UTF-32BE", b"\x00\x00\xFE\xFF") };
        let e = enc_index_by_name(be).unwrap_or(dst);
        let bytes = transcode(th, b, src, e, kw)?;
        if bytes.is_empty() { return Ok(bytes); }
        let mut out = Vec::with_capacity(bom.len() + bytes.len());
        out.extend_from_slice(bom);
        out.extend_from_slice(&bytes);
        return Ok(out);
    }
    if src != dst && (sn == "UTF-16" || sn == "UTF-32") {
        let (name, rest) = match (sn, b) {
            ("UTF-16", [0xFE, 0xFF, r @ ..]) => ("UTF-16BE", r),
            ("UTF-16", [0xFF, 0xFE, r @ ..]) => ("UTF-16LE", r),
            ("UTF-32", [0, 0, 0xFE, 0xFF, r @ ..]) => ("UTF-32BE", r),
            ("UTF-32", [0xFF, 0xFE, 0, 0, r @ ..]) => ("UTF-32LE", r),
            _ if b.is_empty() => return Ok(vec![]),
            _ => {
                let n = if sn == "UTF-16" { 2 } else { 4 };
                return Err(invalid_bytes(th, src, ENC_UTF8, &b[..n.min(b.len())], &[], b.len() < n));
            }
        };
        let e = enc_index_by_name(name).unwrap_or(src);
        return transcode(th, rest, e, dst, kw);
    }
    // ISO-2022-JP uses only the JIS X 0208 portion of EUC-JP. Keep
    // shift state local to this request, even if a fallback runs Ruby.
    if src != dst && (sn == "ISO-2022-JP" || dn == "ISO-2022-JP") {
        let plain = encoding_id("stateless-ISO-2022-JP").unwrap();
        if sn == "ISO-2022-JP" {
            let invalid = kw_get(th, kw, "invalid")? == Some(intern("replace"));
            let mut data = Vec::with_capacity(b.len());
            let mut jis = false;
            let mut rest = b;
            while let Some(&c) = rest.first() {
                let mut invalid_len = 0;
                let mut more = false;
                if c == 0x1b {
                    match rest {
                        [_, b'$', b'B'|b'@', ..] => jis = true,
                        [_, b'(', b'B'|b'J', ..] => jis = false,
                        [_, b'$'|b'(', ..] => { invalid_len = 2; more = true; }
                        _ => { invalid_len = 1; more = true; }
                    }
                    if invalid_len == 0 { rest = &rest[3..]; continue; }
                } else if jis && (0x21..=0x7e).contains(&c) {
                    if let Some(&d @ 0x21..=0x7e) = rest.get(1) {
                        data.extend_from_slice(&[0x92, c | 0x80, d | 0x80]);
                        rest = &rest[2..];
                        continue;
                    }
                    invalid_len = 1;
                    more = true;
                } else if !jis && c.is_ascii() && !matches!(c, 0x0e | 0x0f) {
                    data.push(c);
                    rest = &rest[1..];
                    continue;
                } else {
                    invalid_len = 1;
                }
                if !invalid {
                    let again = if more && rest.len() > invalid_len { &rest[invalid_len..invalid_len + 1] } else { &[] };
                    return Err(invalid_bytes(th, src, plain, &rest[..invalid_len], again, more && again.is_empty()));
                }
                // An invalid stateless byte lets the next stage apply the
                // requested replacement in the final destination encoding.
                data.push(0xff);
                rest = &rest[invalid_len..];
            }
            return transcode(th, &data, plain, dst, kw);
        }
        let data = transcode_step(th, b, src, plain, kw, dst)?;
        let mut out = Vec::with_capacity(data.len());
        let mut jis = false;
        let mut rest = data.as_slice();
        while let Some(&c) = rest.first() {
            let pair = matches!(rest, [0x90|0x92, 0xa1..=0xfe, 0xa1..=0xfe, ..]);
            if !pair && !c.is_ascii() {
                let n = rest.iter().skip(1).take(2).take_while(|&&b| (0xa1..=0xfe).contains(&b)).count() + 1;
                return Err(invalid_unit(th, plain, dst, &rest[..n], &rest[n..]));
            }
            if pair != jis {
                out.extend_from_slice(if pair { b"\x1b$B" } else { b"\x1b(B" });
                jis = pair;
            }
            if pair {
                out.extend_from_slice(&[rest[1] & 0x7f, rest[2] & 0x7f]);
                rest = &rest[3..];
            } else {
                out.push(c);
                rest = &rest[1..];
            }
        }
        if jis { out.extend_from_slice(b"\x1b(B"); }
        return Ok(out);
    }
    let opt =|th: &mut Thread, k: &str| -> R<Value> { Ok(kw_get(th, kw, k)?.unwrap_or(Value::NIL)) };
    let inv_rep = opt(th, "invalid")? == intern("replace");
    let undef_rep = opt(th, "undef")? == intern("replace");
    let xml = opt(th, "xml")?;
    let fallback = opt(th, "fallback")?;
    let univ = opt(th, "universal_newline")?.truthy();
    let crlf = opt(th, "crlf_newline")?.truthy();
    let cr = opt(th, "cr_newline")?.truthy();
    let lf = opt(th, "lf_newline")?.truthy();
    let repl_v = opt(th, "replace")?;
    let unicode_dst = dn.starts_with("UTF-") || dn == "CESU-8";
    let repl: Vec<u8> = if !repl_v.is_nil() {
        let r = expect_str(th, repl_v)?;
        let rb = bytes(r).clone();
        transcode(th, &rb, str_enc(r), dst, None)?
    } else {
        let mut o = vec![];
        encode_cp(if unicode_dst { 0xFFFD } else { b'?' as u32 }, dst, &mut o);
        o
    };
    let sname = enc_info(src).name;
    let dname = enc_info(dst).name;
    let no_conv = src == dst;
    let units = if no_conv && xml.is_nil() && !univ && !crlf && !cr && !lf {
        // same encoding: CRuby only scrubs when invalid: :replace is given
        if !inv_rep {
            return Ok(b.to_vec());
        }
        match decode_units(b, src) {
            Some(u) => u,
            None => {
                // compat11: no decoder (Emacs-Mule, ...): the legacy multibyte families
                // replace each invalid byte structurally
                let mk = mb_kind(src);
                if matches!(mk, MbKind::Sjis | MbKind::EucJp | MbKind::Euc2 | MbKind::EmacsMule) && !enc_valid(b, src) {
                    let mut out = Vec::with_capacity(b.len());
                    let rp: Vec<u8> = if repl.is_empty() && repl_v.is_nil() { b"?".to_vec() } else { repl.clone() };
                    let mut i = 0;
                    while i < b.len() {
                        let n = kind_char_len(mk, b, i);
                        if n == 1 && b[i] >= 0x80 && !(mk == MbKind::Sjis && (0xa1..=0xdf).contains(&b[i])) {
                            out.extend_from_slice(&rp);
                        } else {
                            out.extend_from_slice(&b[i..i + n]);
                        }
                        i += n;
                    }
                    return Ok(out);
                }
                return Ok(b.to_vec());
            }
        }
    } else {
        match decode_units(b, src) {
            Some(u) if has_encoder(dst) => u,
            _ => {
                if src == dst {
                    return Ok(b.to_vec());
                }
                // CRuby str_transcode0: a 7-bit string between ASCII-compatible encodings
                // needs no converter
                let (si, di) = (enc_info(src), enc_info(dst));
                if b.is_ascii() && si.ascii && di.ascii && !si.dummy && !di.dummy {
                    return Ok(b.to_vec());
                }
                return Err(th.raise(enc_err_class("ConverterNotFoundError"), format!("code converter not found ({} to {})", sname, dname)));
            }
        }
    };
    let mut out = Vec::with_capacity(b.len());
    if xml == intern("attr") {
        encode_cp(b'"' as u32, dst, &mut out);
    }
    let mut prev_cr = false;
    for u in &units {
        let cp = match u {
            Unit::Bad(range) => {
                let bad = &b[range.clone()];
                if src == ENC_BINARY || (src != ENC_ASCII && mb_kind(src) == MbKind::Single && !enc_info(src).dummy) {
                    if src == dst {
                        out.extend_from_slice(bad);
                    } else if undef_rep {
                        out.extend_from_slice(&repl);
                    } else {
                        let dumped = str_inspect_bytes(bad, ENC_BINARY);
                        let sname = transcoder_name(src);
                        let dname = transcoder_name(dst);
                        let msg = if dst == ENC_UTF8 {
                            format!("{dumped} from {sname} to UTF-8")
                        } else {
                            format!("{dumped} to UTF-8 in conversion from {sname} to UTF-8 to {dname}")
                        };
                        return Err(undefined_char(th, &msg, src, ENC_UTF8, bad.to_vec()));
                    }
                    continue;
                }
                if inv_rep {
                    out.extend_from_slice(&repl);
                    continue;
                }
                return Err(invalid_unit(th, src, dst, bad, &b[range.end..]));
            }
            Unit::Cp(c) => *c,
        };
        // newline conversion
        if univ {
            if cp == b'\r' as u32 {
                prev_cr = true;
                encode_cp(b'\n' as u32, dst, &mut out);
                continue;
            }
            if cp == b'\n' as u32 && prev_cr {
                prev_cr = false;
                continue;
            }
            prev_cr = false;
        }
        if cp == b'\n' as u32 && (crlf || cr) {
            if crlf {
                encode_cp(b'\r' as u32, dst, &mut out);
                encode_cp(b'\n' as u32, dst, &mut out);
            } else {
                encode_cp(b'\r' as u32, dst, &mut out);
            }
            continue;
        }
        if !xml.is_nil() {
            let attr = xml == intern("attr");
            let rep = match cp {
                0x26 => Some("&amp;"),
                0x3c => Some("&lt;"),
                0x3e => Some("&gt;"),
                0x22 if attr => Some("&quot;"),
                _ => None,
            };
            if let Some(r) = rep {
                for ch in r.bytes() {
                    encode_cp(ch as u32, dst, &mut out);
                }
                continue;
            }
        }
        let mut tmp = vec![];
        if encode_cp(cp, dst, &mut tmp) == Some(true) {
            out.extend_from_slice(&tmp);
            continue;
        }
        // undefined in the destination: undef: :replace wins over fallback: (CRuby)
        if !fallback.is_nil() && !undef_rep {
            let mut sb = vec![];
            encode_cp(cp, src, &mut sb);
            let key = str_from_vec(sb, src);
            // CRuby transcode_loop: Hash#[] (default / default_proc apply), Proc/Method#call,
            // else #[] when the object has it
            let r = if is_proc(fallback) || is_kind(fallback, Kind::Method) && !is_hash(fallback) {
                call(th, fallback, intern("call"), &[key])?
            } else if is_hash(fallback) || respond_to(fallback, intern("[]"), true) {
                call(th, fallback, intern("[]"), &[key])?
            } else {
                Value::NIL
            };
            if !r.is_nil() {
                let r = expect_str(th, r)?;
                let rb = bytes(r).clone();
                let t = match transcode(th, &rb, str_enc(r), dst, None) {
                    Ok(t) => t,
                    Err(_) => {
                        th.head.pending = Value::NIL;
                        return Err(th.arg_error("too big fallback string"));
                    }
                };
                out.extend_from_slice(&t);
                continue;
            }
        }
        if !xml.is_nil() {
            out.extend(format!("&#x{:X};", cp).bytes());
            continue;
        }
        if undef_rep {
            out.extend_from_slice(&repl);
            continue;
        }
        let from = if direct_converter(src, dst) { src } else { ENC_UTF8 };
        let mut failed = vec![];
        encode_cp(cp, from, &mut failed);
        let what = if from == ENC_UTF8 { format!("U+{cp:04X}") } else { str_inspect_bytes(&failed, ENC_BINARY) };
        let sname = transcoder_name(src);
        let dname = transcoder_name(dst);
        let mut to = dst;
        let msg = if dn == "stateless-ISO-2022-JP" {
            let euc = encoding_id("EUC-JP").unwrap();
            let mut encoded = vec![];
            let mut route = sname.to_string();
            if src != euc {
                if !direct_converter(src, euc) { route.push_str(" to UTF-8"); }
                route.push_str(" to EUC-JP");
            }
            route.push_str(" to stateless-ISO-2022-JP");
            if dst != requested { route.push_str(" to ISO-2022-JP"); }
            if encode_cp(cp, euc, &mut encoded) == Some(true) {
                let what = str_inspect_bytes(&encoded, ENC_BINARY);
                let msg = if src == euc && requested == dst {
                    format!("{what} from EUC-JP to {dname}")
                } else {
                    format!("{what} to {dname} in conversion from {route}")
                };
                return Err(undefined_char(th, &msg, euc, dst, encoded));
            }
            to = euc;
            format!("{what} to EUC-JP in conversion from {route}")
        } else if dn == "IBM037" {
            to = encoding_id("ISO-8859-1").unwrap();
            let via = if src == ENC_UTF8 { "" } else { " to UTF-8" };
            format!("{what} to ISO-8859-1 in conversion from {sname}{via} to ISO-8859-1 to {dname}")
        } else if src == from {
            format!("{what} from {sname} to {dname}")
        } else {
            format!("{what} to {dname} in conversion from {sname} to UTF-8 to {dname}")
        };
        return Err(undefined_char(th, &msg, from, to, failed));
    }
    if xml == intern("attr") {
        encode_cp(b'"' as u32, dst, &mut out);
    }
    Ok(out)
}
fn encode_args(th: &mut Thread, s: Value, a: &[Value]) -> R<(u64, u64, Option<Value>)> {
    let (a, kw) = kwargs(th, a);
    if a.len() > 2 {
        return Err(raise_argc(th, a.len(), 0, 2));
    }
    if let Some(x) = kw_get(th, kw, "xml")? {
        if x != intern("text") && x != intern("attr") {
            let i = inspect_str(th, x)?;
            return Err(th.arg_error(format!("unexpected value for xml option: {}", i)));
        }
    }
    // an unknown target name: no converter (CRuby raises ConverterNotFoundError)
    if let Some(&e) = a.first() {
        if is_string(e) && enc_index_by_name(&str_lossy(e)).is_none() {
            let from = match a.get(1) {
                Some(&f) if is_string(f) => str_lossy(f),
                _ => enc_info(str_enc(s)).name.to_string(),
            };
            return Err(th.raise(enc_err_class("ConverterNotFoundError"), format!("code converter not found ({} to {})", from, str_lossy(e))));
        }
    }
    let dst = match a.first() {
        Some(&e) => enc_from_value(th, e)?,
        // no target: Encoding.default_internal when set
        None => match DEF_INT.load(std::sync::atomic::Ordering::Relaxed) {
            u64::MAX => str_enc(s),
            e => e,
        },
    };
    let src = match a.get(1) {
        Some(&e) => enc_from_value(th, e)?,
        None => str_enc(s),
    };
    Ok((dst, src, kw))
}
/// Encoding.default_internal (u64::MAX = nil).
pub static DEF_INT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);
/// Encoding.default_external.
pub static DEF_EXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(ENC_UTF8);
// Record the codeset at startup, before Ruby code can mutate ENV. Use an
// isolated locale so this lookup does not change libc's process-wide locale.
fn locale_charmap() -> &'static str {
    static MAP: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    MAP.get_or_init(|| {
        #[cfg(target_os = "linux")]
        unsafe {
            let locale = libc::newlocale(libc::LC_CTYPE_MASK, c"".as_ptr(), std::ptr::null_mut());
            if !locale.is_null() {
                let ptr = libc::nl_langinfo_l(libc::CODESET, locale);
                let name = if ptr.is_null() { String::new() } else { std::ffi::CStr::from_ptr(ptr).to_string_lossy().into_owned() };
                libc::freelocale(locale);
                if !name.is_empty() { return name; }
            }
            return "ANSI_X3.4-1968".to_string();
        }
        #[cfg(not(target_os = "linux"))]
        "UTF-8".to_string()
    })
}
pub(crate) fn locale_encoding() -> u64 {
    encoding_id(locale_charmap()).unwrap_or(ENC_BINARY)
}
const SPECIAL_ALIASES: [&str; 4] = ["locale", "external", "filesystem", "internal"];
fn encoding_name(name: &str) -> Value {
    fstring(name.as_bytes(), ENC_ASCII)
}
fn s_encode(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let (dst, src, kw) = encode_args(th, s, a)?;
    let b = bytes(s).clone();
    let out = if a.is_empty() && src == dst { b } else { transcode(th, &b, src, dst, kw)? };
    Ok(new_like_enc(s, out, dst))
}
fn new_like_enc(s: Value, b: Vec<u8>, enc: u64) -> Value {
    let n = new_like(s, b);
    set_kbits(n, enc);
    n
}
fn s_encode_bang(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    modify(th, s)?;
    let (dst, src, kw) = encode_args(th, s, a)?;
    let b = bytes(s).clone();
    let out = transcode(th, &b, src, dst, kw)?;
    str_replace_bytes(s, &out);
    set_kbits(s, dst);
    Ok(s)
}
fn scrub_bytes(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R<Option<Vec<u8>>> {
    let enc = str_enc(s);
    let ascii = enc == ENC_ASCII;
    // compat11: the legacy multibyte families (Shift_JIS, EUC, Emacs-Mule) per character too
    let mk = mb_kind(enc);
    let legacy = matches!(mk, MbKind::Sjis | MbKind::EucJp | MbKind::Euc2 | MbKind::EmacsMule | MbKind::Gbk | MbKind::Big5 | MbKind::Gb18030);
    if legacy || wide_unicode(enc) || mk == MbKind::Cesu8 {
        if enc_valid(bytes(s), enc) {
            return Ok(None);
        }
    } else if !(utf8(s) || ascii) || bytes(s).is_ascii() || (!ascii && std::str::from_utf8(bytes(s)).is_ok()) {
        return Ok(None);
    }
    let repl: Option<Vec<u8>> = match a.first() {
        Some(&v) if !v.is_nil() => {
            let r = expect_str(th, v)?;
            if !enc_valid(bytes(r), str_enc(r)) {
                let i = inspect_str(th, r)?;
                return Err(th.arg_error(format!("replacement must be valid byte sequence '{}'", i.trim_matches('"'))));
            }
            enc_check(th, s, r)?;
            Some(bytes(r).clone())
        }
        _ => None,
    };
    if wide_unicode(enc) || mk == MbKind::Cesu8 {
        let mut out = Vec::with_capacity(bytes(s).len());
        let src = bytes(s).clone();
        for unit in decode_units(&src, enc).unwrap_or_default() {
            match unit {
                Unit::Cp(cp) => { encode_cp(cp, enc, &mut out); }
                Unit::Bad(bad) => {
                    if let Some(repl) = &repl {
                        out.extend_from_slice(repl);
                    } else if b.truthy() {
                        let result = yield1(th, b, str_from_vec(src[bad].to_vec(), ENC_BINARY))?;
                        let result = expect_str(th, result)?;
                        enc_check(th, s, result)?;
                        out.extend_from_slice(bytes(result));
                    } else {
                        encode_cp(0xfffd, enc, &mut out);
                    }
                }
            }
        }
        return Ok(Some(out));
    }
    if legacy {
        let src = bytes(s).clone();
        let mut out = Vec::new();
        let mut i = 0;
        while i < src.len() {
            let n = kind_char_len(mk, &src, i);
            let c = src[i];
            if !(n == 1 && c >= 0x80 && !(mk == MbKind::Sjis && (0xa1..=0xdf).contains(&c))) {
                out.extend_from_slice(&src[i..i + n]);
            } else if b.truthy() && repl.is_none() {
                let r = yield1(th, b, str_from_vec(vec![c], ENC_BINARY))?;
                let r = expect_str(th, r)?;
                out.extend_from_slice(bytes(r));
            } else {
                out.extend_from_slice(repl.as_deref().unwrap_or(b"?"));
            }
            i += n;
        }
        return Ok(Some(out));
    }
    if ascii {
        // US-ASCII: every byte >= 0x80 is one invalid sequence, default "?"
        let mut out = Vec::new();
        for &c in bytes(s).clone().iter() {
            if c < 0x80 {
                out.push(c);
            } else if b.truthy() && repl.is_none() {
                let r = yield1(th, b, str_from_vec(vec![c], ENC_BINARY))?;
                let r = expect_str(th, r)?;
                out.extend_from_slice(bytes(r));
            } else {
                out.extend_from_slice(repl.as_deref().unwrap_or(b"?"));
            }
        }
        return Ok(Some(out));
    }
    let src = bytes(s).clone();
    let mut out = Vec::with_capacity(src.len());
    for chunk in src.utf8_chunks() {
        out.extend_from_slice(chunk.valid().as_bytes());
        let bad = chunk.invalid();
        if !bad.is_empty() {
            if b.truthy() && repl.is_none() {
                let r = yield1(th, b, str_from_vec(bad.to_vec(), ENC_BINARY))?;
                let r = expect_str(th, r)?;
                out.extend_from_slice(bytes(r));
            } else {
                out.extend_from_slice(repl.as_deref().unwrap_or("\u{FFFD}".as_bytes()));
            }
        }
    }
    Ok(Some(out))
}
fn s_scrub(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    Ok(match scrub_bytes(th, s, a, b)? {
        Some(v) => new_like(s, v),
        None => new_like(s, bytes(s).clone()),
    })
}
fn s_scrub_b(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    // a frozen String that is already valid is left alone (CRuby str_scrub_bang)
    if !is_frozen(s) {
        modify(th, s)?;
    }
    if let Some(v) = scrub_bytes(th, s, a, b)? {
        modify(th, s)?;
        str_replace_bytes(s, &v);
    }
    Ok(s)
}
/// rb_range_beg_len(err=2) over `n` bytes: RangeError when the begin is outside.
fn bs_range(th: &mut Thread, rng: Value, n: i64) -> R<(i64, i64)> {
    let r = rrange(rng);
    let b0 = if r.beg.is_nil() { 0 } else { expect_int(th, r.beg)? };
    let e0 = if r.end.is_nil() { n } else { expect_int(th, r.end)? };
    let excl = r.excl && !r.end.is_nil();
    let beg = if b0 < 0 { b0 + n } else { b0 };
    if beg < 0 || beg > n {
        let ins = inspect_str(th, rng)?;
        return Err(th.range_error(format!("{} out of range", ins)));
    }
    let mut end = if e0 < 0 { e0 + n } else { e0 };
    if !excl && !r.end.is_nil() {
        end += 1;
    }
    let len = (end - beg).max(0).min(n - beg);
    Ok((beg, len))
}
/// (index, length) checks of bytesplice (str_check_beg_len without the boundary part).
fn bs_index(th: &mut Thread, st: i64, len: i64, n: i64) -> R<(i64, i64)> {
    let beg = if st < 0 { st + n } else { st };
    if beg < 0 || beg > n {
        return Err(th.index_error(format!("index {} out of string", st)));
    }
    if len < 0 {
        return Err(th.index_error(format!("negative length {}", len)));
    }
    Ok((beg, len.min(n - beg)))
}
fn bs_boundary(th: &mut Thread, s: Value, beg: i64, len: i64) -> R<()> {
    if str_enc(s) == ENC_UTF8 {
        let b = bytes(s);
        for off in [beg, beg + len] {
            let o = off as usize;
            if o < b.len() && (b[o] & 0xC0) == 0x80 {
                return Err(th.index_error(format!("offset {} does not land on character boundary", off)));
            }
        }
    }
    Ok(())
}
fn s_bytesplice(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = bytes(s).len() as i64;
    let (beg, len, rep, rb, rl) = match a.len() {
        2 => {
            if !is_range(a[0]) {
                return Err(th.type_error(format!("wrong argument type {} (expected Range)", class_name(obj_class(a[0])))));
            }
            let (b0, l0) = bs_range(th, a[0], n)?;
            let rep = expect_str(th, a[1])?;
            let rn = bytes(rep).len() as i64;
            (b0, l0, rep, 0, rn)
        }
        3 if is_range(a[0]) => {
            let (b0, l0) = bs_range(th, a[0], n)?;
            let rep = expect_str(th, a[1])?;
            if !is_range(a[2]) {
                return Err(th.type_error(format!("wrong argument type {} (expected Range)", class_name(obj_class(a[2])))));
            }
            let rn = bytes(rep).len() as i64;
            let (sb, sl) = bs_range(th, a[2], rn)?;
            (b0, l0, rep, sb, sl)
        }
        3 | 5 => {
            let (st, ln) = (expect_int(th, a[0])?, expect_int(th, a[1])?);
            let (b0, l0) = bs_index(th, st, ln, n)?;
            let rep = expect_str(th, a[2])?;
            let rn = bytes(rep).len() as i64;
            let (sb, sl) = if a.len() == 5 {
                let (x, y) = (expect_int(th, a[3])?, expect_int(th, a[4])?);
                bs_index(th, x, y, rn)?
            } else {
                (0, rn)
            };
            (b0, l0, rep, sb, sl)
        }
        k => return Err(th.arg_error(format!("wrong number of arguments (given {}, expected 2, 3, or 5)", k))),
    };
    bs_boundary(th, s, beg, len)?;
    bs_boundary(th, rep, rb, rl)?;
    let Some(enc) = str_compat(s, rep) else { return Err(compat_error(th, str_enc(s), str_enc(rep))) };
    modify(th, s)?;
    let piece = bytes(rep)[rb as usize..(rb + rl) as usize].to_vec();
    bytes(s).splice(beg as usize..(beg + len) as usize, piece);
    if str_enc(s) != enc {
        set_kbits(s, enc);
    }
    Ok(s)
}

pub fn init() {
    DEF_EXT.store(locale_encoding(), std::sync::atomic::Ordering::Relaxed);
    let _ = STR_CONCAT_IMPL.set(interp_concat);
    let _ = STR_TO_SYM_IMPL.set(str_to_sym);
    let _ = ENCODING_INDEX.set(enc_index_by_name);
    let c = &vm().c;
    let st = c.string;
    include_module(main_thread(), st, c.comparable).ok();
    cdata(st).alloc = Some(s_alloc);
    def_s(st, "new", -1, s_new_s);
    def_private(st, "initialize", -1, s_init);
    def_private(st, "initialize_copy", 1, s_replace);
    def_s(st, "try_convert", 1, |th, _, a, _| {
        if is_string(a[0]) {
            return Ok(a[0]);
        }
        match call_opt(th, a[0], sym::TO_STR, &[])? {
            Some(r) if !r.is_nil() && !is_string(r) => {
                let (c, rc) = (class_name(obj_class(a[0])), class_name(obj_class(r)));
                Err(th.type_error(format!("can't convert {c} to String ({c}#to_str gives {rc})")))
            }
            r => Ok(r.unwrap_or(Value::NIL)),
        }
    });
    for (n, ar, f) in [
        ("to_s", 0, s_to_s as RFn),
        ("to_str", 0, s_to_s),
        ("inspect", 0, s_inspect),
        ("dump", 0, s_dump),
        ("undump", 0, s_undump),
        ("==", 1, s_eq),
        ("===", 1, s_eq),
        ("eql?", 1, s_eql),
        ("hash", 0, s_hash),
        ("<=>", 1, s_cmp),
        ("+", 1, s_plus),
        ("*", 1, s_mul),
        ("%", 1, s_mod),
        ("<<", 1, s_concat),
        ("concat", -1, s_concat),
        ("append_as_bytes", -1, s_append_as_bytes),
        ("length", 0, s_length),
        ("size", 0, s_length),
        ("bytesize", 0, s_bytesize),
        ("empty?", 0, s_empty),
        ("[]", -1, s_aref),
        ("slice", -1, s_aref),
        ("[]=", -1, s_aset),
        ("slice!", -1, s_slice_bang),
        ("byteslice", -1, s_byteslice),
        ("crypt", 1, s_crypt),
        ("byteindex", -1, s_byteindex),
        ("byterindex", -1, s_byterindex),
        ("getbyte", 1, s_getbyte),
        ("setbyte", 2, s_setbyte),
        ("index", -1, s_index),
        ("rindex", -1, s_rindex),
        ("include?", 1, s_include),
        ("start_with?", -1, s_start_with),
        ("end_with?", -1, s_end_with),
        ("=~", 1, s_match_op),
        ("match", -1, s_match),
        ("match?", -1, s_match_p),
        ("scan", 1, s_scan),
        ("sub", -1, s_sub),
        ("gsub", -1, s_gsub),
        ("sub!", -1, s_sub_bang),
        ("gsub!", -1, s_gsub_bang),
        ("split", -1, s_split),
        ("lines", -1, s_lines),
        ("each_line", -1, s_each_line),
        ("chars", 0, s_chars),
        ("grapheme_clusters", 0, |th, s, a, b| { let g = s_graphemes(th, s, a, Value::NIL)?; if b.is_nil() { return Ok(g); } for x in ary_ref(g).clone() { yield1(th, b, x)?; } Ok(s) }),
        ("each_grapheme_cluster", 0, |th, s, a, b| { need_block!(th, b, s, "each_grapheme_cluster", a); let g = s_graphemes(th, s, a, Value::NIL)?; for x in ary_ref(g).clone() { yield1(th, b, x)?; } Ok(s) }),
        ("each_char", 0, s_each_char),
        ("bytes", 0, s_bytes),
        ("each_byte", 0, s_each_byte),
        ("codepoints", 0, s_codepoints),
        ("each_codepoint", 0, s_each_codepoint),
        ("upcase", -1, s_upcase),
        ("upcase!", -1, s_upcase_b),
        ("downcase", -1, s_downcase),
        ("downcase!", -1, s_downcase_b),
        ("capitalize", -1, s_capitalize),
        ("capitalize!", -1, s_capitalize_b),
        ("swapcase", -1, s_swapcase),
        ("swapcase!", -1, s_swapcase_b),
        ("strip", -1, s_strip),
        ("strip!", -1, s_strip_b),
        ("lstrip", -1, s_lstrip),
        ("lstrip!", -1, s_lstrip_b),
        ("rstrip", -1, s_rstrip),
        ("rstrip!", -1, s_rstrip_b),
        ("chomp", -1, s_chomp),
        ("chomp!", -1, s_chomp_b),
        ("chop", 0, s_chop),
        ("chop!", 0, s_chop_b),
        ("reverse", 0, s_reverse),
        // (always self, also when nothing changes)
        ("reverse!", 0, |th, s, a, b| { s_reverse_b(th, s, a, b)?; Ok(s) }),
        ("squeeze", -1, s_squeeze),
        ("squeeze!", -1, s_squeeze_b),
        ("delete", -1, s_delete),
        ("delete!", -1, s_delete_b),
        ("tr", 2, s_tr),
        ("tr!", 2, s_tr_b),
        ("tr_s", 2, s_tr_s),
        ("tr_s!", 2, s_tr_s_b),
        ("succ", 0, s_succ),
        ("succ!", 0, s_succ_b),
        ("next", 0, s_succ),
        ("next!", 0, s_succ_b),
        ("delete_prefix", 1, s_delete_prefix),
        ("delete_prefix!", 1, s_delete_prefix_b),
        ("delete_suffix", 1, s_delete_suffix),
        ("delete_suffix!", 1, s_delete_suffix_b),
        ("count", -1, s_count),
        ("center", -1, |th, s, a, _| pad(th, s, a, 'c')),
        ("ljust", -1, |th, s, a, _| pad(th, s, a, 'l')),
        ("rjust", -1, |th, s, a, _| pad(th, s, a, 'r')),
        ("to_i", -1, s_to_i),
        ("to_f", 0, |th, s, _, _| { let ei = enc_info(str_enc(s)); if !ei.ascii { return Err(th.raise(compat_error_class(), format!("ASCII incompatible encoding: {}", ei.name))); } Ok(float_new(str_to_f(bytes(s)))) }),
        ("to_sym", 0, |th, s, _, _| str_to_sym(th, s)),
        ("to_r", 0, |th, s, _, _| {
            // lenient: the longest prefix that reads as a rational ("0.6.4" -> 3/5), else 0
            let p = rational_prefix(&rstr(s).s.clone());
            let k = vm().c.kernel;
            if p.is_empty() {
                return crate::numeric::rational_new(th, Value::fixnum(0), Value::fixnum(1));
            }
            call(th, k, intern("Rational"), &[str_from(p)])
        }),
        ("to_c", 0, |th, s, _, _| crate::complex::str_to_c(th, s)),
        ("upto", -1, s_upto),
        ("partition", 1, |th, s, a, b| s_partition(th, s, a, b, false)),
        ("rpartition", 1, |th, s, a, b| s_partition(th, s, a, b, true)),
        ("insert", 2, s_insert),
        ("casecmp", 1, s_casecmp),
        ("casecmp?", 1, s_casecmp_p),
        ("ord", 0, s_ord),
        ("sum", -1, s_sum),
        ("hex", 0, s_hex),
        ("oct", 0, s_oct),
        ("replace", 1, s_replace),
        ("prepend", -1, s_prepend),
        ("-@", 0, s_unary_minus),
        ("dedup", 0, s_unary_minus),
        ("+@", 0, s_unary_plus),
        ("clear", 0, s_clear),
        ("chr", 0, |_, s, _, _| Ok(substr(s, 0, 1).unwrap_or_else(|| str_from("")))),
        ("encoding", 0, s_encoding),
        ("force_encoding", 1, s_force_encoding),
        ("valid_encoding?", 0, s_valid_encoding),
        // (never for an ASCII-incompatible encoding such as UTF-16/32, even when empty)
        ("ascii_only?", 0, |_, s, _, _| Ok(bool_v(enc_info(str_enc(s)).ascii && bytes(s).is_ascii()))),
        ("b", 0, |_, s, _, _| Ok(str_from_vec(bytes(s).clone(), ENC_BINARY))),
        ("encode", -1, s_encode),
        ("encode!", -1, s_encode_bang),
        ("unicode_normalize", -1, |th, s, a, _| unicode_norm(th, s, a, "normalize")),
        ("unicode_normalized?", -1, |th, s, a, _| unicode_norm(th, s, a, "normalized?")),
        ("unicode_normalize!", -1, |th, s, a, _| {
            modify(th, s)?;
            let r = unicode_norm(th, s, a, "normalize")?;
            let b = bytes(expect_str(th, r)?).clone();
            str_replace_bytes(s, &b);
            Ok(s)
        }),
        ("scrub", -1, s_scrub),
        ("scrub!", -1, s_scrub_b),
        ("bytesplice", -1, s_bytesplice),
        ("unpack", -1, crate::pack::unpack),
        ("unpack1", -1, s_unpack1),
        ("freeze", 0, |_, s, _, _| Ok(freeze(s))),
        ("itself_string_dummy", 0, s_each_with_index_dummy),
    ] {
        def(st, n, ar, f);
    }
    def_alias(st, "intern", "to_sym");
    // Encoding objects
    let ec = c.encoding;
    undef_method(singleton_class_of(ec).unwrap(), sym::NEW);
    for (i, info) in ENCODINGS.iter().enumerate() {
        let o = new_object(ec);
        ivar_set_raw(o, intern("@name"), encoding_name(info.name));
        ivar_set_raw(o, intern("@index"), Value::fixnum(i as i64));
        freeze(o);
        let mut names = enc_const_names(info.name);
        for a in info.aliases {
            names.extend(enc_const_names(a));
        }
        for n in names {
            if const_get_own(ec, intern(&n)).is_none() {
                const_set(ec, intern(&n), o);
            }
        }
    }
    define_class_under(ec, "CompatibilityError", c.encoding_error);
    let undefined = define_class_under(ec, "UndefinedConversionError", c.encoding_error);
    let invalid = define_class_under(ec, "InvalidByteSequenceError", c.encoding_error);
    for err in [undefined, invalid] {
        def(err, "source_encoding_name", 0, |_, s, _, _| Ok(ivar_get(s, intern("@source_encoding_name"))));
        def(err, "destination_encoding_name", 0, |_, s, _, _| Ok(ivar_get(s, intern("@destination_encoding_name"))));
        def(err, "source_encoding", 0, |_, s, _, _| Ok(error_encoding(s, "@source_encoding_name")));
        def(err, "destination_encoding", 0, |_, s, _, _| Ok(error_encoding(s, "@destination_encoding_name")));
    }
    def(undefined, "error_char", 0, |_, s, _, _| Ok(ivar_get(s, intern("@error_char"))));
    def(invalid, "error_bytes", 0, |_, s, _, _| Ok(ivar_get(s, intern("@error_bytes"))));
    def(invalid, "readagain_bytes", 0, |_, s, _, _| Ok(ivar_get(s, intern("@readagain_bytes"))));
    def(invalid, "incomplete_input?", 0, |_, s, _, _| Ok(ivar_get(s, intern("@incomplete_input"))));
    define_class_under(ec, "ConverterNotFoundError", c.encoding_error);
    def_private(singleton_class_of(ec).unwrap(), "__converter_available?", 1, |th, _, a, _| {
        let id = enc_from_value(th, a[0])?;
        Ok(bool_v(matches!(enc_info(id).name, "ISO-2022-JP" | "UTF-16" | "UTF-32") || has_encoder(id)))
    });
    def(ec, "name", 0, |_, s, _, _| Ok(ivar_get(s, intern("@name"))));
    def_alias(ec, "to_s", "name");
    def(ec, "_dump", -1, |th, s, a, _| {
        check_args(th, a, 0, 1)?;
        Ok(ivar_get(s, intern("@name")))
    });
    // enc_load itself returns the payload. Marshal's compatibility loader
    // then looks up its canonical Encoding (encoding.c: enc_m_loader).
    def_s(ec, "_load", 1, |_, _, a, _| Ok(a[0]));
    def(ec, "inspect", 0, |_, s, _, _| {
        let i = ei(s);
        let name = if i.name == "ASCII-8BIT" { "BINARY (ASCII-8BIT)" } else { i.name };
        let extra = if i.dummy { " (dummy)" } else { "" };
        Ok(str_from_vec(format!("#<Encoding:{name}{extra}>").into_bytes(), ENC_ASCII))
    });
    def(ec, "ascii_compatible?", 0, |_, s, _, _| Ok(bool_v(ei(s).ascii)));
    def(ec, "dummy?", 0, |_, s, _, _| Ok(bool_v(ei(s).dummy)));
    def(ec, "names", 0, |_, s, _, _| {
        let i = ei(s);
        let dynamic = SPECIAL_ALIASES.into_iter().filter(|a| enc_index_by_name(a) == enc_obj_index(s));
        Ok(ary_collect(std::iter::once(i.name).chain(i.aliases.iter().copied()).chain(dynamic).map(encoding_name)))
    });
    def_s(ec, "list", 0, |_, _, _, _| {
        let canonical = registration_order().iter().filter_map(|&(name, id)| {
            (name == enc_info(id).name).then(|| enc_object(id))
        });
        Ok(ary_collect(canonical))
    });
    def_s(ec, "name_list", 0, |_, _, _, _| {
        let names = registration_order().iter().map(|&(name, _)| name);
        Ok(ary_collect(names.chain(SPECIAL_ALIASES).map(encoding_name)))
    });
    def_s(ec, "aliases", 0, |th, _, _, _| {
        let _g = root_scope();
        let h = root(hash_new());
        for &(name, id) in registration_order() {
            let target = enc_info(id).name;
            if name != target {
                hash_set(th, h, encoding_name(name), encoding_name(target))?;
            }
        }
        for alias in SPECIAL_ALIASES {
            if let Some(id) = enc_index_by_name(alias) {
                hash_set(th, h, encoding_name(alias), encoding_name(enc_info(id).name))?;
            }
        }
        Ok(h)
    });
    def_s(ec, "locale_charmap", 0, |_, _, _, _| Ok(str_from_vec(locale_charmap().as_bytes().to_vec(), ENC_ASCII)));
    def_s(ec, "compatible?", 2, |th, _, a, _| {
        if is_string(a[0]) && is_string(a[1]) {
            return Ok(str_compat(a[0], a[1]).map_or(Value::NIL, enc_object));
        }
        let mut object_encs = [None, None];
        for k in 0..2 {
            if is_regexp(a[k]) {
                let e = call_str(th, a[k], "encoding", &[])?;
                object_encs[k] = enc_obj_index(e);
            } else if is_kind(a[k], Kind::Io) && is_a(a[k], vm().c.io) {
                let mut e = call_str(th, a[k], "internal_encoding", &[])?;
                if e.is_nil() { e = call_str(th, a[k], "external_encoding", &[])?; }
                object_encs[k] = enc_obj_index(e);
            }
        }
        let enc_of = |k: usize| -> Option<u64> {
            let v = a[k];
            if is_string(v) { Some(str_enc(v)) }
            else if v.is_static_sym() || is_kind(v, Kind::Symbol) { Some(symbol_encoding(v)) }
            else { enc_obj_index(v).or(object_encs[k]) }
        };
        let (x, y) = match (enc_of(0), enc_of(1)) { (Some(x), Some(y)) => (x, y), _ => return Ok(Value::NIL) };
        if x == y { return Ok(enc_object(x)); }
        let (s0, s1) = (is_string(a[0]), is_string(a[1]));
        if s1 && str_bytes(a[1]).is_empty() { return Ok(enc_object(x)); }
        if !enc_info(x).ascii || !enc_info(y).ascii { return Ok(Value::NIL); }
        if !s1 && y == ENC_ASCII { return Ok(enc_object(x)); }
        if !s0 && x == ENC_ASCII { return Ok(enc_object(y)); }
        let ascii = |v: Value| is_string(v) && str_bytes(v).is_ascii();
        if !s0 { return Ok(if s1 && ascii(a[1]) { enc_object(y) } else { Value::NIL }); }
        if ascii(a[1]) { return Ok(enc_object(x)); }
        if ascii(a[0]) { return Ok(enc_object(y)); }
        Ok(Value::NIL)
    });
    // the stdlib unicode_normalize tables check it (CRuby 4.0: Unicode 17)
    const_set(ec, intern("UNICODE_VERSION"), freeze(str_from_vec(b"17.0.0".to_vec(), ENC_ASCII)));
    use std::sync::atomic::Ordering::Relaxed;
    def_s(ec, "default_external", 0, |_, _, _, _| Ok(enc_object(DEF_EXT.load(Relaxed))));
    def_s(ec, "default_internal", 0, |_, _, _, _| Ok(match DEF_INT.load(Relaxed) { u64::MAX => Value::NIL, e => enc_object(e) }));
    def_s(ec, "default_external=", 1, |th, _, a, _| {
        if a[0].is_nil() {
            return Err(th.arg_error("default external can not be nil"));
        }
        let e = enc_from_value(th, a[0])?;
        DEF_EXT.store(e, Relaxed);
        Ok(a[0])
    });
    def_s(ec, "default_internal=", 1, |th, _, a, _| {
        let e = if a[0].is_nil() { u64::MAX } else { enc_from_value(th, a[0])? };
        DEF_INT.store(e, Relaxed);
        Ok(a[0])
    });
    def_s(ec, "find", 1, |th, _, a, _| {
        if enc_obj_index(a[0]).is_some() { return Ok(a[0]); }
        let s = expect_str(th, a[0])?;
        if enc_info(str_enc(s)).ascii && str_bytes(s).eq_ignore_ascii_case(b"internal") && DEF_INT.load(Relaxed) == u64::MAX {
            return Ok(Value::NIL);
        }
        let e = enc_from_value(th, s)?;
        Ok(enc_object(e))
    });
}
