#!/usr/bin/env python3
"""cg28: 100% bucket table of a cg28_prof.sh all.txt (perf --sort comm,dso,sym).
  python3 bench/cg28_buckets.py all.txt jd|cr [comm-regex] [top]
Each line goes to the first bucket whose regex matches "comm dso sym". Percentages
are of the selected comm's samples (default: the Ruby server process)."""
import re, sys

JD = [
    ("kernel/syscalls", r"\[k\]"),
    ("tier-2 code (LLVM)", r"\[JIT\]|t2:"),
    ("tier-1 code (baseline)", r"memfd:jdruby-baseline"),
    ("tier-0/1 interp: exec loop", r"jdruby_interp::(exec|gen|run_code|run_n)\b"),
    ("tier-0/1 interp: enter/tramp/frames", r"jdruby_interp::(tramp|enter|lazy_code_hook|child_env|osr)"),
    ("tier-1 slow ops bl_op", r"jdruby_interp::baseline::"),
    ("interp other", r"jdruby_interp::"),
    ("call: invoke", r"call::invoke\b"),
    ("call: args/kw bind", r"args::|bind_args|kwargs|kw_"),
    ("call: blocks/procs/env", r"stack_proc|stack_env|fill_proc|blk_ok|call_proc|yield|env_frame|env_new|make_proc|proc_|block_"),
    ("call: dispatch/send/super/tramp", r"call::|jd_rt_send|send_flags|super|builtin_tramp|funcall|rb_funcall"),
    ("lookup: method", r"find_method|ancestors|mro|gmc|respond"),
    ("lookup: const", r"const_|autoload"),
    ("lookup: ivar", r"ivar|iv_index|shape"),
    ("ops fast paths (jd_rt_op_*)", r"jd_rt_op_|ident_op|rb_eq"),
    ("gc + alloc (jdruby_gc)", r"jdruby_gc|write_barrier|::trace\b|>::trace$|r2k"),
    ("mimalloc", r"\bmi_|_mi_"),
    ("libc malloc/free", r"libc.*(malloc|free|_int_|unlink_chunk|consolidate|realloc|calloc)"),
    ("libc mem/str (memcpy/memcmp/memset/strlen)", r"libc.*(mem|str)"),
    ("libc other", r"libc\.so"),
    ("regexp (onig + core::regexp)", r"onig|match_at|forward_search|mbc_enc|regexp|Md>|search_in|backward_search|slow_search|map_search"),
    ("String", r"core::string|str_|::s_|string|Utf8|fstring|encod|transcode|fmt::|format"),
    ("Hash", r"hash|fx::|siphash"),
    ("Array", r"array|ary_|a_each|::a_"),
    ("Symbol/intern", r"sym::|SymTable|intern"),
    ("Time/numeric/bigint", r"core::time|TimeData|num_bigint|core::numeric|core::float|core::integer|rational|bignum"),
    ("exceptions/backtrace/caller", r"exc::|backtrace|caller|raise|throw"),
    ("Kernel/Module/Object builtins", r"core::kernel|core::module|core::object|k_is_a|m_eqq|obj_copy|core::comparable|core::enumerable"),
    ("io/fs/sockets", r"core::io|core::file|core::dir|socket|nio4r"),
    ("C extensions (.so)", r"\.so"),
    ("runtime other", r"jdruby_runtime::|jd_rt_|rb_jd|jdruby_core::|jdruby_capi|rb_"),
    ("locks/atomics/std", r"parking_lot|Mutex|futex|std::|core::"),
]
CR = [
    ("kernel/syscalls", r"\[k\]"),
    ("jit: yjit code", r"\[JIT\]|perf-|yjit::|\[unknown\]"),
    ("yjit compiler", r"yjit"),
    ("interp: vm_exec_core", r"vm_exec_core|vm_base_ptr|vm_get_ep"),
    ("call: invoke/frames/args/blocks", r"vm_call|vm_push_frame|vm_sendish|setup_parameters|invoke_block|vm_callee|vm_invoke|vm_yield|rb_call0|vm_call0|bmethod|rb_block|proc|vm_env|rb_vm_invoke|vm_args|args_setup|vm_caller|rb_yield|rb_funcall|vm_send"),
    ("lookup: method", r"vm_search|callable_method|vm_lookup_cc|rb_method|method_entry|id_table|vm_cc|vm_ci|cc_|respond|search_method"),
    ("lookup: const", r"getconstant|const|autoload"),
    ("lookup: ivar", r"shape|ivar|setivar"),
    ("gc + alloc", r"gc_|rb_gc|newobj|heap_|rb_objspace|mark|sweep|writebarrier|wb_"),
    ("libc malloc/free", r"libc.*(malloc|free|_int_|unlink_chunk|consolidate|realloc|calloc)"),
    ("libc mem/str", r"libc.*(mem|str)"),
    ("libc other", r"libc\.so"),
    ("regexp", r"onig|match_at|rb_reg|forward_search|search_in|mbc_enc|slow_search|map_search"),
    ("String", r"str|enc|sprintf|BSD__|fstring|concurrent_set"),
    ("Hash", r"hash|st_|ar_"),
    ("Array", r"ary"),
    ("Symbol/intern", r"sym|intern"),
    ("Time/numeric/bigint", r"time|big|num|flo|int_|rat"),
    ("exceptions/backtrace/caller", r"exc|backtrace|raise|rb_ec_|caller|location"),
    ("C extensions (.so)", r"\.so"),
    ("ruby other", r"ruby|libruby"),
]

def main():
    path, impl = sys.argv[1], sys.argv[2]
    comm = re.compile(sys.argv[3] if len(sys.argv) > 3 else (r"^jdruby" if impl == "jd" else r"^ruby|^puma|^bin/rails|^rails"))
    top = int(sys.argv[4]) if len(sys.argv) > 4 else 0
    rules = [(n, re.compile(r)) for n, r in (JD if impl == "jd" else CR)]
    agg, tot, rows, allp = {}, 0.0, [], 0.0
    for l in open(path):
        # perf report -t '|': "  4.22%|comm|dso|[.] sym"
        m = re.match(r"\s*([\d.]+)%\s*\|([^|]*)\|([^|]*)\|(\[.\])\s+(.*)$", l.rstrip("\n"))
        if not m:
            continue
        p = float(m.group(1)); allp += p
        if not comm.search(m.group(2)):
            continue
        key = f"{m.group(2)} {m.group(3)} {m.group(4)} {m.group(5)}"
        b = next((n for n, r in rules if r.search(key)), "unattributed")
        agg[b] = agg.get(b, 0) + p; tot += p; rows.append((p, b, m.group(5)[:100]))
    print(f"{impl}: selected comm = {tot:.2f}% of all lane samples ({allp:.1f}% parsed)")
    for b, p in sorted(agg.items(), key=lambda x: -x[1]):
        print(f"  {100 * p / tot:6.2f}%  {b}")
    for p, b, s in sorted(rows, key=lambda r: -r[0])[:top]:
        print(f"  {100 * p / tot:6.2f}%  {b:32s} {s}")
    un = [r for r in rows if r[1] == "unattributed"]
    for p, b, s in sorted(un, key=lambda r: -r[0])[:15]:
        print(f"  unattr {100 * p / tot:6.2f}%  {s}")

main()
