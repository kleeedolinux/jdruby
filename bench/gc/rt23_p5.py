# rt23 patch 5 (main 25069, option A): mutator header flag updates go through
# jdruby_gc::fl_set / fl_clear / set_kind_bits (never rewrite the GC byte a
# concurrent marker sets atomically). Mechanical, one line per site.
EDITS = [
("crates/jdruby-runtime/src/obj.rs", """        // pin first: the address is the key
        hdr(v).flags |= FL_EXIVAR;""", """        // pin first: the address is the key
        jdruby_gc::fl_set(v, FL_EXIVAR);"""),
("crates/jdruby-runtime/src/obj.rs", """pub fn set_kbits(v: Value, b: u64) {
    let h = hdr(v);
    h.flags = (h.flags & 0xffff_ffff) | (b << FL_KIND_SHIFT);
}""", """pub fn set_kbits(v: Value, b: u64) {
    // bits 32..64 only: never rewrites the GC byte (jdruby_gc::set_kind_bits)
    jdruby_gc::set_kind_bits(v, b);
}"""),
("crates/jdruby-runtime/src/obj.rs", """    if v.is_heap() {
        hdr(v).flags |= FL_FROZEN;
    }
    v""", """    if v.is_heap() {
        jdruby_gc::fl_set(v, FL_FROZEN);
    }
    v"""),
("crates/jdruby-runtime/src/class.rs", """    let h = hdr(obj);
    h.class = sc;
    h.flags |= FL_SINGLETON;""", """    let h = hdr(obj);
    h.class = sc;
    jdruby_gc::fl_set(obj, FL_SINGLETON);"""),
("crates/jdruby-runtime/src/entry.rs", """    if !NO_CHILL.load(std::sync::atomic::Ordering::Relaxed) {
        hdr(v).flags |= FL_CHILLED;
    }""", """    if !NO_CHILL.load(std::sync::atomic::Ordering::Relaxed) {
        jdruby_gc::fl_set(v, FL_CHILLED);
    }"""),
("crates/jdruby-runtime/src/call.rs", """    if on { hdr(v).flags |= FL_RUBY2_KW } else { hdr(v).flags &= !FL_RUBY2_KW }""",
 """    if on { jdruby_gc::fl_set(v, FL_RUBY2_KW) } else { jdruby_gc::fl_clear(v, FL_RUBY2_KW) }"""),
("crates/jdruby-core/src/kernel.rs", """                hdr(n).flags |= hdr(v).flags & (jdruby_runtime::entry::FL_CHILLED | jdruby_runtime::entry::FL_CHILLED_SYM);""",
 """                jdruby_gc::fl_set(n, hdr(v).flags & (jdruby_runtime::entry::FL_CHILLED | jdruby_runtime::entry::FL_CHILLED_SYM));"""),
("crates/jdruby-core/src/kernel.rs", """            hdr(n).class = cls;
            hdr(n).flags &= !FL_FROZEN;""", """            hdr(n).class = cls;
            jdruby_gc::fl_clear(n, FL_FROZEN);"""),
("crates/jdruby-core/src/marshal.rs", """                if refreeze {
                    hdr(o).flags &= !FL_FROZEN;
                }""", """                if refreeze {
                    jdruby_gc::fl_clear(o, FL_FROZEN);
                }"""),
("crates/jdruby-core/src/marshal.rs", """                if refreeze {
                    hdr(o).flags |= FL_FROZEN;
                }""", """                if refreeze {
                    jdruby_gc::fl_set(o, FL_FROZEN);
                }"""),
("crates/jdruby-core/src/proc_.rs", """    hdr(v).flags |= jdruby_runtime::entry::FL_CHILLED_SYM;""",
 """    jdruby_gc::fl_set(v, jdruby_runtime::entry::FL_CHILLED_SYM);"""),
("crates/jdruby-core/src/range.rs", """    wb(o, c);
    hdr(o).flags &= !FL_FROZEN;""", """    wb(o, c);
    jdruby_gc::fl_clear(o, FL_FROZEN);"""),
("crates/jdruby-core/src/range.rs", """    if class_of(s) == vm().c.range {
        hdr(s).flags |= FL_FROZEN;
    }""", """    if class_of(s) == vm().c.range {
        jdruby_gc::fl_set(s, FL_FROZEN);
    }"""),
("crates/jdruby-core/src/string.rs", """    hdr(v).flags &= !(FL_CHILLED | FL_CHILLED_SYM);""",
 """    jdruby_gc::fl_clear(v, FL_CHILLED | FL_CHILLED_SYM);"""),
]
