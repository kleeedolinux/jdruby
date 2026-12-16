//! Strings, encodings, symbols and IDs.
//!
//! `RSTRING_PTR` returns the String's byte buffer (inline in the object or
//! a JDGC buffer object). It stays valid while C holds the String VALUE
//! (objects reachable from the C stack never move) and until the String is
//! resized. It is always NUL-terminated (one spare byte is reserved).
use crate::jmp::{ok, raise};
use crate::*;
use jdruby_runtime::*;
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_long, c_void, CString};

// ---- encodings ---------------------------------------------------------------------
#[repr(C)]
pub struct Encoding {
    pub name: *const c_char,
    pub min_enc_len: c_int,
    pub max_enc_len: c_int,
    pub index: c_int,
    pub ascii_compat: c_int,
}
unsafe impl Sync for Encoding {}
pub const IDX_BINARY: c_int = 0;
pub const IDX_UTF8: c_int = 1;
pub const IDX_ASCII: c_int = 2;
#[no_mangle]
pub static rb_jd_encodings: [Encoding; 3] = [
    Encoding { name: c"ASCII-8BIT".as_ptr(), min_enc_len: 1, max_enc_len: 1, index: 0, ascii_compat: 1 },
    Encoding { name: c"UTF-8".as_ptr(), min_enc_len: 1, max_enc_len: 4, index: 1, ascii_compat: 1 },
    Encoding { name: c"US-ASCII".as_ptr(), min_enc_len: 1, max_enc_len: 1, index: 2, ascii_compat: 1 },
];
// C index <-> JDRuby encoding id: CRuby's 0/1/2 are ASCII-8BIT/UTF-8/US-ASCII, JDRuby's
// table (jdruby-core string.rs ENCODINGS) has UTF-8/ASCII-8BIT/US-ASCII first; every other
// encoding keeps its JDRuby id as its C index (compat3: the C API used to know only 3).
pub fn idx_of_ours(e: u64) -> c_int {
    match e {
        ENC_UTF8 => IDX_UTF8,
        ENC_BINARY => IDX_BINARY,
        ENC_ASCII => IDX_ASCII,
        n => n as c_int,
    }
}
pub fn ours_of_idx(i: c_int) -> u64 {
    match i {
        IDX_UTF8 => ENC_UTF8,
        IDX_ASCII => ENC_ASCII,
        IDX_BINARY => ENC_BINARY,
        n if n > 2 && n < 256 => n as u64,
        _ => ENC_BINARY,
    }
}
/// The Encoding object of a JDRuby encoding id (via an empty String of that encoding).
fn enc_obj_of_ours(e: u64) -> Option<Value> {
    let s = str_new_class(&[], e, vm().c.string);
    let _g = root_scope();
    root(s);
    match call(th(), s, intern("encoding"), &[]) {
        Ok(v) => Some(v),
        Err(_) => {
            th().clear_pending();
            None
        }
    }
}
static EXTRA_ENCS: std::sync::Mutex<Option<HashMap<c_int, usize>>> = std::sync::Mutex::new(None);
pub fn enc_ptr(i: c_int) -> *const Encoding {
    if (0..3).contains(&i) {
        return &rb_jd_encodings[i as usize];
    }
    if !(3..256).contains(&i) {
        return std::ptr::null();
    }
    if let Some(&p) = EXTRA_ENCS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).get(&i) {
        return p as *const Encoding;
    }
    let Some(eo) = enc_obj_of_ours(i as u64) else { return std::ptr::null() };
    let name = match call(th(), eo, intern("name"), &[]) {
        Ok(n) => str_lossy(n),
        Err(_) => {
            th().clear_pending();
            return std::ptr::null();
        }
    };
    let ascii = call(th(), eo, intern("ascii_compatible?"), &[]).map(|v| v.truthy()).unwrap_or_else(|_| {
        th().clear_pending();
        false
    });
    let u = name.to_ascii_uppercase();
    let (min, max) = if u.starts_with("UTF-16") || u.starts_with("UCS-2") {
        (2, 4)
    } else if u.starts_with("UTF-32") || u.starts_with("UCS-4") {
        (4, 4)
    } else if u.starts_with("EUC-JP") || u.starts_with("EUCJP") || u.starts_with("CP51932") || u.starts_with("EUC-JIS") {
        (1, 3)
    } else if u.contains("SJIS") || u.contains("SHIFT_JIS") || u.starts_with("WINDOWS-31J") || u.starts_with("CP932") || u.starts_with("BIG5") || u.starts_with("GBK") || u.starts_with("CP949") || u.starts_with("EUC-KR") || u.starts_with("EUC-TW") || u.starts_with("CP936") {
        (1, 2)
    } else if u.starts_with("GB18030") || u.starts_with("UTF8") || u.starts_with("UTF-8") || u.starts_with("CESU-8") {
        (1, 4)
    } else {
        (1, 1)
    };
    let cname = CString::new(name).unwrap_or_default();
    let e: &'static Encoding = Box::leak(Box::new(Encoding { name: Box::leak(cname.into_boxed_c_str()).as_ptr(), min_enc_len: min, max_enc_len: max, index: i, ascii_compat: ascii as c_int }));
    EXTRA_ENCS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(i, e as *const Encoding as usize);
    e
}
pub fn init_enc() {}

fn set_enc(s: Value, e: u64) {
    set_kbits(s, (kbits(s) & !0xff) | e);
}
fn enc_index_of(v: Value) -> c_int {
    if is_string(v) {
        idx_of_ours(str_enc(v))
    } else if v.is_static_sym() || is_symbol(v) {
        let b = sym_bytes(v);
        if b.is_ascii() { IDX_ASCII } else { IDX_UTF8 }
    } else if v.is_heap() && class_of(v) == vm().c.encoding {
        enc_index_of_encobj(v)
    } else if v.is_heap() && is_kind(v, Kind::Regexp) {
        IDX_UTF8
    } else {
        -1
    }
}
fn enc_index_of_encobj(e: Value) -> c_int {
    let n = ok(call(th(), e, intern("to_s"), &[]));
    find_index(&str_lossy(n))
}
fn find_index(name: &str) -> c_int {
    let u = name.to_ascii_uppercase();
    match u.as_str() {
        "UTF-8" | "UTF8" | "CP65001" | "UTF8-MAC" | "UTF-8-MAC" => IDX_UTF8,
        "ASCII-8BIT" | "BINARY" => IDX_BINARY,
        "US-ASCII" | "ASCII" | "ANSI_X3.4-1968" | "646" => IDX_ASCII,
        "EXTERNAL" | "LOCALE" | "FILESYSTEM" => IDX_UTF8,
        _ => {
            // any other encoding JDRuby knows: Encoding.find(name), then its id
            let Some(ec) = const_get_own(vm().c.object, intern("Encoding")) else { return -1 };
            let t = th();
            let r = (|| -> R<c_int> {
                let e = call(t, ec, intern("find"), &[str_from(name)])?;
                let s = str_new_class(&[], ENC_BINARY, vm().c.string);
                let _g = root_scope();
                root(s);
                let s = call(t, s, intern("force_encoding"), &[e])?;
                Ok(idx_of_ours(str_enc(s)))
            })();
            match r {
                Ok(i) => i,
                Err(_) => {
                    t.clear_pending();
                    -1
                }
            }
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_find_index(name: *const c_char) -> c_int {
    find_index(cstr(name))
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_alias(_alias: *const c_char, _orig: *const c_char) -> c_int {
    -1
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_find(name: *const c_char) -> *const Encoding {
    enc_ptr(find_index(cstr(name)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_from_index(i: c_int) -> *const Encoding {
    enc_ptr(i)
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_to_index(e: *const Encoding) -> c_int {
    if e.is_null() { 0 } else { (*e).index }
}
#[no_mangle]
pub unsafe extern "C" fn rb_utf8_encoding() -> *const Encoding {
    enc_ptr(IDX_UTF8)
}
#[no_mangle]
pub unsafe extern "C" fn rb_ascii8bit_encoding() -> *const Encoding {
    enc_ptr(IDX_BINARY)
}
#[no_mangle]
pub unsafe extern "C" fn rb_usascii_encoding() -> *const Encoding {
    enc_ptr(IDX_ASCII)
}
#[no_mangle]
pub unsafe extern "C" fn rb_utf8_encindex() -> c_int {
    IDX_UTF8
}
#[no_mangle]
pub unsafe extern "C" fn rb_ascii8bit_encindex() -> c_int {
    IDX_BINARY
}
#[no_mangle]
pub unsafe extern "C" fn rb_usascii_encindex() -> c_int {
    IDX_ASCII
}
#[no_mangle]
pub unsafe extern "C" fn rb_locale_encoding() -> *const Encoding {
    enc_ptr(IDX_UTF8)
}
#[no_mangle]
pub unsafe extern "C" fn rb_filesystem_encoding() -> *const Encoding {
    enc_ptr(IDX_UTF8)
}
#[no_mangle]
pub unsafe extern "C" fn rb_default_external_encoding() -> *const Encoding {
    enc_ptr(IDX_UTF8)
}
#[no_mangle]
pub unsafe extern "C" fn rb_default_internal_encoding() -> *const Encoding {
    // Encoding.default_internal (sqlite3's statement.c transcodes results to it)
    let ec = const_get_own(vm().c.object, intern("Encoding"));
    let v = match ec {
        Some(c) => match call(th(), c, intern("default_internal"), &[]) {
            Ok(v) => v,
            Err(_) => {
                th().clear_pending();
                Value::NIL
            }
        },
        None => Value::NIL,
    };
    if v.is_nil() {
        return std::ptr::null();
    }
    // the C API models only UTF-8 / US-ASCII / BINARY: others (EUC-JP, ...) read as unset
    match rb_to_encoding_index(v) {
        i if i < 0 => std::ptr::null(),
        i => enc_ptr(i),
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_locale_encindex() -> c_int {
    IDX_UTF8
}
#[no_mangle]
pub unsafe extern "C" fn rb_filesystem_encindex() -> c_int {
    IDX_UTF8
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_from_encoding(e: *const Encoding) -> Value {
    if e.is_null() {
        return Value::NIL;
    }
    let n = match (*e).index {
        IDX_UTF8 => "UTF_8",
        IDX_ASCII => "US_ASCII",
        IDX_BINARY => "BINARY",
        i => return enc_obj_of_ours(ours_of_idx(i)).unwrap_or(Value::NIL),
    };
    path_lookup(&format!("Encoding::{n}")).unwrap_or(Value::NIL)
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_default_external() -> Value {
    rb_enc_from_encoding(enc_ptr(IDX_UTF8))
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_default_internal() -> Value {
    Value::NIL
}
#[no_mangle]
pub unsafe extern "C" fn rb_to_encoding_index(v: Value) -> c_int {
    if is_string(v) {
        return find_index(&str_lossy(v));
    }
    // an Encoding object: its own index (enc_index_of gives an object's encoding)
    if let Some(ec) = const_get_own(vm().c.object, intern("Encoding")) {
        if v.is_heap() && is_a(v, ec) {
            if let Ok(n) = call(th(), v, intern("name"), &[]) {
                return find_index(&str_lossy(n));
            }
            th().clear_pending();
        }
    }
    enc_index_of(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_to_encoding(v: Value) -> *const Encoding {
    let i = rb_to_encoding_index(v);
    if i < 0 {
        let n = if is_string(v) { str_lossy(v) } else { ok(inspect_str(th(), v)) };
        raise(vm().c.argument_error, &format!("unknown encoding name - {n}"));
    }
    enc_ptr(i)
}
#[no_mangle]
pub unsafe extern "C" fn rb_find_encoding(v: Value) -> *const Encoding {
    enc_ptr(rb_to_encoding_index(v))
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_get_index(v: Value) -> c_int {
    enc_index_of(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_get(v: Value) -> *const Encoding {
    enc_ptr(enc_index_of(v))
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_encoding(v: Value) -> Value {
    rb_enc_from_encoding(rb_enc_get(v))
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_set_index(v: Value, i: c_int) {
    if is_string(v) {
        set_enc(v, ours_of_idx(i));
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_associate_index(v: Value, i: c_int) -> Value {
    if is_string(v) {
        ok(check_frozen(th(), v));
        set_enc(v, ours_of_idx(i));
    }
    v
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_associate(v: Value, e: *const Encoding) -> Value {
    rb_enc_associate_index(v, rb_enc_to_index(e))
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_copy(dst: Value, src: Value) {
    rb_enc_associate_index(dst, enc_index_of(src));
}
fn ascii_only(b: &[u8]) -> bool {
    b.is_ascii()
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_compatible(a: Value, b: Value) -> *const Encoding {
    let ia = enc_index_of(a);
    let ib = enc_index_of(b);
    if ia == ib {
        return enc_ptr(ia);
    }
    let aa = !is_string(a) || ascii_only(str_bytes(a));
    let ba = !is_string(b) || ascii_only(str_bytes(b));
    if is_string(b) && str_bytes(b).is_empty() {
        return enc_ptr(ia);
    }
    if is_string(a) && str_bytes(a).is_empty() {
        return enc_ptr(ib);
    }
    if ba {
        return enc_ptr(ia);
    }
    if aa {
        return enc_ptr(ib);
    }
    std::ptr::null()
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_check(a: Value, b: Value) -> *const Encoding {
    let e = rb_enc_compatible(a, b);
    if e.is_null() {
        let disp = |e: *const Encoding| if (*e).index == IDX_BINARY { "BINARY (ASCII-8BIT)" } else { cstr((*e).name) };
        let na = disp(rb_enc_get(a));
        let nb = disp(rb_enc_get(b));
        raise(crate::rb_eEncCompatError, &format!("incompatible character encodings: {na} and {nb}"));
    }
    e
}
pub const ENC_CODERANGE_UNKNOWN: c_int = 0;
pub const ENC_CODERANGE_7BIT: c_int = 1 << 20;
pub const ENC_CODERANGE_VALID: c_int = 2 << 20;
pub const ENC_CODERANGE_BROKEN: c_int = 3 << 20;
#[no_mangle]
pub unsafe extern "C" fn rb_enc_str_coderange(s: Value) -> c_int {
    let b = str_bytes(s);
    if b.is_ascii() {
        ENC_CODERANGE_7BIT
    } else if str_enc(s) == ENC_UTF8 {
        if std::str::from_utf8(b).is_ok() { ENC_CODERANGE_VALID } else { ENC_CODERANGE_BROKEN }
    } else if str_enc(s) == ENC_ASCII {
        ENC_CODERANGE_BROKEN
    } else {
        ENC_CODERANGE_VALID
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_enc_coderange_clear(_s: Value) {}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_str_asciionly_p(s: Value) -> c_int {
    // never for an ASCII-incompatible encoding (UTF-16/32: "a\0" is not ASCII text;
    // oj dumped 'ab'.encode('UTF-16LE') raw). compat5
    let e = enc_ptr(enc_index_of(s));
    if !e.is_null() && (*e).ascii_compat == 0 {
        return 0;
    }
    str_bytes(s).is_ascii() as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_valid_encoding_p(s: Value) -> Value {
    Value::from_bool(rb_enc_str_coderange(s) != ENC_CODERANGE_BROKEN)
}
fn utf8_len(b: u8) -> usize {
    match b {
        0..=0x7f => 1,
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => 0,
    }
}
/// Returns the byte length of the character at p (>0), or a CRuby-style
/// negative/invalid marker via `precise`.
unsafe fn char_len(p: *const c_char, e: *const c_char, enc: *const Encoding) -> (bool, usize) {
    let n = e.offset_from(p) as usize;
    if n == 0 {
        return (false, 1);
    }
    let s = std::slice::from_raw_parts(p as *const u8, n);
    if enc.is_null() || (*enc).index != IDX_UTF8 {
        return (true, 1);
    }
    let l = utf8_len(s[0]);
    if l == 0 || l > n {
        return (false, 1);
    }
    if std::str::from_utf8(&s[..l]).is_err() {
        return (false, 1);
    }
    (true, l)
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_mbclen(p: *const c_char, e: *const c_char, enc: *const Encoding) -> c_int {
    char_len(p, e, enc).1 as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_fast_mbclen(p: *const c_char, e: *const c_char, enc: *const Encoding) -> c_int {
    char_len(p, e, enc).1 as c_int
}
/// > 0: valid char length; -1 - n: needs more bytes; -1: invalid (CRuby
/// MBCLEN_* encodings simplified: invalid = -1).
#[no_mangle]
pub unsafe extern "C" fn rb_enc_precise_mbclen(p: *const c_char, e: *const c_char, enc: *const Encoding) -> c_int {
    let n = e.offset_from(p) as usize;
    if n == 0 {
        return -2;
    }
    if enc.is_null() || (*enc).index != IDX_UTF8 {
        return 1;
    }
    let s = std::slice::from_raw_parts(p as *const u8, n);
    let l = utf8_len(s[0]);
    if l == 0 {
        return -1;
    }
    if l > n {
        return -1 - (l - n) as c_int;
    }
    if std::str::from_utf8(&s[..l]).is_err() { -1 } else { l as c_int }
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_codepoint_len(p: *const c_char, e: *const c_char, len: *mut c_int, enc: *const Encoding) -> u32 {
    let (okc, l) = char_len(p, e, enc);
    if !okc {
        raise(vm().c.argument_error, &format!("invalid byte sequence in {}", cstr((*enc).name)));
    }
    if !len.is_null() {
        *len = l as c_int;
    }
    let s = std::slice::from_raw_parts(p as *const u8, l);
    if l == 1 {
        return s[0] as u32;
    }
    std::str::from_utf8_unchecked(s).chars().next().map(|c| c as u32).unwrap_or(0)
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_codelen(c: c_int, enc: *const Encoding) -> c_int {
    if enc.is_null() || (*enc).index != IDX_UTF8 {
        return 1;
    }
    char::from_u32(c as u32).map(|c| c.len_utf8() as c_int).unwrap_or(1)
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_mbcput(c: u32, buf: *mut c_char, enc: *const Encoding) -> c_int {
    if enc.is_null() || (*enc).index != IDX_UTF8 {
        *buf = c as c_char;
        return 1;
    }
    let ch = char::from_u32(c).unwrap_or('\u{fffd}');
    let mut b = [0u8; 4];
    let s = ch.encode_utf8(&mut b);
    std::ptr::copy_nonoverlapping(s.as_ptr(), buf as *mut u8, s.len());
    s.len() as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_uint_chr(c: u32, enc: *const Encoding) -> Value {
    let mut b = [0 as c_char; 4];
    let n = rb_enc_mbcput(c, b.as_mut_ptr(), enc);
    let s = str_new_class(std::slice::from_raw_parts(b.as_ptr() as *const u8, n as usize), ours_of_idx(rb_enc_to_index(enc)), vm().c.string);
    s
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_strlen(p: *const c_char, e: *const c_char, enc: *const Encoding) -> c_long {
    let mut q = p;
    let mut n = 0;
    while q < e {
        q = q.add(char_len(q, e, enc).1);
        n += 1;
    }
    n
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_nth(p: *const c_char, e: *const c_char, nth: c_long, enc: *const Encoding) -> *const c_char {
    let mut q = p;
    let mut i = 0;
    while q < e && i < nth {
        q = q.add(char_len(q, e, enc).1);
        i += 1;
    }
    q
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_toupper(c: c_int, _e: *const Encoding) -> c_int {
    (c as u8).to_ascii_uppercase() as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_tolower(c: c_int, _e: *const Encoding) -> c_int {
    (c as u8).to_ascii_lowercase() as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_encode(s: Value, to: Value, ecflags: c_int, opts: Value) -> Value {
    let _ = ecflags;
    let mut a = vec![to];
    if !opts.is_nil() {
        a.push(opts);
    }
    ok(call_kw(th(), s, intern("encode"), &a, Value::NIL, !opts.is_nil()))
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_conv_enc(s: Value, from: *const Encoding, to: *const Encoding) -> Value {
    if to.is_null() || !is_string(s) {
        return s;
    }
    // CRuby rb_str_conv_enc_opts: same encoding -> s; a 7-bit string going to an
    // ASCII-compatible encoding is a re-tagged copy (sqlite3 column names under
    // Encoding.default_internal: ActiveRecord base_test respect_internal_encoding); compat4
    let fi = if from.is_null() { enc_index_of(s) } else { rb_enc_to_index(from) };
    let ti = rb_enc_to_index(to);
    if fi == ti {
        return s;
    }
    let fp = if from.is_null() { enc_ptr(fi) } else { from };
    if (*to).ascii_compat != 0 && !fp.is_null() && (*fp).ascii_compat != 0 && ascii_only(&str_bytes(s)[..]) {
        return new_str(&str_bytes(s)[..], ours_of_idx(ti));
    }
    let e = rb_enc_from_encoding(to);
    match call(th(), s, intern("encode"), &[e]) {
        Ok(v) => v,
        Err(_) => {
            th().clear_pending();
            s
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_conv_enc_opts(s: Value, f: *const Encoding, to: *const Encoding, _fl: c_int, _o: Value) -> Value {
    rb_str_conv_enc(s, f, to)
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_export_to_enc(s: Value, to: *const Encoding) -> Value {
    rb_str_conv_enc(s, std::ptr::null(), to)
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_export(s: Value) -> Value {
    s
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_export_locale(s: Value) -> Value {
    s
}

// ---- strings ------------------------------------------------------------------------
pub fn new_str(b: &[u8], enc: u64) -> Value {
    str_new_class(b, enc, vm().c.string)
}
fn need_str(v: Value) -> Value {
    if is_string(v) { v } else { ok(expect_str(th(), v)) }
}
/// Sets the length without touching the bytes before it (C wrote them) and writes the
/// terminator at the new length (rb_str_set_len semantics; buf.rs keeps a hidden byte
/// after the capacity, so n == capacity is in bounds).
pub unsafe fn set_len_raw(s: Value, n: usize) {
    set_len_keep(s, n);
    *str_bytes(s).as_mut_ptr_raw().add(n) = 0;
}
/// Sets the length touching no byte at all (internal: growing while keeping the bytes C
/// wrote beyond the length).
unsafe fn set_len_keep(s: Value, n: usize) {
    let b = str_bytes(s);
    b.unshare();
    assert!(n <= b.capacity());
    let g = b as *mut StrBuf as *mut u8;
    *(g.add(8) as *mut u32) = n as u32;
}
/// The byte pointer handed to C. Nothing is written (CRuby's RSTRING_PTR is a plain
/// load): C extensions write into the capacity beyond the length and only set the length
/// afterwards (pg's PG_RB_STR_ENSURE_CAPA re-reads RSTRING_PTR in between; Rails'
/// postgresql array defaults came out as "\0\0.23,3.45}" when this re-terminated).
/// Termination is the String layout's invariant (buf.rs, yj10: every owned StrBuf has a
/// hidden byte after its capacity and buf[len] == 0 after every length change), so an
/// owned String is always NUL-terminated here. A copy-on-write shared String (substring,
/// dup) points into another owner's buffer and is NOT terminated at its end, as in CRuby;
/// C asking for a C string ([`cstr_ptr`]) or a writable buffer (rb_str_modify & co)
/// unshares it once.
fn str_ptr(s: Value) -> *mut c_char {
    let b = str_bytes(s);
    let p = b.as_mut_ptr_raw();
    // C keeps the byte pointer: neither the String nor its buffer moves
    jdruby_gc::pin_permanent(s);
    if let Some(buf) = b.buffer() {
        jdruby_gc::pin_permanent(buf);
    }
    p as *mut c_char
}
/// StringValueCStr / rb_str_fill_terminator: a pointer whose byte at len is 0. A shared
/// String gets its own (terminated) copy first; an owned one already is terminated.
fn cstr_ptr(s: Value) -> *mut c_char {
    str_bytes(s).unshare();
    str_ptr(s)
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_rstring_ptr(s: Value) -> *mut c_char {
    str_ptr(s)
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_rstring_len(s: Value) -> c_long {
    str_bytes(s).len() as c_long
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_new(p: *const c_char, n: c_long) -> Value {
    if p.is_null() {
        let s = str_with_capacity(n as usize, ENC_BINARY, vm().c.string);
        str_bytes(s).resize(n as usize, 0);
        return s;
    }
    new_str(mem(p, n as i64), ENC_BINARY)
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_new_cstr(p: *const c_char) -> Value {
    new_str(cbytes(p), ENC_BINARY)
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_new_static(p: *const c_char, n: c_long) -> Value {
    rb_str_new(p, n)
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_new_shared(s: Value) -> Value {
    rb_str_dup(s)
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_new_frozen(s: Value) -> Value {
    if is_frozen(s) {
        return s;
    }
    freeze(rb_str_dup(s))
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_new_with_class(s: Value, p: *const c_char, n: c_long) -> Value {
    str_new_class(mem(p, n as i64), str_enc(s), class_of(s))
}
#[no_mangle]
pub unsafe extern "C" fn rb_usascii_str_new(p: *const c_char, n: c_long) -> Value {
    let s = rb_str_new(p, n);
    set_enc(s, ENC_ASCII);
    s
}
#[no_mangle]
pub unsafe extern "C" fn rb_usascii_str_new_cstr(p: *const c_char) -> Value {
    new_str(cbytes(p), ENC_ASCII)
}
#[no_mangle]
pub unsafe extern "C" fn rb_usascii_str_new_static(p: *const c_char, n: c_long) -> Value {
    rb_usascii_str_new(p, n)
}
#[no_mangle]
pub unsafe extern "C" fn rb_utf8_str_new(p: *const c_char, n: c_long) -> Value {
    let s = rb_str_new(p, n);
    set_enc(s, ENC_UTF8);
    s
}
#[no_mangle]
pub unsafe extern "C" fn rb_utf8_str_new_cstr(p: *const c_char) -> Value {
    new_str(cbytes(p), ENC_UTF8)
}
#[no_mangle]
pub unsafe extern "C" fn rb_utf8_str_new_static(p: *const c_char, n: c_long) -> Value {
    rb_utf8_str_new(p, n)
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_str_new(p: *const c_char, n: c_long, e: *const Encoding) -> Value {
    let s = rb_str_new(p, n);
    set_enc(s, ours_of_idx(rb_enc_to_index(e)));
    s
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_str_new_cstr(p: *const c_char, e: *const Encoding) -> Value {
    new_str(cbytes(p), ours_of_idx(rb_enc_to_index(e)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_str_new_static(p: *const c_char, n: c_long, e: *const Encoding) -> Value {
    rb_enc_str_new(p, n, e)
}
#[no_mangle]
pub unsafe extern "C" fn rb_external_str_new(p: *const c_char, n: c_long) -> Value {
    rb_utf8_str_new(p, n)
}
#[no_mangle]
pub unsafe extern "C" fn rb_external_str_new_cstr(p: *const c_char) -> Value {
    rb_utf8_str_new_cstr(p)
}
#[no_mangle]
pub unsafe extern "C" fn rb_locale_str_new(p: *const c_char, n: c_long) -> Value {
    rb_utf8_str_new(p, n)
}
#[no_mangle]
pub unsafe extern "C" fn rb_locale_str_new_cstr(p: *const c_char) -> Value {
    rb_utf8_str_new_cstr(p)
}
#[no_mangle]
pub unsafe extern "C" fn rb_filesystem_str_new(p: *const c_char, n: c_long) -> Value {
    rb_utf8_str_new(p, n)
}
#[no_mangle]
pub unsafe extern "C" fn rb_filesystem_str_new_cstr(p: *const c_char) -> Value {
    rb_utf8_str_new_cstr(p)
}
#[no_mangle]
pub unsafe extern "C" fn rb_external_str_new_with_enc(p: *const c_char, n: c_long, e: *const Encoding) -> Value {
    rb_enc_str_new(p, n, e)
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_buf_new(capa: c_long) -> Value {
    str_with_capacity(capa.max(0) as usize + 1, ENC_BINARY, vm().c.string)
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_buf_new_cstr(p: *const c_char) -> Value {
    rb_str_new_cstr(p)
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_tmp_new(n: c_long) -> Value {
    rb_str_new(std::ptr::null(), n)
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_str_buf_cat(s: Value, p: *const c_char, n: c_long, e: *const Encoding) -> Value {
    // string.c rb_enc_cr_str_buf_cat: an ASCII-only (or empty) receiver takes the
    // encoding of non-ASCII bytes appended in another ASCII-compatible encoding (nokogiri
    // html_standard_serialize builds UTF-8 into rb_str_buf_new: was left BINARY). compat5
    let adopt = !e.is_null() && (*e).ascii_compat != 0 && n > 0 && {
        let src = std::slice::from_raw_parts(p as *const u8, n as usize);
        let cur = enc_index_of(s);
        cur != rb_enc_to_index(e) && !src.is_ascii() && str_bytes(s).is_ascii() && {
            let ce = enc_ptr(cur);
            ce.is_null() || (*ce).ascii_compat != 0
        }
    };
    let r = rb_str_cat(s, p, n);
    if adopt {
        rb_enc_associate(s, e);
    }
    r
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_cat(s: Value, p: *const c_char, n: c_long) -> Value {
    ok(check_frozen(th(), s));
    let src = mem(p, n as i64);
    let b = str_bytes(s);
    let base = b.as_mut_ptr_raw() as usize;
    let pa = p as usize;
    if pa >= base && pa < base + b.capacity() {
        let copy = src.to_vec();
        b.extend_from_slice(&copy);
    } else {
        b.extend_from_slice(src);
    }
    s
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_buf_cat(s: Value, p: *const c_char, n: c_long) -> Value {
    rb_str_cat(s, p, n)
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_cat_cstr(s: Value, p: *const c_char) -> Value {
    rb_str_cat(s, p, cbytes(p).len() as c_long)
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_cat2(s: Value, p: *const c_char) -> Value {
    rb_str_cat_cstr(s, p)
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_buf_cat2(s: Value, p: *const c_char) -> Value {
    rb_str_cat_cstr(s, p)
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_buf_cat_ascii(s: Value, p: *const c_char) -> Value {
    rb_str_cat_cstr(s, p)
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_buf_append(s: Value, o: Value) -> Value {
    rb_str_append(s, o)
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_append(s: Value, o: Value) -> Value {
    let o = need_str(o);
    ok(call(th(), s, intern("<<"), &[o]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_concat(s: Value, o: Value) -> Value {
    ok(call(th(), s, intern("<<"), &[o]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_plus(a: Value, b: Value) -> Value {
    ok(call(th(), a, intern("+"), &[b]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_times(a: Value, b: Value) -> Value {
    ok(call(th(), a, intern("*"), &[b]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_dup(s: Value) -> Value {
    str_new_class(str_bytes(s), str_enc(s), class_of(s))
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_resurrect(s: Value) -> Value {
    new_str(str_bytes(s), str_enc(s))
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_replace(s: Value, o: Value) -> Value {
    ok(call(th(), s, intern("replace"), &[o]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_resize(s: Value, n: c_long) -> Value {
    let n = n.max(0) as usize;
    let b = str_bytes(s);
    // yj9: a copy-on-write String gets its own bytes first (cap 0 shared)
    b.unshare();
    let cap = b.capacity();
    if n <= cap {
        set_len_raw(s, n);
    } else {
        // bytes C wrote between len and cap stay (CRuby keeps them too)
        set_len_keep(s, cap);
        str_bytes(s).resize(n, 0);
    }
    s
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_set_len(s: Value, n: c_long) {
    let n = n.max(0) as usize;
    if n > str_bytes(s).capacity() {
        raise(vm().c.argument_error, "probable buffer overflow");
    }
    set_len_raw(s, n);
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_modify(s: Value) {
    ok(check_frozen(th(), s));
    str_bytes(s).unshare();
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_modify_expand(s: Value, expand: c_long) {
    ok(check_frozen(th(), s));
    let b = str_bytes(s);
    b.unshare();
    let len = b.len();
    let need = len + expand.max(0) as usize;
    if need > b.capacity() {
        // keep bytes C may have written beyond len (the terminator byte at len included)
        let cap = b.capacity();
        set_len_keep(s, cap);
        str_bytes(s).reserve(need - cap);
        set_len_keep(s, len);
    }
}
/// Bytes C may write without growing (the terminator lives in the hidden byte after it).
#[no_mangle]
pub unsafe extern "C" fn rb_str_capacity(s: Value) -> usize {
    str_bytes(s).capacity()
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_freeze(s: Value) -> Value {
    freeze(s)
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_locktmp(s: Value) -> Value {
    s
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_unlocktmp(s: Value) -> Value {
    s
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_drop_bytes(s: Value, n: c_long) -> Value {
    let b = str_bytes(s);
    let n = (n.max(0) as usize).min(b.len());
    b.drain(..n);
    s
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_update(s: Value, beg: c_long, len: c_long, v: Value) {
    ok(call(th(), s, intern("[]="), &[Value::fixnum(beg as i64), Value::fixnum(len as i64), v]));
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_substr(s: Value, beg: c_long, len: c_long) -> Value {
    ok(call(th(), s, intern("[]"), &[Value::fixnum(beg as i64), Value::fixnum(len as i64)]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_subseq(s: Value, beg: c_long, len: c_long) -> Value {
    let b = str_bytes(s);
    let beg = (beg.max(0) as usize).min(b.len());
    let end = (beg + len.max(0) as usize).min(b.len());
    new_str(&b[beg..end], str_enc(s))
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_length(s: Value) -> Value {
    ok(call(th(), s, intern("length"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_strlen(s: Value) -> c_long {
    rb_str_length(s).as_fixnum() as c_long
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_hash(s: Value) -> u64 {
    ok(key_hash(th(), s, false))
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_equal(a: Value, b: Value) -> Value {
    Value::from_bool(ok(rb_eq(th(), a, b)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_cmp(a: Value, b: Value) -> c_int {
    let x: &[u8] = str_bytes(a);
    let y: &[u8] = str_bytes(b);
    match x.cmp(y) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_inspect(s: Value) -> Value {
    ok(call(th(), s, intern("inspect"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_dump(s: Value) -> Value {
    ok(call(th(), s, intern("dump"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_split(s: Value, sep: *const c_char) -> Value {
    ok(call(th(), s, intern("split"), &[str_new(cbytes(sep))]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_intern(s: Value) -> Value {
    intern_bytes(str_bytes(s))
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_to_str(v: Value) -> Value {
    need_str(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_scrub(s: Value, repl: Value) -> Value {
    let a = if repl.is_nil() { vec![] } else { vec![repl] };
    let r = ok(call(th(), s, intern("scrub"), &a));
    if ok(rb_eq(th(), r, s)) { Value::NIL } else { r }
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_succ(s: Value) -> Value {
    ok(call(th(), s, intern("succ"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_ellipsize(s: Value, len: c_long) -> Value {
    let b = str_bytes(s);
    if b.len() as c_long <= len {
        return s;
    }
    let mut v = b[..(len.max(3) - 3) as usize].to_vec();
    v.extend_from_slice(b"...");
    new_str(&v, str_enc(s))
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_as_string(v: Value) -> Value {
    if is_string(v) {
        return v;
    }
    ok(to_s(th(), v))
}
#[no_mangle]
pub unsafe extern "C" fn rb_string_value(p: *mut Value) -> Value {
    let v = need_str(*p);
    *p = v;
    v
}
#[no_mangle]
pub unsafe extern "C" fn rb_string_value_ptr(p: *mut Value) -> *mut c_char {
    str_ptr(rb_string_value(p))
}
#[no_mangle]
pub unsafe extern "C" fn rb_string_value_cstr(p: *mut Value) -> *mut c_char {
    let s = rb_string_value(p);
    if str_bytes(s).contains(&0) {
        raise(vm().c.argument_error, "string contains null byte");
    }
    cstr_ptr(s)
}
#[no_mangle]
pub unsafe extern "C" fn rb_check_string_type(v: Value) -> Value {
    if is_string(v) {
        return v;
    }
    match ok(call_opt(th(), v, intern("to_str"), &[])) {
        Some(s) if is_string(s) => s,
        _ => Value::NIL,
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_String(v: Value) -> Value {
    ok(call(th(), vm().c.kernel, intern("String"), &[v]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_fstring(s: Value) -> Value {
    rb_str_new_frozen(s)
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_to_interned_str(s: Value) -> Value {
    interned(rb_str_new_frozen(s))
}
/// The fstring-table copy of `s` (String#-@: the same object as `-"lit"`; msgpack
/// `freeze: true` dedup specs). compat5
unsafe fn interned(s: Value) -> Value {
    ok(call(th(), s, intern("-@"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_interned_str(p: *const c_char, n: c_long) -> Value {
    interned(rb_usascii_str_new(p, n))
}
#[no_mangle]
pub unsafe extern "C" fn rb_interned_str_cstr(p: *const c_char) -> Value {
    interned(rb_usascii_str_new_cstr(p))
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_interned_str(p: *const c_char, n: c_long, e: *const Encoding) -> Value {
    interned(rb_enc_str_new(p, n, if e.is_null() { enc_ptr(IDX_BINARY) } else { e }))
}
#[no_mangle]
pub unsafe extern "C" fn rb_enc_interned_str_cstr(p: *const c_char, e: *const Encoding) -> Value {
    interned(rb_enc_str_new_cstr(p, if e.is_null() { enc_ptr(IDX_BINARY) } else { e }))
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_str_from_buf(p: *const c_char, n: c_long) -> Value {
    rb_utf8_str_new(p, n)
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_vcatf_raw(s: Value, p: *const c_char, n: c_long) -> Value {
    rb_str_cat(s, p, n)
}
#[no_mangle]
pub unsafe extern "C" fn rb_memhash(p: *const c_void, n: c_long) -> u64 {
    // FNV-1a, stable within the process
    let b = std::slice::from_raw_parts(p as *const u8, n.max(0) as usize);
    let mut h: u64 = 0xcbf29ce484222325;
    for &x in b {
        h ^= x as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}
#[no_mangle]
pub unsafe extern "C" fn rb_memcicmp(a: *const c_void, b: *const c_void, n: c_long) -> c_int {
    let x = std::slice::from_raw_parts(a as *const u8, n as usize);
    let y = std::slice::from_raw_parts(b as *const u8, n as usize);
    for i in 0..x.len() {
        let (p, q) = (x[i].to_ascii_lowercase(), y[i].to_ascii_lowercase());
        if p != q {
            return if p < q { -1 } else { 1 };
        }
    }
    0
}

// ---- symbols / IDs ----------------------------------------------------------------------
static mut NAMES: Option<HashMap<u64, CString>> = None;
#[no_mangle]
pub unsafe extern "C" fn rb_intern(p: *const c_char) -> ID {
    sym2id(intern_bytes(cbytes(p)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_intern2(p: *const c_char, n: c_long) -> ID {
    sym2id(intern_bytes(mem(p, n as i64)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_intern3(p: *const c_char, n: c_long, _e: *const Encoding) -> ID {
    rb_intern2(p, n)
}
#[no_mangle]
pub unsafe extern "C" fn rb_intern_const(p: *const c_char) -> ID {
    rb_intern(p)
}
#[no_mangle]
pub unsafe extern "C" fn rb_intern_str(s: Value) -> ID {
    sym2id(intern_bytes(str_bytes(s)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_id2name(id: ID) -> *const c_char {
    let m = NAMES.get_or_insert_with(HashMap::new);
    m.entry(id).or_insert_with(|| CString::new(sym_bytes(id2sym(id)).to_vec()).unwrap_or_default()).as_ptr()
}
#[no_mangle]
pub unsafe extern "C" fn rb_id2str(id: ID) -> Value {
    // Symbol#name: frozen, with the symbol's own encoding (a Shift_JIS or binary symbol
    // was reported as UTF-8: msgpack format_spec). compat5
    ok(call(th(), id2sym(id), intern("name"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_sym2str(s: Value) -> Value {
    rb_id2str(sym2id(s))
}
#[no_mangle]
pub unsafe extern "C" fn rb_id2sym(id: ID) -> Value {
    id2sym(id)
}
#[no_mangle]
pub unsafe extern "C" fn rb_sym2id(s: Value) -> ID {
    sym2id(to_sym(s))
}
#[no_mangle]
pub unsafe extern "C" fn rb_to_id(v: Value) -> ID {
    sym2id(to_sym(v))
}
#[no_mangle]
pub unsafe extern "C" fn rb_to_symbol(v: Value) -> Value {
    to_sym(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_check_id(p: *mut Value) -> ID {
    let v = *p;
    if v.is_static_sym() {
        return sym2id(v);
    }
    let s = rb_check_string_type(v);
    if s.is_nil() {
        let ins = ok(inspect_str(th(), v));
        raise(vm().c.type_error, &format!("{ins} is not a symbol nor a string"));
    }
    *p = s;
    sym_lookup(str_bytes(s)).map(sym2id).unwrap_or(0)
}
#[no_mangle]
pub unsafe extern "C" fn rb_check_symbol(p: *mut Value) -> Value {
    match rb_check_id(p) {
        0 => Value::NIL,
        id => id2sym(id),
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_check_id_cstr(p: *const c_char, n: c_long, _e: *const Encoding) -> ID {
    sym_lookup(mem(p, n as i64)).map(sym2id).unwrap_or(0)
}
#[no_mangle]
pub unsafe extern "C" fn rb_check_symbol_cstr(p: *const c_char, n: c_long, _e: *const Encoding) -> Value {
    sym_lookup(mem(p, n as i64)).unwrap_or(Value::NIL)
}
#[no_mangle]
pub unsafe extern "C" fn rb_sym_all_symbols() -> Value {
    ok(call(th(), vm().c.symbol, intern("all_symbols"), &[]))
}
fn name_of(id: ID) -> &'static [u8] {
    sym_bytes(id2sym(id))
}
#[no_mangle]
pub unsafe extern "C" fn rb_is_const_id(id: ID) -> c_int {
    name_of(id).first().is_some_and(|c| c.is_ascii_uppercase()) as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_is_instance_id(id: ID) -> c_int {
    let n = name_of(id);
    (n.first() == Some(&b'@') && n.get(1) != Some(&b'@')) as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_is_class_id(id: ID) -> c_int {
    name_of(id).starts_with(b"@@") as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_is_global_id(id: ID) -> c_int {
    name_of(id).starts_with(b"$") as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_is_local_id(id: ID) -> c_int {
    name_of(id).first().is_some_and(|c| c.is_ascii_lowercase() || *c == b'_' || *c >= 0x80) as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_is_attrset_id(id: ID) -> c_int {
    let n = name_of(id);
    (n.ends_with(b"=") && n != b"==" && n != b"===" && n != b"!=" && n != b"<=" && n != b">=") as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_id_attrset(id: ID) -> ID {
    let mut n = name_of(id).to_vec();
    n.push(b'=');
    sym2id(intern_bytes(&n))
}
#[no_mangle]
pub unsafe extern "C" fn rb_sym_to_s(s: Value) -> Value {
    new_str(sym_bytes(s), ENC_UTF8)
}
#[no_mangle]
pub unsafe extern "C" fn rb_must_asciicompat(s: Value) {
    let _ = s;
}
