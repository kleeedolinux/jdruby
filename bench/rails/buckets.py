#!/usr/bin/env python3
"""Bucket a perf profile by cause (runs on the box).
  sudo perf report -i X.data --no-children --sort dso,sym --stdio -g none --percent-limit 0 | python3 buckets.py jd|cruby [top]
Self-time attribution (no call graph): each symbol goes to the first bucket whose regex
matches "dso sym". Prints bucket percentages and the top-N symbols with their bucket."""
import re, sys

JD = [
    ("kernel (syscalls, page faults)", r"kernel\.kallsyms|\[k\]"),
    ("malloc (mimalloc/libc)", r"\bmi_|_mi_|\bmalloc\b|\bcfree\b|calloc|realloc|\bfree\b|malloc_usable_size"),
    ("libc other (memcpy/memset/locks)", r"^libc\.so"),
    ("jit: baseline code", r"memfd:jdruby-baseline"),
    ("jit: llvm code (anon)", r"^(\[unknown\]|//anon|\[anon|\[JIT\]|perf-)"),
    ("jit: llvm compile (libLLVM)", r"libLLVM"),
    ("jit: baseline compile", r"jdruby_baseline::|jdruby_interp::baseline::(translate|compile)"),
    ("interp: baseline slow path bl_op", r"jdruby_interp::baseline::"),
    ("gc: heap index lookup (Index::find/btree)", r"heap::Index|btree::node::NodeRef<.*usize, usize"),
    ("gc: roots (fstring table, conservative stack)", r"fstring_roots|visit_conservative|snapshot_own_stack|scan_thread|mark_from_roots"),
    ("gc: mark/trace/sweep/alloc", r"jdruby_gc::|::trace\b|>::trace$|write_barrier|r2k_mark"),
    ("malloc (mimalloc/libc)", r"\bmi_|_mi_|\bmalloc\b|\bcfree\b|calloc|realloc|\bfree\b"),
    ("parse (prism)", r"\bpm_|parser_lex|lex_|parse_|prism"),
    ("lower/relower/opt (HIR)", r"jdruby_lower|relower|jdruby_ir::|jdruby_opt|decode_slow|jdruby_aot"),
    ("regexp (onig compile+match)", r"onig|match_at|optimize_nodes|compile_tree|fetch_token|tune_tree|add_code_range|prs_|forward_search|jdruby_core::regexp|i_apply_case_fold|mbc_enc_len|bitset|node_new|setup_tree|renumber|parse_and_tune"),
    ("method lookup / send / call", r"find_method|call::|ancestors|mro_collect|args::|interp::send|method_added|respond|super_call|me_replace_code|assume::"),
    ("constants/autoload", r"const_|autoload"),
    ("symbols/intern", r"sym::|SymTable|intern"),
    ("exceptions/backtrace", r"exc::|backtrace|raise"),
    ("string ops", r"string|str_|Utf8|from_utf8|fstring|format_inner|fmt::|memchr|memcpy|memmove|encoding"),
    ("hash ops", r"hash::|core::hash|siphash|fx"),
    ("array ops", r"core::array|ary_"),
    ("interp: dispatch loop", r"jdruby_interp::"),
    ("io/fs (jdruby core)", r"core::io|core::file|core::dir|glob|statx|readdir"),
    ("runtime other", r"jdruby_runtime::|jdruby_core::|jd_rt_"),
    ("c extensions", r"\.so"),
]
CR = [
    ("kernel (syscalls, page faults)", r"kernel\.kallsyms|\[k\]"),
    ("malloc (libc)", r"\bmalloc|cfree|calloc|realloc|\bfree\b|_int_|malloc_usable_size"),
    ("libc other (memcpy/memset/locks)", r"^libc\.so"),
    ("jit: yjit", r"yjit|\[unknown\]|//anon"),
    ("symbols/intern + fstring tables", r"concurrent_set|sym_set|rb_sym|intern|fstring"),
    ("interp: vm_exec_core", r"vm_exec_core|vm_base_ptr|vm_get_ep|vm_env"),
    ("method lookup / send / call", r"vm_call|vm_search|vm_sendish|callable_method|rb_call0|vm_lookup_cc|funcall|setup_parameters|invoke_block|vm_callee|vm_invoke|vm_yield|rb_method|method_entry|id_table|vm_cc|vm_ci|rb_vm_call|vm_call0|cc_|bmethod|rb_obj_respond|vm_respond|super|rb_block|proc"),
    ("constants/autoload", r"getconstant|const|autoload"),
    ("ivars/shapes", r"shape|ivar|setivar"),
    ("gc + alloc", r"gc_|rb_gc|newobj|heap_|rb_objspace|mark|sweep|writebarrier"),
    ("malloc (libc)", r"malloc|cfree|calloc|realloc|\bfree\b|_int_"),
    ("parse/compile (iseq)", r"pm_|parse|compile|iseq|lex|count_num_cache"),
    ("regexp", r"onig|match_at|rb_reg|optimize_nodes|forward_search"),
    ("string ops", r"str|enc|memcpy|memmove|memchr|sprintf|BSD__"),
    ("hash ops", r"hash|st_|ar_"),
    ("array ops", r"ary"),
    ("symbols/intern", r"sym|intern"),
    ("exceptions/backtrace", r"exc|backtrace|raise|rb_ec_"),
    ("io/fs", r"io_|rb_file|stat|dir|glob"),
    ("ruby other", r"^ruby|libruby"),
    ("c extensions", r"\.so"),
]

def main():
    impl = sys.argv[1]; top = int(sys.argv[2]) if len(sys.argv) > 2 else 40
    rules = [(n, re.compile(r)) for n, r in (JD if impl == "jd" else CR)]
    rows = []
    for l in sys.stdin:
        m = re.match(r"\s*([\d.]+)%\s+(\S.*?)\s{2,}(\[.\])\s+(.*)$", l)
        if not m:
            continue
        pct, dso, kind, sym = float(m.group(1)), m.group(2).strip(), m.group(3), m.group(4).strip()
        key = f"{dso} {kind} {sym}"
        b = next((n for n, r in rules if r.search(key)), "unattributed")
        rows.append((pct, dso, sym, b))
    tot = sum(r[0] for r in rows) or 1
    agg = {}
    for p, _, _, b in rows:
        agg[b] = agg.get(b, 0) + p
    print(f"buckets ({impl}, self time, % of samples)")
    for b, p in sorted(agg.items(), key=lambda x: -x[1]):
        print(f"  {100 * p / tot:6.2f}%  {b}")
    print(f"top {top} symbols")
    for p, d, s, b in sorted(rows, key=lambda r: -r[0])[:top]:
        print(f"  {p:6.2f}%  {s[:90]:90s} [{d.split('/')[-1][:24]}] -> {b}")

main()
