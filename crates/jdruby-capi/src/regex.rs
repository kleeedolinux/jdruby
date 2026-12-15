//! Onigmo-compatible subset (regions, onig_search/onig_match on a Regexp
//! handle) used by strscan and friends. `regex_t` is a small struct holding
//! the Regexp VALUE; matching calls the JDRuby Regexp engine through
//! `Regexp#match` and reads byte offsets with `MatchData#byteoffset`.
use crate::jmp::{catch, ok, throw};
use crate::*;
use jdruby_runtime::*;
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_long, c_void};

#[repr(C)]
pub struct RegexT {
    pub re: Value,
}
#[repr(C)]
pub struct Region {
    pub allocated: c_int,
    pub num_regs: c_int,
    pub beg: *mut isize,
    pub end: *mut isize,
    pub history_root: *mut c_void,
}

static mut HANDLES: Option<HashMap<u64, Box<RegexT>>> = None;
/// Encoding of the String the current `rb_reg_onig_match` works on.
static mut CUR_ENC: u64 = ENC_UTF8;

#[no_mangle]
pub unsafe extern "C" fn rb_jd_regex_ptr(re: Value) -> *mut RegexT {
    let m = HANDLES.get_or_insert_with(HashMap::new);
    let b = m.entry(re.0).or_insert_with(|| {
        crate::data::rb_gc_register_mark_object(re);
        Box::new(RegexT { re })
    });
    &mut **b
}
#[no_mangle]
pub unsafe extern "C" fn rb_reg_prepare_re(re: Value, _str: Value) -> *mut RegexT {
    rb_jd_regex_ptr(re)
}
#[no_mangle]
pub unsafe extern "C" fn rb_reg_onig_match(re: Value, s: Value, f: *const c_void, args: *mut c_void, regs: *mut Region) -> isize {
    let reg = rb_jd_regex_ptr(re);
    let prev = CUR_ENC;
    CUR_ENC = if is_string(s) { str_enc(s) } else { ENC_UTF8 };
    let mut out: isize = -1;
    let r = catch(|| {
        let g: unsafe extern "C" fn(*mut RegexT, Value, *mut Region, *mut c_void) -> isize = std::mem::transmute(f);
        out = g(reg, s, regs, args);
        Value::NIL
    });
    CUR_ENC = prev;
    if r.is_err() {
        throw();
    }
    out
}

unsafe fn resize(r: *mut Region, n: c_int) {
    if (*r).allocated < n {
        let sz = n.max(1) as usize * std::mem::size_of::<isize>();
        (*r).beg = crate::data::ruby_xrealloc((*r).beg as *mut c_void, sz) as *mut isize;
        (*r).end = crate::data::ruby_xrealloc((*r).end as *mut c_void, sz) as *mut isize;
        (*r).allocated = n;
    }
    (*r).num_regs = n;
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_onig_region_init(r: *mut Region) {
    (*r).allocated = 0;
    (*r).num_regs = 0;
    (*r).beg = std::ptr::null_mut();
    (*r).end = std::ptr::null_mut();
    (*r).history_root = std::ptr::null_mut();
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_onig_region_new() -> *mut Region {
    let r = crate::data::ruby_xcalloc(1, std::mem::size_of::<Region>()) as *mut Region;
    rb_jd_onig_region_init(r);
    r
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_onig_region_free(r: *mut Region, free_self: c_int) {
    if r.is_null() {
        return;
    }
    crate::data::ruby_xfree((*r).beg as *mut c_void);
    crate::data::ruby_xfree((*r).end as *mut c_void);
    rb_jd_onig_region_init(r);
    if free_self != 0 {
        crate::data::ruby_xfree(r as *mut c_void);
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_onig_region_clear(r: *mut Region) {
    for i in 0..(*r).num_regs.max(0) as usize {
        *(*r).beg.add(i) = -1;
        *(*r).end.add(i) = -1;
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_onig_region_resize(r: *mut Region, n: c_int) -> c_int {
    resize(r, n);
    0
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_onig_region_set(r: *mut Region, at: c_int, beg: c_int, end: c_int) -> c_int {
    if at < 0 {
        return -1;
    }
    if at >= (*r).allocated {
        let old = (*r).num_regs;
        resize(r, at + 1);
        for i in old..at {
            *(*r).beg.add(i as usize) = -1;
            *(*r).end.add(i as usize) = -1;
        }
    } else if at >= (*r).num_regs {
        (*r).num_regs = at + 1;
    }
    *(*r).beg.add(at as usize) = beg as isize;
    *(*r).end.add(at as usize) = end as isize;
    0
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_onig_region_copy(to: *mut Region, from: *const Region) {
    resize(to, (*from).num_regs);
    for i in 0..(*from).num_regs.max(0) as usize {
        *(*to).beg.add(i) = *(*from).beg.add(i);
        *(*to).end.add(i) = *(*from).end.add(i);
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_reg_region_copy(to: *mut Region, from: *const Region) -> c_int {
    rb_jd_onig_region_copy(to, from);
    0
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_onig_region_memsize(r: *const Region) -> usize {
    std::mem::size_of::<Region>() + 2 * (*r).allocated.max(0) as usize * std::mem::size_of::<isize>()
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_onig_free(_reg: *mut RegexT) {}

fn byte_to_char(s: Value, off: usize) -> usize {
    let b = str_bytes(s);
    if b.is_ascii() || str_enc(s) != ENC_UTF8 {
        return off;
    }
    b[..off.min(b.len())].iter().filter(|&&c| (c & 0xc0) != 0x80).count()
}
unsafe fn search(reg: *mut RegexT, base: *const u8, end: *const u8, start: *const u8, anchored: bool, region: *mut Region) -> (isize, isize) {
    let t = th();
    let n = end.offset_from(base).max(0) as usize;
    let off = start.offset_from(base).max(0) as usize;
    let s = str_new_class(std::slice::from_raw_parts(base, n), CUR_ENC, vm().c.string);
    let _g = root_scope();
    root(s);
    let re = (*reg).re;
    let m = ok(call(t, re, intern("match"), &[s, Value::fixnum(byte_to_char(s, off) as i64)]));
    if m.is_nil() {
        return (-1, -1);
    }
    root(m);
    let bo = ok(call(t, m, intern("byteoffset"), &[Value::fixnum(0)]));
    let b0 = ary_ref(bo)[0].as_fixnum() as isize;
    let e0 = ary_ref(bo)[1].as_fixnum() as isize;
    if anchored && b0 != off as isize {
        return (-1, -1);
    }
    if !region.is_null() {
        let size = ok(call(t, m, intern("size"), &[])).as_fixnum() as c_int;
        resize(region, size);
        for i in 0..size as usize {
            let o = ok(call(t, m, intern("byteoffset"), &[Value::fixnum(i as i64)]));
            let (x, y) = (ary_ref(o)[0], ary_ref(o)[1]);
            *(*region).beg.add(i) = if x.is_nil() { -1 } else { x.as_fixnum() as isize };
            *(*region).end.add(i) = if y.is_nil() { -1 } else { y.as_fixnum() as isize };
        }
    }
    (b0, e0)
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_onig_search(reg: *mut RegexT, s: *const u8, end: *const u8, start: *const u8, _range: *const u8, region: *mut Region, _opt: u32) -> isize {
    search(reg, s, end, start, false, region).0
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_onig_match(reg: *mut RegexT, s: *const u8, end: *const u8, at: *const u8, region: *mut Region, _opt: u32) -> isize {
    let (b, e) = search(reg, s, end, at, true, region);
    if b < 0 {
        return -1;
    }
    // onig_match returns the match length
    e - b
}
fn named(reg: *mut RegexT) -> Vec<(Vec<u8>, Vec<i64>)> {
    let t = th();
    let re = unsafe { (*reg).re };
    let nc = intern("named_captures");
    if find_method(class_of(re), nc).is_none() {
        // core without Regexp#named_captures: named groups are numbered in order
        let names = ok(call(t, re, intern("names"), &[]));
        return ary_ref(names).iter().enumerate().map(|(i, &n)| (str_bytes(n).clone(), vec![i as i64 + 1])).collect();
    }
    let h = ok(call(t, re, nc, &[]));
    hash_pairs(h)
        .into_iter()
        .map(|(k, v)| (str_bytes(k).clone(), ary_ref(v).iter().map(|x| x.as_fixnum()).collect()))
        .collect()
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_onig_name_to_backref_number(reg: *mut RegexT, name: *const u8, name_end: *const u8, _r: *const Region) -> c_int {
    let n = std::slice::from_raw_parts(name, name_end.offset_from(name).max(0) as usize);
    for (k, v) in named(reg) {
        if k == n {
            return v.last().copied().unwrap_or(-1) as c_int;
        }
    }
    -1
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_onig_foreach_name(reg: *mut RegexT, f: *const c_void, arg: *mut c_void) -> c_int {
    let g: unsafe extern "C" fn(*const u8, *const u8, c_int, *mut c_int, *mut RegexT, *mut c_void) -> c_int = std::mem::transmute(f);
    for (k, v) in named(reg) {
        let mut list: Vec<c_int> = v.iter().map(|&x| x as c_int).collect();
        let mut rc = 0;
        let r = catch(|| {
            rc = g(k.as_ptr(), k.as_ptr().add(k.len()), list.len() as c_int, list.as_mut_ptr(), reg, arg);
            Value::NIL
        });
        if r.is_err() {
            throw();
        }
        if rc != 0 {
            return rc;
        }
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_onig_number_of_names(reg: *const RegexT) -> c_int {
    named(reg as *mut RegexT).len() as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_onig_number_of_captures(reg: *const RegexT) -> c_int {
    let t = th();
    let s = ok(call(t, (*reg).re, intern("source"), &[]));
    let src = ok(call(t, s, intern("+"), &[str_from("|")]));
    let m = ok(call(t, vm().c.regexp, intern("new"), &[src]));
    let md = ok(call(t, m, intern("match"), &[str_from("")]));
    (ok(call(t, md, intern("size"), &[])).as_fixnum() - 1) as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_memsearch(x: *const c_void, m: c_long, y: *const c_void, n: c_long, _e: *const c_void) -> c_long {
    let pat = std::slice::from_raw_parts(x as *const u8, m.max(0) as usize);
    let hay = std::slice::from_raw_parts(y as *const u8, n.max(0) as usize);
    if pat.is_empty() {
        return 0;
    }
    hay.windows(pat.len()).position(|w| w == pat).map(|p| p as c_long).unwrap_or(-1)
}
#[no_mangle]
pub unsafe extern "C" fn rb_reg_search(re: Value, s: Value, pos: c_long, _reverse: c_int) -> c_long {
    let m = ok(call(th(), re, intern("match"), &[s, Value::fixnum(pos as i64)]));
    if m.is_nil() {
        return -1;
    }
    let _ = gvar_set(th(), intern("$~"), m);
    ok(call(th(), m, intern("begin"), &[Value::fixnum(0)])).as_fixnum() as c_long
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_match_regs(_m: Value) -> *mut Region {
    crate::jmp::raise(vm().c.not_implemented_error, "RMATCH_REGS is not supported")
}
#[allow(dead_code)]
fn _c(_: *const c_char) {}
