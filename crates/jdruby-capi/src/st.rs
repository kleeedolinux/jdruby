//! `st_table` (ruby/st.h): insertion-ordered hash table over machine words,
//! used directly by many extensions. `num_entries` is a public field.
use crate::jmp::{catch, throw};
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr};

pub type StData = usize;
#[repr(C)]
pub struct HashType {
    pub compare: Option<unsafe extern "C" fn(StData, StData) -> c_int>,
    pub hash: Option<unsafe extern "C" fn(StData) -> StData>,
}
#[repr(C)]
pub struct StTable {
    pub ty: *const HashType,
    pub num_entries: usize,
    imp: *mut Imp,
}
#[derive(Default, Clone)]
struct Imp {
    ents: Vec<Option<(StData, StData, u64)>>,
    idx: HashMap<u64, Vec<usize>>,
}

unsafe extern "C" fn numcmp(a: StData, b: StData) -> c_int {
    (a != b) as c_int
}
unsafe extern "C" fn numhash(a: StData) -> StData {
    a
}
unsafe extern "C" fn strcmp_(a: StData, b: StData) -> c_int {
    let x = CStr::from_ptr(a as *const c_char).to_bytes();
    let y = CStr::from_ptr(b as *const c_char).to_bytes();
    (x != y) as c_int
}
unsafe extern "C" fn strhash(a: StData) -> StData {
    let b = CStr::from_ptr(a as *const c_char).to_bytes();
    crate::string::rb_memhash(b.as_ptr() as *const c_void, b.len() as i64 as _) as StData
}
unsafe extern "C" fn strcasecmp_(a: StData, b: StData) -> c_int {
    let x = CStr::from_ptr(a as *const c_char).to_bytes();
    let y = CStr::from_ptr(b as *const c_char).to_bytes();
    (!x.eq_ignore_ascii_case(y)) as c_int
}
unsafe extern "C" fn strcasehash(a: StData) -> StData {
    let b = CStr::from_ptr(a as *const c_char).to_bytes().to_ascii_lowercase();
    crate::string::rb_memhash(b.as_ptr() as *const c_void, b.len() as _) as StData
}
#[no_mangle]
pub static st_hashtype_num: HashType = HashType { compare: Some(numcmp), hash: Some(numhash) };
static ST_STR: HashType = HashType { compare: Some(strcmp_), hash: Some(strhash) };
static ST_STRCASE: HashType = HashType { compare: Some(strcasecmp_), hash: Some(strcasehash) };
unsafe impl Sync for HashType {}

unsafe fn imp(t: *mut StTable) -> &'static mut Imp {
    &mut *(*t).imp
}
unsafe fn h(t: *mut StTable, k: StData) -> u64 {
    match (*(*t).ty).hash {
        Some(f) => f(k) as u64,
        None => k as u64,
    }
}
unsafe fn eq(t: *mut StTable, a: StData, b: StData) -> bool {
    if a == b {
        return true;
    }
    match (*(*t).ty).compare {
        Some(f) => f(a, b) == 0,
        None => false,
    }
}
unsafe fn find(t: *mut StTable, k: StData, hv: u64) -> Option<usize> {
    let m = imp(t);
    let list = m.idx.get(&hv)?.clone();
    for i in list {
        if let Some((kk, _, _)) = m.ents[i] {
            if eq(t, kk, k) {
                return Some(i);
            }
        }
    }
    None
}
unsafe fn add(t: *mut StTable, k: StData, v: StData, hv: u64) {
    let m = imp(t);
    m.ents.push(Some((k, v, hv)));
    m.idx.entry(hv).or_default().push(m.ents.len() - 1);
    (*t).num_entries += 1;
}
unsafe fn remove_at(t: *mut StTable, i: usize) {
    let m = imp(t);
    if let Some((_, _, hv)) = m.ents[i].take() {
        if let Some(l) = m.idx.get_mut(&hv) {
            l.retain(|&x| x != i);
        }
        (*t).num_entries -= 1;
    }
    if (*t).num_entries == 0 {
        m.ents.clear();
        m.idx.clear();
    }
}

#[no_mangle]
pub unsafe extern "C" fn st_init_table(ty: *const HashType) -> *mut StTable {
    Box::into_raw(Box::new(StTable { ty, num_entries: 0, imp: Box::into_raw(Box::default()) }))
}
#[no_mangle]
pub unsafe extern "C" fn st_init_table_with_size(ty: *const HashType, _n: usize) -> *mut StTable {
    st_init_table(ty)
}
#[no_mangle]
pub unsafe extern "C" fn st_init_numtable() -> *mut StTable {
    st_init_table(&st_hashtype_num)
}
#[no_mangle]
pub unsafe extern "C" fn st_init_numtable_with_size(_n: usize) -> *mut StTable {
    st_init_numtable()
}
#[no_mangle]
pub unsafe extern "C" fn st_init_strtable() -> *mut StTable {
    st_init_table(&ST_STR)
}
#[no_mangle]
pub unsafe extern "C" fn st_init_strtable_with_size(_n: usize) -> *mut StTable {
    st_init_strtable()
}
#[no_mangle]
pub unsafe extern "C" fn st_init_strcasetable() -> *mut StTable {
    st_init_table(&ST_STRCASE)
}
#[no_mangle]
pub unsafe extern "C" fn st_init_strcasetable_with_size(_n: usize) -> *mut StTable {
    st_init_strcasetable()
}
#[no_mangle]
pub unsafe extern "C" fn st_free_table(t: *mut StTable) {
    if !t.is_null() {
        drop(Box::from_raw((*t).imp));
        drop(Box::from_raw(t));
    }
}
#[no_mangle]
pub unsafe extern "C" fn st_memsize(t: *const StTable) -> usize {
    std::mem::size_of::<StTable>() + (*t).num_entries * 40
}
#[no_mangle]
pub unsafe extern "C" fn st_clear(t: *mut StTable) {
    let m = imp(t);
    m.ents.clear();
    m.idx.clear();
    (*t).num_entries = 0;
}
#[no_mangle]
pub unsafe extern "C" fn st_copy(t: *mut StTable) -> *mut StTable {
    let n = st_init_table((*t).ty);
    *imp(n) = imp(t).clone();
    (*n).num_entries = (*t).num_entries;
    n
}
#[no_mangle]
pub unsafe extern "C" fn st_lookup(t: *mut StTable, k: StData, v: *mut StData) -> c_int {
    match find(t, k, h(t, k)) {
        Some(i) => {
            if !v.is_null() {
                *v = imp(t).ents[i].unwrap().1;
            }
            1
        }
        None => 0,
    }
}
#[no_mangle]
pub unsafe extern "C" fn st_get_key(t: *mut StTable, k: StData, out: *mut StData) -> c_int {
    match find(t, k, h(t, k)) {
        Some(i) => {
            if !out.is_null() {
                *out = imp(t).ents[i].unwrap().0;
            }
            1
        }
        None => 0,
    }
}
#[no_mangle]
pub unsafe extern "C" fn st_is_member(t: *mut StTable, k: StData) -> c_int {
    st_lookup(t, k, std::ptr::null_mut())
}
#[no_mangle]
pub unsafe extern "C" fn st_insert(t: *mut StTable, k: StData, v: StData) -> c_int {
    let hv = h(t, k);
    match find(t, k, hv) {
        Some(i) => {
            imp(t).ents[i].as_mut().unwrap().1 = v;
            1
        }
        None => {
            add(t, k, v, hv);
            0
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn st_insert2(t: *mut StTable, k: StData, v: StData, f: Option<unsafe extern "C" fn(StData) -> StData>) -> c_int {
    let hv = h(t, k);
    match find(t, k, hv) {
        Some(i) => {
            imp(t).ents[i].as_mut().unwrap().1 = v;
            1
        }
        None => {
            let k = match f {
                Some(f) => f(k),
                None => k,
            };
            add(t, k, v, hv);
            0
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn st_add_direct(t: *mut StTable, k: StData, v: StData) {
    add(t, k, v, h(t, k));
}
#[no_mangle]
pub unsafe extern "C" fn st_delete(t: *mut StTable, k: *mut StData, v: *mut StData) -> c_int {
    match find(t, *k, h(t, *k)) {
        Some(i) => {
            let (kk, vv, _) = imp(t).ents[i].unwrap();
            *k = kk;
            if !v.is_null() {
                *v = vv;
            }
            remove_at(t, i);
            1
        }
        None => {
            if !v.is_null() {
                *v = 0;
            }
            0
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn st_delete_safe(t: *mut StTable, k: *mut StData, v: *mut StData, _never: StData) -> c_int {
    st_delete(t, k, v)
}
#[no_mangle]
pub unsafe extern "C" fn st_shift(t: *mut StTable, k: *mut StData, v: *mut StData) -> c_int {
    let m = imp(t);
    for i in 0..m.ents.len() {
        if let Some((kk, vv, _)) = m.ents[i] {
            *k = kk;
            if !v.is_null() {
                *v = vv;
            }
            remove_at(t, i);
            return 1;
        }
    }
    0
}
type UpdateFn = unsafe extern "C" fn(*mut StData, *mut StData, StData, c_int) -> c_int;
#[no_mangle]
pub unsafe extern "C" fn st_update(t: *mut StTable, k: StData, f: UpdateFn, arg: StData) -> c_int {
    let hv = h(t, k);
    let found = find(t, k, hv);
    let (mut kk, mut vv) = match found {
        Some(i) => {
            let e = imp(t).ents[i].unwrap();
            (e.0, e.1)
        }
        None => (k, 0),
    };
    let mut r = 0;
    let res = catch(|| {
        r = f(&mut kk, &mut vv, arg, found.is_some() as c_int);
        jdruby_runtime::Value::NIL
    });
    if res.is_err() {
        throw();
    }
    match (r, found) {
        (0, Some(i)) => imp(t).ents[i] = Some((kk, vv, hv)),
        (0, None) => add(t, kk, vv, hv),
        (2, Some(i)) => remove_at(t, i),
        _ => {}
    }
    found.is_some() as c_int
}
type ForeachFn = unsafe extern "C" fn(StData, StData, StData) -> c_int;
#[no_mangle]
pub unsafe extern "C" fn st_foreach(t: *mut StTable, f: ForeachFn, arg: StData) -> c_int {
    let mut i = 0;
    while i < imp(t).ents.len() {
        if let Some((k, v, _)) = imp(t).ents[i] {
            let mut r = 0;
            let res = catch(|| {
                r = f(k, v, arg);
                jdruby_runtime::Value::NIL
            });
            if res.is_err() {
                throw();
            }
            match r {
                1 => return 1,
                2 => remove_at(t, i),
                _ => {}
            }
        }
        i += 1;
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn st_foreach_safe(t: *mut StTable, f: ForeachFn, arg: StData) {
    st_foreach(t, f, arg);
}
#[no_mangle]
pub unsafe extern "C" fn st_foreach_check(t: *mut StTable, f: ForeachFn, arg: StData, _never: StData) -> c_int {
    st_foreach(t, f, arg)
}
#[no_mangle]
pub unsafe extern "C" fn st_keys(t: *mut StTable, out: *mut StData, size: usize) -> usize {
    let mut n = 0;
    for (k, _, _) in imp(t).ents.iter().flatten() {
        if n >= size {
            break;
        }
        *out.add(n) = *k;
        n += 1;
    }
    n
}
#[no_mangle]
pub unsafe extern "C" fn st_values(t: *mut StTable, out: *mut StData, size: usize) -> usize {
    let mut n = 0;
    for (_, v, _) in imp(t).ents.iter().flatten() {
        if n >= size {
            break;
        }
        *out.add(n) = *v;
        n += 1;
    }
    n
}
#[no_mangle]
pub unsafe extern "C" fn st_numcmp(a: StData, b: StData) -> c_int {
    numcmp(a, b)
}
#[no_mangle]
pub unsafe extern "C" fn st_numhash(a: StData) -> StData {
    a
}
#[no_mangle]
pub unsafe extern "C" fn st_hash(p: *const c_void, n: usize, h: StData) -> StData {
    (crate::string::rb_memhash(p, n as _) ^ h as u64) as StData
}
#[no_mangle]
pub unsafe extern "C" fn st_hash_start(h: StData) -> StData {
    h
}
#[no_mangle]
pub unsafe extern "C" fn st_locale_insensitive_strcasecmp(a: *const c_char, b: *const c_char) -> c_int {
    let x = CStr::from_ptr(a).to_bytes().to_ascii_lowercase();
    let y = CStr::from_ptr(b).to_bytes().to_ascii_lowercase();
    x.cmp(&y) as c_int
}
#[no_mangle]
pub unsafe extern "C" fn st_locale_insensitive_strncasecmp(a: *const c_char, b: *const c_char, n: usize) -> c_int {
    let x: Vec<u8> = CStr::from_ptr(a).to_bytes().iter().take(n).map(|c| c.to_ascii_lowercase()).collect();
    let y: Vec<u8> = CStr::from_ptr(b).to_bytes().iter().take(n).map(|c| c.to_ascii_lowercase()).collect();
    x.cmp(&y) as c_int
}
/// Marks every VALUE stored as key/value of a table (helper for dmark).
#[no_mangle]
pub unsafe extern "C" fn rb_mark_hash(t: *mut StTable) {
    for (k, v, _) in imp(t).ents.clone().into_iter().flatten() {
        crate::data::rb_gc_mark_maybe(jdruby_runtime::Value(k as u64));
        crate::data::rb_gc_mark_maybe(jdruby_runtime::Value(v as u64));
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_mark_set(t: *mut StTable) {
    for (k, _, _) in imp(t).ents.clone().into_iter().flatten() {
        crate::data::rb_gc_mark_maybe(jdruby_runtime::Value(k as u64));
    }
}
