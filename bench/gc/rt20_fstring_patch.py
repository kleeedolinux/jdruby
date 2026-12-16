"""rt20: proposed patch for obj2's crates/jdruby-runtime/src/entry.rs (fstring
table root provider -> jdruby_gc::GenRoots: young pauses skip interned strings
that are already old). Applied only in rt20's box slot until obj2 agrees.
Usage: python3 bench/gc/rt20_fstring_patch.py crates/jdruby-runtime/src/entry.rs
"""
import sys

p = sys.argv[1]
s = open(p, encoding="utf-8").read()
old_roots = """unsafe fn fstring_roots(v: &mut jdruby_gc::Visitor) {
    if let Some(m) = (*(&raw const FSTRINGS)).as_ref() {
        for &x in m.values() {
            v.visit_value(x);
        }
    }
}"""
new_roots = """/// The table's values in insertion order: entries are never removed, so a
/// young collection visits only the ones after the old prefix (rt20: the
/// 11.6k Rails fstrings cost 0.3-0.5 ms in every young pause).
static mut FSTRING_ROOTS: jdruby_gc::GenRoots = jdruby_gc::GenRoots::new();
unsafe fn fstring_roots(v: &mut jdruby_gc::Visitor) {
    (*(&raw mut FSTRING_ROOTS)).visit(v);
}"""
old_ins = """    m.insert((b.to_vec(), enc), s);
    s
}"""
new_ins = """    m.insert((b.to_vec(), enc), s);
    unsafe { (*(&raw mut FSTRING_ROOTS)).push(s) };
    s
}"""
if new_roots in s:
    print("already patched")
    sys.exit(0)
assert s.count(old_roots) == 1, "fstring_roots changed"
assert s.count(old_ins) == 1, "fstring insert changed"
s = s.replace(old_roots, new_roots).replace(old_ins, new_ins)
open(p, "w", encoding="utf-8").write(s)
print("patched", p)
