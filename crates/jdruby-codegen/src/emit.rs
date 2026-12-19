//! JDRuby IR -> textual LLVM IR.
//!
//! Every IR register becomes an `alloca i64` in the entry block (LLVM
//! `mem2reg` turns them into SSA). Every function has the `JdFn` signature,
//! reserves a `Frame` on the stack and links it at `th.frame`. Instructions
//! that can raise compare their result with `UNDEF` and branch to the block
//! handler or to the function's exit path.

use jdruby_abi as abi;
use jdruby_abi::rtfns::{Ty, RT_FNS};
use jdruby_ir::*;
use std::fmt::Write;

const NIL: u64 = abi::NIL_BITS;
const TRUE: u64 = abi::TRUE_BITS;
const FALSE: u64 = abi::FALSE_BITS;
const UNDEF: u64 = abi::UNDEF_BITS;
/// Byte offset of the captured env in the runtime's `RProc` (object
/// layout: jdruby-abi meta.rs `OBJ_BASE_SIZE`).
pub use jdruby_abi::PROC_ENV_OFFSET;
use jdruby_abi::{OBJ_SLOTS_OFFSET, THREAD_KW_OFFSET, THREAD_STACK_LIMIT_OFFSET};

#[derive(Clone, Debug, Default)]
pub struct EmitOpts {
    /// Unique per module: prefix of every global so many modules can share
    /// one JIT process.
    pub prefix: String,
    /// Also emit a C `main` calling `jdruby_aot_start` (ahead-of-time build).
    pub aot_main: bool,
    /// The eager JIT driver retains this module's HIR for TracePoint.
    pub trace_eager: bool,
    /// JIT only: large methods (`lazy_roots`) get a stub that compiles the
    /// method and its blocks on first call (`jd_cg_lazy`, token
    /// `module << 32 | func`).
    pub lazy: Option<u32>,
    /// Lazy module: emit only the subtree rooted at `.0`; its metas already
    /// exist in the parent module at the given addresses (by function index).
    pub only: Option<(usize, Vec<(usize, u64)>)>,
    /// With `only`: also emit a loop-entry (on-stack replacement) variant of
    /// the root, `{prefix}osr{root}(th, self, regs, blk, data, fr)`, that takes
    /// over a live interpreter activation (ADR-0002): `regs` holds every
    /// virtual register, `fr` is the activation's linked frame (its `env`
    /// field is the function's env); it starts at this block and returns
    /// the function's result, unlinking `fr` like a normal return.
    pub osr: Option<usize>,
    /// With `osr`: how many registers the interpreter's `regs` array holds
    /// (the unoptimised function's `nregs`; the optimised root may have
    /// more, added by inlining/SROA: those start as nil). 0 = all.
    pub osr_nregs: u32,
    /// With `only` (tier-1 promotion): functions without inlined frames or
    /// scalar-replaced state deoptimise to the interpreter (ADR-0003,
    /// `jdruby_interp::jd_deopt`): typed-version guards resume there instead
    /// of in a generic copy, and core-operator fast paths rely on the
    /// "operator is builtin" assumptions, checked once at entry, after every
    /// instruction that may run Ruby code and in the poll's slow path.
    pub deopt: bool,
    /// (function, block, instruction) whose typed speculation failed
    /// repeatedly (deopt counts, ADR-0003): emitted untyped in typed
    /// versions (raw doubles boxed first).
    pub ban: Vec<(u32, u32, u32)>,
}

/// Functions in the subtree of `root` (itself and every function whose
/// parent chain reaches it), ascending.
pub fn subtree(p: &Program, root: usize) -> Vec<usize> {
    (0..p.funcs.len())
        .filter(|&fi| {
            let mut c = Some(FuncId(fi as u32));
            while let Some(x) = c {
                if x.0 as usize == root {
                    return true;
                }
                c = p.funcs[x.0 as usize].parent;
            }
            false
        })
        .collect()
}

/// Outermost method enclosing `fi` (itself included).
fn outer_method(p: &Program, fi: usize) -> Option<usize> {
    let mut c = Some(FuncId(fi as u32));
    let mut r = None;
    while let Some(x) = c {
        if matches!(p.funcs[x.0 as usize].kind, FuncKind::Method) {
            r = Some(x.0 as usize);
        }
        c = p.funcs[x.0 as usize].parent;
    }
    r
}

/// Minimum IR size (instructions of the method and its blocks) for a lazy
/// method; `JDRUBY_LAZY_MIN` overrides.
fn lazy_min() -> usize {
    std::env::var("JDRUBY_LAZY_MIN").ok().and_then(|v| v.parse().ok()).unwrap_or(12)
}

/// Methods compiled lazily (first call) when the JIT asks for it: only in
/// big programs (most of a required library is never called), only methods
/// whose subtree is not tiny. `JDRUBY_LAZY=0` disables, `=1` ignores the
/// program-size threshold.
pub fn lazy_roots(p: &Program) -> Vec<usize> {
    let mode = std::env::var("JDRUBY_LAZY").ok();
    if mode.as_deref() == Some("0") {
        return vec![];
    }
    let size = |fi: usize| p.funcs[fi].blocks.iter().map(|b| b.insts.len() + 1).sum::<usize>();
    let total: usize = (0..p.funcs.len()).map(size).sum();
    if total < 3000 && mode.as_deref() != Some("1") {
        return vec![];
    }
    // size of every top-level method's subtree, one parent walk per function
    let mut root_of = vec![None; p.funcs.len()];
    let mut sub = vec![0usize; p.funcs.len()];
    for fi in 0..p.funcs.len() {
        let mut c = Some(FuncId(fi as u32));
        let mut r = None;
        while let Some(x) = c {
            if matches!(p.funcs[x.0 as usize].kind, FuncKind::Method) {
                r = Some(x.0 as usize); // outermost method wins
            }
            c = p.funcs[x.0 as usize].parent;
        }
        root_of[fi] = r;
        if let Some(r) = r {
            sub[r] += size(fi);
        }
    }
    let min = lazy_min();
    let out: Vec<usize> = (0..p.funcs.len()).filter(|&fi| root_of[fi] == Some(fi) && sub[fi] >= min).collect();
    out
}

/// Names of the exported symbols of an emitted module.
pub struct ModuleNames {
    /// `ptr init()`: interns symbols, returns the entry `FuncMeta`.
    pub init: String,
    /// The entry function (`JdFn`).
    pub entry: String,
    /// `ptr f(ptr parent)` links an eval root to its binding's metadata
    /// and returns the address of the `i64` holding its new env, if any.
    pub eval_env: String,
}

pub fn names(opts: &EmitOpts) -> ModuleNames {
    ModuleNames {
        init: format!("{}init", opts.prefix),
        entry: format!("{}main", opts.prefix),
        eval_env: format!("{}evalenvp", opts.prefix),
    }
}

fn llty(t: Ty) -> &'static str {
    match t {
        Ty::V | Ty::I => "i64",
        Ty::P => "ptr",
        Ty::F => "double",
        Ty::Void => "void",
    }
}

fn rtfn(name: &str) -> &'static abi::RtFn {
    jdruby_abi::rtfns::all_fns().find(|f| f.name == name).unwrap_or_else(|| panic!("unknown rt fn {name}"))
}

fn bytes_lit(b: &[u8]) -> String {
    let mut s = String::from("c\"");
    for &c in b {
        if (0x20..0x7f).contains(&c) && c != b'"' && c != b'\\' {
            s.push(c as char);
        } else {
            let _ = write!(s, "\\{:02X}", c);
        }
    }
    s.push('"');
    s
}

struct ModCx<'a> {
    p: &'a Program,
    pre: String,
    trace_eager: bool,
    /// Named registers of each function, for a hook enabled mid-call.
    trace_regs: std::collections::HashMap<usize, Vec<Reg>>,
    out: String,
    /// Symbol names: program symbols followed by extra ones (env slot names).
    syms: Vec<String>,
    ncc: u32,
    nsc: u32,
    /// Per-site fstring slots of frozen literals (`@{pre}fs{i}`, 0 = not yet resolved).
    nfs: u32,
    /// Interned-value arrays to fill in init: (global, sym indices).
    sym_arrays: Vec<(String, Vec<usize>)>,
    /// Lazy modules (`EmitOpts::only`) intern / emit only what they use.
    used_syms: std::collections::BTreeSet<usize>,
    used_strs: std::collections::BTreeSet<usize>,
    /// Lazy module: functions whose meta is addressable here (inlining
    /// guards on other callees always miss).
    meta_ok: Option<Vec<usize>>,
    /// `EmitOpts::deopt`: the OSR-root field of deopt position words.
    deopt_root: Option<u64>,
    ban: Vec<(u32, u32, u32)>,
    /// Raw-double register lists of deopt stubs emitted.
    nraw: u32,
    /// Method names whose call sites rely on the unit's invalid word
    /// (`@{pre}inval`, registered with `jd_rt_assume_dep` in init).
    dep_names: std::collections::BTreeSet<usize>,
    /// Method names (symbol indices) with a unique-definition word
    /// (`@{pre}uw{i}`, from `jd_rt_name_word` in init; cg14 direct calls).
    uniq_names: std::collections::BTreeSet<usize>,
    /// Core-operator redefinition bits assumed by any function here (also
    /// registered: `jd_rt_assume_dep(word, bit)`).
    amask_all: u32,
}

impl<'a> ModCx<'a> {
    fn sym_index(&mut self, s: &str) -> usize {
        if let Some(i) = self.syms.iter().position(|x| x == s) {
            return i;
        }
        self.syms.push(s.to_string());
        self.syms.len() - 1
    }
}

pub fn emit_module(p: &Program, opts: &EmitOpts) -> String {
    let mut m = ModCx {
        p,
        pre: opts.prefix.clone(),
        trace_eager: opts.trace_eager,
        trace_regs: if opts.trace_eager {
            p.register_locals.iter().map(|(fi, locals)| {
                // The final register determines the spill buffer's size,
                // including for programs loaded from a serialized cache.
                let mut regs: Vec<_> = locals.iter().map(|(r, _)| *r).collect();
                regs.sort_unstable();
                regs.dedup();
                (*fi as usize, regs)
            }).collect()
        } else {
            Default::default()
        },
        out: String::new(),
        syms: p.symbols.clone(),
        ncc: 0,
        nsc: 0,
        nfs: 0,
        sym_arrays: vec![],
        used_syms: Default::default(),
        used_strs: Default::default(),
        meta_ok: opts.only.as_ref().map(|(_, a)| a.iter().map(|x| x.0).collect()),
        deopt_root: match (&opts.only, opts.deopt) {
            (Some((r, _)), true) => Some(if opts.osr.is_some() { *r as u64 + 1 } else { 0 }),
            _ => None,
        },
        ban: opts.ban.clone(),
        nraw: 0,
        dep_names: Default::default(),
        uniq_names: Default::default(),
        amask_all: 0,
    };
    let pre = m.pre.clone();
    let mut body = String::new();

    // Function metadata statics.
    let file = p.file.as_bytes();
    let mut head = String::new();
    let _ = writeln!(head, "; JDRuby module {}", p.file.replace('\n', " "));
    let _ = writeln!(head, "%Frame = type {{ ptr, i64, i64, i64, i64, ptr, i32, i32, i64 }}");
    let _ = writeln!(head, "%StrRef = type {{ ptr, i64 }}");
    let _ = writeln!(head, "%ParamSpec = type {{ i32, i32, i32, i32, ptr, i32, i32, i32, i32, i32 }}");
    let _ = writeln!(
        head,
        "%FuncMeta = type {{ %StrRef, ptr, i32, i8, %ParamSpec, i32, i32, ptr, ptr, ptr }}"
    );
    let _ = writeln!(head, "@{pre}file = private unnamed_addr constant [{} x i8] {}", file.len(), bytes_lit(file));
    // cg31: FuncMeta.file points at one StrRef per module
    let _ = writeln!(head, "@{pre}fileref = internal constant %StrRef {{ ptr @{pre}file, i64 {} }}", file.len());
    if opts.only.is_none() {
        for (i, s) in p.strings.iter().enumerate() {
            let _ = writeln!(head, "@{pre}str{i} = private unnamed_addr constant [{} x i8] {}", s.len(), bytes_lit(s));
        }
    }

    let roots = match opts.lazy {
        Some(_) if opts.only.is_none() && !opts.aot_main => lazy_roots(p),
        _ => vec![],
    };
    let rootset: std::collections::HashSet<usize> = roots.iter().copied().collect();
    let mut under = vec![None; p.funcs.len()];
    let mut members: std::collections::HashMap<usize, Vec<usize>> = Default::default();
    if !rootset.is_empty() {
        for (fi, u) in under.iter_mut().enumerate() {
            if let Some(r) = outer_method(p, fi).filter(|r| rootset.contains(r)) {
                *u = Some(r);
                members.entry(r).or_default().push(fi);
            }
        }
    }
    let only_set: Option<Vec<usize>> = opts.only.as_ref().map(|(r, _)| subtree(p, *r));
    // Partial compiles refer to the original function metadata. Only a
    // module that owns its metas needs to emit closure capture tables.
    let mut captures = std::collections::HashMap::new();
    let mut capture_init = String::new();
    if only_set.is_none() {
        for (fi, names) in &p.outer_names {
            captures.insert(*fi as usize, names.as_slice());
        }
    }
    for (fi, f) in p.funcs.iter().enumerate() {
        if let Some(set) = &only_set {
            if set.contains(&fi) {
                let code = FnCx::new(&mut m, fi).emit();
                let root = opts.only.as_ref().unwrap().0;
                if fi == root {
                    body.push_str(&code.replacen(&format!("define internal i64 @{pre}f{fi}("), &format!("define i64 @{pre}f{fi}("), 1));
                    if let Some(b) = opts.osr {
                        let mut c = FnCx::new(&mut m, fi);
                        c.osr = Some(b);
                        c.osr_nregs = opts.osr_nregs;
                        c.reg_entry = false;
                        c.lazy_fr = false;
                        body.push_str(&c.emit());
                    }
                } else {
                    body.push_str(&code);
                }
                if self_inline_clone(p, fi) {
                    let mut c = FnCx::new(&mut m, fi);
                    c.clone_copy = true;
                    body.push_str(&c.emit());
                }
            }
            continue;
        }
        // metadata
        let nm = f.name.as_bytes();
        let _ = writeln!(head, "@{pre}fname{fi} = private unnamed_addr constant [{} x i8] {}", nm.len(), bytes_lit(nm));
        let pr = &f.params;
        let kw_names = if pr.kw.is_empty() {
            "null".to_string()
        } else {
            let g = format!("@{pre}kw{fi}");
            let _ = writeln!(head, "{g} = internal global [{} x i64] zeroinitializer", pr.kw.len());
            m.sym_arrays.push((g.clone(), kw_perm(pr).iter().map(|&i| pr.kw[i].0 .0 as usize).collect()));
            g
        };
        let outer = captures.get(&fi).copied().unwrap_or_default();
        let writes = abi::env_write_words(p.slot_writes(fi), f.env_slots.len());
        let has_writes = writes.len() != 0;
        let env_names = if f.env_slots.is_empty() && outer.is_empty() {
            "null".to_string()
        } else {
            let g = format!("@{pre}envn{fi}");
            let slots = f.env_slots.len();
            let after_captures = slots + usize::from(!outer.is_empty()) + outer.len();
            let words = after_captures + writes.len();
            let _ = writeln!(head, "{g} = internal global [{words} x i64] zeroinitializer");
            let idx: Vec<usize> = f.env_slots.iter().map(|s| m.sym_index(s)).collect();
            m.sym_arrays.push((g.clone(), idx));
            if !outer.is_empty() {
                let _ = writeln!(capture_init, "  store i64 {}, ptr getelementptr (i64, ptr {g}, i64 {slots})", outer.len());
                for (i, (name, write, assignments)) in outer.iter().enumerate() {
                    let sym = m.sym_index(name);
                    let flags = abi::outer_var_flags(*write, *assignments);
                    let _ = writeln!(capture_init, "  %capture{fi}_{i} = or i64 %v{sym}, {flags}");
                    let _ = writeln!(capture_init, "  store i64 %capture{fi}_{i}, ptr getelementptr (i64, ptr {g}, i64 {})", slots + 1 + i);
                }
            }
            for (i, word) in writes.enumerate() {
                let _ = writeln!(capture_init, "  store i64 {word}, ptr getelementptr (i64, ptr {g}, i64 {})", after_captures + i);
            }
            g
        };
        let param_names = if pr.names.is_empty() || pr.names.len() != pr.slot_count() as usize {
            "null".to_string()
        } else {
            // ParamSpec order: keyword section permuted like the kw names
            let mut names = pr.names.clone();
            let kwbase = (pr.req + pr.opt + pr.rest as u32 + pr.post) as usize;
            let perm = kw_perm(pr);
            if kwbase + perm.len() <= names.len() {
                for (j, &k) in perm.iter().enumerate() {
                    names[kwbase + j] = pr.names[kwbase + k].clone();
                }
            }
            let g = format!("@{pre}pn{fi}");
            let _ = writeln!(head, "{g} = internal global [{} x i64] zeroinitializer", names.len());
            let idx: Vec<usize> = names.iter().map(|s| m.sym_index(s)).collect();
            m.sym_arrays.push((g.clone(), idx));
            g
        };
        let parent_meta = p.binding_parent(f).map_or_else(|| "null".to_string(), |id| format!("@{pre}meta{}", id.0));
        let mut slot = pr.req + pr.opt;
        let rest_slot = if pr.rest { slot as i32 } else { -1 };
        slot += pr.rest as u32 + pr.post + pr.kw.len() as u32;
        let kwrest_slot = if pr.kwrest { slot as i32 } else { -1 };
        slot += pr.kwrest as u32;
        let block_slot = if pr.block { slot as i32 } else { -1 };
        let mut pflags = 0u32;
        if pr.no_kwargs {
            pflags |= abi::PARAM_NO_KWARGS;
        }
        if pr.forward_all {
            pflags |= abi::PARAM_FORWARD_ALL;
        }
        if pr.autosplat {
            pflags |= abi::PARAM_BLOCK_AUTOSPLAT;
        }
        if pr.is_simple() {
            pflags |= abi::PARAM_SIMPLE;
        }
        let kind = match f.kind {
            FuncKind::Top => 0,
            FuncKind::Method => 1,
            FuncKind::Block => 2,
            FuncKind::Lambda => 3,
            FuncKind::ClassBody => 4,
            FuncKind::Eval => 5,
        };
        let kw_req = pr.kw.iter().filter(|k| k.1).count();
        let _ = writeln!(
            head,
            "@{pre}meta{fi} = internal global %FuncMeta {{ %StrRef {{ ptr @{pre}fname{fi}, i64 {} }}, ptr @{pre}fileref, i32 {}, i8 {kind}, %ParamSpec {{ i32 {}, i32 {}, i32 {}, i32 {rest_slot}, ptr {kw_names}, i32 {}, i32 {kw_req}, i32 {kwrest_slot}, i32 {block_slot}, i32 {pflags} }}, i32 {}, i32 {}, ptr {env_names}, ptr {param_names}, ptr {parent_meta} }}",
            nm.len(),
            f.line,
            pr.req,
            pr.opt,
            pr.post,
            pr.kw.len(),
            f.env_slots.len(),
            (if f.full_env { abi::FUNC_FULL_ENV } else { 0 })
                | (if !outer.is_empty() { abi::FUNC_OUTER_VARS } else { 0 })
                | (if has_writes { abi::FUNC_ENV_WRITES } else { 0 })
                | (if p.entry.is_some_and(|e| p.funcs[e.0 as usize].kind == FuncKind::Eval) { abi::FUNC_EVAL_SOURCE } else { 0 })
                | (if f.kind == FuncKind::Method && !pr.block && !pr.forward_all && !pr.uses_block { abi::FUNC_IGNORES_BLOCK } else { 0 })
                | (if jdruby_ir::blkesc::blk_noescape(p, fi, f) { abi::FUNC_BLK_NOESCAPE } else { 0 })
                | (if jdruby_ir::blkesc::blk_lazy_env(p, fi, f) { abi::FUNC_BLK_LAZY_ENV } else { 0 })
        );
        if let Some(r) = under[fi] {
            if r == fi {
                let sub = members.remove(&fi).unwrap_or_default();
                let ms: Vec<String> = sub.iter().map(|k| format!("ptr @{pre}meta{k}")).collect();
                let _ = writeln!(head, "@{pre}lz{fi} = internal global ptr null");
                let _ = writeln!(head, "@{pre}lzm{fi} = internal constant [{} x ptr] [{}]", ms.len(), ms.join(", "));
                let tok = ((opts.lazy.unwrap() as u64) << 32) | fi as u64;
                let _ = writeln!(
                    body,
                    "define internal i64 @{pre}f{fi}(ptr %th, i64 %self, i64 %argc, ptr %argv, i64 %blk, i64 %data) {{
entry:
  %p = load ptr, ptr @{pre}lz{fi}
  %z = icmp eq ptr %p, null
  br i1 %z, label %c, label %go
c:
  %q = call ptr @jd_cg_lazy(ptr %th, ptr @{pre}lz{fi}, ptr @{pre}lzm{fi}, i64 {tok})
  br label %go
go:
  %f = phi ptr [ %p, %entry ], [ %q, %c ]
  %r = musttail call i64 %f(ptr %th, i64 %self, i64 %argc, ptr %argv, i64 %blk, i64 %data)
  ret i64 %r
}}"
                );
            }
            continue;
        }
        let code = FnCx::new(&mut m, fi).emit();
        body.push_str(&code);
        if self_inline_clone(p, fi) {
            // Recursion unrolled once: self-calls of f go to an always-inline
            // copy whose own self-calls go back to f (one frame per Ruby call
            // is kept; call/return, prologue and argument passing go).
            let mut c = FnCx::new(&mut m, fi);
            c.clone_copy = true;
            body.push_str(&c.emit());
        }
    }

    // Symbol table + init.
    let nsyms = m.syms.len().max(1);
    let _ = writeln!(head, "@{pre}syms = internal global [{nsyms} x i64] zeroinitializer");
    let lean = opts.only.is_some();
    if lean {
        for &i in &m.used_strs {
            let s = &p.strings[i];
            let _ = writeln!(head, "@{pre}str{i} = private unnamed_addr constant [{} x i8] {}", s.len(), bytes_lit(s));
        }
    }
    for (i, s) in m.syms.iter().enumerate() {
        if lean && !m.used_syms.contains(&i) {
            continue;
        }
        let bytes = if let Some((b, enc)) = p.encoded_symbol(i) {
            let _ = writeln!(head, "@{pre}se{i} = private unnamed_addr constant [{} x i8] {}", enc.len(), bytes_lit(enc.as_bytes()));
            b
        } else {
            s.as_bytes()
        };
        let _ = writeln!(head, "@{pre}sn{i} = private unnamed_addr constant [{} x i8] {}", bytes.len(), bytes_lit(bytes));
    }
    for i in 0..m.ncc {
        let _ = writeln!(head, "@{pre}cc{i} = internal global [4 x i64] zeroinitializer");
    }
    for i in 0..m.nsc {
        let _ = writeln!(head, "@{pre}sc{i} = internal global [2 x i64] zeroinitializer");
    }
    for i in 0..m.nfs {
        let _ = writeln!(head, "@{pre}fs{i} = internal global i64 0");
    }
    let n = names(opts);
    let _ = writeln!(head, "@{pre}redefp = internal global ptr null");
    let _ = writeln!(head, "@{pre}serialp = internal global ptr null");
    let _ = writeln!(head, "@{pre}cserialp = internal global ptr null");
    let _ = writeln!(head, "@{pre}corep = internal global ptr null");
    let _ = writeln!(head, "@{pre}evalenv = internal global i64 0");
    let _ = writeln!(head, "@{pre}inval = internal global i32 0");
    for &i in &m.uniq_names {
        let _ = writeln!(head, "@{pre}uw{i} = internal global ptr null");
    }
    let entry = p.entry.map(|e| e.0).unwrap_or(0);
    let _ = writeln!(body, "define ptr @{pre}evalenvp(ptr %parent) {{");
    if opts.only.is_none() && p.funcs.get(entry as usize).is_some_and(|f| f.kind == FuncKind::Eval) {
        // Set the final field of the newly allocated FuncMeta before
        // publishing it. The binding and its env remain GC-managed.
        let _ = writeln!(body, "  store ptr %parent, ptr getelementptr inbounds (%FuncMeta, ptr @{pre}meta{entry}, i32 0, i32 9)");
    }
    let _ = writeln!(body, "  ret ptr @{pre}evalenv\n}}");
    let _ = writeln!(body, "define ptr @{}() {{", n.init);
    if opts.trace_eager {
        let _ = writeln!(head, "@{pre}tracep = internal global ptr null");
        // Lazy children have only a subtree's metas and refer back to
        // their parent. Publish all lexical identities once in its init.
        let metas = if only_set.is_none() {
            let n = p.funcs.len();
            let members = (0..n).map(|i| format!("ptr @{pre}meta{i}")).collect::<Vec<_>>();
            let _ = writeln!(head, "@{pre}trace_meta = internal constant [{n} x ptr] [{}]", members.join(", "));
            format!("ptr @{pre}trace_meta, i64 {n}")
        } else {
            "ptr null, i64 0".to_string()
        };
        let _ = writeln!(body, "  %trace = call ptr @jd_interp_trace_mask({metas})\n  store ptr %trace, ptr @{pre}tracep");
    }
    // The flags word is process-global; the runtime ignores `th` here.
    let _ = writeln!(body, "  %rf = call ptr @jd_rt_redef_flags(ptr null)
  store ptr %rf, ptr @{pre}redefp
  %ms = call ptr @jd_rt_method_serial(ptr null)
  store ptr %ms, ptr @{pre}serialp
  %cs = call ptr @jd_rt_const_serial(ptr null)
  store ptr %cs, ptr @{pre}cserialp
  %cc = call ptr @jd_rt_core_classes(ptr null)
  store ptr %cc, ptr @{pre}corep");
    for (i, s) in m.syms.iter().enumerate() {
        if lean && !m.used_syms.contains(&i) {
            continue;
        }
        if let Some((b, enc)) = p.encoded_symbol(i) {
            let _ = writeln!(body, "  %v{i} = call i64 @jd_rt_intern_encoded(ptr @{pre}sn{i}, i64 {}, ptr @{pre}se{i}, i64 {})", b.len(), enc.len());
        } else {
            let _ = writeln!(body, "  %v{i} = call i64 @jd_rt_intern(ptr @{pre}sn{i}, i64 {})", s.len());
        }
        let _ = writeln!(body, "  %p{i} = getelementptr inbounds [{nsyms} x i64], ptr @{pre}syms, i64 0, i64 {i}");
        let _ = writeln!(body, "  store i64 %v{i}, ptr %p{i}");
    }
    for &i in &m.dep_names {
        let _ = writeln!(body, "  call void @jd_rt_assume_dep(ptr @{pre}inval, i64 %v{i})");
    }
    for &i in &m.uniq_names {
        let _ = writeln!(body, "  %uw{i} = call ptr @jd_rt_name_word(i64 %v{i})\n  store ptr %uw{i}, ptr @{pre}uw{i}");
    }
    for k in 0..16 {
        if m.amask_all & (1 << k) != 0 {
            let _ = writeln!(body, "  call void @jd_rt_assume_dep(ptr @{pre}inval, i64 {})", 1u32 << k);
        }
    }
    for (ai, (g, idx)) in m.sym_arrays.iter().enumerate() {
        for (j, &si) in idx.iter().enumerate() {
            let _ = writeln!(body, "  %a{ai}_{j} = getelementptr inbounds i64, ptr {g}, i64 {j}");
            let _ = writeln!(body, "  store i64 %v{si}, ptr %a{ai}_{j}");
        }
    }
    body.push_str(&capture_init);
    if p.funcs.is_empty() || opts.only.is_some() {
        let _ = writeln!(body, "  ret ptr null\n}}");
    } else {
        let _ = writeln!(body, "  ret ptr @{pre}meta{entry}\n}}");
        let _ = writeln!(
            body,
            "define i64 @{}(ptr %th, i64 %self, i64 %argc, ptr %argv, i64 %blk, i64 %data) {{\n  %r = tail call i64 @{pre}f{entry}(ptr %th, i64 %self, i64 %argc, ptr %argv, i64 %blk, i64 %data)\n  ret i64 %r\n}}",
            n.entry
        );
    }
    if opts.aot_main {
        let _ = writeln!(body, "declare i32 @jdruby_aot_start(i32, ptr, ptr, ptr)");
        let _ = writeln!(
            body,
            "define i32 @main(i32 %argc, ptr %argv) {{\n  %r = call i32 @jdruby_aot_start(i32 %argc, ptr %argv, ptr @{}, ptr @{})\n  ret i32 %r\n}}",
            n.init, n.entry
        );
    }

    // Runtime declarations from the single table.
    for f in jdruby_abi::rtfns::all_fns() {
        let ps: Vec<&str> = f.params.iter().map(|&t| llty(t)).collect();
        let _ = writeln!(head, "declare {} @{}({})", llty(f.ret), f.name, ps.join(", "));
    }
    // (cg15 experiment: jd_lnk `noinline cold` instead of inlined: fib
    // compile +2 ms, fib 58 -> 65 ms, binary_trees 429 -> 516 ms: rejected)
    head.push_str(PRELUDE);
    head.push_str("declare ptr @jd_cg_lazy(ptr, ptr, ptr, i64)
");
    head.push_str(&body);
    if let Some((_, addrs)) = &opts.only {
        // metas live in the parent module
        head = subst_metas(&head, &pre, addrs);
    }
    head
}

/// Replaces `@{pre}meta{k}` by the parent's meta. cg25: as the external
/// symbol `@{pre}xm{k}` (see `ext_meta_sym`), resolved at link time, NOT as an
/// absolute address: the module text is the key of the persistent code cache
/// (oop_server.rs `cache`), and addresses (ASLR, heap) made every warm run
/// miss it (11 tier-2 compiles of every Rails boot went to the server again).
/// `JDRUBY_JIT_ABS_META=1` restores the absolute form.
fn subst_metas(text: &str, pre: &str, addrs: &[(usize, u64)]) -> String {
    let abs = std::env::var("JDRUBY_JIT_ABS_META").as_deref() == Ok("1");
    let pat = format!("@{pre}meta");
    let mut out = String::with_capacity(text.len());
    let mut used: Vec<usize> = vec![];
    let mut rest = text;
    while let Some(i) = rest.find(&pat) {
        out.push_str(&rest[..i]);
        let after = &rest[i + pat.len()..];
        let nd = after.bytes().take_while(|b| b.is_ascii_digit()).count();
        let k: usize = after[..nd].parse().unwrap_or(usize::MAX);
        match addrs.iter().find(|a| a.0 == k) {
            Some((_, a)) if abs => out.push_str(&format!("inttoptr (i64 {a} to ptr)")),
            Some(_) => {
                out.push_str(&format!("@{}", ext_meta_sym(pre, k)));
                if !used.contains(&k) {
                    used.push(k);
                }
            }
            None => out.push_str(&rest[i..i + pat.len() + nd]),
        }
        rest = &after[nd..];
    }
    out.push_str(rest);
    used.sort_unstable();
    for k in used {
        let _ = writeln!(out, "@{} = external global i8, align 8", ext_meta_sym(pre, k));
    }
    out
}

/// Name of the external symbol standing for parent meta `k` in a module
/// emitted with `EmitOpts::only` (`subst_metas`).
pub fn ext_meta_sym(pre: &str, k: usize) -> String {
    format!("{pre}xm{k}")
}

/// The text of `subst_metas` with the absolute form (in-process MCJIT,
/// which resolves no data symbols of ours).
pub fn abs_metas(text: String, opts: &EmitOpts) -> String {
    let Some((_, addrs)) = &opts.only else { return text };
    let mut t = text;
    // longest index first: `xm1` must not eat the start of `xm10`
    let mut v = addrs.clone();
    v.sort_unstable_by(|x, y| y.0.cmp(&x.0));
    for &(k, a) in &v {
        let s = ext_meta_sym(&opts.prefix, k);
        let decl = format!("@{s} = external global i8, align 8\n");
        if t.contains(&decl) {
            t = t.replace(&decl, "").replace(&format!("@{s}"), &format!("inttoptr (i64 {a} to ptr)"));
        }
    }
    t
}

/// Address for an `ext_meta_sym` name of `opts` (linker / MCJIT mapping).
pub fn ext_meta_addr(opts: &EmitOpts, name: &str) -> Option<usize> {
    let (_, addrs) = opts.only.as_ref()?;
    let k: usize = name.strip_prefix(opts.prefix.as_str())?.strip_prefix("xm")?.parse().ok()?;
    addrs.iter().find(|a| a.0 == k).map(|a| a.1 as usize)
}

const PRELUDE: &str = r#"
declare { i64, i1 } @llvm.sadd.with.overflow.i64(i64, i64)
declare { i64, i1 } @llvm.ssub.with.overflow.i64(i64, i64)
declare { i64, i1 } @llvm.smul.with.overflow.i64(i64, i64)
declare i64 @llvm.fshl.i64(i64, i64, i64)
declare ptr @llvm.frameaddress.p0(i32)
declare i64 @llvm.read_register.i64(metadata)
declare double @llvm.sqrt.f64(double)
declare void @jd_cg_count(i64)
declare i64 @jd_deopt(ptr, ptr, ptr, i64, ptr, ptr, i64, ptr) cold
declare i64 @jd_deopt_tick()
declare void @jd_guard_fail(ptr, i64) cold
declare i64 @llvm.fshr.i64(i64, i64, i64)
define internal i64 @jd_tlab_bump(ptr %th, i64 %size, i64 %flags, i64 %cls) alwaysinline {
  %tp = getelementptr inbounds i8, ptr %th, i64 40
  %tl = load ptr, ptr %tp
  %tn = icmp eq ptr %tl, null
  br i1 %tn, label %slow, label %b, !prof !0
b:
  %cur = load i64, ptr %tl
  %lp = getelementptr inbounds i8, ptr %tl, i64 8
  %lim = load i64, ptr %lp
  %end = add i64 %cur, %size
  %ok = icmp ule i64 %end, %lim
  br i1 %ok, label %fast, label %slow, !prof !2
fast:
  store i64 %end, ptr %tl
  %cp = getelementptr inbounds i8, ptr %tl, i64 16
  %cnt = load i64, ptr %cp
  %cnt1 = add i64 %cnt, 1
  store i64 %cnt1, ptr %cp
  %blk = and i64 %cur, -32768
  %off = sub i64 %cur, %blk
  %g = lshr i64 %off, 3
  %wi = lshr i64 %g, 6
  %wo = shl i64 %wi, 3
  %wa0 = add i64 %blk, 256
  %wa = add i64 %wa0, %wo
  %wp = inttoptr i64 %wa to ptr
  %bi = and i64 %g, 63
  %bit = shl i64 1, %bi
  %w = load i64, ptr %wp
  %w1 = or i64 %w, %bit
  store i64 %w1, ptr %wp
  %hp = inttoptr i64 %cur to ptr
  store i64 %flags, ptr %hp
  %clp = getelementptr inbounds i8, ptr %hp, i64 8
  store i64 %cls, ptr %clp
  ret i64 %cur
slow:
  ret i64 0
}
define internal i64 @jd_alloc_obj(ptr %th, i64 %cls, ptr %cc) noinline {
  %k = load i64, ptr %cc
  %hit = icmp eq i64 %k, %cls
  br i1 %hit, label %a, label %slow, !prof !2
a:
  %capp = getelementptr inbounds i8, ptr %cc, i64 8
  %cap = load i64, ptr %capp
  %s8 = shl i64 %cap, 3
  %size = add i64 %s8, 24
  %tp = getelementptr inbounds i8, ptr %th, i64 40
  %tl = load ptr, ptr %tp
  %tn = icmp eq ptr %tl, null
  br i1 %tn, label %slow, label %b, !prof !0
b:
  %cur = load i64, ptr %tl
  %lp = getelementptr inbounds i8, ptr %tl, i64 8
  %lim = load i64, ptr %lp
  %end = add i64 %cur, %size
  %ok = icmp ule i64 %end, %lim
  br i1 %ok, label %fast, label %slow, !prof !2
fast:
  store i64 %end, ptr %tl
  %cp = getelementptr inbounds i8, ptr %tl, i64 16
  %cnt = load i64, ptr %cp
  %cnt1 = add i64 %cnt, 1
  store i64 %cnt1, ptr %cp
  %blk = and i64 %cur, -32768
  %off = sub i64 %cur, %blk
  %g = lshr i64 %off, 3
  %wi = lshr i64 %g, 6
  %wo = shl i64 %wi, 3
  %wa0 = add i64 %blk, 256
  %wa = add i64 %wa0, %wo
  %wp = inttoptr i64 %wa to ptr
  %bi = and i64 %g, 63
  %bit = shl i64 1, %bi
  %w = load i64, ptr %wp
  %w1 = or i64 %w, %bit
  store i64 %w1, ptr %wp
  %hp = inttoptr i64 %cur to ptr
  %fl0 = shl i64 %cap, 32
  %fl = or i64 %fl0, 1
  store i64 %fl, ptr %hp
  %clp = getelementptr inbounds i8, ptr %hp, i64 8
  store i64 %cls, ptr %clp
  br label %loop
loop:
  %i = phi i64 [ 0, %fast ], [ %i1, %body ]
  %dn = icmp eq i64 %i, %cap
  br i1 %dn, label %out, label %body
body:
  %io = shl i64 %i, 3
  %so = add i64 %io, 24
  %sa = add i64 %cur, %so
  %sp = inttoptr i64 %sa to ptr
  store i64 36, ptr %sp
  %i1 = add i64 %i, 1
  br label %loop
out:
  ret i64 %cur
slow:
  %v = call i64 @jd_rt_obj_new_c(ptr %th, i64 %cls, ptr %cc)
  ret i64 %v
}
define internal i64 @jd_flo_box(ptr %th, double %d) alwaysinline {
  %b = bitcast double %d to i64
  %top0 = lshr i64 %b, 60
  %top = and i64 %top0, 7
  %t3 = sub i64 %top, 3
  %t4 = and i64 %t3, -2
  %c1 = icmp eq i64 %t4, 0
  %c2 = icmp ne i64 %b, 3458764513820540928
  %c = and i1 %c1, %c2
  br i1 %c, label %enc, label %other
enc:
  %r = call i64 @llvm.fshl.i64(i64 %b, i64 %b, i64 3)
  %r1 = and i64 %r, -2
  %r2 = or i64 %r1, 2
  ret i64 %r2
other:
  %z = icmp eq i64 %b, 0
  br i1 %z, label %zero, label %heap
zero:
  ret i64 -9223372036854775806
heap:
  %h = call i64 @jd_rt_float_new(ptr %th, double %d)
  ret i64 %h
}
define internal i64 @jd_class_of(ptr %core, i64 %v) alwaysinline {
  %lo = and i64 %v, 7
  %isp = icmp eq i64 %lo, 0
  %nz = icmp ne i64 %v, 0
  %h = and i1 %isp, %nz
  br i1 %h, label %heap, label %imm
heap:
  %p = inttoptr i64 %v to ptr
  %cp = getelementptr inbounds i8, ptr %p, i64 8
  %c = load i64, ptr %cp
  ret i64 %c
imm:
  %fx = and i64 %v, 1
  %f2 = and i64 %v, 3
  %isfl = icmp eq i64 %f2, 2
  %lb = and i64 %v, 255
  %issy = icmp eq i64 %lb, 12
  %isnil = icmp eq i64 %v, 4
  %istrue = icmp eq i64 %v, 20
  %i0 = select i1 %istrue, i64 3, i64 4
  %i1 = select i1 %isnil, i64 2, i64 %i0
  %i2 = select i1 %issy, i64 5, i64 %i1
  %i3 = select i1 %isfl, i64 1, i64 %i2
  %isfx = icmp ne i64 %fx, 0
  %i4 = select i1 %isfx, i64 0, i64 %i3
  %tp = getelementptr inbounds i64, ptr %core, i64 %i4
  %tc = load i64, ptr %tp, !invariant.load !1
  ret i64 %tc
}
define internal i64 @jd_class_of_inv(ptr %core, i64 %v) alwaysinline {
  %lo = and i64 %v, 7
  %isp = icmp eq i64 %lo, 0
  %nz = icmp ne i64 %v, 0
  %h = and i1 %isp, %nz
  br i1 %h, label %heap, label %imm, !prof !2
heap:
  %p = inttoptr i64 %v to ptr
  %cp = getelementptr inbounds i8, ptr %p, i64 8
  %c = load i64, ptr %cp, !invariant.load !1
  ret i64 %c
imm:
  %c2 = call i64 @jd_class_of(ptr %core, i64 %v)
  ret i64 %c2
}
define internal void @jd_lnk(ptr %th, ptr %fr, ptr %lk, i64 %self, i64 %data, i64 %blk, ptr %meta) alwaysinline {
  %l = load i1, ptr %lk
  br i1 %l, label %done, label %do, !prof !2
do:
  %prev = load ptr, ptr %th
  store ptr %prev, ptr %fr
  %f1 = getelementptr inbounds %Frame, ptr %fr, i32 0, i32 1
  store i64 %self, ptr %f1
  %f2 = getelementptr inbounds %Frame, ptr %fr, i32 0, i32 2
  store i64 %data, ptr %f2
  %f3 = getelementptr inbounds %Frame, ptr %fr, i32 0, i32 3
  store i64 %blk, ptr %f3
  %f4 = getelementptr inbounds %Frame, ptr %fr, i32 0, i32 4
  store i64 4, ptr %f4
  %f5 = getelementptr inbounds %Frame, ptr %fr, i32 0, i32 5
  store ptr %meta, ptr %f5
  %f7 = getelementptr inbounds %Frame, ptr %fr, i32 0, i32 7
  store i32 0, ptr %f7
  %f8 = getelementptr inbounds %Frame, ptr %fr, i32 0, i32 8
  store i64 4, ptr %f8
  store ptr %fr, ptr %th
  store i1 true, ptr %lk
  br label %done
done:
  ret void
}
define internal void @jd_unlnk(ptr %th, ptr %fr, ptr %lk) alwaysinline {
  %l = load i1, ptr %lk
  br i1 %l, label %do, label %done
do:
  %prev = load ptr, ptr %fr
  store ptr %prev, ptr %th
  br label %done
done:
  ret void
}
define internal i64 @jd_flo_box_cold(ptr %th, double %d) noinline cold {
  %r = call i64 @jd_flo_box(ptr %th, double %d)
  ret i64 %r
}
define internal double @jd_flo_unbox(i64 %v) alwaysinline {
  %z = icmp eq i64 %v, -9223372036854775806
  %b63 = lshr i64 %v, 63
  %two = sub i64 2, %b63
  %m = and i64 %v, -4
  %t = or i64 %two, %m
  %r = call i64 @llvm.fshr.i64(i64 %t, i64 %t, i64 3)
  %d = bitcast i64 %r to double
  %res = select i1 %z, double 0.0, double %d
  ret double %res
}
"#;

#[derive(Clone, Copy, PartialEq)]
enum Op {
    Add,
    Sub,
    Mul,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    Div,
    Mod,
    And,
    Or,
    Xor,
}

fn op_of(name: &str) -> Option<Op> {
    Some(match name {
        "+" => Op::Add,
        "-" => Op::Sub,
        "*" => Op::Mul,
        "<" => Op::Lt,
        "<=" => Op::Le,
        ">" => Op::Gt,
        ">=" => Op::Ge,
        "==" => Op::Eq,
        "!=" => Op::Ne,
        "/" => Op::Div,
        "%" => Op::Mod,
        "&" => Op::And,
        "|" => Op::Or,
        "^" => Op::Xor,
        _ => return None,
    })
}

struct FnCx<'m, 'a> {
    m: &'m mut ModCx<'a>,
    fi: usize,
    f: &'a Function,
    o: String,
    t: u32,
    /// Label to branch to when an instruction raises in the current block.
    exc: String,
    max_args: usize,
    nscratch: u32,
    /// yj5: frame slots `%spk{i}` for block literals built as stack procs.
    nspk: u32,
    /// The stack proc of the call being emitted (closed after the call).
    spk_live: Option<String>,
    /// cpx2: the `&blk` value of the block-pass send being emitted on the
    /// direct path (nil or a Proc, possibly a frame block: `blk_for_me`).
    bp_live: Option<String>,
    // ---- typed block versions (see jdruby_opt::types) ----
    info: Option<jdruby_opt::types::FnInfo>,
    /// Emitting a specialised version.
    spec: bool,
    /// Per register in the current version: ST_* code.
    st: Vec<u8>,
    /// (block, instruction) being emitted.
    cur: (usize, usize),
    /// Specialised versions per block: (entry key, label).
    versions: Vec<Vec<(Vec<(Reg, u8)>, String)>>,
    work: Vec<(usize, Vec<(Reg, u8)>, String)>,
    /// Out-of-line code (side exits, edge fixups), appended after the body.
    side: String,
    nx: u32,
    cc_k: u32,
    /// The current send could hit an attr accessor (name shape allows it).
    dc_attr: bool,
    /// The current send is `nil?` (0) or `!` (1): inline the builtin.
    dc_pred: Option<(SymId, u8)>,
    /// The pending call names the method being compiled: when the cache
    /// resolves to this very function, call it directly (known callee).
    dc_self: bool,
    /// The pending call is an fcall (implicit self receiver).
    dc_fcall: bool,
    /// Emitting the always-inline copy `f{fi}x` (see `self_inline_clone`).
    clone_copy: bool,
    /// Sinkable array literals (jdruby-opt escape.rs) and, once passed,
    /// their element registers by destination.
    sink: std::collections::HashSet<(usize, usize)>,
    sunk: Vec<(Reg, Vec<Reg>)>,
    has_clone: bool,
    cache_memo: std::collections::HashMap<(usize, usize, u32, u8), String>,
    /// Receiver of ivar instructions (`%self`, or an inlined callee's self).
    selfv: String,
    /// Current frame (`%fr` or the virtual frame `%ifrN` of an inlined callee).
    cur_fr: String,
    /// Frame slot current at the entry of each block (jdruby-opt inline.rs).
    frame_in: Vec<Option<u32>>,
    nslots: u32,
    /// Per block: generic copy behind scalar-replacement exits (compact code).
    cold: Vec<bool>,
    /// The body is `f{fi}r(th, self, blk, data, a0..a{req-1})` (arguments in
    /// registers, arity known); `f{fi}` is a thin `JdFn` wrapper that checks
    /// argc and loads argv. Self-recursive direct calls use `f{fi}r`.
    reg_entry: bool,
    /// The frame is filled and linked lazily (`@jd_lnk`, before the first
    /// call that could observe it): leaf paths of a method never touch it.
    lazy_fr: bool,
    /// Emitting the loop-entry variant `osr{fi}` entering this block.
    osr: Option<usize>,
    /// `EmitOpts::osr_nregs` (0 = all registers come from the interpreter).
    osr_nregs: u32,
    /// Deoptimisation to the interpreter (ADR-0003, `EmitOpts::deopt`) is on
    /// for this function: (OSR-root field, live registers before each
    /// instruction, live registers before each terminator).
    dm: Option<(u64, Vec<Vec<Vec<Reg>>>, Vec<Vec<Reg>>)>,
    /// Redefinition bits assumed clear (fast paths without per-operation
    /// checks; `redef_ok`).
    amask: u32,
    /// A call that may run Ruby code was emitted since the last assumption
    /// check.
    called: bool,
    /// Deopt stubs emitted (they use the `%dregs` spill array).
    ndeopt: u32,
    /// Shared deopt stubs by (position, frame, raw-double registers).
    stubs: std::collections::HashMap<String, String>,
    /// `JDRUBY_DEOPT_EVERY`: a forced-deopt test point before every
    /// instruction.
    forced: bool,
}

/// Deopt position reasons (jdruby-interp `DEOPT_*`).
const DEOPT_GUARD: u64 = 1;
const DEOPT_ASSUME: u64 = 2;
const DEOPT_FORCED: u64 = 3;
const DEOPT_EXIT: u64 = 4;
/// Local failures of one typed guard after which the interpreter is told
/// (`jd_guard_fail`: ban the speculation there and recompile).
const GUARD_FAILS: u32 = 64;
/// Callees that never run Ruby code (and so cannot redefine anything): no
/// assumption check after them. Everything else may (method calls, `#hash`,
/// `#to_s`, `<=>`, `method_missing`, autoload, signal handlers in the poll).
const PURE_CALLS: &[&str] = &[
    "@llvm.",
    "@jd_class_of",
    "@jd_flo_box",
    "@jd_flo_unbox",
    "@jd_lnk(",
    "@jd_unlnk(",
    "@jd_deopt",
    "@jd_guard_fail(",
    "@jd_cg_count(",
    "@jd_alloc_obj(",
    "@jd_tlab_bump(",
    "@jd_rt_write_barrier(",
    "@jd_rt_str_new(",
    "@jd_rt_array_new(",
    "@jd_rt_env_new(",
    "@jd_rt_env_frame(",
    "@jd_rt_make_proc(",
    "@jd_rt_ivar_get(",
];

/// yj7: functions whose Env may live in their native frame (same rule as
/// jdruby-interp decode: 1..=32 slots, methods and blocks; eval roots and
/// class bodies keep a heap Env).
fn stack_env_fn(f: &Function) -> bool {
    !f.env_slots.is_empty() && f.env_slots.len() <= 32 && matches!(f.kind, FuncKind::Method | FuncKind::Block | FuncKind::Lambda)
}
const STACK_ENV_SLOTS_OFF: usize = abi::ENV_SLOTS_OFFSET;

/// Inline Array layout (jdruby-runtime buf.rs GCVEC_*; obj.rs ARY_INLINE_MAX).
const ARY_INLINE_MAX: usize = 16;
use jdruby_abi::{ARY_CAP_OFFSET, ARY_INLINE_OFFSET, ARY_LEN_OFFSET, ARY_PTR_OFFSET};
/// `Kind::Array` header flags (jdruby-abi object.rs).
const KIND_ARRAY: u64 = 7;
/// `JDRUBY_NOINLALLOC=1`: always allocate literals through the runtime.
fn inline_alloc_off() -> bool {
    use std::sync::OnceLock;
    static V: OnceLock<bool> = OnceLock::new();
    *V.get_or_init(|| std::env::var_os("JDRUBY_NOINLALLOC").is_some())
}
/// yj5 `JDRUBY_STACK_PROC=1` (read at emit time): block literals passed to a
/// call are built in a frame slot (`jd_rt_stack_proc_make`); calls through
/// an inline cache pass them on only to entries that may keep them
/// (`blk_ok` byte, else `jd_rt_blk_pass`). Returns (on, check mode).
fn stack_proc_emit() -> (bool, bool) {
    use std::sync::OnceLock;
    static V: OnceLock<(bool, bool)> = OnceLock::new();
    *V.get_or_init(|| {
        let on = |k: &str| std::env::var(k).map_or(false, |v| v == "1");
        // yj6: default ON (JDRUBY_STACK_PROC=0 kills), as call.rs stack_proc_init
        (std::env::var("JDRUBY_STACK_PROC").map_or(true, |v| v != "0"), on("JDRUBY_STACK_PROC_CHECK"))
    })
}

/// cpx2 `JDRUBY_YIELD_DIRECT=0` (read at emit time): `yield` always calls
/// `jd_rt_yield`. Also off in stack-proc CHECK mode (the runtime path
/// verifies the handler's generation stamp).
fn yield_direct_emit() -> bool {
    use std::sync::OnceLock;
    static V: OnceLock<bool> = OnceLock::new();
    *V.get_or_init(|| std::env::var("JDRUBY_YIELD_DIRECT").map_or(true, |v| v != "0") && !stack_proc_emit().1)
}

/// cpx2 `JDRUBY_BLOCKPASS_DIRECT=0` (read at emit time): sends with `&blk`
/// always call `jd_rt_send`.
fn blockpass_direct_emit() -> bool {
    use std::sync::OnceLock;
    static V: OnceLock<bool> = OnceLock::new();
    *V.get_or_init(|| std::env::var("JDRUBY_BLOCKPASS_DIRECT").map_or(true, |v| v != "0") && stack_proc_emit().0 && !stack_proc_emit().1)
}

/// cpx2 `JDRUBY_BIND_INLINE=0` (read at emit time): functions with optional
/// or `&blk` parameters always call `jd_rt_bind_args`.
fn bind_inline_emit() -> bool {
    use std::sync::OnceLock;
    static V: OnceLock<bool> = OnceLock::new();
    *V.get_or_init(|| std::env::var("JDRUBY_BIND_INLINE").map_or(true, |v| v != "0"))
}

/// Use the site's polymorphic inline cache for user-defined [] and []=.
fn index_cache_emit() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("JDRUBY_INDEX_CACHE").as_deref() != Ok("0"))
}

/// Register states inside a specialised version.
const ST_UNK: u8 = 0;
/// Tagged fixnum in `%r`.
const ST_FIX: u8 = 1;
/// Raw double in `%d` only.
const ST_FLO: u8 = 2;
/// Raw double in `%d` and the same Float boxed in `%r`.
const ST_FLOB: u8 = 3;

impl<'m, 'a> FnCx<'m, 'a> {
    /// Read the current mask, including when the TracePoint was enabled
    /// by a previous Ruby call in this activation.
    fn trace_mask(&mut self) -> String {
        let mask = self.tmp();
        self.line(&format!("{mask} = load atomic i32, ptr %tracep monotonic, align 4"));
        mask
    }

    /// Every eager Ruby entry (including recursive register entries) can
    /// switch to the original HIR before arguments are bound or effects run.
    fn trace_entry(&self, o: &mut String, reg: bool) {
        let (pre, fi) = (&self.m.pre, self.fi);
        let _ = writeln!(o, "  %tracep = load ptr, ptr @{pre}tracep, !invariant.load !1
  %tm = load atomic i32, ptr %tracep monotonic, align 4
  %observed = icmp ne i32 %tm, 0
  br i1 %observed, label %trace_enter, label %compiled, !prof !0
trace_enter:");
        let args = if reg {
            let count = self.f.params.req;
            let _ = writeln!(o, "  %ta = alloca [{} x i64]", count.max(1));
            for i in 0..count {
                let _ = writeln!(o, "  %tp{i} = getelementptr inbounds i64, ptr %ta, i64 {i}\n  store i64 %a{i}, ptr %tp{i}");
            }
            format!("i64 {count}, ptr %ta")
        } else {
            "i64 %argc, ptr %argv".to_string()
        };
        let _ = writeln!(o, "  %tr = call i64 @jd_interp_trace_enter(ptr %th, i64 %self, {args}, i64 %blk, i64 %data, ptr @{pre}meta{fi}, i64 {fi})
  ret i64 %tr
compiled:");
    }

    /// A newly enabled TracePoint must bypass inlined bodies. The usual
    /// miss path performs the send with its full method or block entry.
    fn trace_inline_guard(&mut self, value: String) -> String {
        if !self.m.trace_eager {
            return value;
        }
        let mask = self.trace_mask();
        let active = self.tmp();
        let guarded = self.tmp();
        self.line(&format!("{active} = icmp ne i32 {mask}, 0"));
        self.line(&format!("{guarded} = select i1 {active}, i64 {FALSE}, i64 {value}"));
        guarded
    }

    /// Hooks can be enabled by a callee of an already compiled activation.
    /// Its register locals must survive both a callback and the final
    /// refresh of any Binding the hook kept, even after it was disabled.
    fn trace_event(&mut self, event: u32, value: &str) {
        let regs = self.m.trace_regs.get(&self.fi).cloned().unwrap_or_default();
        let line = event == abi::trace_ev::LINE;
        if !self.m.trace_eager || self.cur_fr != "%fr" || (event == 0 && regs.is_empty()) {
            return;
        }
        let mut fire = if event == 0 {
            "false".to_string()
        } else {
            let mask = self.trace_mask();
            let bits = self.tmp();
            let active = self.tmp();
            self.line(&format!("{bits} = and i32 {mask}, {event}"));
            self.line(&format!("{active} = icmp ne i32 {bits}, 0"));
            active
        };
        if !line && !regs.is_empty() {
            let binding = self.tmp();
            let saved = self.tmp();
            self.line(&format!("{binding} = load i64, ptr %trace_binding"));
            self.line(&format!("{saved} = icmp ne i64 {binding}, {NIL}"));
            let enabled = self.tmp();
            self.line(&format!("{enabled} = or i1 {fire}, {saved}"));
            fire = enabled;
        }
        let done = self.label();
        let slow = self.side_block(|s| {
            let (bi, ii) = s.cur;
            let generic = line && s.spec && !regs.is_empty();
            if generic {
                // TracePoint#binding can change a local's type. Continue
                // in the boxed version after this line, without refiring it.
                let live = s.info.as_ref().unwrap().live_at[bi][ii].clone();
                s.box_raw(&live);
            }
            let mut slots = Vec::new();
            for &reg in &regs {
                let v = s.get(reg);
                let slot = s.tmp();
                s.line(&format!("{slot} = getelementptr inbounds i64, ptr %trace_regs, i64 {reg}"));
                s.line(&format!("store i64 {v}, ptr {slot}"));
                slots.push((reg, slot));
            }
            let (buffer, count, binding) = match regs.last() {
                Some(r) => ("%trace_regs", r + 1, "%trace_binding"),
                None => ("null", 0, "null"),
            };
            let result = s.call("jd_interp_trace_event", &[
                "%th".into(), "%fr".into(), event.to_string(), value.into(), s.fi.to_string(),
                buffer.into(), count.to_string(), binding.into(),
            ]);
            if line {
                for (reg, slot) in slots {
                    let changed = s.tmp();
                    s.line(&format!("{changed} = load i64, ptr {slot}"));
                    s.line(&format!("store i64 {changed}, ptr %r{reg}"));
                }
                // This callback has already materialized the live values
                // and written back any binding changes. Even on an error
                // it must take the generic rescue/unwind path, without
                // overwriting a changed local with its old raw double.
                let spec = s.spec;
                if generic {
                    s.spec = false;
                }
                s.check(&result);
                s.spec = spec;
            } else {
                let err = s.tmp();
                let ok = s.label();
                s.line(&format!("{err} = icmp eq i64 {result}, {UNDEF}"));
                s.line(&format!("br i1 {err}, label %exit_undef, label %{ok}, !prof !0"));
                s.start(&ok);
            }
            if generic {
                s.line(&format!("br label %g{bi}_{}", ii + 1));
            } else {
                s.line(&format!("br label %{done}"));
            }
        });
        self.line(&format!("br i1 {fire}, label %{slow}, label %{done}, !prof !0"));
        self.start(&done);
    }

    fn new(m: &'m mut ModCx<'a>, fi: usize) -> Self {
        let f = &m.p.funcs[fi];
        let mut info = jdruby_opt::types::analyze(m.p, f);
        // generic copy behind scalar-replacement exits: no typed versions
        let cold = cold_blocks(f);
        for (b, &c) in cold.iter().enumerate() {
            if c {
                info.in_loop[b] = false;
            }
        }
        let on = info.worth && f.blocks.len() < 4000 && std::env::var_os("JDRUBY_NOSPEC").is_none();
        let has_clone = self_inline_clone(m.p, fi);
        let sink = jdruby_opt::escape::sinkable_arrays(m.p, f);
        let (frame_in, nslots) = frame_states(f);
        // deopt needs every live value in a register of this function:
        // no virtual frames, scalar-replaced objects or sunk arrays
        let dm = match m.deopt_root {
            Some(root)
                if (!cold.iter().any(|&c| c) || std::env::var_os("JDRUBY_DEOPT_NOSROA").is_none())
                    && sink.is_empty()
                    && !has_clone
                    && f.kind != FuncKind::Eval
                    && !jdruby_opt::types::huge(f)
                    && f.blocks.len() < (1 << 22) =>
            {
                Some((root, info.live_at.clone(), info.live_term.clone()))
            }
            _ => None,
        };
        if m.deopt_root.is_some() && std::env::var_os("JDRUBY_DEOPT_DEBUG").is_some() {
            eprintln!(
                "deopt f{fi} {}: dm={} cold={} sink={} clone={}",
                f.name,
                dm.is_some(),
                cold.iter().filter(|&&c| c).count(),
                sink.len(),
                has_clone
            );
        }
        let forced = dm.is_some() && std::env::var_os("JDRUBY_DEOPT_EVERY").is_some();
        FnCx {
            dm,
            amask: 0,
            called: false,
            ndeopt: 0,
            stubs: Default::default(),
            forced,
            m,
            fi,
            f,
            o: String::new(),
            t: 0,
            exc: "exit_undef".into(),
            max_args: 1,
            nscratch: 0,
            nspk: 0,
            spk_live: None,
            bp_live: None,
            info: if on { Some(info) } else { None },
            spec: false,
            st: vec![],
            cur: (0, 0),
            versions: vec![vec![]; f.blocks.len()],
            work: vec![],
            side: String::new(),
            nx: 0,
            cc_k: 0,
            dc_attr: true,
            dc_pred: None,
            dc_self: false,
            dc_fcall: false,
            clone_copy: false,
            sink,
            sunk: vec![],
            has_clone,
            cache_memo: Default::default(),
            selfv: "%self".into(),
            cur_fr: "%fr".into(),
            frame_in,
            nslots,
            cold,
            reg_entry: matches!(f.kind, FuncKind::Method)
                && f.params.is_simple()
                && f.params.req <= 8
                && std::env::var_os("JDRUBY_NOREGENTRY").is_none(),
            lazy_fr: matches!(f.kind, FuncKind::Method)
                && f.env_slots.is_empty()
                && !f.catches_return
                && nslots == 0
                // in a loop the link state becomes a loop-carried flag that
                // keeps self/blk/data alive: link eagerly there (nbody)
                && !has_loop(f)
                && std::env::var_os("JDRUBY_NOLAZYFR").is_none(),
            osr: None,
            osr_nregs: 0,
        }
    }
    /// Address of function `f`'s meta when this module can reference it.
    fn meta_of(&self, f: FuncId) -> Option<String> {
        match &self.m.meta_ok {
            Some(set) if !set.contains(&(f.0 as usize)) => None,
            _ => Some(format!("@{}meta{}", self.m.pre, f.0)),
        }
    }
    /// Per-site resolution cache `[key, method serial, value]` (a zeroed
    /// CallCache): the value when `key` and the serial match, else `slow(cc)`
    /// (the runtime refills the cache).
    fn resolve_cached(&mut self, key: &str, slow: impl FnOnce(&mut Self, String) -> String) -> String {
        let cc = self.new_cc();
        let w0 = self.load_field_g(&cc, 0);
        let w1 = self.load_field_g(&cc, 1);
        let ser = self.tmp();
        self.line(&format!("{ser} = load i64, ptr %serial"));
        let c0 = self.tmp();
        self.line(&format!("{c0} = icmp eq i64 {w0}, {key}"));
        let c1 = self.tmp();
        self.line(&format!("{c1} = icmp eq i64 {w1}, {ser}"));
        let ok = self.and_all(&[c0, c1]);
        let lf = self.label();
        let ls = self.label();
        let lj = self.label();
        self.line(&format!("br i1 {ok}, label %{lf}, label %{ls}, !prof !2"));
        self.start(&lf);
        let v = self.load_field_g(&cc, 2);
        self.line(&format!("br label %{lj}"));
        self.start(&ls);
        let s = slow(self, cc);
        self.line(&format!("br label %{lj}"));
        self.start(&lj);
        let p = self.tmp();
        self.line(&format!("{p} = phi i64 [ {v}, %{lf} ], [ {s}, %{ls} ]"));
        p
    }
    fn frame_name(&self, s: Option<u32>) -> String {
        match s {
            Some(k) => format!("%ifr{k}"),
            None => "%fr".into(),
        }
    }
    fn tmp(&mut self) -> String {
        self.t += 1;
        format!("%t{}", self.t)
    }
    fn label(&mut self) -> String {
        self.t += 1;
        format!("L{}", self.t)
    }
    fn line(&mut self, s: &str) {
        if self.dm.is_some() && s.contains("call ") && !PURE_CALLS.iter().any(|p| s.contains(p)) {
            self.called = true;
        }
        if self.lazy_fr
            && s.contains("call ")
            && !["@llvm.", "@jd_class_of(", "@jd_class_of_inv(", "@jd_flo_unbox(", "@jd_flo_box(", "@jd_tlab_bump("]
                .iter()
                .any(|p| s.contains(p))
        {
            // The frame is linked before anything that can observe it.
            // Slow paths that rejoin a fast path (operator fallbacks, the
            // interrupt poll) restore the link state they found, so the state
            // stays a compile-time constant on the fast paths.
            let restore = s.contains("@jd_rt_op_") || s.contains("@jd_rt_poll(") || s.contains("@jd_rt_array_new(");
            self.t += 1;
            let w = format!("%lkw{}", self.t);
            if restore {
                let _ = writeln!(self.o, "  {w} = load i1, ptr %lkd");
            }
            let _ = writeln!(self.o, "  {w}l = load i32, ptr %lineloc\n  store i32 {w}l, ptr %frline");
            let _ = writeln!(
                self.o,
                "  call void @jd_lnk(ptr %th, ptr %fr, ptr %lkd, i64 %self, i64 %data, i64 %blk, ptr @{}meta{})",
                self.m.pre,
                self.fi
            );
            self.o.push_str("  ");
            self.o.push_str(s);
            self.o.push('\n');
            if restore {
                let _ = writeln!(
                    self.o,
                    "  {w}p = load ptr, ptr %fr\n  {w}s = select i1 {w}, ptr %fr, ptr {w}p\n  store ptr {w}s, ptr %th\n  store i1 {w}, ptr %lkd"
                );
            }
            return;
        }
        self.o.push_str("  ");
        self.o.push_str(s);
        self.o.push('\n');
    }
    fn start(&mut self, l: &str) {
        let _ = writeln!(self.o, "{l}:");
    }
    fn get(&mut self, r: Reg) -> String {
        if self.spec && self.stv(r) == ST_FLO {
            let d = self.tmp();
            self.line(&format!("{d} = load double, ptr %d{r}"));
            let t = self.tmp();
            self.line(&format!("{t} = call i64 @jd_flo_box(ptr %th, double {d})"));
            return t;
        }
        let t = self.tmp();
        self.line(&format!("{t} = load i64, ptr %r{r}"));
        t
    }
    fn set(&mut self, r: Reg, v: &str) {
        self.line(&format!("store i64 {v}, ptr %r{r}"));
        self.set_st(r, ST_UNK);
    }
    fn stv(&self, r: Reg) -> u8 {
        self.st.get(r as usize).copied().unwrap_or(ST_UNK)
    }
    fn set_st(&mut self, r: Reg, v: u8) {
        if self.spec {
            let r = r as usize;
            if r >= self.st.len() {
                self.st.resize(r + 1, ST_UNK);
            }
            self.st[r] = v;
        }
    }
    fn hint(&self, r: Reg) -> jdruby_opt::types::Ty {
        match &self.info {
            Some(i) => i.hint.get(r as usize).copied().unwrap_or(jdruby_opt::types::Ty::Unknown),
            None => jdruby_opt::types::Ty::Unknown,
        }
    }
    /// Emits `f` into the side buffer (out of line) and returns its label.
    fn side_block(&mut self, f: impl FnOnce(&mut Self)) -> String {
        self.nx += 1;
        let l = format!("X{}", self.nx);
        let saved = std::mem::take(&mut self.o);
        self.start(&l);
        f(self);
        let code = std::mem::replace(&mut self.o, saved);
        self.side.push_str(&code);
        l
    }
    /// Stores the raw-only doubles among `live` boxed into `%r`.
    fn box_raw(&mut self, live: &[Reg]) {
        for &r in live {
            if self.stv(r) == ST_FLO {
                let d = self.tmp();
                self.line(&format!("{d} = load double, ptr %d{r}"));
                let t = self.tmp();
                self.line(&format!("{t} = call i64 @jd_flo_box_cold(ptr %th, double {d})"));
                self.line(&format!("store i64 {t}, ptr %r{r}"));
            }
        }
    }
    /// Side exit: continue in the generic version before the current
    /// instruction.
    fn side_exit(&mut self) -> String {
        let (b, i) = self.cur;
        let id = ((self.fi as u64) << 32) | ((b as u64) << 16) | i as u64;
        // With deopt a failed typed guard still takes this cheap local exit
        // into the generic copy; a per-point counter reports the point to
        // the interpreter once it failed GUARD_FAILS times, which bans the
        // speculation there and recompiles (`jd_guard_fail`).
        let gpos = self.dm.as_ref().map(|(root, _, _)| (root << 48) | (DEOPT_GUARD << 44) | ((b as u64) << 22) | i as u64);
        self.side_block(|s| {
            if std::env::var_os("JDRUBY_SPECSTAT").is_some() {
                s.line(&format!("call void @jd_cg_count(i64 {id})"));
            }
            if let Some(pos) = gpos {
                s.m.nraw += 1;
                let pre = s.m.pre.clone();
                let g = format!("@{pre}gf{}", s.m.nraw);
                let _ = writeln!(s.m.out, "{g} = internal global i32 0");
                let c = s.tmp();
                s.line(&format!("{c} = load i32, ptr {g}"));
                let c1 = s.tmp();
                s.line(&format!("{c1} = add i32 {c}, 1"));
                s.line(&format!("store i32 {c1}, ptr {g}"));
                let hit = s.tmp();
                s.line(&format!("{hit} = icmp eq i32 {c1}, {GUARD_FAILS}"));
                let lr = s.label();
                let lc = s.label();
                s.line(&format!("br i1 {hit}, label %{lr}, label %{lc}"));
                s.start(&lr);
                let fi = s.fi;
                s.line(&format!("call void @jd_guard_fail(ptr @{pre}meta{fi}, i64 {pos})"));
                s.line(&format!("br label %{lc}"));
                s.start(&lc);
            }
            let live = s.info.as_ref().unwrap().live_at[b][i].clone();
            s.box_raw(&live);
            s.line(&format!("br label %g{b}_{i}"));
        })
    }
    /// Out-of-line deopt stub resuming the interpreter before instruction
    /// `i` of block `b` (`i` = the block length: before its terminator):
    /// spills the live registers (raw doubles boxed; `ovr` = a register
    /// whose value is still only in an SSA value) into `%dregs`, calls
    /// `jd_deopt` and returns its result. Returns the stub's label.
    fn deopt_stub(&mut self, b: usize, i: usize, why: u64, ovr: Option<(Reg, String)>) -> String {
        let (root, la, lt) = self.dm.as_ref().unwrap();
        let mut live = if i < la[b].len() { la[b][i].clone() } else { lt[b].clone() };
        let pos = (root << 48) | (why << 44) | ((b as u64) << 22) | i as u64;
        // stubs of the same point and register states are shared
        let key = if ovr.is_none() {
            let raw: Vec<Reg> = live.iter().copied().filter(|&r| self.stv(r) == ST_FLO).collect();
            let k = format!("{pos}/{}/{raw:?}", self.cur_fr);
            if let Some(l) = self.stubs.get(&k) {
                return l.clone();
            }
            Some(k)
        } else {
            None
        };
        self.ndeopt += 1;
        let called = self.called;
        let st_saved = self.st.clone();
        let l = self.side_block(|s| {
            if let Some((r, v)) = &ovr {
                s.line(&format!("store i64 {v}, ptr %r{r}"));
                if (*r as usize) < s.st.len() {
                    s.st[*r as usize] = ST_UNK;
                }
                if !live.contains(r) {
                    live.push(*r);
                }
            }
            // raw doubles go over as bits; the interpreter boxes them
            let mut raw = vec![];
            for &r in &live {
                let v = s.tmp();
                if s.stv(r) == ST_FLO {
                    s.line(&format!("{v} = load i64, ptr %d{r}"));
                    raw.push(r);
                } else {
                    s.line(&format!("{v} = load i64, ptr %r{r}"));
                }
                let p = s.tmp();
                s.line(&format!("{p} = getelementptr inbounds i64, ptr %dregs, i64 {r}"));
                s.line(&format!("store i64 {v}, ptr {p}"));
            }
            let fi = s.fi;
            let pre = s.m.pre.clone();
            let rawg = if raw.is_empty() {
                "null".to_string()
            } else {
                // list of raw registers, terminated by u32::MAX
                s.m.nraw += 1;
                let g = format!("@{pre}draw{}", s.m.nraw);
                let items: Vec<String> = raw.iter().map(|r| format!("i32 {r}")).chain(["i32 -1".to_string()]).collect();
                let _ = writeln!(s.m.out, "{g} = internal constant [{} x i32] [{}]", items.len(), items.join(", "));
                g
            };
            let (ifrs, cur) = match s.cur_fr.strip_prefix("%ifr") {
                Some(k) => ("%ifrs".to_string(), k.to_string()),
                None => ((if s.nslots > 0 { "%ifrs" } else { "null" }).to_string(), "-1".to_string()),
            };
            let v = s.tmp();
            s.line(&format!(
                "{v} = call i64 @jd_deopt(ptr %th, ptr %fr, ptr @{pre}meta{fi}, i64 {pos}, ptr %dregs, ptr {ifrs}, i64 {cur}, ptr {rawg})"
            ));
            s.line(&format!("ret i64 {v}"));
        });
        self.st = st_saved;
        self.called = called;
        if let Some(k) = key {
            self.stubs.insert(k, l.clone());
        }
        l
    }
    /// Deopt-on-invalidation check of the registered "core operator is
    /// builtin" assumptions (`amask`, final value bound in the prologue as
    /// `%amask`) at a deopt point before (b, i).
    fn assume_check(&mut self, b: usize, i: usize, ovr: Option<(Reg, String)>) {
        let stub = self.deopt_stub(b, i, DEOPT_ASSUME, ovr);
        // the unit's invalid word (assume.rs): set by definition changes
        // of the method names and by redefinition of the operators the
        // unit assumes
        let iv = self.tmp();
        self.line(&format!("{iv} = load i32, ptr @{}inval", self.m.pre));
        let c = self.tmp();
        self.line(&format!("{c} = icmp ne i32 {iv}, 0"));
        let ok = self.label();
        self.line(&format!("br i1 {c}, label %{stub}, label %{ok}, !prof !0"));
        self.start(&ok);
        self.called = false;
    }
    /// Forced-deopt test point (`JDRUBY_DEOPT_EVERY`) before (b, i).
    fn forced_point(&mut self, b: usize, i: usize) {
        let stub = self.deopt_stub(b, i, DEOPT_FORCED, None);
        let t = self.tmp();
        self.line(&format!("{t} = call i64 @jd_deopt_tick()"));
        let c = self.tmp();
        self.line(&format!("{c} = icmp ne i64 {t}, 0"));
        let ok = self.label();
        self.line(&format!("br i1 {c}, label %{stub}, label %{ok}"));
        self.start(&ok);
    }
    /// Exception target for the current position.
    fn exc_target(&mut self) -> String {
        let e = self.exc.clone();
        if e == "exit_undef" && self.m.trace_eager && self.osr.is_none() {
            // Only body failures reach this label. Argument binding errors
            // and an exception raised by a return hook unlink directly.
            if self.spec && self.st.contains(&ST_FLO) {
                if let Some(regs) = self.m.trace_regs.get(&self.fi).cloned() {
                    return self.side_block(|s| {
                        s.box_raw(&regs);
                        s.line("br label %trace_unwind");
                    });
                }
            }
            return "trace_unwind".into();
        }
        if self.spec && e != "exit_undef" && self.st.iter().any(|&x| x == ST_FLO) {
            let h = self.f.blocks[self.cur.0].handler.unwrap().0 as usize;
            let li = &self.info.as_ref().unwrap().live_in[h];
            let live: Vec<Reg> = (0..li.len() as Reg).filter(|&r| li[r as usize]).collect();
            return self.side_block(|s| {
                s.box_raw(&live);
                s.line(&format!("br label %{e}"));
            });
        }
        e
    }
    /// Label of the specialised version of `b` for `key` (created on demand),
    /// None when the block is out of versions.
    fn version(&mut self, b: usize, key: Vec<(Reg, u8)>) -> Option<String> {
        if let Some((_, l)) = self.versions[b].iter().find(|(k, _)| *k == key) {
            return Some(l.clone());
        }
        // the untyped version (key []) is always available
        if key.is_empty() || self.versions[b].len() < jdruby_opt::types::MAX_VERSIONS {
            let l = format!("s{b}_{}", self.versions[b].len());
            self.versions[b].push((key.clone(), l.clone()));
            self.work.push((b, key, l.clone()));
            return Some(l);
        }
        None
    }
    /// With deopt, the generic copy of loop blocks (entered only from failed
    /// typed guards) uses no assumptions and has no checks after its calls:
    /// edges from it into code that relies on assumptions check them first.
    fn assumes(&self) -> bool {
        self.dm.is_some() && (self.spec || !self.info.as_ref().is_some_and(|i| i.in_loop[self.cur.0]))
    }
    fn checked_edge(&mut self, b: usize, target: String) -> String {
        let saved = self.cur;
        let l = self.side_block(|s| {
            s.cur = (b, 0);
            s.assume_check(b, 0, None);
            s.line(&format!("br label %{target}"));
        });
        self.cur = saved;
        l
    }
    /// Label to branch to for a CFG edge to block `b` from the current
    /// version.
    fn edge(&mut self, b: BlockId) -> String {
        let b = b.0 as usize;
        let in_loop = |s: &Self, x: usize| s.info.as_ref().map(|i| i.in_loop[x]).unwrap_or(false);
        if !self.spec {
            if self.dm.is_some() && self.cold[b] {
                return format!("bb{b}");
            }
            // loop entry from generic code: enter the unspecialised-key version
            // (also on back edges: re-enter after a failed speculation)
            let from_fallback = self.dm.is_some() && in_loop(self, self.cur.0);
            if in_loop(self, b) && (!in_loop(self, self.cur.0) || b <= self.cur.0) {
                let l = self.version(b, vec![]).unwrap_or_else(|| format!("bb{b}"));
                return if from_fallback && l != format!("bb{b}") { self.checked_edge(b, l) } else { l };
            }
            if from_fallback && !in_loop(self, b) {
                return self.checked_edge(b, format!("bb{b}"));
            }
            return format!("bb{b}");
        }
        let live = self.info.as_ref().unwrap().live_in[b].clone();
        let mut key = vec![];
        for (r, &x) in self.st.iter().enumerate() {
            // Only raw doubles are part of the key: Fixnum knowledge is
            // cheap to rediscover (one tag test) and keying on it would
            // multiply the versions.
            if x >= ST_FLO && live.get(r).copied().unwrap_or(false) {
                key.push((r as Reg, ST_FLO));
            }
        }
        // with deopt the generic copy of a scalar-replaced function is a
        // deopt stub per block: no typed versions of it
        let to_cold = self.dm.is_some() && self.cold[b];
        if in_loop(self, b) && !to_cold {
            if let Some(l) = self.version(b, key) {
                return l;
            }
        }
        // out of versions: box and continue in the untyped version (loop
        // blocks) or the generic code
        let target = if in_loop(self, b) && !to_cold { self.version(b, vec![]).unwrap() } else { format!("bb{b}") };
        if self.st.iter().any(|&x| x == ST_FLO) {
            let li = &self.info.as_ref().unwrap().live_in[b];
            let live: Vec<Reg> = (0..li.len() as Reg).filter(|&r| li[r as usize]).collect();
            return self.side_block(|s| {
                s.box_raw(&live);
                s.line(&format!("br label %{target}"));
            });
        }
        target
    }
    fn call(&mut self, name: &str, args: &[String]) -> String {
        let f = rtfn(name);
        assert_eq!(f.params.len(), args.len(), "arity of {name}");
        let a: Vec<String> =
            f.params.iter().zip(args).map(|(t, v)| format!("{} {}", llty(*t), v)).collect();
        if f.ret == Ty::Void {
            self.line(&format!("call void @{name}({})", a.join(", ")));
            String::new()
        } else {
            let t = self.tmp();
            self.line(&format!("{t} = call {} @{name}({})", llty(f.ret), a.join(", ")));
            t
        }
    }
    /// Branch to the exception path if `v` is UNDEF.
    fn check(&mut self, v: &str) {
        let exc = self.exc_target();
        let c = self.tmp();
        let ok = self.label();
        self.line(&format!("{c} = icmp eq i64 {v}, {UNDEF}"));
        self.line(&format!("br i1 {c}, label %{exc}, label %{ok}, !prof !0"));
        self.start(&ok);
    }
    fn sym(&mut self, s: SymId) -> String {
        self.sym_idx(s.0 as usize)
    }
    fn sym_idx(&mut self, i: usize) -> String {
        let pre = self.m.pre.clone();
        self.m.used_syms.insert(i);
        let p = self.tmp();
        let line = format!("{p} = getelementptr inbounds i64, ptr @{pre}syms, i64 {i}");
        self.line(&line);
        let t = self.tmp();
        self.line(&format!("{t} = load i64, ptr {p}, !invariant.load !1"));
        t
    }
    /// Inline caches are shared by the generic and specialised versions of
    /// the same instruction, so a cache filled by the slow path of one serves
    /// the fast path of the other.
    fn new_cc(&mut self) -> String {
        let k = (self.cur.0, self.cur.1, self.cc_k, 0u8);
        self.cc_k += 1;
        if let Some(c) = self.cache_memo.get(&k) {
            return c.clone();
        }
        self.m.ncc += 1;
        let c = format!("@{}cc{}", self.m.pre, self.m.ncc - 1);
        self.cache_memo.insert(k, c.clone());
        c
    }
    fn new_sc(&mut self) -> String {
        let k = (self.cur.0, self.cur.1, self.cc_k, 1u8);
        self.cc_k += 1;
        if let Some(c) = self.cache_memo.get(&k) {
            return c.clone();
        }
        self.m.nsc += 1;
        let c = format!("@{}sc{}", self.m.pre, self.m.nsc - 1);
        self.cache_memo.insert(k, c.clone());
        c
    }
    fn fnref(&self, f: FuncId) -> (String, String) {
        (format!("@{}f{}", self.m.pre, f.0), format!("@{}meta{}", self.m.pre, f.0))
    }
    /// Store registers into the shared argv buffer, return the pointer.
    fn argv(&mut self, regs: &[Reg]) -> String {
        if regs.is_empty() {
            return "null".into();
        }
        self.max_args = self.max_args.max(regs.len());
        for (i, &r) in regs.iter().enumerate() {
            let v = self.get(r);
            let p = self.tmp();
            self.line(&format!("{p} = getelementptr inbounds i64, ptr %argbuf, i64 {i}"));
            self.line(&format!("store i64 {v}, ptr {p}"));
        }
        "%argbuf".into()
    }
    fn flags(fl: &CallFlags) -> u64 {
        let mut x = 0;
        if fl.fcall {
            x |= abi::CALL_FCALL;
        }
        if fl.vcall {
            x |= abi::CALL_VCALL;
        }
        if fl.splat {
            x |= abi::CALL_SPLAT;
            if fl.lead != 0 {
                x |= abi::CALL_SPLAT_LEAD | (fl.lead as u64) << abi::CALL_LEAD_SHIFT;
            }
        }
        if fl.kwargs {
            x |= abi::CALL_KWARGS;
        }
        if fl.assign {
            x |= abi::CALL_ASSIGN;
        }
        x
    }
    /// Env value of the current function for blocks created here.
    fn env_for_child(&self) -> &'static str {
        if !self.f.env_slots.is_empty() {
            "%myenv"
        } else {
            "%outer"
        }
    }
    fn block_arg(&mut self, b: &Option<BlockArg>, flags: &mut u64) -> String {
        match b {
            None => NIL.to_string(),
            Some(BlockArg::Pass(r)) => {
                *flags |= abi::CALL_BLOCK_PASS;
                self.get(*r)
            }
            Some(BlockArg::Literal(fid)) => {
                let (code, meta) = self.fnref(*fid);
                let env = self.env_for_child().to_string();
                if stack_proc_emit().0 {
                    let slot = format!("%spk{}", self.nspk);
                    self.nspk += 1;
                    let v = self.call("jd_rt_stack_proc_make", &["%th".into(), "%fr".into(), code, meta, env, slot]);
                    self.spk_live = Some(v.clone());
                    return v;
                }
                self.call("jd_rt_make_proc", &["%th".into(), "%fr".into(), code, meta, env, "0".into()])
            }
        }
    }
    /// cpx2 direct yield (docs/adr/0008): `yield a, b` without splat or
    /// keywords calls the block body itself when the home method's block is
    /// a compiled Proc (code pointer set, no native function) and the stack
    /// has room: `code(th, proc.self, argc, argv, nil, proc)`, as
    /// `call_proc_full` does, without jd_rt_yield -> yield_frame ->
    /// call_proc_full (~100 instructions). An UNDEF result goes through
    /// `jd_rt_yield_ret` (break/return/next aimed at the proc). Everything
    /// else (no block, native proc, Symbol proc, stack exhausted) takes
    /// `jd_rt_yield`. Returns the unchecked result.
    fn yield_direct(&mut self, argc: usize, av: &str, fl: u64) -> String {
        let lslow = self.label();
        let lfast = self.label();
        let lund = self.label();
        let lj = self.label();
        let here = self.label();
        self.line(&format!("br label %{here}"));
        self.start(&here);
        // the block of the home method: `%blk` in a method, the enclosing
        // proc's `outer_blk` in a block body (whose `%data` is that proc)
        let blk = if matches!(self.f.kind, FuncKind::Method) {
            "%blk".to_string()
        } else {
            let lb = self.label();
            let dh = self.heap_test("%data");
            self.line(&format!("br i1 {dh}, label %{lb}, label %{lslow}, !prof !2"));
            self.start(&lb);
            let dfl = self.load_field("%data", 0);
            let dk = self.tmp();
            self.line(&format!("{dk} = and i64 {dfl}, {}", abi::KIND_MASK));
            let dp = self.tmp();
            self.line(&format!("{dp} = icmp eq i64 {dk}, {}", abi::Kind::Proc as u64));
            let lb2 = self.label();
            self.line(&format!("br i1 {dp}, label %{lb2}, label %{lslow}, !prof !2"));
            self.start(&lb2);
            self.load_field("%data", abi::PROC_OUTER_BLK_OFFSET)
        };
        let h = self.heap_test(&blk);
        let l1 = self.label();
        self.line(&format!("br i1 {h}, label %{l1}, label %{lslow}, !prof !2"));
        self.start(&l1);
        let flg = self.load_field(&blk, 0);
        let k = self.tmp();
        self.line(&format!("{k} = and i64 {flg}, {}", abi::KIND_MASK));
        let isp = self.tmp();
        self.line(&format!("{isp} = icmp eq i64 {k}, {}", abi::Kind::Proc as u64));
        let nat = self.load_field(&blk, abi::PROC_NATIVE_OFFSET);
        let nn = self.tmp();
        self.line(&format!("{nn} = icmp eq i64 {nat}, 0"));
        let code = self.load_field(&blk, abi::PROC_CODE_OFFSET);
        let hc = self.tmp();
        self.line(&format!("{hc} = icmp ne i64 {code}, 0"));
        let sp = self.tmp();
        self.line(&format!("{sp} = call i64 @llvm.read_register.i64(metadata !3)"));
        let lp = self.tmp();
        self.line(&format!("{lp} = getelementptr inbounds i8, ptr %th, i64 {THREAD_STACK_LIMIT_OFFSET}"));
        let lim = self.tmp();
        self.line(&format!("{lim} = load i64, ptr {lp}"));
        let sok = self.tmp();
        self.line(&format!("{sok} = icmp uge i64 {sp}, {lim}"));
        let ok = self.and_all(&[isp, nn, hc, sok]);
        self.line(&format!("br i1 {ok}, label %{lfast}, label %{lslow}, !prof !2"));
        self.start(&lfast);
        let kp = self.tmp();
        self.line(&format!("{kp} = getelementptr inbounds i8, ptr %th, i64 {THREAD_KW_OFFSET}"));
        self.line(&format!("store i8 0, ptr {kp}"));
        let ps = self.load_field(&blk, abi::PROC_SELF_OFFSET);
        let cp = self.tmp();
        self.line(&format!("{cp} = inttoptr i64 {code} to ptr"));
        let d = self.tmp();
        self.line(&format!("{d} = call i64 {cp}(ptr %th, i64 {ps}, i64 {argc}, ptr {av}, i64 {NIL}, i64 {blk})"));
        let u = self.tmp();
        self.line(&format!("{u} = icmp eq i64 {d}, {UNDEF}"));
        let lfast_end = self.label();
        self.line(&format!("br label %{lfast_end}"));
        self.start(&lfast_end);
        self.line(&format!("br i1 {u}, label %{lund}, label %{lj}, !prof !0"));
        self.start(&lund);
        let d2 = self.call("jd_rt_yield_ret", &["%th".into(), blk.clone()]);
        let lund_end = self.label();
        self.line(&format!("br label %{lund_end}"));
        self.start(&lund_end);
        self.line(&format!("br label %{lj}"));
        self.start(&lslow);
        let d3 = self.call("jd_rt_yield", &["%th".into(), "%fr".into(), argc.to_string(), av.to_string(), fl.to_string()]);
        let lslow_end = self.label();
        self.line(&format!("br label %{lslow_end}"));
        self.start(&lslow_end);
        self.line(&format!("br label %{lj}"));
        self.start(&lj);
        let v = self.tmp();
        self.line(&format!("{v} = phi i64 [ {d}, %{lfast_end} ], [ {d2}, %{lund_end} ], [ {d3}, %{lslow_end} ]"));
        v
    }
    /// After the call a stack proc was passed to (normal and exception
    /// return alike, before `check`): CHECK mode closes it. Without CHECK
    /// nothing is needed: the slot simply dies with the frame (or is
    /// rebuilt by the next execution of the literal).
    fn stack_proc_close(&mut self) {
        if let Some(v) = self.spk_live.take() {
            if stack_proc_emit().1 {
                self.call("jd_rt_stack_proc_exit", &[v]);
            }
        }
    }
    /// `blk` as passed to cached entry `me` (a stack proc only if `me` may
    /// receive it): inline test of the entry's `blk_ok` byte, else the
    /// runtime decides (`jd_rt_blk_pass`).
    fn blk_for_me(&mut self, me: &str, blk: &str) -> String {
        if self.spk_live.as_deref() != Some(blk) && self.bp_live.as_deref() != Some(blk) {
            return blk.to_string();
        }
        let k = self.load_byte(me, abi::ME_KIND_OFFSET + 1);
        let ok = self.tmp();
        self.line(&format!("{ok} = icmp ne i8 {k}, 0"));
        let here = self.label();
        let lslow = self.label();
        let lj = self.label();
        self.line(&format!("br label %{here}"));
        self.start(&here);
        self.line(&format!("br i1 {ok}, label %{lj}, label %{lslow}, !prof !2"));
        self.start(&lslow);
        let e = self.call("jd_rt_blk_pass", &[me.to_string(), blk.to_string()]);
        self.line(&format!("br label %{lj}"));
        self.start(&lj);
        let v = self.tmp();
        self.line(&format!("{v} = phi i64 [ {blk}, %{here} ], [ {e}, %{lslow} ]"));
        v
    }
    fn const_base(&mut self, b: ConstBase) -> String {
        match b {
            ConstBase::Lexical | ConstBase::Top => UNDEF.to_string(),
            ConstBase::Scoped(r) => self.get(r),
        }
    }
    /// Pointer to the env `depth` function-levels up.
    fn env_at(&mut self, depth: u32) -> String {
        if depth == 0 {
            if stack_env_fn(self.f) {
                return self.env_fwd("%myenv");
            }
            return "%myenv".into();
        }
        // Count env hops: ancestors 1..depth-1 that own an env.
        let mut hops = 0;
        let mut cur = self.f.parent;
        for _ in 1..depth {
            match cur {
                Some(c) => {
                    let pf = &self.m.p.funcs[c.0 as usize];
                    if !pf.env_slots.is_empty() {
                        hops += 1;
                    }
                    cur = pf.parent;
                }
                // Beyond an eval root: every outer scope is one env.
                None => hops += 1,
            }
        }
        let mut e = self.env_fwd("%outer");
        for _ in 0..hops {
            let pp = self.tmp();
            self.line(&format!("{pp} = inttoptr i64 {e} to ptr"));
            let g = self.tmp();
            self.line(&format!("{g} = getelementptr inbounds i8, ptr {pp}, i64 {}", abi::ENV_PARENT_OFFSET));
            let n = self.tmp();
            self.line(&format!("{n} = load i64, ptr {g}"));
            e = self.env_fwd(&n);
        }
        e
    }
    /// yj7: `e`, or the heap copy of a materialised frame Env (jdruby-runtime
    /// call.rs env_live: ENV_FWD = header bit 32, copy in the class word).
    fn env_fwd(&mut self, e: &str) -> String {
        let pp = self.tmp();
        self.line(&format!("{pp} = inttoptr i64 {e} to ptr"));
        let fl = self.tmp();
        self.line(&format!("{fl} = load i64, ptr {pp}"));
        let b = self.tmp();
        self.line(&format!("{b} = and i64 {fl}, {}", 1u64 << 32));
        let c = self.tmp();
        self.line(&format!("{c} = icmp ne i64 {b}, 0"));
        let cp = self.tmp();
        self.line(&format!("{cp} = getelementptr inbounds i8, ptr {pp}, i64 8"));
        let cl = self.tmp();
        self.line(&format!("{cl} = load i64, ptr {cp}"));
        let r = self.tmp();
        self.line(&format!("{r} = select i1 {c}, i64 {cl}, i64 {e}"));
        r
    }
    fn env_slot_ptr(&mut self, depth: u32, slot: u32) -> String {
        let e = self.env_at(depth);
        let pp = self.tmp();
        self.line(&format!("{pp} = inttoptr i64 {e} to ptr"));
        let g = self.tmp();
        self.line(&format!(
            "{g} = getelementptr inbounds i8, ptr {pp}, i64 {}",
            abi::ENV_SLOTS_OFFSET + 8 * slot as usize
        ));
        g
    }
    fn redef_ok(&mut self, mask: u32) -> String {
        if self.assumes() {
            // registered assumption: checked at deopt points, not here
            self.amask |= mask;
            self.m.amask_all |= mask;
            return "true".into();
        }
        let w = self.tmp();
        self.line(&format!("{w} = load i32, ptr %redef"));
        let a = self.tmp();
        self.line(&format!("{a} = and i32 {w}, {mask}"));
        let c = self.tmp();
        self.line(&format!("{c} = icmp eq i32 {a}, 0"));
        c
    }
    fn trace_exit(&mut self, v: &str) {
        self.trace_event(match self.f.kind {
            FuncKind::Method => abi::trace_ev::RETURN,
            FuncKind::Block | FuncKind::Lambda => abi::trace_ev::B_RETURN,
            FuncKind::ClassBody => abi::trace_ev::END,
            _ => 0,
        }, v);
    }
    fn leave(&mut self, v: &str) {
        self.trace_exit(v);
        if self.lazy_fr {
            // raw: not a call that needs the frame
            self.o.push_str("  call void @jd_unlnk(ptr %th, ptr %fr, ptr %lkd)\n");
        } else {
            self.line("store ptr %prevfr, ptr %th");
        }
        self.line(&format!("ret i64 {v}"));
    }

    /// Speculative operator in a specialised version (see module
    /// jdruby_opt::types). Returns false when it does not apply.
    fn spec_binop(&mut self, op: Op, dst: Reg, a: Reg, b: Reg) -> bool {
        use jdruby_opt::types::Ty;
        let arith = matches!(op, Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Mod | Op::And | Op::Or | Op::Xor);
        let float_ok = matches!(op, Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Lt | Op::Le | Op::Gt | Op::Ge);
        let fix_ok = !matches!(op, Op::Eq | Op::Ne);
        let (sa, sb) = (self.stv(a), self.stv(b));
        let (ha, hb, hd) = (self.hint(a), self.hint(b), self.hint(dst));
        let flo = |s: u8| s >= ST_FLO;
        let ef = |s: u8, h: Ty| s == ST_FIX || (s == ST_UNK && h == Ty::Fixnum);
        let want_float = float_ok
            && !(ef(sa, ha) && ef(sb, hb))
            && (flo(sa) || flo(sb) || ha == Ty::Float || hb == Ty::Float || (arith && hd == Ty::Float));
        let want_fix = !want_float
            && fix_ok
            && !flo(sa)
            && !flo(sb)
            && (sa == ST_FIX || sb == ST_FIX || ha == Ty::Fixnum || hb == Ty::Fixnum);
        if !want_float && !want_fix {
            return false;
        }
        let exit = self.side_exit();
        let mut conds: Vec<String> = vec![];
        if want_float {
            // (raw double, refine to: 0 none / ST_FLOB / ST_FIX)
            let mut ds: Vec<(String, u8)> = vec![];
            let mut int_side = false;
            for (r, s) in [(a, sa), (b, sb)] {
                let expect_fix = s == ST_FIX || (s == ST_UNK && self.hint(r) == Ty::Fixnum);
                if flo(s) {
                    let d = self.tmp();
                    self.line(&format!("{d} = load double, ptr %d{r}"));
                    ds.push((d, 0));
                } else if expect_fix {
                    // Integer op Float / Float op Integer: C-cast semantics as
                    // CRuby's fix_mul/flo_mul & co
                    int_side = true;
                    let v = self.tmp();
                    self.line(&format!("{v} = load i64, ptr %r{r}"));
                    if s != ST_FIX {
                        let c = self.tmp();
                        self.line(&format!("{c} = trunc i64 {v} to i1"));
                        conds.push(c);
                    }
                    let x = self.tmp();
                    self.line(&format!("{x} = ashr i64 {v}, 1"));
                    if !arith {
                        // exact comparison only while the conversion is exact
                        let o = self.tmp();
                        self.line(&format!("{o} = add i64 {x}, 9007199254740992"));
                        let c = self.tmp();
                        self.line(&format!("{c} = icmp ult i64 {o}, 18014398509481984"));
                        conds.push(c);
                    }
                    let d = self.tmp();
                    self.line(&format!("{d} = sitofp i64 {x} to double"));
                    ds.push((d, if s == ST_FIX { 0 } else { ST_FIX }));
                } else {
                    let v = self.tmp();
                    self.line(&format!("{v} = load i64, ptr %r{r}"));
                    let tg = self.tmp();
                    self.line(&format!("{tg} = and i64 {v}, 3"));
                    let c = self.tmp();
                    self.line(&format!("{c} = icmp eq i64 {tg}, 2"));
                    conds.push(c);
                    let d = self.tmp();
                    self.line(&format!("{d} = call double @jd_flo_unbox(i64 {v})"));
                    ds.push((d, ST_FLOB));
                }
            }
            let mut mask = if arith { abi::REDEF_FLOAT_ARITH } else { abi::REDEF_FLOAT_CMP };
            if int_side {
                mask |= if arith { abi::REDEF_INT_ARITH } else { abi::REDEF_INT_CMP };
            }
            let rok = self.redef_ok(mask);
            conds.push(rok);
            let c = self.and_all(&conds);
            let lgo = self.label();
            self.line(&format!("br i1 {c}, label %{lgo}, label %{exit}, !prof !2"));
            self.start(&lgo);
            for (i, r) in [a, b].into_iter().enumerate() {
                if ds[i].1 == ST_FLOB {
                    self.line(&format!("store double {}, ptr %d{r}", ds[i].0));
                    self.set_st(r, ST_FLOB);
                } else if ds[i].1 == ST_FIX {
                    self.set_st(r, ST_FIX);
                }
            }
            let (da, db) = (ds[0].0.clone(), ds[1].0.clone());
            if arith {
                let ins = match op {
                    Op::Add => "fadd",
                    Op::Sub => "fsub",
                    Op::Div => "fdiv",
                    _ => "fmul",
                };
                let d = self.tmp();
                self.line(&format!("{d} = {ins} double {da}, {db}"));
                self.line(&format!("store double {d}, ptr %d{dst}"));
                self.set_st(dst, ST_FLO);
            } else {
                let pred = match op {
                    Op::Lt => "olt",
                    Op::Le => "ole",
                    Op::Gt => "ogt",
                    _ => "oge",
                };
                let c = self.tmp();
                self.line(&format!("{c} = fcmp {pred} double {da}, {db}"));
                let r = self.tmp();
                self.line(&format!("{r} = select i1 {c}, i64 {TRUE}, i64 {FALSE}"));
                self.set(dst, &r);
            }
            return true;
        }
        // fixnum
        let mut vs = vec![];
        for (r, s) in [(a, sa), (b, sb)] {
            let v = self.tmp();
            self.line(&format!("{v} = load i64, ptr %r{r}"));
            if s != ST_FIX {
                let c = self.tmp();
                self.line(&format!("{c} = trunc i64 {v} to i1"));
                conds.push(c);
            }
            vs.push((v, s != ST_FIX));
        }
        let rok = self.redef_ok(if arith { abi::REDEF_INT_ARITH } else { abi::REDEF_INT_CMP });
        conds.push(rok);
        let c = self.and_all(&conds);
        let lgo = self.label();
        self.line(&format!("br i1 {c}, label %{lgo}, label %{exit}, !prof !2"));
        self.start(&lgo);
        for (i, r) in [a, b].into_iter().enumerate() {
            if vs[i].1 {
                self.set_st(r, ST_FIX);
            }
        }
        let (x, y) = (vs[0].0.clone(), vs[1].0.clone());
        let res = match op {
            Op::Add | Op::Sub | Op::Mul => {
                let ym1 = self.tmp();
                self.line(&format!("{ym1} = sub i64 {y}, 1"));
                let (intr, xx) = match op {
                    Op::Add => ("sadd", x.clone()),
                    Op::Sub => ("ssub", x.clone()),
                    _ => {
                        let t = self.tmp();
                        self.line(&format!("{t} = ashr i64 {x}, 1"));
                        ("smul", t)
                    }
                };
                let s = self.tmp();
                self.line(&format!("{s} = call {{ i64, i1 }} @llvm.{intr}.with.overflow.i64(i64 {xx}, i64 {ym1})"));
                let r0 = self.tmp();
                self.line(&format!("{r0} = extractvalue {{ i64, i1 }} {s}, 0"));
                let ov = self.tmp();
                self.line(&format!("{ov} = extractvalue {{ i64, i1 }} {s}, 1"));
                let lok = self.label();
                self.line(&format!("br i1 {ov}, label %{exit}, label %{lok}, !prof !0"));
                self.start(&lok);
                if op == Op::Mul {
                    let r = self.tmp();
                    self.line(&format!("{r} = or i64 {r0}, 1"));
                    r
                } else {
                    r0
                }
            }
            Op::And | Op::Or | Op::Xor => {
                let r = self.tmp();
                match op {
                    Op::And => self.line(&format!("{r} = and i64 {x}, {y}")),
                    Op::Or => self.line(&format!("{r} = or i64 {x}, {y}")),
                    _ => {
                        let t = self.tmp();
                        self.line(&format!("{t} = xor i64 {x}, {y}"));
                        self.line(&format!("{r} = or i64 {t}, 1"));
                    }
                }
                r
            }
            Op::Div | Op::Mod => {
                let xs = self.tmp();
                self.line(&format!("{xs} = ashr i64 {x}, 1"));
                let ys = self.tmp();
                self.line(&format!("{ys} = ashr i64 {y}, 1"));
                let z = self.tmp();
                self.line(&format!("{z} = icmp eq i64 {ys}, 0"));
                let lnz = self.label();
                self.line(&format!("br i1 {z}, label %{exit}, label %{lnz}, !prof !0"));
                self.start(&lnz);
                // floor semantics; the only overflow is MIN / -1, caught by
                // the re-tag check below
                let q = self.tmp();
                self.line(&format!("{q} = sdiv i64 {xs}, {ys}"));
                let rm = self.tmp();
                self.line(&format!("{rm} = srem i64 {xs}, {ys}"));
                let rnz = self.tmp();
                self.line(&format!("{rnz} = icmp ne i64 {rm}, 0"));
                let sx = self.tmp();
                self.line(&format!("{sx} = xor i64 {rm}, {ys}"));
                let neg = self.tmp();
                self.line(&format!("{neg} = icmp slt i64 {sx}, 0"));
                let adj = self.tmp();
                self.line(&format!("{adj} = and i1 {rnz}, {neg}"));
                let v = if op == Op::Div {
                    let a1 = self.tmp();
                    self.line(&format!("{a1} = zext i1 {adj} to i64"));
                    let q2 = self.tmp();
                    self.line(&format!("{q2} = sub i64 {q}, {a1}"));
                    q2
                } else {
                    let yy = self.tmp();
                    self.line(&format!("{yy} = select i1 {adj}, i64 {ys}, i64 0"));
                    let r2 = self.tmp();
                    self.line(&format!("{r2} = add i64 {rm}, {yy}"));
                    r2
                };
                let t = self.tmp();
                self.line(&format!("{t} = shl i64 {v}, 1"));
                let back = self.tmp();
                self.line(&format!("{back} = ashr i64 {t}, 1"));
                let fits = self.tmp();
                self.line(&format!("{fits} = icmp eq i64 {back}, {v}"));
                let tagged = self.tmp();
                self.line(&format!("{tagged} = or i64 {t}, 1"));
                let lok = self.label();
                self.line(&format!("br i1 {fits}, label %{lok}, label %{exit}, !prof !2"));
                self.start(&lok);
                tagged
            }
            _ => {
                let pred = match op {
                    Op::Lt => "slt",
                    Op::Le => "sle",
                    Op::Gt => "sgt",
                    _ => "sge",
                };
                let c = self.tmp();
                self.line(&format!("{c} = icmp {pred} i64 {x}, {y}"));
                let r = self.tmp();
                self.line(&format!("{r} = select i1 {c}, i64 {TRUE}, i64 {FALSE}"));
                r
            }
        };
        self.set(dst, &res);
        if arith {
            self.set_st(dst, ST_FIX);
        }
        true
    }
    /// `Math.sqrt(x)` inline when the site's CallCache holds the builtin
    /// singleton method `sqrt` of a Module (only `Math` has one) and `x` is a
    /// non-negative flonum; otherwise the normal send (generic version) or a
    /// side exit (specialised version).
    fn math_sqrt(&mut self, dst: Reg, recv: Reg, name: SymId, arg: Reg) {
        let r = self.get(recv);
        let cc = self.new_cc();
        let lslow = if self.spec { self.side_exit() } else { self.label() };
        let lh = self.label();
        let lm = self.label();
        let lf = self.label();
        let h = self.heap_test(&r);
        self.line(&format!("br i1 {h}, label %{lh}, label %{lslow}"));
        self.start(&lh);
        let cls = self.load_field(&r, 8);
        let w0 = self.load_field_g(&cc, 0);
        let w1 = self.load_field_g(&cc, 1);
        let ser = self.tmp();
        self.line(&format!("{ser} = load i64, ptr %serial"));
        let c0 = self.tmp();
        self.line(&format!("{c0} = icmp eq i64 {cls}, {w0}"));
        let c1 = self.tmp();
        self.line(&format!("{c1} = icmp eq i64 {w1}, {ser}"));
        let c = self.and_all(&[c0, c1]);
        self.line(&format!("br i1 {c}, label %{lm}, label %{lslow}, !prof !2"));
        self.start(&lm);
        let me = self.load_field_g(&cc, 2);
        let k = self.load_byte(&me, abi::ME_KIND_OFFSET);
        let ck = self.tmp();
        self.line(&format!("{ck} = icmp eq i8 {k}, 0"));
        let owner = self.load_field(&me, abi::ME_OWNER_OFFSET);
        let co = self.tmp();
        self.line(&format!("{co} = icmp eq i64 {owner}, {cls}"));
        let orig = self.load_field(&me, abi::ME_ORIG_NAME_OFFSET);
        let sy = self.sym(name);
        let cn = self.tmp();
        self.line(&format!("{cn} = icmp eq i64 {orig}, {sy}"));
        let fl = self.load_field(&r, 0);
        let rk = self.tmp();
        self.line(&format!("{rk} = and i64 {fl}, 255"));
        let cm = self.tmp();
        self.line(&format!("{cm} = icmp eq i64 {rk}, {}", abi::Kind::Module as u8));
        let mut conds = vec![ck, co, cn, cm];
        let d = if self.spec && self.stv(arg) >= ST_FLO {
            let d = self.tmp();
            self.line(&format!("{d} = load double, ptr %d{arg}"));
            d
        } else {
            let v = self.get(arg);
            let tg = self.tmp();
            self.line(&format!("{tg} = and i64 {v}, 3"));
            let ct = self.tmp();
            self.line(&format!("{ct} = icmp eq i64 {tg}, 2"));
            conds.push(ct);
            let d = self.tmp();
            self.line(&format!("{d} = call double @jd_flo_unbox(i64 {v})"));
            d
        };
        let nn = self.tmp();
        self.line(&format!("{nn} = fcmp oge double {d}, 0.0"));
        conds.push(nn);
        let call = self.and_all(&conds);
        self.line(&format!("br i1 {call}, label %{lf}, label %{lslow}, !prof !2"));
        self.start(&lf);
        let q = self.tmp();
        self.line(&format!("{q} = call double @llvm.sqrt.f64(double {d})"));
        if self.spec {
            self.line(&format!("store double {q}, ptr %d{dst}"));
            self.set_st(dst, ST_FLO);
            return;
        }
        let bx = self.tmp();
        self.line(&format!("{bx} = call i64 @jd_flo_box(ptr %th, double {q})"));
        let lj = self.label();
        self.line(&format!("br label %{lj}"));
        self.start(&lslow);
        let av = self.argv(&[arg]);
        let n = self.sym(name);
        let send_args = ["%th".to_string(), r.clone(), n, "1".into(), av.clone(), NIL.to_string(), "0".into(), cc.clone()];
        self.dc_attr = false;
        let v = self.direct_call(name, &r, &cc, 1, &av, &NIL.to_string(), &send_args);
        self.check(&v);
        let lcur = format!("L{}", self.t);
        self.line(&format!("br label %{lj}"));
        self.start(&lj);
        let p = self.tmp();
        self.line(&format!("{p} = phi i64 [ {bx}, %{lf} ], [ {v}, %{lcur} ]"));
        self.set(dst, &p);
    }
    /// Branches to `lfail` unless `a` is a plain Array (exact class Array);
    /// returns (pointer to the elements, len as i64).
    fn array_guard(&mut self, a: &str, lfail: &str) -> (String, String) {
        let h = self.heap_test(a);
        let l1 = self.label();
        self.line(&format!("br i1 {h}, label %{l1}, label %{lfail}"));
        self.start(&l1);
        let cls = self.load_field(a, 8);
        let ap = self.tmp();
        self.line(&format!("{ap} = getelementptr inbounds i64, ptr %core, i64 {}", abi::CC_ARRAY));
        let ac = self.tmp();
        self.line(&format!("{ac} = load i64, ptr {ap}, !invariant.load !1"));
        let c = self.tmp();
        self.line(&format!("{c} = icmp eq i64 {cls}, {ac}"));
        let l2 = self.label();
        self.line(&format!("br i1 {c}, label %{l2}, label %{lfail}, !prof !2"));
        self.start(&l2);
        let pp = self.load_field(a, ARY_PTR_OFFSET);
        let p = self.tmp();
        self.line(&format!("{p} = inttoptr i64 {pp} to ptr"));
        let p8 = self.tmp();
        self.line(&format!("{p8} = inttoptr i64 {a} to ptr"));
        let lp = self.tmp();
        self.line(&format!("{lp} = getelementptr inbounds i8, ptr {p8}, i64 {ARY_LEN_OFFSET}"));
        let l32 = self.tmp();
        self.line(&format!("{l32} = load i32, ptr {lp}"));
        let len = self.tmp();
        self.line(&format!("{len} = zext i32 {l32} to i64"));
        (p, len)
    }
    /// Inline `a[i]` / `a[i] = v` for plain Arrays and in-range fixnum
    /// indices (Array layout: jdruby-runtime buf.rs GcVec, element pointer at
    /// +24, u32 len at +32); everything else calls jd_rt_op_aref/aset.
    /// yj11 (runtime buf.rs ARY_PACK_FIX = 1 << 26, ARY_PACK_FLO = 1 << 27,
    /// both = empty Array): before an inline store of `val` into a mutable
    /// Array with header flags `fl`, drop the packed bits `val` does not fit
    /// (16-bit read-modify-write of flag bits 16..32, like jdruby_gc::fl_clear).
    fn packed_adjust(&mut self, a: &str, fl: &str, val: &str) {
        let isfx = self.tmp();
        self.line(&format!("{isfx} = trunc i64 {val} to i1"));
        let t = self.tmp();
        self.line(&format!("{t} = and i64 {val}, 3"));
        let isfl = self.tmp();
        self.line(&format!("{isfl} = icmp eq i64 {t}, 2"));
        let k1 = self.tmp();
        self.line(&format!("{k1} = select i1 {isfl}, i64 {}, i64 0", 1u64 << 27));
        let keep = self.tmp();
        self.line(&format!("{keep} = select i1 {isfx}, i64 {}, i64 {k1}", 1u64 << 26));
        let dr = self.tmp();
        self.line(&format!("{dr} = xor i64 {keep}, -1"));
        let pk = self.tmp();
        self.line(&format!("{pk} = and i64 {fl}, {}", 3u64 << 26));
        let d2 = self.tmp();
        self.line(&format!("{d2} = and i64 {pk}, {dr}"));
        // bits to drop, and not frozen
        let fz = self.tmp();
        self.line(&format!("{fz} = and i64 {fl}, {}", abi::FL_FROZEN));
        let isp = self.tmp();
        self.line(&format!("{isp} = icmp eq i64 {fz}, 0"));
        let isp2 = self.tmp();
        self.line(&format!("{isp2} = icmp ne i64 {d2}, 0"));
        let c = self.and_all(&[isp, isp2]);
        let ladj = self.label();
        let lc = self.label();
        self.line(&format!("br i1 {c}, label %{ladj}, label %{lc}, !prof !0"));
        self.start(&ladj);
        let sh = self.tmp();
        self.line(&format!("{sh} = lshr i64 {d2}, 16"));
        let d16 = self.tmp();
        self.line(&format!("{d16} = trunc i64 {sh} to i16"));
        let m16 = self.tmp();
        self.line(&format!("{m16} = xor i16 {d16}, -1"));
        let p8 = self.tmp();
        self.line(&format!("{p8} = inttoptr i64 {a} to ptr"));
        let q = self.tmp();
        self.line(&format!("{q} = getelementptr inbounds i8, ptr {p8}, i64 2"));
        let h = self.tmp();
        self.line(&format!("{h} = load volatile i16, ptr {q}"));
        let h2 = self.tmp();
        self.line(&format!("{h2} = and i16 {h}, {m16}"));
        self.line(&format!("store volatile i16 {h2}, ptr {q}"));
        self.line(&format!("br label %{lc}"));
        self.start(&lc);
    }
    /// Plain operator fallback, with the same flags as entry.rs::op_call.
    /// Use the already boxed operands (get() can allocate for a Float).
    fn operator_call(&mut self, name: SymId, recv: &str, arg: &str, extra: Option<&str>) -> String {
        let argc = if extra.is_some() { 2 } else { 1 };
        self.max_args = self.max_args.max(argc);
        self.line(&format!("store i64 {arg}, ptr %argbuf"));
        if let Some(value) = extra {
            let p = self.tmp();
            self.line(&format!("{p} = getelementptr inbounds i64, ptr %argbuf, i64 1"));
            self.line(&format!("store i64 {value}, ptr {p}"));
        }
        let cc = self.new_cc();
        let args = ["%th".into(), recv.into(), self.sym(name), argc.to_string(), "%argbuf".into(), NIL.to_string(), "0".into(), cc.clone()];
        self.dc_attr = false;
        self.dc_self = false;
        self.dc_pred = None;
        self.direct_call(name, recv, &cc, argc, "%argbuf", &NIL.to_string(), &args)
    }
    fn array_index(&mut self, a: &str, i: &str, v: Option<&str>, name: SymId) -> String {
        let lslow = self.label();
        let lj = self.label();
        let rok = self.redef_ok(abi::REDEF_ARRAY_INDEX);
        let fx = self.tmp();
        self.line(&format!("{fx} = trunc i64 {i} to i1"));
        let c = self.and_all(&[rok, fx]);
        let l0 = self.label();
        self.line(&format!("br i1 {c}, label %{l0}, label %{lslow}, !prof !2"));
        self.start(&l0);
        let (p, len) = self.array_guard(a, &lslow);
        if let Some(val) = v {
            let fl = self.load_field(a, 0);
            let fz = self.tmp();
            self.line(&format!("{fz} = and i64 {fl}, {}", abi::FL_FROZEN));
            let nf = self.tmp();
            self.line(&format!("{nf} = icmp eq i64 {fz}, 0"));
            self.packed_adjust(a, &fl, val);
            // yj9: a copy-on-write (shared) Array has cap 0: stores go
            // through jd_rt_op_aset, which copies first (runtime buf.rs)
            let p8 = self.tmp();
            self.line(&format!("{p8} = inttoptr i64 {a} to ptr"));
            let cp = self.tmp();
            self.line(&format!("{cp} = getelementptr inbounds i8, ptr {p8}, i64 {ARY_CAP_OFFSET}"));
            let cap = self.tmp();
            self.line(&format!("{cap} = load i32, ptr {cp}"));
            let own = self.tmp();
            self.line(&format!("{own} = icmp ne i32 {cap}, 0"));
            let nf = self.and_all(&[nf, own]);
            let l = self.label();
            self.line(&format!("br i1 {nf}, label %{l}, label %{lslow}"));
            self.start(&l);
        }
        let x = self.tmp();
        self.line(&format!("{x} = ashr i64 {i}, 1"));
        let neg = self.tmp();
        self.line(&format!("{neg} = icmp slt i64 {x}, 0"));
        let xl = self.tmp();
        self.line(&format!("{xl} = add i64 {x}, {len}"));
        let k = self.tmp();
        self.line(&format!("{k} = select i1 {neg}, i64 {xl}, i64 {x}"));
        let inr = self.tmp();
        self.line(&format!("{inr} = icmp ult i64 {k}, {len}"));
        let lin = self.label();
        let mut fast: Vec<(String, String)> = vec![];
        match v {
            None => {
                // out-of-range reads are nil without a call
                let lout = self.label();
                self.line(&format!("br i1 {inr}, label %{lin}, label %{lout}, !prof !2"));
                self.start(&lin);
                let ep = self.tmp();
                self.line(&format!("{ep} = getelementptr inbounds i64, ptr {p}, i64 {k}"));
                let e = self.tmp();
                self.line(&format!("{e} = load i64, ptr {ep}"));
                self.line(&format!("br label %{lj}"));
                self.start(&lout);
                // ax1: a SPARSE Array (runtime buf.rs ARY_SPARSE = 1 << 28)
                // has no inline elements: its reads ask the runtime
                let sfl = self.load_field(a, 0);
                let sb = self.tmp();
                self.line(&format!("{sb} = and i64 {sfl}, {}", 1u64 << 28));
                let sc = self.tmp();
                self.line(&format!("{sc} = icmp eq i64 {sb}, 0"));
                let lnil = self.label();
                self.line(&format!("br i1 {sc}, label %{lnil}, label %{lslow}, !prof !2"));
                self.start(&lnil);
                self.line(&format!("br label %{lj}"));
                fast.push((e, lin));
                fast.push((NIL.to_string(), lnil));
            }
            Some(val) => {
                self.line(&format!("br i1 {inr}, label %{lin}, label %{lslow}, !prof !2"));
                self.start(&lin);
                let ep = self.tmp();
                self.line(&format!("{ep} = getelementptr inbounds i64, ptr {p}, i64 {k}"));
                self.line(&format!("store i64 {val}, ptr {ep}"));
                let h = self.heap_test(val);
                let lb = self.label();
                let ld = self.label();
                self.line(&format!("br i1 {h}, label %{lb}, label %{ld}"));
                self.start(&lb);
                let ap = self.tmp();
                self.line(&format!("{ap} = inttoptr i64 {a} to ptr"));
                self.call("jd_rt_write_barrier_slot", &[ap, ep.clone(), val.to_string()]);
                self.line(&format!("br label %{ld}"));
                self.start(&ld);
                self.line(&format!("br label %{lj}"));
                fast.push((val.to_string(), ld));
            }
        }
        self.start(&lslow);
        // Keep the runtime's specialised Hash and Array operations, including
        // copy-on-write, sparse storage and growth. For other heap receivers
        // (e.g. subclasses overriding []), dispatch inline on cache hits.
        if !self.compact() && index_cache_emit() {
            let runtime = self.label();
            let heap = self.label();
            let send = self.label();
            let h = self.heap_test(a);
            self.line(&format!("br i1 {h}, label %{heap}, label %{runtime}, !prof !2"));
            self.start(&heap);
            let cls = self.load_field(a, 8);
            let hash = self.load_field_g("%core", abi::CC_HASH);
            let array = self.load_field_g("%core", abi::CC_ARRAY);
            let is_hash = self.tmp();
            let is_array = self.tmp();
            let core = self.tmp();
            self.line(&format!("{is_hash} = icmp eq i64 {cls}, {hash}"));
            self.line(&format!("{is_array} = icmp eq i64 {cls}, {array}"));
            self.line(&format!("{core} = or i1 {is_hash}, {is_array}"));
            self.line(&format!("br i1 {core}, label %{runtime}, label %{send}"));
            self.start(&send);
            let result = self.operator_call(name, a, i, v);
            self.check(&result);
            let done = format!("L{}", self.t);
            self.line(&format!("br label %{lj}"));
            // Like jd_rt_op_aset, return the RHS after a successful store.
            fast.push((v.map_or(result, str::to_owned), done));
            self.start(&runtime);
        }
        let sv = match v {
            None => self.call("jd_rt_op_aref", &["%th".into(), a.to_string(), i.to_string()]),
            Some(val) => self.call("jd_rt_op_aset", &["%th".into(), a.to_string(), i.to_string(), val.to_string()]),
        };
        self.check(&sv);
        let lcur = format!("L{}", self.t);
        self.line(&format!("br label %{lj}"));
        self.start(&lj);
        let res = self.tmp();
        let mut inc: Vec<String> = fast.iter().map(|(x, l)| format!("[ {x}, %{l} ]")).collect();
        inc.push(format!("[ {sv}, %{lcur} ]"));
        self.line(&format!("{res} = phi i64 {}", inc.join(", ")));
        res
    }
    /// `a << v`: inline append for a plain Array with spare capacity (store at
    /// ptr + 8 * len, len += 1, write barrier on the array); otherwise a send
    /// through the site's CallCache (String#<< and friends). Unchecked.
    fn array_push(&mut self, a: &str, v: &str, name: SymId) -> String {
        let lslow = self.label();
        let lj = self.label();
        let rok = self.redef_ok(abi::REDEF_ARRAY_INDEX);
        let l0 = self.label();
        self.line(&format!("br i1 {rok}, label %{l0}, label %{lslow}, !prof !2"));
        self.start(&l0);
        let (p, len) = self.array_guard(a, &lslow);
        let fl = self.load_field(a, 0);
        let fz = self.tmp();
        // (ax1: or SPARSE, 1 << 28: its pushes go through the runtime)
        self.line(&format!("{fz} = and i64 {fl}, {}", abi::FL_FROZEN | 1u64 << 28));
        let nf = self.tmp();
        self.line(&format!("{nf} = icmp eq i64 {fz}, 0"));
        self.packed_adjust(a, &fl, v);
        let p8 = self.tmp();
        self.line(&format!("{p8} = inttoptr i64 {a} to ptr"));
        let cp = self.tmp();
        self.line(&format!("{cp} = getelementptr inbounds i8, ptr {p8}, i64 {ARY_CAP_OFFSET}"));
        let cap = self.tmp();
        self.line(&format!("{cap} = load i32, ptr {cp}"));
        let cap64 = self.tmp();
        self.line(&format!("{cap64} = zext i32 {cap} to i64"));
        let room = self.tmp();
        self.line(&format!("{room} = icmp ult i64 {len}, {cap64}"));
        let ok = self.and_all(&[nf, room]);
        let lf = self.label();
        self.line(&format!("br i1 {ok}, label %{lf}, label %{lslow}, !prof !2"));
        self.start(&lf);
        let ep = self.tmp();
        self.line(&format!("{ep} = getelementptr inbounds i64, ptr {p}, i64 {len}"));
        self.line(&format!("store i64 {v}, ptr {ep}"));
        let n1 = self.tmp();
        self.line(&format!("{n1} = add i64 {len}, 1"));
        let n32 = self.tmp();
        self.line(&format!("{n32} = trunc i64 {n1} to i32"));
        let lp = self.tmp();
        self.line(&format!("{lp} = getelementptr inbounds i8, ptr {p8}, i64 {ARY_LEN_OFFSET}"));
        self.line(&format!("store i32 {n32}, ptr {lp}"));
        let h = self.heap_test(v);
        let lb = self.label();
        let ld = self.label();
        self.line(&format!("br i1 {h}, label %{lb}, label %{ld}"));
        self.start(&lb);
        self.call("jd_rt_write_barrier_slot", &[p8.clone(), ep.clone(), v.to_string()]);
        self.line(&format!("br label %{ld}"));
        self.start(&ld);
        self.line(&format!("br label %{lj}"));
        self.start(&lslow);
        let sv = self.operator_call(name, a, v, None);
        let lx = self.label();
        self.line(&format!("br label %{lx}"));
        self.start(&lx);
        self.line(&format!("br label %{lj}"));
        self.start(&lj);
        let res = self.tmp();
        self.line(&format!("{res} = phi i64 [ {a}, %{ld} ], [ {sv}, %{lx} ]"));
        res
    }
    /// `a.size` / `a.length`: inline length when the site's CallCache holds
    /// the builtin Array#size/length (identity: builtin kind, owner = Array,
    /// original name) for a plain Array; else a normal send. Unchecked result.
    fn array_size(&mut self, r: &str, name: SymId) -> String {
        let cc = self.new_cc();
        let lslow = self.label();
        let lj = self.label();
        let (_p, len) = self.array_guard(r, &lslow);
        let lg = self.label();
        let cls = self.load_field(r, 8);
        let w0 = self.load_field_g(&cc, 0);
        let w1 = self.load_field_g(&cc, 1);
        let ser = self.tmp();
        self.line(&format!("{ser} = load i64, ptr %serial"));
        let c0 = self.tmp();
        self.line(&format!("{c0} = icmp eq i64 {cls}, {w0}"));
        let c1 = self.tmp();
        self.line(&format!("{c1} = icmp eq i64 {w1}, {ser}"));
        let c = self.and_all(&[c0, c1]);
        self.line(&format!("br i1 {c}, label %{lg}, label %{lslow}, !prof !2"));
        self.start(&lg);
        let me = self.load_field_g(&cc, 2);
        let k = self.load_byte(&me, abi::ME_KIND_OFFSET);
        let ck = self.tmp();
        self.line(&format!("{ck} = icmp eq i8 {k}, 0"));
        let owner = self.load_field(&me, abi::ME_OWNER_OFFSET);
        let co = self.tmp();
        self.line(&format!("{co} = icmp eq i64 {owner}, {cls}"));
        let orig = self.load_field(&me, abi::ME_ORIG_NAME_OFFSET);
        let sy = self.sym(name);
        let cn = self.tmp();
        self.line(&format!("{cn} = icmp eq i64 {orig}, {sy}"));
        // ax1: not SPARSE (1 << 28: its length lives in the runtime table)
        let sfl = self.load_field(r, 0);
        let sb = self.tmp();
        self.line(&format!("{sb} = and i64 {sfl}, {}", 1u64 << 28));
        let ns = self.tmp();
        self.line(&format!("{ns} = icmp eq i64 {sb}, 0"));
        let ok = self.and_all(&[ck, co, cn, ns]);
        let lf = self.label();
        self.line(&format!("br i1 {ok}, label %{lf}, label %{lslow}, !prof !2"));
        self.start(&lf);
        let t = self.tmp();
        self.line(&format!("{t} = shl i64 {len}, 1"));
        let fv = self.tmp();
        self.line(&format!("{fv} = or i64 {t}, 1"));
        self.line(&format!("br label %{lj}"));
        self.start(&lslow);
        let n = self.sym(name);
        let send_args =
            ["%th".to_string(), r.to_string(), n, "0".into(), "null".into(), NIL.to_string(), "0".into(), cc.clone()];
        self.dc_attr = true;
        let v = self.direct_call(name, r, &cc, 0, "null", &NIL.to_string(), &send_args);
        let lx = self.label();
        self.line(&format!("br label %{lx}"));
        self.start(&lx);
        self.line(&format!("br label %{lj}"));
        self.start(&lj);
        let res = self.tmp();
        self.line(&format!("{res} = phi i64 [ {fv}, %{lf} ], [ {v}, %{lx} ]"));
        res
    }
    /// `[e0, ..].size` / `.length` / `.empty?` on a literal that was not
    /// allocated (escape.rs): builtin Array method -> constant; otherwise
    /// materialise the array here and send.
    fn sunk_array_call(&mut self, nm: &str, name: SymId, elems: &[Reg]) -> String {
        let n = elems.len();
        let cc = self.new_cc();
        let lslow = self.label();
        let lf = self.label();
        let lj = self.label();
        let lg = self.label();
        let ap = self.tmp();
        self.line(&format!("{ap} = getelementptr inbounds i64, ptr %core, i64 {}", abi::CC_ARRAY));
        let cls = self.tmp();
        self.line(&format!("{cls} = load i64, ptr {ap}, !invariant.load !1"));
        let w0 = self.load_field_g(&cc, 0);
        let w1 = self.load_field_g(&cc, 1);
        let ser = self.tmp();
        self.line(&format!("{ser} = load i64, ptr %serial"));
        let c0 = self.tmp();
        self.line(&format!("{c0} = icmp eq i64 {cls}, {w0}"));
        let c1 = self.tmp();
        self.line(&format!("{c1} = icmp eq i64 {w1}, {ser}"));
        let c = self.and_all(&[c0, c1]);
        self.line(&format!("br i1 {c}, label %{lg}, label %{lslow}, !prof !2"));
        self.start(&lg);
        let me = self.load_field_g(&cc, 2);
        let k = self.load_byte(&me, abi::ME_KIND_OFFSET);
        let ck = self.tmp();
        self.line(&format!("{ck} = icmp eq i8 {k}, 0"));
        let owner = self.load_field(&me, abi::ME_OWNER_OFFSET);
        let co = self.tmp();
        self.line(&format!("{co} = icmp eq i64 {owner}, {cls}"));
        let orig = self.load_field(&me, abi::ME_ORIG_NAME_OFFSET);
        let sy = self.sym(name);
        let cn = self.tmp();
        self.line(&format!("{cn} = icmp eq i64 {orig}, {sy}"));
        let ok = self.and_all(&[ck, co, cn]);
        self.line(&format!("br i1 {ok}, label %{lf}, label %{lslow}, !prof !2"));
        self.start(&lf);
        let fv = if nm == "empty?" {
            if n == 0 { TRUE } else { FALSE }.to_string()
        } else {
            ((n as i64) * 2 + 1).to_string()
        };
        self.line(&format!("br label %{lj}"));
        self.start(&lslow);
        let av = self.argv(elems);
        let a = self.call("jd_rt_array_new", &["%th".to_string(), n.to_string(), av]);
        let s = self.sym(name);
        let v = self.call("jd_rt_send", &["%th".to_string(), a, s, "0".into(), "null".into(), NIL.to_string(), "0".into(), cc]);
        let lx = self.label();
        self.line(&format!("br label %{lx}"));
        self.start(&lx);
        self.line(&format!("br label %{lj}"));
        self.start(&lj);
        let res = self.tmp();
        self.line(&format!("{res} = phi i64 [ {fv}, %{lf} ], [ {v}, %{lx} ]"));
        res
    }

    /// `[a, b, ...]` with 1..=ARY_INLINE_MAX elements: TLAB bump allocation
    /// (jdruby-abi meta.rs THREAD_TLAB_OFFSET rules) of an Array with the
    /// elements inline, laid out as `obj.rs` `ary_from_slice` does (ptr to
    /// +40, len/cap = n at +32/+36). Fresh young object: no barrier, like
    /// the runtime constructor. Slow path: `jd_rt_array_new`.
    fn ary_new_inline(&mut self, elems: &[Reg]) -> String {
        let n = elems.len();
        let vals: Vec<String> = elems.iter().map(|&r| self.get(r)).collect();
        let cp = self.tmp();
        self.line(&format!("{cp} = getelementptr inbounds i64, ptr %core, i64 {}", abi::CC_ARRAY));
        let cls = self.tmp();
        self.line(&format!("{cls} = load i64, ptr {cp}"));
        let size = ARY_INLINE_OFFSET + 8 * n;
        let p = self.tmp();
        self.line(&format!("{p} = call i64 @jd_tlab_bump(ptr %th, i64 {size}, i64 {KIND_ARRAY}, i64 {cls})"));
        let z = self.tmp();
        self.line(&format!("{z} = icmp eq i64 {p}, 0"));
        let lf = self.label();
        let ls = self.label();
        let lj = self.label();
        self.line(&format!("br i1 {z}, label %{ls}, label %{lf}, !prof !0"));
        self.start(&lf);
        let hp = self.tmp();
        self.line(&format!("{hp} = inttoptr i64 {p} to ptr"));
        let f = |s: &mut Self, off: usize, ty: &str, v: &str| {
            let a = s.tmp();
            s.line(&format!("{a} = getelementptr inbounds i8, ptr {hp}, i64 {off}"));
            s.line(&format!("store {ty} {v}, ptr {a}"));
        };
        let ip = self.tmp();
        self.line(&format!("{ip} = getelementptr inbounds i8, ptr {hp}, i64 {ARY_INLINE_OFFSET}"));
        f(self, ARY_PTR_OFFSET, "ptr", &ip);
        f(self, ARY_LEN_OFFSET, "i32", &n.to_string());
        f(self, ARY_CAP_OFFSET, "i32", &n.to_string());
        for (i, v) in vals.iter().enumerate() {
            f(self, ARY_INLINE_OFFSET + 8 * i, "i64", v);
        }
        self.line(&format!("br label %{lj}"));
        self.start(&ls);
        let av = self.argv(elems);
        let s = self.call("jd_rt_array_new", &["%th".to_string(), n.to_string(), av]);
        self.line(&format!("br label %{lj}"));
        self.start(&lj);
        let res = self.tmp();
        self.line(&format!("{res} = phi i64 [ {p}, %{lf} ], [ {s}, %{ls} ]"));
        res
    }

    fn load_field_g(&mut self, g: &str, word: usize) -> String {
        let p = self.tmp();
        self.line(&format!("{p} = getelementptr inbounds i64, ptr {g}, i64 {word}"));
        let x = self.tmp();
        self.line(&format!("{x} = load i64, ptr {p}"));
        x
    }
    fn and_all(&mut self, cs: &[String]) -> String {
        let mut c = cs[0].clone();
        for x in &cs[1..] {
            let t = self.tmp();
            self.line(&format!("{t} = and i1 {c}, {x}"));
            c = t;
        }
        c
    }

    /// Generic fallback code of a function that has specialised versions:
    /// kept small (runtime calls instead of inline fast paths) because it
    /// only runs after a failed speculation.
    fn compact(&self) -> bool {
        (!self.spec && self.info.as_ref().is_some_and(|i| i.in_loop[self.cur.0])) || self.cold[self.cur.0]
    }

    fn binop(&mut self, op: Op, name: SymId, dst: Reg, recv: Reg, arg: Reg) {
        let a = self.get(recv);
        let b = self.get(arg);
        if self.compact() && !matches!(op, Op::And | Op::Or | Op::Xor) {
            let l = self.label();
            self.line(&format!("br label %{l}"));
            let ld = self.label();
            return self.binop_slow(op, name, dst, arg, a, b, l, ld, vec![]);
        }
        let arith = matches!(op, Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Mod | Op::And | Op::Or | Op::Xor);
        let has_float = !matches!(op, Op::Mod | Op::And | Op::Or | Op::Xor);
        let (imask, fmask) = if arith {
            (abi::REDEF_INT_ARITH, abi::REDEF_FLOAT_ARITH)
        } else {
            (abi::REDEF_INT_CMP, abi::REDEF_FLOAT_CMP)
        };
        let lfix = self.label();
        let lnf = self.label();
        let lflo = self.label();
        let lslow = self.label();
        let ldone = self.label();
        let mut incoming: Vec<(String, String)> = vec![];
        // fixnum test
        let both = self.tmp();
        self.line(&format!("{both} = and i64 {a}, {b}"));
        let bit = self.tmp();
        self.line(&format!("{bit} = trunc i64 {both} to i1"));
        let rok = self.redef_ok(imask);
        let c = self.tmp();
        self.line(&format!("{c} = and i1 {bit}, {rok}"));
        self.line(&format!("br i1 {c}, label %{lfix}, label %{lnf}, !prof !2"));
        self.start(&lfix);
        match op {
            Op::Add | Op::Sub | Op::Mul => {
                let bm1 = self.tmp();
                self.line(&format!("{bm1} = sub i64 {b}, 1"));
                let s = self.tmp();
                let (intr, x) = match op {
                    Op::Add => ("sadd", a.clone()),
                    Op::Sub => ("ssub", a.clone()),
                    _ => {
                        let x = self.tmp();
                        self.line(&format!("{x} = ashr i64 {a}, 1"));
                        ("smul", x)
                    }
                };
                self.line(&format!(
                    "{s} = call {{ i64, i1 }} @llvm.{intr}.with.overflow.i64(i64 {x}, i64 {bm1})"
                ));
                let r0 = self.tmp();
                self.line(&format!("{r0} = extractvalue {{ i64, i1 }} {s}, 0"));
                let ov = self.tmp();
                self.line(&format!("{ov} = extractvalue {{ i64, i1 }} {s}, 1"));
                let r = if op == Op::Mul {
                    let r = self.tmp();
                    self.line(&format!("{r} = or i64 {r0}, 1"));
                    r
                } else {
                    r0
                };
                let lok = self.label();
                self.line(&format!("br i1 {ov}, label %{lslow}, label %{lok}, !prof !0"));
                self.start(&lok);
                incoming.push((r, lok.clone()));
                self.line(&format!("br label %{ldone}"));
            }
            Op::And | Op::Or | Op::Xor => {
                let r = self.tmp();
                match op {
                    Op::And => self.line(&format!("{r} = and i64 {a}, {b}")),
                    Op::Or => self.line(&format!("{r} = or i64 {a}, {b}")),
                    _ => {
                        let x = self.tmp();
                        self.line(&format!("{x} = xor i64 {a}, {b}"));
                        self.line(&format!("{r} = or i64 {x}, 1"));
                    }
                }
                incoming.push((r, lfix.clone()));
                self.line(&format!("br label %{ldone}"));
            }
            Op::Div | Op::Mod => {
                // Ruby floors: adjust when the remainder's sign differs.
                let x = self.tmp();
                self.line(&format!("{x} = ashr i64 {a}, 1"));
                let y = self.tmp();
                self.line(&format!("{y} = ashr i64 {b}, 1"));
                let z = self.tmp();
                self.line(&format!("{z} = icmp eq i64 {y}, 0"));
                let lnz = self.label();
                self.line(&format!("br i1 {z}, label %{lslow}, label %{lnz}, !prof !0"));
                self.start(&lnz);
                let q = self.tmp();
                self.line(&format!("{q} = sdiv i64 {x}, {y}"));
                let rm = self.tmp();
                self.line(&format!("{rm} = srem i64 {x}, {y}"));
                let rnz = self.tmp();
                self.line(&format!("{rnz} = icmp ne i64 {rm}, 0"));
                let sx = self.tmp();
                self.line(&format!("{sx} = xor i64 {rm}, {y}"));
                let neg = self.tmp();
                self.line(&format!("{neg} = icmp slt i64 {sx}, 0"));
                let adj = self.tmp();
                self.line(&format!("{adj} = and i1 {rnz}, {neg}"));
                let v = if op == Op::Div {
                    let a1 = self.tmp();
                    self.line(&format!("{a1} = zext i1 {adj} to i64"));
                    let q2 = self.tmp();
                    self.line(&format!("{q2} = sub i64 {q}, {a1}"));
                    q2
                } else {
                    let yy = self.tmp();
                    self.line(&format!("{yy} = select i1 {adj}, i64 {y}, i64 0"));
                    let r2 = self.tmp();
                    self.line(&format!("{r2} = add i64 {rm}, {yy}"));
                    r2
                };
                let t = self.tmp();
                self.line(&format!("{t} = shl i64 {v}, 1"));
                let back = self.tmp();
                self.line(&format!("{back} = ashr i64 {t}, 1"));
                let fits = self.tmp();
                self.line(&format!("{fits} = icmp eq i64 {back}, {v}"));
                let tagged = self.tmp();
                self.line(&format!("{tagged} = or i64 {t}, 1"));
                let lok = self.label();
                self.line(&format!("br i1 {fits}, label %{lok}, label %{lslow}, !prof !2"));
                self.start(&lok);
                incoming.push((tagged, lok.clone()));
                self.line(&format!("br label %{ldone}"));
            }
            _ => {
                let pred = match op {
                    Op::Lt => "slt",
                    Op::Le => "sle",
                    Op::Gt => "sgt",
                    Op::Ge => "sge",
                    Op::Eq => "eq",
                    _ => "ne",
                };
                let c = self.tmp();
                self.line(&format!("{c} = icmp {pred} i64 {a}, {b}"));
                let r = self.tmp();
                self.line(&format!("{r} = select i1 {c}, i64 {TRUE}, i64 {FALSE}"));
                incoming.push((r, lfix.clone()));
                self.line(&format!("br label %{ldone}"));
            }
        }
        // flonum test
        self.start(&lnf);
        if !has_float {
            self.line(&format!("br label %{lslow}"));
            return self.binop_slow(op, name, dst, arg, a, b, lslow, ldone, incoming);
        }
        let ta = self.tmp();
        self.line(&format!("{ta} = and i64 {a}, 3"));
        let tb = self.tmp();
        self.line(&format!("{tb} = and i64 {b}, 3"));
        let ca = self.tmp();
        self.line(&format!("{ca} = icmp eq i64 {ta}, 2"));
        let cb = self.tmp();
        self.line(&format!("{cb} = icmp eq i64 {tb}, 2"));
        let cab = self.tmp();
        self.line(&format!("{cab} = and i1 {ca}, {cb}"));
        let rok = self.redef_ok(fmask);
        let c2 = self.tmp();
        self.line(&format!("{c2} = and i1 {cab}, {rok}"));
        self.line(&format!("br i1 {c2}, label %{lflo}, label %{lslow}"));
        self.start(&lflo);
        let da = self.tmp();
        self.line(&format!("{da} = call double @jd_flo_unbox(i64 {a})"));
        let db = self.tmp();
        self.line(&format!("{db} = call double @jd_flo_unbox(i64 {b})"));
        let r = self.tmp();
        if arith {
            let ins = match op {
                Op::Add => "fadd",
                Op::Sub => "fsub",
                Op::Div => "fdiv",
                _ => "fmul",
            };
            let d = self.tmp();
            self.line(&format!("{d} = {ins} double {da}, {db}"));
            self.line(&format!("{r} = call i64 @jd_flo_box(ptr %th, double {d})"));
        } else {
            let pred = match op {
                Op::Lt => "olt",
                Op::Le => "ole",
                Op::Gt => "ogt",
                Op::Ge => "oge",
                Op::Eq => "oeq",
                _ => "une",
            };
            let c = self.tmp();
            self.line(&format!("{c} = fcmp {pred} double {da}, {db}"));
            self.line(&format!("{r} = select i1 {c}, i64 {TRUE}, i64 {FALSE}"));
        }
        incoming.push((r, lflo.clone()));
        self.line(&format!("br label %{ldone}"));
        self.binop_slow(op, name, dst, arg, a, b, lslow, ldone, incoming)
    }

    #[allow(clippy::too_many_arguments)]
    fn binop_slow(
        &mut self,
        op: Op,
        name: SymId,
        dst: Reg,
        arg: Reg,
        a: String,
        b: String,
        lslow: String,
        ldone: String,
        mut incoming: Vec<(String, String)>,
    ) {
        self.start(&lslow);
        let f = match op {
            Op::Add => Some("jd_rt_op_add"),
            Op::Sub => Some("jd_rt_op_sub"),
            Op::Mul => Some("jd_rt_op_mul"),
            Op::Div => Some("jd_rt_op_div"),
            Op::Mod => Some("jd_rt_op_mod"),
            Op::Lt => Some("jd_rt_op_lt"),
            Op::Le => Some("jd_rt_op_le"),
            Op::Gt => Some("jd_rt_op_gt"),
            Op::Ge => Some("jd_rt_op_ge"),
            Op::Eq => Some("jd_rt_op_eq"),
            Op::Ne => Some("jd_rt_op_neq"),
            Op::And | Op::Or | Op::Xor => None,
        };
        let s = match f {
            Some(f) => self.call(f, &["%th".into(), a, b]),
            None => {
                let n = self.sym(name);
                let av = self.argv(&[arg]);
                let cc = self.new_cc();
                self.call("jd_rt_send", &["%th".into(), a, n, "1".into(), av, NIL.to_string(), "0".into(), cc])
            }
        };
        self.check(&s);
        if self.assumes() {
            // the operator call may have run Ruby code: deopt point right
            // after this instruction (its result still in `s`)
            let (b, i) = self.cur;
            self.assume_check(b, i + 1, Some((dst, s.clone())));
        }
        // `check` (or `assume_check`) started a new label; find it for the phi.
        let lcur = format!("L{}", self.t);
        incoming.push((s, lcur));
        self.line(&format!("br label %{ldone}"));
        self.start(&ldone);
        let phi: Vec<String> = incoming.iter().map(|(v, l)| format!("[ {v}, %{l} ]")).collect();
        let res = self.tmp();
        self.line(&format!("{res} = phi i64 {}", phi.join(", ")));
        self.set(dst, &res);
    }

    fn not_impl(&mut self, what: &str) {
        let msg = format!("JDRuby back end: IR instruction {what} is not implemented");
        // private per-site string
        let g = format!("@{}ni{}_{}", self.m.pre, self.fi, self.t);
        self.t += 1;
        self.m.out.push_str(&format!(
            "{g} = private unnamed_addr constant [{} x i8] {}\n",
            msg.len(),
            bytes_lit(msg.as_bytes())
        ));
        let v = self.call("jd_rt_not_implemented", &["%th".into(), g, msg.len().to_string()]);
        self.check(&v);
    }

    fn inst(&mut self, i: &Inst) {
        let th = || "%th".to_string();
        let cfr = self.cur_fr.clone();
        let fr = || cfr.clone();
        match i {
            Inst::Nil(d) => self.set(*d, &NIL.to_string()),
            Inst::True(d) => self.set(*d, &TRUE.to_string()),
            Inst::False(d) => self.set(*d, &FALSE.to_string()),
            Inst::SelfVal(d) => self.set(*d, "%self"),
            Inst::Int(d, n) => {
                if abi::Value::fixable(*n) {
                    self.set(*d, &(abi::Value::fixnum(*n).0 as i64).to_string());
                    self.set_st(*d, ST_FIX);
                } else {
                    let s = n.to_string();
                    self.big(*d, s.as_bytes());
                }
            }
            Inst::BigInt(d, s) => {
                let b = self.m.p.strings[s.0 as usize].clone();
                self.big(*d, &b);
            }
            Inst::Float(d, x) => match abi::Value::flonum(*x) {
                Some(v) => {
                    self.set(*d, &(v.0 as i64).to_string());
                    if self.spec {
                        self.line(&format!("store double 0x{:016X}, ptr %d{d}", x.to_bits()));
                        self.set_st(*d, ST_FLOB);
                    }
                }
                None => {
                    let v = self.call("jd_rt_float_new", &[th(), format!("0x{:016X}", x.to_bits())]);
                    self.set(*d, &v);
                }
            },
            Inst::Sym(d, s) => {
                let v = self.sym(*s);
                self.set(*d, &v);
            }
            Inst::Str { dst, s, binary, frozen, mutable } => {
                let len = self.m.p.strings[s.0 as usize].len();
                let fl = (*binary as u32) | ((*frozen as u32) << 1) | ((*mutable as u32) << 3);
                self.m.used_strs.insert(s.0 as usize);
                let g = format!("@{}str{}", self.m.pre, s.0);
                if *frozen && fstr_cache() {
                    // frozen literal: the pinned, immortal fstring, resolved
                    // once into a per-site slot (no GC root needed: the
                    // fstring table roots it; entry.rs `fstring`)
                    let slot = format!("@{}fs{}", self.m.pre, self.m.nfs);
                    self.m.nfs += 1;
                    let l0 = self.label();
                    let ls = self.label();
                    let lj = self.label();
                    self.line(&format!("br label %{l0}"));
                    self.start(&l0);
                    let x = self.tmp();
                    self.line(&format!("{x} = load i64, ptr {slot}"));
                    let nz = self.tmp();
                    self.line(&format!("{nz} = icmp ne i64 {x}, 0"));
                    self.line(&format!("br i1 {nz}, label %{lj}, label %{ls}, !prof !2"));
                    self.start(&ls);
                    let v = self.call("jd_rt_str_new", &[th(), g, len.to_string(), fl.to_string()]);
                    self.line(&format!("store i64 {v}, ptr {slot}"));
                    self.line(&format!("br label %{lj}"));
                    self.start(&lj);
                    let p = self.tmp();
                    self.line(&format!("{p} = phi i64 [ {x}, %{l0} ], [ {v}, %{ls} ]"));
                    self.set(*dst, &p);
                    return;
                }
                let v = self.call("jd_rt_str_new", &[th(), g, len.to_string(), fl.to_string()]);
                self.set(*dst, &v);
            }
            Inst::Move { dst, src } if self.spec && self.stv(*src) != ST_UNK => {
                let x = self.stv(*src);
                if x != ST_FLO {
                    let v = self.tmp();
                    self.line(&format!("{v} = load i64, ptr %r{src}"));
                    self.line(&format!("store i64 {v}, ptr %r{dst}"));
                }
                if x >= ST_FLO {
                    let v = self.tmp();
                    self.line(&format!("{v} = load double, ptr %d{src}"));
                    self.line(&format!("store double {v}, ptr %d{dst}"));
                }
                self.set_st(*dst, x);
            }
            Inst::Move { dst, src } => {
                let v = self.get(*src);
                self.set(*dst, &v);
            }
            Inst::EnvGet { dst, depth, slot } => {
                let p = self.env_slot_ptr(*depth, *slot);
                let v = self.tmp();
                self.line(&format!("{v} = load i64, ptr {p}"));
                self.set(*dst, &v);
            }
            Inst::EnvSet { depth, slot, src } => {
                let v = self.get(*src);
                let e = self.env_at(*depth);
                let base = self.tmp();
                self.line(&format!("{base} = inttoptr i64 {e} to ptr"));
                let p = self.tmp();
                self.line(&format!(
                    "{p} = getelementptr inbounds i8, ptr {base}, i64 {}",
                    abi::ENV_SLOTS_OFFSET + 8 * *slot as usize
                ));
                self.line(&format!("store i64 {v}, ptr {p}"));
                // write barrier only for heap values (low 3 bits 0, not false)
                let lo = self.tmp();
                self.line(&format!("{lo} = and i64 {v}, 7"));
                let z = self.tmp();
                self.line(&format!("{z} = icmp eq i64 {lo}, 0"));
                let nz = self.tmp();
                self.line(&format!("{nz} = icmp ne i64 {v}, 0"));
                let h = self.tmp();
                self.line(&format!("{h} = and i1 {z}, {nz}"));
                let lb = self.label();
                let ld = self.label();
                self.line(&format!("br i1 {h}, label %{lb}, label %{ld}"));
                self.start(&lb);
                self.call("jd_rt_write_barrier", &[base, v]);
                self.line(&format!("br label %{ld}"));
                self.start(&ld);
            }
            Inst::IvarGet { dst, name } if self.compact() => {
                let c = self.new_sc();
                let n = self.sym(*name);
                let v = self.call("jd_rt_ivar_get", &[th(), self.selfv.clone(), n, c]);
                self.check(&v);
                self.set(*dst, &v);
            }
            Inst::IvarSet { name, src } if self.compact() => {
                let s = self.get(*src);
                let c = self.new_sc();
                let n = self.sym(*name);
                let v = self.call("jd_rt_ivar_set", &[th(), self.selfv.clone(), n, s, c]);
                self.check(&v);
            }
            Inst::IvarGet { dst, name } => {
                let c = self.new_sc();
                let (lf, ls, slotp) = self.ivar_guard(&c, false);
                self.start(&lf);
                let raw = self.tmp();
                self.line(&format!("{raw} = load i64, ptr {slotp}"));
                let u = self.tmp();
                self.line(&format!("{u} = icmp eq i64 {raw}, {UNDEF}"));
                let fv = self.tmp();
                self.line(&format!("{fv} = select i1 {u}, i64 {NIL}, i64 {raw}"));
                let lj = self.label();
                self.line(&format!("br label %{lj}"));
                self.start(&ls);
                let n = self.sym(*name);
                let v = self.call("jd_rt_ivar_get", &[th(), self.selfv.clone(), n, c]);
                self.check(&v);
                let lcur = format!("L{}", self.t);
                self.line(&format!("br label %{lj}"));
                self.start(&lj);
                let p = self.tmp();
                self.line(&format!("{p} = phi i64 [ {fv}, %{lf} ], [ {v}, %{lcur} ]"));
                self.set(*dst, &p);
            }
            Inst::IvarSet { name, src } => {
                let s = self.get(*src);
                let c = self.new_sc();
                let (lf, ls, slotp) = self.ivar_guard(&c, true);
                let lj = self.label();
                self.start(&lf);
                self.line(&format!("store i64 {s}, ptr {slotp}"));
                let h = self.heap_test(&s);
                let lb = self.label();
                self.line(&format!("br i1 {h}, label %{lb}, label %{lj}"));
                self.start(&lb);
                let sp = self.tmp();
                self.line(&format!("{sp} = inttoptr i64 {} to ptr", self.selfv));
                self.call("jd_rt_write_barrier", &[sp, s.clone()]);
                self.line(&format!("br label %{lj}"));
                self.start(&ls);
                let n = self.sym(*name);
                let v = self.call("jd_rt_ivar_set", &[th(), self.selfv.clone(), n, s, c]);
                self.check(&v);
                self.line(&format!("br label %{lj}"));
                self.start(&lj);
            }
            Inst::GvarGet { dst, name } => {
                let n = self.sym(*name);
                let v = self.call("jd_rt_gvar_get", &[th(), n]);
                self.check(&v);
                self.set(*dst, &v);
            }
            Inst::GvarSet { name, src } => {
                let n = self.sym(*name);
                let s = self.get(*src);
                let v = self.call("jd_rt_gvar_set", &[th(), n, s]);
                self.check(&v);
            }
            Inst::CvarGet { dst, name } => {
                let n = self.sym(*name);
                let v = self.call("jd_rt_cvar_get", &[th(), fr(), n]);
                self.check(&v);
                self.set(*dst, &v);
            }
            Inst::CvarSet { name, src } => {
                let n = self.sym(*name);
                let s = self.get(*src);
                let v = self.call("jd_rt_cvar_set", &[th(), fr(), n, s]);
                self.check(&v);
            }
            Inst::ConstGet { dst, base, name } => {
                let n = self.sym(*name);
                let v = match base {
                    ConstBase::Lexical => {
                        // inline cache hit: words = [const serial, value]
                        let c = self.new_sc();
                        let csp = self.tmp();
                        self.line(&format!("{csp} = load ptr, ptr @{}cserialp, !invariant.load !1", self.m.pre));
                        let cs = self.tmp();
                        self.line(&format!("{cs} = load i64, ptr {csp}"));
                        let w0 = self.load_field_g(&c, 0);
                        let w1 = self.load_field_g(&c, 1);
                        let e = self.tmp();
                        self.line(&format!("{e} = icmp eq i64 {w0}, {cs}"));
                        let nz = self.tmp();
                        self.line(&format!("{nz} = icmp ne i64 {w1}, 0"));
                        let ok = self.and_all(&[e, nz]);
                        let lh = self.label();
                        let lm = self.label();
                        let lj = self.label();
                        let cur = self.label();
                        self.line(&format!("br label %{cur}"));
                        self.start(&cur);
                        self.line(&format!("br i1 {ok}, label %{lh}, label %{lm}, !prof !2"));
                        self.start(&lm);
                        let v = self.call("jd_rt_const_get", &[th(), fr(), n, c]);
                        let lm2 = self.label();
                        self.line(&format!("br label %{lm2}"));
                        self.start(&lm2);
                        self.line(&format!("br label %{lj}"));
                        self.start(&lh);
                        self.line(&format!("br label %{lj}"));
                        self.start(&lj);
                        let r = self.tmp();
                        self.line(&format!("{r} = phi i64 [ {w1}, %{lh} ], [ {v}, %{lm2} ]"));
                        r
                    }
                    ConstBase::Top => self.call("jd_rt_const_get_top", &[th(), n]),
                    ConstBase::Scoped(r) => {
                        let b = self.get(*r);
                        self.call("jd_rt_const_get_from", &[th(), b, n])
                    }
                };
                self.check(&v);
                self.set(*dst, &v);
            }
            Inst::ConstSet { base, name, src } => {
                let b = self.const_base(*base);
                let n = self.sym(*name);
                let s = self.get(*src);
                let v = self.call("jd_rt_const_set", &[th(), fr(), b, n, s]);
                self.check(&v);
            }
            Inst::SpecialGet { dst, which } => {
                let (k, n) = special(*which);
                let v = self.call("jd_rt_special_get", &[th(), fr(), k.to_string(), n.to_string()]);
                self.check(&v);
                self.set(*dst, &v);
            }
            Inst::SpecialSet { which, src } => {
                let (k, _) = special(*which);
                let s = self.get(*src);
                let v = self.call("jd_rt_special_set", &[th(), fr(), k.to_string(), s]);
                self.check(&v);
            }
            Inst::Send { dst, recv, name, args, blk, flags } => {
                let nm = self.m.p.symbols[name.0 as usize].clone();
                if nm == jdruby_opt::envdemote::ITER_OK {
                    // envdemote guard: no core iterator name redefined
                    let w = self.tmp();
                    self.line(&format!("{w} = load i32, ptr %redef"));
                    let a = self.tmp();
                    self.line(&format!("{a} = and i32 {w}, {}", abi::REDEF_CORE_ITER));
                    let c = self.tmp();
                    self.line(&format!("{c} = icmp eq i32 {a}, 0"));
                    let r = self.tmp();
                    self.line(&format!("{r} = select i1 {c}, i64 {TRUE}, i64 {FALSE}"));
                    self.set(*dst, &r);
                    return;
                }
                if let Some(k) = self.sunk.iter().position(|x| x.0 == *recv) {
                    let (_, elems) = self.sunk.remove(k);
                    let v = self.sunk_array_call(&nm, *name, &elems);
                    self.check(&v);
                    self.set(*dst, &v);
                    return;
                }
                if let (Some(op), 1, None, false, false) =
                    (op_of(&nm), args.len(), blk, flags.splat, flags.kwargs)
                {
                    if self.spec && self.spec_binop(op, *dst, *recv, args[0]) {
                        return;
                    }
                    self.binop(op, *name, *dst, *recv, args[0]);
                    return;
                }
                // Index / append operators: the runtime entry inlines the
                // Array/Hash case and falls back to full dispatch.
                let plain = blk.is_none() && !flags.splat && !flags.kwargs;
                let opfn = match (nm.as_str(), args.len()) {
                    ("[]", 1) if plain => Some("jd_rt_op_aref"),
                    ("[]=", 2) if plain => Some("jd_rt_op_aset"),
                    ("<<", 1) if plain => Some("jd_rt_op_lshift"),
                    _ => None,
                };
                if nm == "sqrt" && args.len() == 1 && plain && jdruby_opt::types::is_math(self.m.p, self.f, *recv) {
                    self.math_sqrt(*dst, *recv, *name, args[0]);
                    return;
                }
                if opfn == Some("jd_rt_op_lshift") && !self.compact() {
                    let a = self.get(*recv);
                    let v = self.get(args[0]);
                    let res = self.array_push(&a, &v, *name);
                    self.check(&res);
                    self.set(*dst, &res);
                    return;
                }
                if opfn == Some("jd_rt_op_aref") || opfn == Some("jd_rt_op_aset") {
                    let a = self.get(*recv);
                    let i = self.get(args[0]);
                    let v = if args.len() == 2 { Some(self.get(args[1])) } else { None };
                    let res = self.array_index(&a, &i, v.as_deref(), *name);
                    self.set(*dst, &res);
                    return;
                }
                if (nm == "size" || nm == "length") && args.is_empty() && plain {
                    let r = self.get(*recv);
                    let res = self.array_size(&r, *name);
                    self.check(&res);
                    self.set(*dst, &res);
                    return;
                }
                if let Some(f) = opfn {
                    let mut a = vec!["%th".to_string(), self.get(*recv)];
                    for r in args {
                        let v = self.get(*r);
                        a.push(v);
                    }
                    let v = self.call(f, &a);
                    self.check(&v);
                    self.set(*dst, &v);
                    return;
                }
                let mut fl = Self::flags(flags);
                let b = self.block_arg(blk, &mut fl);
                let r = self.get(*recv);
                let n = self.sym(*name);
                let av = self.argv(args);
                let cc = self.new_cc();
                let direct = fl & (abi::CALL_SPLAT | abi::CALL_KWARGS | abi::CALL_BLOCK_PASS) == 0;
                let send_args = [th(), r.clone(), n, args.len().to_string(), av.clone(), b.clone(), fl.to_string(), cc.clone()];
                self.dc_attr = match args.len() {
                    0 => !nm.ends_with(['?', '!', '=']) && nm.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_'),
                    1 => nm.ends_with('=') && nm.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_'),
                    _ => false,
                };
                self.dc_pred = match (nm.as_str(), args.len(), blk.is_none()) {
                    ("nil?", 0, true) => Some((*name, 0)),
                    ("!", 0, true) => Some((*name, 1)),
                    _ => None,
                };
                self.dc_self = matches!(self.f.kind, FuncKind::Method) && self.f.name == nm;
                self.dc_fcall = flags.fcall;
                let v = if direct && !self.compact() {
                    self.direct_call(*name, &r, &cc, args.len(), &av, &b, &send_args)
                } else if fl & (abi::CALL_SPLAT | abi::CALL_KWARGS) == 0 && !self.compact() && blockpass_direct_emit() {
                    // cpx2: `f(a, &blk)` with blk nil or a Proc (all but a
                    // few of the ~2.4k block-pass sends of a Rails request):
                    // the cached direct call, as for a send without flags
                    // (send_flags only converts the block; a frame block is
                    // passed on only to entries that may receive it:
                    // blk_for_me). Anything else: jd_rt_send.
                    let isn = self.tmp();
                    self.line(&format!("{isn} = icmp eq i64 {b}, {NIL}"));
                    let lchk = self.label();
                    let ld = self.label();
                    let ls = self.label();
                    let lj = self.label();
                    self.line(&format!("br i1 {isn}, label %{ld}, label %{lchk}"));
                    self.start(&lchk);
                    let h = self.heap_test(&b);
                    let lk = self.label();
                    self.line(&format!("br i1 {h}, label %{lk}, label %{ls}, !prof !2"));
                    self.start(&lk);
                    let bf = self.load_field(&b, 0);
                    let bk = self.tmp();
                    self.line(&format!("{bk} = and i64 {bf}, {}", abi::KIND_MASK));
                    let bp = self.tmp();
                    self.line(&format!("{bp} = icmp eq i64 {bk}, {}", abi::Kind::Proc as u64));
                    self.line(&format!("br i1 {bp}, label %{ld}, label %{ls}, !prof !2"));
                    self.start(&ld);
                    self.bp_live = Some(b.clone());
                    let d1 = self.direct_call(*name, &r, &cc, args.len(), &av, &b, &send_args);
                    self.bp_live = None;
                    let ld_end = self.label();
                    self.line(&format!("br label %{ld_end}"));
                    self.start(&ld_end);
                    self.line(&format!("br label %{lj}"));
                    self.start(&ls);
                    let d2 = self.call("jd_rt_send", &send_args);
                    let ls_end = self.label();
                    self.line(&format!("br label %{ls_end}"));
                    self.start(&ls_end);
                    self.line(&format!("br label %{lj}"));
                    self.start(&lj);
                    let v = self.tmp();
                    self.line(&format!("{v} = phi i64 [ {d1}, %{ld_end} ], [ {d2}, %{ls_end} ]"));
                    v
                } else {
                    self.call("jd_rt_send", &send_args)
                };
                self.stack_proc_close();
                self.check(&v);
                self.set(*dst, &v);
            }
            Inst::Super { dst, args, blk, flags, zsuper } => {
                let mut fl = Self::flags(flags);
                if *zsuper {
                    fl |= abi::CALL_ZSUPER;
                }
                let b = self.block_arg(blk, &mut fl);
                let zargs;
                let args = if *zsuper && args.is_empty() {
                    zargs = self.zsuper_args(&mut fl);
                    &zargs
                } else {
                    args
                };
                let av = self.argv(args);
                let scc = self.new_cc();
                let v = self.call("jd_rt_super_cc", &[th(), fr(), args.len().to_string(), av, b, fl.to_string(), scc]);
                self.stack_proc_close();
                self.check(&v);
                self.set(*dst, &v);
            }
            Inst::Yield { dst, args, flags } => {
                let fl = Self::flags(flags);
                let av = self.argv(args);
                let v = if fl & (abi::CALL_SPLAT | abi::CALL_KWARGS | abi::CALL_BLOCK_PASS) == 0
                    && self.cur_fr == "%fr"
                    && matches!(self.f.kind, FuncKind::Method | FuncKind::Block)
                    && yield_direct_emit()
                {
                    self.yield_direct(args.len(), &av, fl)
                } else {
                    self.call("jd_rt_yield", &[th(), fr(), args.len().to_string(), av, fl.to_string()])
                };
                self.check(&v);
                self.set(*dst, &v);
            }
            Inst::MakeProc { dst, func, lambda } => {
                let (code, meta) = self.fnref(*func);
                let env = self.env_for_child().to_string();
                let v = self.call(
                    "jd_rt_make_proc",
                    &[th(), fr(), code, meta, env, (*lambda as u32).to_string()],
                );
                self.set(*dst, &v);
            }
            Inst::BlockProc(d) => {
                let v = self.call("jd_rt_block_proc", &[th(), fr()]);
                self.set(*d, &v);
            }
            Inst::Array { dst, elems } if self.sink.contains(&(self.cur.0, self.cur.1)) => {
                self.sunk.retain(|x| x.0 != *dst);
                self.sunk.push((*dst, elems.clone()));
            }
            Inst::Array { dst, elems } if !elems.is_empty() && elems.len() <= ARY_INLINE_MAX && !inline_alloc_off() => {
                let v = self.ary_new_inline(elems);
                self.set(*dst, &v);
            }
            Inst::Array { dst, elems } => {
                let av = self.argv(elems);
                let v = self.call("jd_rt_array_new", &[th(), elems.len().to_string(), av]);
                self.set(*dst, &v);
            }
            Inst::Splat { dst, src } => {
                let s = self.get(*src);
                let v = self.call("jd_rt_splat", &[th(), s]);
                self.check(&v);
                self.set(*dst, &v);
            }
            Inst::ArrayPush { ary, src } => {
                let a = self.get(*ary);
                let s = self.get(*src);
                self.call("jd_rt_array_push", &[th(), a, s]);
            }
            Inst::ArrayConcat { ary, src } => {
                let a = self.get(*ary);
                let s = self.get(*src);
                self.call("jd_rt_array_concat", &[th(), a, s]);
            }
            Inst::Hash { dst, pairs } => {
                let av = self.argv(pairs);
                let v = self.call("jd_rt_hash_new", &[th(), pairs.len().to_string(), av]);
                self.check(&v);
                self.set(*dst, &v);
            }
            Inst::HashMerge { hash, src } => {
                let a = self.get(*hash);
                let s = self.get(*src);
                let v = self.call("jd_rt_hash_merge", &[th(), a, s]);
                self.check(&v);
            }
            Inst::Range { dst, lo, hi, exclusive } => {
                let a = self.get(*lo);
                let b = self.get(*hi);
                let v = self.call("jd_rt_range_new", &[th(), a, b, (*exclusive as u32).to_string()]);
                self.check(&v);
                self.set(*dst, &v);
            }
            Inst::StrConcat { dst, parts } => {
                let av = self.argv(parts);
                let v = self.call("jd_rt_str_concat", &[th(), parts.len().to_string(), av]);
                self.check(&v);
                self.set(*dst, &v);
            }
            Inst::StrToSym { dst, src } => {
                let s = self.get(*src);
                let v = self.call("jd_rt_str_to_sym", &[th(), s]);
                self.check(&v);
                self.set(*dst, &v);
            }
            Inst::RegexpOnceEnter { dst, site } => {
                let v = self.call("jd_rt_regexp_once_enter", &[th(), site.to_string()]);
                self.check(&v);
                self.set(*dst, &v);
            }
            Inst::RegexpOnceFinish { state, site, src } => {
                let token = self.get(*state);
                let v = src.map_or_else(|| NIL.to_string(), |r| self.get(r));
                self.call("jd_rt_regexp_once_finish", &[th(), site.to_string(), token, v]);
            }
            Inst::Regexp { dst, src, opts, site } if *opts & jdruby_ir::RE_STATIC != 0 && re_cache() => {
                // constant literal (cg23): the shared, pinned and rooted
                // Regexp (runtime assume.rs `jd_rt_regexp_lit`), resolved
                // once into a per-site slot like frozen string literals
                let slot = format!("@{}fs{}", self.m.pre, self.m.nfs);
                self.m.nfs += 1;
                let l0 = self.label();
                let ls = self.label();
                let lj = self.label();
                self.line(&format!("br label %{l0}"));
                self.start(&l0);
                let x = self.tmp();
                self.line(&format!("{x} = load i64, ptr {slot}"));
                let nz = self.tmp();
                self.line(&format!("{nz} = icmp ne i64 {x}, 0"));
                self.line(&format!("br i1 {nz}, label %{lj}, label %{ls}, !prof !2"));
                self.start(&ls);
                let s = self.get(*src);
                let v = self.call("jd_rt_regexp_lit", &[th(), s, (((*site as u64) << 32) | *opts as u64).to_string()]);
                self.check(&v);
                self.line(&format!("store i64 {v}, ptr {slot}"));
                self.line(&format!("br label %{lj}"));
                self.start(&lj);
                // (the slow path ends in check()'s block: reload, no phi)
                let p = self.tmp();
                self.line(&format!("{p} = load i64, ptr {slot}"));
                self.set(*dst, &p);
            }
            Inst::Regexp { dst, src, opts, site } => {
                let s = self.get(*src);
                // Interpolated literals are fresh. Static literals still
                // resolve to their site's object with the fast path off.
                let v = self.call("jd_rt_regexp_lit", &[th(), s, (((*site as u64) << 32) | *opts as u64).to_string()]);
                self.check(&v);
                self.set(*dst, &v);
            }
            Inst::DefMethod { dst, name, func } => {
                let n = self.sym(*name);
                let (c, mt) = self.fnref(*func);
                let v = self.call("jd_rt_def_method", &[th(), fr(), n, c, mt]);
                self.check(&v);
                self.set(*dst, &v);
            }
            Inst::DefSingletonMethod { dst, recv, name, func } => {
                let r = self.get(*recv);
                let n = self.sym(*name);
                let (c, mt) = self.fnref(*func);
                let v = self.call("jd_rt_def_smethod", &[th(), fr(), r, n, c, mt]);
                self.check(&v);
                self.set(*dst, &v);
            }
            Inst::DefClass { dst, base, name, superclass, body } => {
                let b = self.const_base(*base);
                let n = self.sym(*name);
                let s = match superclass {
                    Some(r) => self.get(*r),
                    None => UNDEF.to_string(),
                };
                let cls = self.call("jd_rt_def_class", &[th(), fr(), b, n, s]);
                self.check(&cls);
                self.exec_body(*dst, &cls, *body);
            }
            Inst::DefModule { dst, base, name, body } => {
                let b = self.const_base(*base);
                let n = self.sym(*name);
                let md = self.call("jd_rt_def_module", &[th(), fr(), b, n]);
                self.check(&md);
                self.exec_body(*dst, &md, *body);
            }
            Inst::SingletonClass { dst, obj, body } => {
                let o = self.get(*obj);
                let c = self.call("jd_rt_singleton_class", &[th(), o]);
                self.check(&c);
                self.exec_body(*dst, &c, *body);
            }
            Inst::Alias { new, old } => {
                let a = self.sym(*new);
                let b = self.sym(*old);
                let v = self.call("jd_rt_alias", &[th(), fr(), a, b]);
                self.check(&v);
            }
            Inst::AliasDyn { new, old } => {
                let a = self.get(*new);
                let b = self.get(*old);
                let v = self.call("jd_rt_alias", &[th(), fr(), a, b]);
                self.check(&v);
            }
            Inst::GvarAlias { new, old } => {
                let a = self.sym(*new);
                let b = self.sym(*old);
                self.call("jd_rt_gvar_alias", &[th(), a, b]);
            }
            Inst::Undef { name } => {
                let a = self.get(*name);
                let v = self.call("jd_rt_undef", &[th(), fr(), a]);
                self.check(&v);
            }
            Inst::ExcTake(d) => {
                let v = self.call("jd_rt_exc_take", &[th()]);
                self.check(&v);
                self.set(*d, &v);
            }
            Inst::ExcMatch { dst, exc, matcher } => {
                let e = self.get(*exc);
                let m = self.get(*matcher);
                let v = self.call("jd_rt_exc_match", &[th(), e, m]);
                self.check(&v);
                self.set(*dst, &v);
            }
            Inst::ErrinfoSet { src } => {
                let s = self.get(*src);
                self.call("jd_rt_errinfo_set", &[th(), s]);
            }
            Inst::PendingSave(d) => {
                let v = self.call("jd_rt_pending_save", &[th()]);
                self.set(*d, &v);
            }
            Inst::PendingRestore { saved } => {
                let s = self.get(*saved);
                let v = self.call("jd_rt_pending_restore", &[th(), s]);
                self.check(&v);
            }
            Inst::CatchBreak(d) => {
                let v = self.call("jd_rt_catch", &[th(), fr(), abi::THROW_BREAK.to_string()]);
                self.check(&v);
                self.set(*d, &v);
            }
            Inst::Defined { dst, what } => {
                let nil = NIL.to_string();
                let (k, a, b) = match what {
                    DefinedKind::Ivar(s) => (abi::DEFINED_IVAR, self.sym(*s), nil),
                    DefinedKind::Gvar(s) => (abi::DEFINED_GVAR, self.sym(*s), nil),
                    DefinedKind::Cvar(s) => (abi::DEFINED_CVAR, self.sym(*s), nil),
                    DefinedKind::Const(ConstBase::Lexical, s) => (abi::DEFINED_CONST, self.sym(*s), nil),
                    DefinedKind::Const(ConstBase::Top, s) => {
                        (abi::DEFINED_CONST_FROM, UNDEF.to_string(), self.sym(*s))
                    }
                    DefinedKind::Const(ConstBase::Scoped(r), s) => {
                        let b = self.get(*r);
                        (abi::DEFINED_CONST_FROM, b, self.sym(*s))
                    }
                    DefinedKind::Method(Some(r), s) => {
                        let b = self.get(*r);
                        (abi::DEFINED_METHOD, b, self.sym(*s))
                    }
                    DefinedKind::Method(None, s) => (abi::DEFINED_FUNC, "%self".into(), self.sym(*s)),
                    DefinedKind::Yield => (abi::DEFINED_YIELD, nil.clone(), nil),
                    DefinedKind::Super => (abi::DEFINED_ZSUPER, nil.clone(), nil),
                };
                let v = self.call("jd_rt_defined", &[th(), fr(), k.to_string(), a, b]);
                self.check(&v);
                self.set(*dst, &v);
            }
            Inst::Not { dst, src } => {
                let s = self.get(*src);
                let ok = self.redef_ok(abi::REDEF_NOT);
                let lf = self.label();
                let ls = self.label();
                let ld = self.label();
                self.line(&format!("br i1 {ok}, label %{lf}, label %{ls}, !prof !2"));
                self.start(&lf);
                let m = self.tmp();
                self.line(&format!("{m} = and i64 {s}, {}", !NIL as i64));
                let z = self.tmp();
                self.line(&format!("{z} = icmp eq i64 {m}, 0"));
                let r = self.tmp();
                self.line(&format!("{r} = select i1 {z}, i64 {TRUE}, i64 {FALSE}"));
                self.line(&format!("br label %{ld}"));
                self.start(&ls);
                let v = self.call("jd_rt_op_not", &[th(), s]);
                self.check(&v);
                let lcur = format!("L{}", self.t);
                self.line(&format!("br label %{ld}"));
                self.start(&ld);
                let p = self.tmp();
                self.line(&format!("{p} = phi i64 [ {r}, %{lf} ], [ {v}, %{lcur} ]"));
                self.set(*dst, &p);
            }
            Inst::IsNil { dst, src } => {
                let s = self.get(*src);
                let c = self.tmp();
                self.line(&format!("{c} = icmp eq i64 {s}, {NIL}"));
                let r = self.tmp();
                self.line(&format!("{r} = select i1 {c}, i64 {TRUE}, i64 {FALSE}"));
                self.set(*dst, &r);
            }
            Inst::IsType { dst, src, ty } => {
                // `T === src` without dispatch: immediate tag test, then the
                // heap kind byte (Header.flags bits 0..8) when it is a pointer
                // In a specialised version the type may be known: no test,
                // and above all no boxing of a raw double.
                let known = if self.spec {
                    match (self.stv(*src), ty) {
                        (ST_FIX, DeclTy::Integer) | (ST_FLO | ST_FLOB, DeclTy::Float) => Some(true),
                        (ST_FIX | ST_FLO | ST_FLOB, DeclTy::Integer | DeclTy::Float | DeclTy::String | DeclTy::Array | DeclTy::Nil) => Some(false),
                        _ => None,
                    }
                } else {
                    None
                };
                if let Some(k) = known {
                    self.set(*dst, &(if k { TRUE } else { FALSE }).to_string());
                    return;
                }
                let s = self.get(*src);
                let (imm, kind): (Option<String>, Option<u8>) = match ty {
                    DeclTy::Integer => (Some(format!("and i64 {s}, {}", abi::FIXNUM_FLAG)), Some(abi::Kind::Bignum as u8)),
                    DeclTy::Float => {
                        let m = self.tmp();
                        self.line(&format!("{m} = and i64 {s}, {}", abi::FLONUM_MASK));
                        (Some(format!("xor i64 {m}, {}", abi::FLONUM_FLAG ^ 1)), Some(abi::Kind::Float as u8))
                    }
                    DeclTy::String => (None, Some(abi::Kind::String as u8)),
                    DeclTy::Array => (None, Some(abi::Kind::Array as u8)),
                    DeclTy::Nil => (Some(format!("icmp eq i64 {s}, {NIL}")), None),
                    DeclTy::Untyped => (None, None),
                };
                // immediate part as i1
                let ib = match (&imm, ty) {
                    (Some(e), DeclTy::Nil) => {
                        let c = self.tmp();
                        self.line(&format!("{c} = {e}"));
                        c
                    }
                    (Some(e), DeclTy::Float) => {
                        // (s & MASK) ^ (FLAG ^ 1) == 1  <=>  (s & MASK) == FLAG
                        let x = self.tmp();
                        self.line(&format!("{x} = {e}"));
                        let c = self.tmp();
                        self.line(&format!("{c} = icmp eq i64 {x}, 1"));
                        c
                    }
                    (Some(e), _) => {
                        let x = self.tmp();
                        self.line(&format!("{x} = {e}"));
                        let c = self.tmp();
                        self.line(&format!("{c} = icmp ne i64 {x}, 0"));
                        c
                    }
                    (None, _) => if matches!(ty, DeclTy::Untyped) { "true".to_string() } else { "false".to_string() },
                };
                let res = if let Some(k) = kind {
                    // cg21: a passing immediate skips the heap test
                    // (short circuit, likely), then the kind byte
                    let l0 = self.label();
                    let ln = self.label();
                    let lh = self.label();
                    let lj = self.label();
                    self.line(&format!("br label %{l0}"));
                    self.start(&l0);
                    self.line(&format!("br i1 {ib}, label %{lj}, label %{ln}, !prof !2"));
                    self.start(&ln);
                    let h = self.heap_test(&s);
                    self.line(&format!("br i1 {h}, label %{lh}, label %{lj}"));
                    self.start(&lh);
                    let p = self.tmp();
                    self.line(&format!("{p} = inttoptr i64 {s} to ptr"));
                    let kb = self.tmp();
                    self.line(&format!("{kb} = load i8, ptr {p}"));
                    let kc = self.tmp();
                    self.line(&format!("{kc} = icmp eq i8 {kb}, {k}"));
                    self.line(&format!("br label %{lj}"));
                    self.start(&lj);
                    let ph = self.tmp();
                    self.line(&format!("{ph} = phi i1 [ true, %{l0} ], [ false, %{ln} ], [ {kc}, %{lh} ]"));
                    ph
                } else {
                    ib
                };
                let r = self.tmp();
                self.line(&format!("{r} = select i1 {res}, i64 {TRUE}, i64 {FALSE}"));
                self.set(*dst, &r);
            }
            Inst::Line(n) | Inst::Position(n) if self.cur_fr != "%fr" => {
                let g = self.tmp();
                let f = self.cur_fr.clone();
                self.line(&format!("{g} = getelementptr inbounds %Frame, ptr {f}, i32 0, i32 6"));
                self.line(&format!("store i32 {n}, ptr {g}"));
            }
            Inst::Line(n) | Inst::Position(n) if self.lazy_fr => {
                // lazy frame: the line lives in a local (promoted to SSA) and
                // is written to the frame right before each call that could
                // observe it (`line`), so leaf paths touch no stack memory
                // and LLVM can shrink-wrap the callee-saved register saves
                self.line(&format!("store i32 {n}, ptr %lineloc"));
                if matches!(i, Inst::Line(_)) {
                    self.trace_event(abi::trace_ev::LINE, &NIL.to_string());
                }
            }
            Inst::Line(n) | Inst::Position(n) => {
                self.line(&format!("store i32 {n}, ptr %frline"));
                if matches!(i, Inst::Line(_)) {
                    self.trace_event(abi::trace_ev::LINE, &NIL.to_string());
                }
            }
            Inst::IvarGetOf { dst, obj, name } => {
                let o = self.get(*obj);
                let old = std::mem::replace(&mut self.selfv, o);
                self.inst(&Inst::IvarGet { dst: *dst, name: *name });
                self.selfv = old;
            }
            Inst::IvarSetOf { obj, name, src } => {
                let o = self.get(*obj);
                let old = std::mem::replace(&mut self.selfv, o);
                self.inst(&Inst::IvarSet { name: *name, src: *src });
                self.selfv = old;
            }
            Inst::FramePush { slot, func, recv, data } => {
                let f = format!("%ifr{slot}");
                let me = self.get(*recv);
                let d = self.get(*data);
                let prev = self.cur_fr.clone();
                let meta = self.meta_of(*func).unwrap_or_else(|| "null".into());
                let line = self.m.p.funcs[func.0 as usize].line;
                let fields: [(u32, &str, String); 9] = [
                    (0, "ptr", prev),
                    (1, "i64", me),
                    (2, "i64", d),
                    (3, "i64", NIL.to_string()),
                    (4, "i64", NIL.to_string()),
                    (5, "ptr", meta),
                    (6, "i32", line.to_string()),
                    (7, "i32", "0".into()),
                    (8, "i64", NIL.to_string()),
                ];
                for (k, ty, v) in fields {
                    let g = self.tmp();
                    self.line(&format!("{g} = getelementptr inbounds %Frame, ptr {f}, i32 0, i32 {k}"));
                    self.line(&format!("store {ty} {v}, ptr {g}"));
                }
                self.line(&format!("store ptr {f}, ptr %th"));
                self.cur_fr = f;
            }
            Inst::FrameSet { slot } => {
                let f = self.frame_name(*slot);
                self.line(&format!("store ptr {f}, ptr %th"));
                self.cur_fr = f;
            }
            Inst::InlineCheck { dst, recv, name, callee, fcall, of_class } => {
                let is_op = !*of_class && op_of(&self.m.p.symbols[name.0 as usize]).is_some();
                if !*of_class && self.spec && self.st[*recv as usize] != ST_UNK {
                    // typed number in this version: the callee is a user method
                    self.set(*dst, &FALSE.to_string());
                    return;
                }
                if let Callee::Func(f) = callee {
                    if self.meta_of(*f).is_none() {
                        self.set(*dst, &FALSE.to_string());
                        return;
                    }
                }
                let r = self.get(*recv);
                let lop = if is_op {
                    // operators on immediates stay with the specialised binop
                    let h = self.heap_test(&r);
                    let lh = self.label();
                    let lm = self.label();
                    let lj = self.label();
                    self.line(&format!("br i1 {h}, label %{lh}, label %{lm}"));
                    self.start(&lm);
                    self.line(&format!("br label %{lj}"));
                    self.start(&lh);
                    Some((lm, lj))
                } else {
                    None
                };
                let (key, kind) = match callee {
                    Callee::Func(f) => {
                        let m = self.meta_of(*f).unwrap();
                        let k = self.tmp();
                        self.line(&format!("{k} = ptrtoint ptr {m} to i64"));
                        (k, 0)
                    }
                    Callee::AttrReader(s) => (self.sym(*s), 2),
                    Callee::AttrWriter(s) => (self.sym(*s), 3),
                };
                let cls = self.tmp();
                if *of_class {
                    self.line(&format!("{cls} = add i64 {r}, 0"));
                } else {
                    self.line(&format!("{cls} = call i64 @jd_class_of(ptr %core, i64 {r})"));
                }
                let n = self.sym(*name);
                let v = self.resolve_cached(&cls, |s, cc| {
                    s.call("jd_rt_inline_check", &[th(), r.clone(), n.clone(), key.clone(), (kind | (*fcall as u32) << 8 | (*of_class as u32) << 9).to_string(), cc])
                });
                let v = match lop {
                    Some((lm, lj)) => {
                        let lx = self.label();
                        self.line(&format!("br label %{lx}"));
                        self.start(&lx);
                        self.line(&format!("br label %{lj}"));
                        self.start(&lj);
                        let p = self.tmp();
                        self.line(&format!("{p} = phi i64 [ {FALSE}, %{lm} ], [ {v}, %{lx} ]"));
                        p
                    }
                    None => v,
                };
                let v = self.trace_inline_guard(v);
                self.set(*dst, &v);
            }
            Inst::NewCheck { dst, cls, init } => {
                let c = self.get(*cls);
                let Some(m) = self.meta_of(*init) else {
                    self.set(*dst, &FALSE.to_string());
                    return;
                };
                let v = self.resolve_cached(&c, |s, cc| s.call("jd_rt_new_check", &[th(), c.clone(), m.clone(), cc]));
                let v = self.trace_inline_guard(v);
                self.set(*dst, &v);
            }
            Inst::NewObj { dst, cls } => {
                let c = self.get(*cls);
                // inline TLAB bump allocation (prelude @jd_alloc_obj; ABI in
                // jdruby-abi meta.rs THREAD_TLAB_OFFSET), slow path
                // jd_rt_obj_new_c fills the site cache [class, slot count]
                let cc = self.new_cc();
                let v = self.tmp();
                self.line(&format!("{v} = call i64 @jd_alloc_obj(ptr %th, i64 {c}, ptr {cc})"));
                self.set(*dst, &v);
            }
            Inst::Poll => {
                let p = self.tmp();
                self.line(&format!("{p} = getelementptr inbounds i8, ptr %th, i64 {}", abi::THREAD_INTERRUPT_OFFSET));
                let w = self.tmp();
                self.line(&format!("{w} = load volatile i64, ptr {p}"));
                let c = self.tmp();
                self.line(&format!("{c} = icmp ne i64 {w}, 0"));
                let ls = self.label();
                let ld = self.label();
                self.line(&format!("br i1 {c}, label %{ls}, label %{ld}, !prof !0"));
                self.start(&ls);
                let v = self.call("jd_rt_poll", &[th()]);
                self.check(&v);
                if self.assumes() {
                    // interrupts, signal traps and thread switches run here
                    let (b, i) = self.cur;
                    self.assume_check(b, i + 1, None);
                }
                self.line(&format!("br label %{ld}"));
                self.start(&ld);
            }
            #[allow(unreachable_patterns)]
            other => {
                let s = format!("{other:?}");
                let name = s.split(|c: char| !c.is_alphanumeric()).next().unwrap_or("?").to_string();
                self.not_impl(&name);
            }
        }
    }

    /// Implicit-argument `super`: the current values of the parameter
    /// registers. Returns argument registers (may use scratch registers past
    /// `nregs`, see `scratch`).
    fn zsuper_args(&mut self, fl: &mut u64) -> Vec<Reg> {
        let p = self.f.params.clone();
        let pos = p.req + p.opt;
        let mut out: Vec<Reg> = (0..pos).collect();
        let mut next = pos;
        if p.rest {
            // [*pre, *rest, *post] as one splatted Array
            let rest = next;
            next += 1;
            let av = self.argv(&out);
            let a = self.call("jd_rt_array_new", &["%th".into(), out.len().to_string(), av]);
            let r = self.get(rest);
            self.call("jd_rt_array_concat", &["%th".into(), a.clone(), r]);
            for i in 0..p.post {
                let v = self.get(next + i);
                self.call("jd_rt_array_push", &["%th".into(), a.clone(), v]);
            }
            next += p.post;
            let s = self.scratch(0);
            self.set(s, &a);
            out = vec![s];
            *fl |= abi::CALL_SPLAT;
        } else {
            out.extend(next..next + p.post);
            next += p.post;
        }
        if !p.kw.is_empty() || p.kwrest {
            let mut pairs = vec![];
            for (i, (name, _)) in p.kw.iter().enumerate() {
                let k = self.sym(*name);
                let s = self.scratch(1 + 2 * i as u32);
                self.set(s, &k);
                pairs.push(s);
                pairs.push(next + i as u32);
            }
            next += p.kw.len() as u32;
            let av = self.argv(&pairs);
            let h = self.call("jd_rt_hash_new", &["%th".into(), pairs.len().to_string(), av]);
            if p.kwrest {
                let r = self.get(next);
                self.call("jd_rt_hash_merge", &["%th".into(), h.clone(), r]);
            }
            let s = self.scratch(1 + 2 * p.kw.len() as u32);
            self.set(s, &h);
            if *fl & abi::CALL_SPLAT != 0 {
                let a = self.get(out[0]);
                self.call("jd_rt_array_push", &["%th".into(), a, h]);
            } else {
                out.push(s);
            }
            *fl |= abi::CALL_KWARGS;
        }
        out
    }

    /// Inline ivar guard on `%self` against SlotCache `sc`: branches to the
    /// returned fast label (with the slot pointer computed) or slow label.
    fn ivar_guard(&mut self, sc: &str, for_set: bool) -> (String, String, String) {
        let lf = self.label();
        let ls = self.label();
        let lh = self.label();
        let h = self.heap_test(&self.selfv.clone());
        self.line(&format!("br i1 {h}, label %{lh}, label %{ls}"));
        self.start(&lh);
        let flags = self.load_field(&self.selfv.clone(), 0);
        let cls = self.load_field(&self.selfv.clone(), 8);
        let w0 = self.tmp();
        self.line(&format!("{w0} = load i64, ptr {sc}"));
        let w1p = self.tmp();
        self.line(&format!("{w1p} = getelementptr inbounds i64, ptr {sc}, i64 1"));
        let w1 = self.tmp();
        self.line(&format!("{w1} = load i64, ptr {w1p}"));
        let idx = self.tmp();
        self.line(&format!("{idx} = sub i64 {w1}, 1"));
        let n = self.tmp();
        self.line(&format!("{n} = lshr i64 {flags}, 32"));
        let c0 = self.tmp();
        self.line(&format!("{c0} = icmp eq i64 {cls}, {w0}"));
        // w1 == 0 makes idx huge (unsigned), so `idx < n` also covers it
        let c1 = self.tmp();
        self.line(&format!("{c1} = icmp ult i64 {idx}, {n}"));
        let mut c = self.tmp();
        self.line(&format!("{c} = and i1 {c0}, {c1}"));
        if for_set {
            let fz = self.tmp();
            self.line(&format!("{fz} = and i64 {flags}, {}", abi::FL_FROZEN));
            let nf = self.tmp();
            self.line(&format!("{nf} = icmp eq i64 {fz}, 0"));
            let c2 = self.tmp();
            self.line(&format!("{c2} = and i1 {c}, {nf}"));
            c = c2;
        }
        let lslot = self.label();
        self.line(&format!("br i1 {c}, label %{lslot}, label %{ls}, !prof !2"));
        self.start(&lslot);
        let off = self.tmp();
        self.line(&format!("{off} = shl i64 {idx}, 3"));
        let off2 = self.tmp();
        self.line(&format!("{off2} = add i64 {off}, {OBJ_SLOTS_OFFSET}"));
        let p = self.tmp();
        self.line(&format!("{p} = inttoptr i64 {} to ptr", self.selfv));
        let slotp = self.tmp();
        self.line(&format!("{slotp} = getelementptr inbounds i8, ptr {p}, i64 {off2}"));
        self.line(&format!("br label %{lf}"));
        (lf, ls, slotp)
    }

    /// `i1` that is true when `v` is a heap pointer.
    fn heap_test(&mut self, v: &str) -> String {
        let lo = self.tmp();
        self.line(&format!("{lo} = and i64 {v}, 7"));
        let z = self.tmp();
        self.line(&format!("{z} = icmp eq i64 {lo}, 0"));
        let nz = self.tmp();
        self.line(&format!("{nz} = icmp ne i64 {v}, 0"));
        let h = self.tmp();
        self.line(&format!("{h} = and i1 {z}, {nz}"));
        h
    }

    /// Load the i64 at byte offset `off` of heap Value `v`.
    fn load_field(&mut self, v: &str, off: usize) -> String {
        let p = self.tmp();
        self.line(&format!("{p} = inttoptr i64 {v} to ptr"));
        let g = self.tmp();
        self.line(&format!("{g} = getelementptr inbounds i8, ptr {p}, i64 {off}"));
        let x = self.tmp();
        self.line(&format!("{x} = load i64, ptr {g}"));
        x
    }

    /// Call through the per-site CallCache when it matches (heap receiver of
    /// the cached class, unchanged method serial, stack not exhausted);
    /// otherwise `jd_rt_send`. Returns the (unchecked) result.
    fn direct_call(&mut self, name: SymId, r: &str, cc: &str, argc: usize, av: &str, blk: &str, send_args: &[String]) -> String {
        let lh = self.label();
        let lk = self.label();
        let ld = self.label();
        let ls = self.label();
        let lj = self.label();
        // Two-entry polymorphic cache: `cc` and a second CallCache; the
        // runtime refills whichever is empty or stale (else the second).
        let cc1 = cc.to_string();
        let cc2 = self.new_cc();
        // cg14 unique-definition self-recursion: an fcall of the method's own
        // name, while the name has exactly one definition in the system
        // (assume.rs `jd_rt_name_word`: one load + compare) and this
        // activation runs under that name, resolves to this activation's
        // own entry `%data`: call the register entry directly, no class or
        // serial check (only the stack check).
        let mut uniq_in: Option<(String, String)> = None;
        if self.dc_self
            && self.dc_fcall
            && self.reg_entry
            && argc == self.f.params.req as usize
            && self.cur_fr == "%fr"
            && !self.assumes()
            && uniq_calls()
        {
            let i = name.0 as usize;
            self.m.uniq_names.insert(i);
            let sy = self.sym(name);
            let pre = self.m.pre.clone();
            let wp = self.tmp();
            self.line(&format!("{wp} = load ptr, ptr @{pre}uw{i}, !invariant.load !1"));
            let w = self.tmp();
            self.line(&format!("{w} = load i64, ptr {wp}, align 8"));
            let _ = sy;
            let ok = self.tmp();
            self.line(&format!("{ok} = icmp eq i64 {w}, 0"));
            let lu = self.label();
            let lc = self.label();
            self.line(&format!("br i1 {ok}, label %{lu}, label %{lh}, !prof !2"));
            self.start(&lu);
            // (lu has no phi users: extra blocks here are fine)
            let ublk = self.blk_for_me("%data", blk);
            let sp = self.tmp();
            self.line(&format!("{sp} = call i64 @llvm.read_register.i64(metadata !3)"));
            let lp = self.tmp();
            self.line(&format!("{lp} = getelementptr inbounds i8, ptr %th, i64 {THREAD_STACK_LIMIT_OFFSET}"));
            let lim = self.tmp();
            self.line(&format!("{lim} = load i64, ptr {lp}"));
            let sok = self.tmp();
            self.line(&format!("{sok} = icmp uge i64 {sp}, {lim}"));
            self.line(&format!("br i1 {sok}, label %{lc}, label %{lh}, !prof !2"));
            self.start(&lc);
            let kp = self.tmp();
            self.line(&format!("{kp} = getelementptr inbounds i8, ptr %th, i64 {THREAD_KW_OFFSET}"));
            self.line(&format!("store i8 0, ptr {kp}"));
            let own = format!("@{}f{}", self.m.pre, self.fi);
            let target = if self.has_clone && !self.clone_copy { format!("{own}x") } else { own };
            let mut a = String::new();
            for k in 0..argc {
                let p = self.tmp();
                self.line(&format!("{p} = getelementptr inbounds i64, ptr {av}, i64 {k}"));
                let x = self.tmp();
                self.line(&format!("{x} = load i64, ptr {p}"));
                a.push_str(&format!(", i64 {x}"));
            }
            let d = self.tmp();
            self.line(&format!("{d} = call i64 {target}r(ptr %th, i64 {r}, i64 {ublk}, i64 %data{a})"));
            self.line(&format!("br label %{lj}"));
            uniq_in = Some((d, lc));
            // the cache path below calls through the entry's code pointer
            // (no second inlined copy of the leaf wrapper)
            self.dc_self = false;
        } else {
            self.line(&format!("br label %{lh}"));
        }
        self.start(&lh);
        let cls = self.tmp();
        // The header load may be merged across calls (invariant.load): an
        // object's class only changes when it gets a singleton class, which
        // bumps the method serial, so a stale class can only make the
        // (class, serial) check below miss, never hit wrongly. A register
        // keeps its object alive, so the address cannot be reused meanwhile.
        self.line(&format!("{cls} = call i64 @jd_class_of_inv(ptr %core, i64 {r})"));
        let ser = self.tmp();
        self.line(&format!("{ser} = load i64, ptr %serial"));
        let w0 = self.load_field_g(&cc1, 0);
        let w1 = self.load_field_g(&cc1, 1);
        let c0 = self.tmp();
        self.line(&format!("{c0} = icmp eq i64 {cls}, {w0}"));
        let c1 = self.tmp();
        self.line(&format!("{c1} = icmp eq i64 {w1}, {ser}"));
        // With deopt the site relies on the registered "resolution of `name`
        // is unchanged" assumption (assume.rs: the unit's invalid word, set
        // by every definition change of `name`, is checked after each call):
        // a cached (class, entry) pair stays valid, no serial comparison.
        let assumed = self.assumes();
        if assumed {
            self.m.dep_names.insert(name.0 as usize);
        }
        let ch1 = if assumed { c0 } else { self.and_all(&[c0, c1.clone()]) };
        let lsec = self.label();
        let lsel = self.label();
        self.line(&format!("br i1 {ch1}, label %{lsel}, label %{lsec}, !prof !2"));
        self.start(&lsec);
        let v0 = self.load_field_g(&cc2, 0);
        let v1 = self.load_field_g(&cc2, 1);
        let d0 = self.tmp();
        self.line(&format!("{d0} = icmp eq i64 {cls}, {v0}"));
        let d1 = self.tmp();
        self.line(&format!("{d1} = icmp eq i64 {v1}, {ser}"));
        let ch2 = if assumed { d0 } else { self.and_all(&[d0, d1]) };
        self.line(&format!("br i1 {ch2}, label %{lsel}, label %{ls}"));
        self.start(&lsel);
        let ccp = self.tmp();
        self.line(&format!("{ccp} = phi ptr [ {cc1}, %{lh} ], [ {cc2}, %{lsec} ]"));
        let cc = ccp.as_str();
        let c = "true".to_string();
        // slow path refills cc1 unless it holds a live entry for another class
        let nz = self.tmp();
        let _ = &nz;
        let pick = (cc1.clone(), cc2.clone(), c1);
        // Attribute accessors in the cache are inlined: read/write the slot
        // through the ME's own ivar cache, no call, no frame.
        let mut attr_in: Vec<(String, String)> = uniq_in.into_iter().collect();
        // Builtin predicates with fixed semantics (identity: builtin kind and
        // original name), inlined: `x.nil?`, `!x`.
        if let (Some((nsym, which)), 0) = (self.dc_pred.take(), argc) {
            let me = self.load_field_g(cc, 2);
            let k = self.load_byte(&me, abi::ME_KIND_OFFSET);
            let ck = self.tmp();
            self.line(&format!("{ck} = icmp eq i8 {k}, 0"));
            let orig = self.load_field(&me, abi::ME_ORIG_NAME_OFFSET);
            let sy = self.sym(nsym);
            let cn = self.tmp();
            self.line(&format!("{cn} = icmp eq i64 {orig}, {sy}"));
            let ok = self.and_all(&[ck, cn]);
            let lp = self.label();
            let lno = self.label();
            self.line(&format!("br i1 {ok}, label %{lp}, label %{lno}, !prof !2"));
            self.start(&lp);
            let t = self.tmp();
            if which == 0 {
                self.line(&format!("{t} = icmp eq i64 {r}, {NIL}"));
            } else {
                let m = self.tmp();
                self.line(&format!("{m} = and i64 {r}, {}", !NIL as i64));
                self.line(&format!("{t} = icmp eq i64 {m}, 0"));
            }
            let v = self.tmp();
            self.line(&format!("{v} = select i1 {t}, i64 {TRUE}, i64 {FALSE}"));
            self.line(&format!("br label %{lj}"));
            attr_in.push((v, lp));
            self.start(&lno);
        }
        if argc <= 1 && blk == NIL.to_string() && self.dc_attr {
            let la = self.label();
            let lslot = self.label();
            self.line(&format!("br i1 {c}, label %{la}, label %{ls}, !prof !2"));
            self.start(&la);
            let hh = self.heap_test(r);
            let la2 = self.label();
            self.line(&format!("br i1 {hh}, label %{la2}, label %{lk}"));
            self.start(&la2);
            let mep = self.tmp();
            self.line(&format!("{mep} = getelementptr inbounds i64, ptr {cc}, i64 2"));
            let me = self.tmp();
            self.line(&format!("{me} = load i64, ptr {mep}"));
            let kind = if argc == 0 { abi::ME_KIND_ATTR_READER } else { abi::ME_KIND_ATTR_WRITER };
            let k = self.load_byte(&me, abi::ME_KIND_OFFSET);
            let isa = self.tmp();
            self.line(&format!("{isa} = icmp eq i8 {k}, {kind}"));
            let lic = self.label();
            self.line(&format!("br i1 {isa}, label %{lic}, label %{lk}"));
            self.start(&lic);
            let key = self.load_field(&me, abi::ME_IC_OFFSET);
            let w1 = self.load_field(&me, abi::ME_IC_OFFSET + 8);
            let flags = self.load_field(r, 0);
            let idx = self.tmp();
            self.line(&format!("{idx} = sub i64 {w1}, 1"));
            let n = self.tmp();
            self.line(&format!("{n} = lshr i64 {flags}, 32"));
            let c0 = self.tmp();
            self.line(&format!("{c0} = icmp eq i64 {cls}, {key}"));
            let c1 = self.tmp();
            self.line(&format!("{c1} = icmp ult i64 {idx}, {n}"));
            let mut cc2 = self.tmp();
            self.line(&format!("{cc2} = and i1 {c0}, {c1}"));
            if argc == 1 {
                let fz = self.tmp();
                self.line(&format!("{fz} = and i64 {flags}, {}", abi::FL_FROZEN));
                let nf = self.tmp();
                self.line(&format!("{nf} = icmp eq i64 {fz}, 0"));
                let c2 = self.tmp();
                self.line(&format!("{c2} = and i1 {cc2}, {nf}"));
                cc2 = c2;
            }
            self.line(&format!("br i1 {cc2}, label %{lslot}, label %{lk}, !prof !2"));
            self.start(&lslot);
            let off = self.tmp();
            self.line(&format!("{off} = shl i64 {idx}, 3"));
            let off2 = self.tmp();
            self.line(&format!("{off2} = add i64 {off}, {OBJ_SLOTS_OFFSET}"));
            let p = self.tmp();
            self.line(&format!("{p} = inttoptr i64 {r} to ptr"));
            let slotp = self.tmp();
            self.line(&format!("{slotp} = getelementptr inbounds i8, ptr {p}, i64 {off2}"));
            if argc == 0 {
                let raw = self.tmp();
                self.line(&format!("{raw} = load i64, ptr {slotp}"));
                let u = self.tmp();
                self.line(&format!("{u} = icmp eq i64 {raw}, {UNDEF}"));
                let fv = self.tmp();
                self.line(&format!("{fv} = select i1 {u}, i64 {NIL}, i64 {raw}"));
                self.line(&format!("br label %{lj}"));
                attr_in.push((fv, lslot));
            } else {
                let v = self.tmp();
                self.line(&format!("{v} = load i64, ptr {av}"));
                self.line(&format!("store i64 {v}, ptr {slotp}"));
                let h = self.heap_test(&v);
                let lb = self.label();
                self.line(&format!("br i1 {h}, label %{lb}, label %{lj}"));
                attr_in.push((v.clone(), lslot.clone()));
                self.start(&lb);
                self.call("jd_rt_write_barrier", &[p, v.clone()]);
                self.line(&format!("br label %{lj}"));
                attr_in.push((v, lb));
            }
        } else {
            self.line(&format!("br i1 {c}, label %{lk}, label %{ls}, !prof !2"));
        }
        self.start(&lk);
        // stack check: sp >= th.stack_limit
        let sp = self.tmp();
        self.line(&format!("{sp} = call i64 @llvm.read_register.i64(metadata !3)"));
        let spi = self.tmp();
        self.line(&format!("{spi} = add i64 {sp}, 0"));
        let lp = self.tmp();
        self.line(&format!("{lp} = getelementptr inbounds i8, ptr %th, i64 {THREAD_STACK_LIMIT_OFFSET}"));
        let lim = self.tmp();
        self.line(&format!("{lim} = load i64, ptr {lp}"));
        let ok = self.tmp();
        self.line(&format!("{ok} = icmp uge i64 {spi}, {lim}"));
        self.line(&format!("br i1 {ok}, label %{ld}, label %{ls}, !prof !2"));
        self.start(&ld);
        let kp = self.tmp();
        self.line(&format!("{kp} = getelementptr inbounds i8, ptr %th, i64 {THREAD_KW_OFFSET}"));
        self.line(&format!("store i8 0, ptr {kp}"));
        let mep = self.tmp();
        self.line(&format!("{mep} = getelementptr inbounds i64, ptr {cc}, i64 2"));
        let me = self.tmp();
        self.line(&format!("{me} = load i64, ptr {mep}"));
        // a stack proc goes on only to entries that may receive it (adds
        // blocks: the phi predecessor of the plain call is `ldc` below)
        let blk_in = blk;
        let blk_s = self.blk_for_me(&me, blk_in);
        let blk = blk_s.as_str();
        let fp = self.tmp();
        self.line(&format!("{fp} = getelementptr inbounds i64, ptr {cc}, i64 3"));
        let f = self.tmp();
        if self.dm.is_some() {
            // the cache stays valid across tier swaps of a compiled entry's
            // code (no serial check under assumptions): call its current code
            let f3 = self.tmp();
            self.line(&format!("{f3} = load ptr, ptr {fp}"));
            let k = self.load_byte(&me, abi::ME_KIND_OFFSET);
            let isc = self.tmp();
            self.line(&format!("{isc} = icmp eq i8 {k}, 1"));
            let mp = self.tmp();
            self.line(&format!("{mp} = inttoptr i64 {me} to ptr"));
            let mf = self.tmp();
            self.line(&format!("{mf} = getelementptr inbounds i8, ptr {mp}, i64 {}", abi::ME_FUNC_OFFSET));
            let fc = self.tmp();
            self.line(&format!("{fc} = load ptr, ptr {mf}"));
            self.line(&format!("{f} = select i1 {isc}, ptr {fc}, ptr {f3}"));
        } else {
            self.line(&format!("{f} = load ptr, ptr {fp}"));
        }
        let dv = self.tmp();
        if std::mem::take(&mut self.dc_self) {
            // self-recursion: a direct call lets LLVM see the callee
            let own = format!("@{}f{}", self.m.pre, self.fi);
            let target = if self.has_clone && !self.clone_copy { format!("{own}x") } else { own.clone() };
            let is = self.tmp();
            if self.dm.is_some() {
                // the cached entry is this activation's own method entry
                // (`data`): the same body, whatever code it runs now
                self.line(&format!("{is} = icmp eq i64 {me}, %data"));
            } else {
                self.line(&format!("{is} = icmp eq ptr {f}, {own}"));
            }
            let lsd = self.label();
            let lin = self.label();
            let lme = self.label();
            self.line(&format!("br i1 {is}, label %{lsd}, label %{lin}, !prof !2"));
            self.start(&lsd);
            let d1 = self.tmp();
            if self.reg_entry && argc == self.f.params.req as usize {
                let mut a = String::new();
                for i in 0..argc {
                    let p = self.tmp();
                    self.line(&format!("{p} = getelementptr inbounds i64, ptr {av}, i64 {i}"));
                    let x = self.tmp();
                    self.line(&format!("{x} = load i64, ptr {p}"));
                    a.push_str(&format!(", i64 {x}"));
                }
                self.line(&format!("{d1} = call i64 {target}r(ptr %th, i64 {r}, i64 {blk}, i64 {me}{a})"));
            } else {
                self.line(&format!("{d1} = call i64 {target}(ptr %th, i64 {r}, i64 {argc}, ptr {av}, i64 {blk}, i64 {me})"));
            }
            self.line(&format!("br label %{lme}"));
            self.start(&lin);
            let d2 = self.tmp();
            self.line(&format!("{d2} = call i64 {f}(ptr %th, i64 {r}, i64 {argc}, ptr {av}, i64 {blk}, i64 {me})"));
            self.line(&format!("br label %{lme}"));
            self.start(&lme);
            self.line(&format!("{dv} = phi i64 [ {d1}, %{lsd} ], [ {d2}, %{lin} ]"));
            self.line(&format!("br label %{lj}"));
            // phi predecessor for the join below is `lme`
            let phi_pred = lme;
            self.start(&ls);
            return self.direct_call_tail(dv, phi_pred, ls, pick, send_args, attr_in, lj);
        }
        self.line(&format!(
            "{dv} = call i64 {f}(ptr %th, i64 {r}, i64 {argc}, ptr {av}, i64 {blk}, i64 {me})"
        ));
        let ldc = if blk != blk_in {
            let l = self.label();
            self.line(&format!("br label %{l}"));
            self.start(&l);
            l
        } else {
            ld
        };
        self.line(&format!("br label %{lj}"));
        self.start(&ls);
        self.direct_call_tail(dv, ldc, ls, pick, send_args, attr_in, lj)
    }

    fn direct_call_tail(
        &mut self,
        dv: String,
        ld: String,
        ls: String,
        pick: (String, String, String),
        send_args: &[String],
        attr_in: Vec<(String, String)>,
        lj: String,
    ) -> String {
        let mut inc = {
            // cc1 live (right serial) => it belongs to another class: use cc2
            let (p1, p2, live1) = pick;
            let w1 = self.load_field_g(&p1, 1);
            let ser = self.tmp();
            self.line(&format!("{ser} = load i64, ptr %serial"));
            let l1 = self.tmp();
            self.line(&format!("{l1} = icmp eq i64 {w1}, {ser}"));
            let _ = live1;
            let sel = self.tmp();
            self.line(&format!("{sel} = select i1 {l1}, ptr {p2}, ptr {p1}"));
            let mut sa = send_args.to_vec();
            *sa.last_mut().unwrap() = sel;
            let sv = self.call("jd_rt_send", &sa);
            self.line(&format!("br label %{lj}"));
            format!("[ {dv}, %{ld} ], [ {sv}, %{ls} ]")
        };
        self.start(&lj);
        let v = self.tmp();
        for (x, l) in attr_in {
            inc.push_str(&format!(", [ {x}, %{l} ]"));
        }
        self.line(&format!("{v} = phi i64 {inc}"));
        v
    }

    /// Load the byte at offset `off` of pointer-valued i64 `v`.
    fn load_byte(&mut self, v: &str, off: usize) -> String {
        let p = self.tmp();
        self.line(&format!("{p} = inttoptr i64 {v} to ptr"));
        let g = self.tmp();
        self.line(&format!("{g} = getelementptr inbounds i8, ptr {p}, i64 {off}"));
        let x = self.tmp();
        self.line(&format!("{x} = load i8, ptr {g}"));
        x
    }

    /// Scratch register `i` (allocated past the function's own registers).
    fn scratch(&mut self, i: u32) -> Reg {
        self.nscratch = self.nscratch.max(i + 1);
        self.f.nregs + i
    }

    fn big(&mut self, d: Reg, digits: &[u8]) {
        let g = format!("@{}big{}{}_{}", self.m.pre, self.fi, if self.osr.is_some() { "o" } else { "" }, self.t);
        self.t += 1;
        self.m.out.push_str(&format!(
            "{g} = private unnamed_addr constant [{} x i8] {}\n",
            digits.len(),
            bytes_lit(digits)
        ));
        let v = self.call("jd_rt_int_from_str", &["%th".into(), g, digits.len().to_string(), "10".into()]);
        self.check(&v);
        self.set(d, &v);
    }

    fn exec_body(&mut self, dst: Reg, module: &str, body: FuncId) {
        let (c, mt) = self.fnref(body);
        let v = self.call("jd_rt_exec_body", &["%th".into(), "%fr".into(), module.to_string(), c, mt]);
        self.check(&v);
        self.set(dst, &v);
    }

    fn term(&mut self, t: &Term) {
        match t {
            Term::Unset => {
                self.line("unreachable");
            }
            Term::Jump(b) => {
                let l = self.edge(*b);
                self.line(&format!("br label %{l}"))
            }
            Term::Branch { cond, then, els } => {
                let v = self.get(*cond);
                let m = self.tmp();
                self.line(&format!("{m} = and i64 {v}, {}", !NIL as i64));
                let c = self.tmp();
                self.line(&format!("{c} = icmp ne i64 {m}, 0"));
                let (lt, le) = (self.edge(*then), self.edge(*els));
                // `#:` entry check: the raising side is cold (cg21)
                let chk = matches!(self.f.blocks.get(self.cur.0).and_then(|b| b.insts.last()), Some(Inst::IsType { dst, .. }) if dst == cond);
                self.line(&format!("br i1 {c}, label %{lt}, label %{le}{}", if chk { ", !prof !2" } else { "" }));
            }
            Term::BranchUndef { reg, then, els } => {
                let v = self.get(*reg);
                let c = self.tmp();
                self.line(&format!("{c} = icmp eq i64 {v}, {UNDEF}"));
                let (lt, le) = (self.edge(*then), self.edge(*els));
                self.line(&format!("br i1 {c}, label %{lt}, label %{le}"));
            }
            Term::Return(r) => {
                let v = self.get(*r);
                self.leave(&v);
            }
            Term::Raise(r) => {
                let v = self.get(*r);
                self.call("jd_rt_raise", &["%th".into(), v]);
                let e = self.exc_target();
                self.line(&format!("br label %{e}"));
            }
            Term::Throw { kind, val } => {
                let v = self.get(*val);
                let k = match kind {
                    ThrowKind::Break => abi::THROW_BREAK,
                    ThrowKind::Return => abi::THROW_RETURN,
                    ThrowKind::Next => abi::THROW_NEXT,
                };
                self.call("jd_rt_throw", &["%th".into(), "%fr".into(), k.to_string(), v]);
                let e = self.exc_target();
                self.line(&format!("br label %{e}"));
            }
            #[allow(unreachable_patterns)]
            Term::Propagate | _ => {
                let e = self.exc_target();
                self.line(&format!("br label %{e}"));
            }
        }
    }

    fn emit(mut self) -> String {
        let f = self.f;
        let pre = self.m.pre.clone();
        let fi = self.fi;
        // Body first (into self.o) so we know max_args; prologue prepended.
        let handlers: Vec<bool> = {
            let mut h = vec![false; f.blocks.len()];
            for b in &f.blocks {
                if let Some(x) = b.handler {
                    h[x.0 as usize] = true;
                }
            }
            h
        };
        let dmode = self.dm.is_some();
        // compiled code entered after an assumption broke (recursive direct
        // calls, call caches not yet refilled) leaves at once
        let entry_stub = if dmode {
            let b = self.osr.unwrap_or(0);
            self.cur = (b, 0);
            Some(self.deopt_stub(b, 0, DEOPT_ASSUME, None))
        } else {
            None
        };
        for (bi, b) in f.blocks.iter().enumerate() {
            // Typed-version guards exit locally into this generic copy (also
            // with deopt); blocks no exit reaches are dropped by LLVM.
            self.exc = match b.handler {
                Some(h) => format!("bb{}", h.0),
                None => "exit_undef".into(),
            };
            self.start(&format!("bb{bi}"));
            self.cur_fr = self.frame_name(self.frame_in[bi]);
            self.called = false;
            if dmode && self.cold[bi] {
                // generic copy of a scalar-replaced function (an inlining
                // guard missed; the exit materialised the virtual objects
                // into their registers): continue in the interpreter
                self.cur = (bi, 0);
                self.st.iter_mut().for_each(|x| *x = ST_UNK);
                let stub = self.deopt_stub(bi, 0, DEOPT_EXIT, None);
                self.line(&format!("br label %{stub}"));
                continue;
            }
            self.cur = (bi, 0);
            if dmode && handlers[bi] && self.assumes() {
                // reached from a raising call: may have run Ruby code
                self.assume_check(bi, 0, None);
            }
            for (ii, i) in b.insts.iter().enumerate() {
                if self.info.is_some() {
                    self.line(&format!("br label %g{bi}_{ii}"));
                    self.start(&format!("g{bi}_{ii}"));
                }
                self.cur = (bi, ii);
                self.cc_k = 0;
                if self.forced {
                    self.forced_point(bi, ii);
                }
                self.inst(i);
                if self.called && self.assumes() {
                    self.assume_check(bi, ii + 1, None);
                }
            }
            self.cur = (bi, b.insts.len());
            if self.m.trace_eager && self.info.is_some() && matches!(b.insts.last(), Some(Inst::Line(_))) {
                self.line(&format!("br label %g{bi}_{}", b.insts.len()));
                self.start(&format!("g{bi}_{}", b.insts.len()));
            }
            if self.forced {
                self.forced_point(bi, b.insts.len());
            }
            self.term(&b.term);
        }
        // specialised versions, reachable from the entry
        let mut osr_label = self.osr.map(|b| format!("bb{b}"));
        if self.info.is_some() {
            if self.info.as_ref().unwrap().in_loop[0] {
                self.version(0, vec![]);
            }
            if let Some(b) = self.osr {
                if self.info.as_ref().unwrap().in_loop[b] {
                    osr_label = self.version(b, vec![]);
                }
            }
            self.spec = true;
            while let Some((bi, key, l)) = self.work.pop() {
                let b = &f.blocks[bi];
                self.exc = match b.handler {
                    Some(h) => format!("bb{}", h.0),
                    None => "exit_undef".into(),
                };
                self.st = vec![ST_UNK; (f.nregs + 64) as usize];
                for (r, x) in key {
                    self.st[r as usize] = x;
                }
                self.start(&l);
                self.cur_fr = self.frame_name(self.frame_in[bi]);
                self.called = false;
                for (ii, i) in b.insts.iter().enumerate() {
                    self.cur = (bi, ii);
                    self.cc_k = 0;
                    if self.forced {
                        self.forced_point(bi, ii);
                    }
                    if dmode && self.m.ban.contains(&(fi as u32, bi as u32, ii as u32)) {
                        // speculation failed here repeatedly: untyped, with
                        // the raw doubles boxed (they stay valid raw too)
                        let live = self.dm.as_ref().unwrap().1[bi][ii].clone();
                        self.box_raw(&live);
                        for r in live {
                            if self.stv(r) == ST_FLO {
                                self.st[r as usize] = ST_FLOB;
                            }
                        }
                        self.spec = false;
                        self.inst(i);
                        self.spec = true;
                        match jdruby_opt::dst_of(i) {
                            Ok(Some(d)) => self.set_st(d, ST_UNK),
                            Ok(None) => {}
                            Err(()) => self.st.iter_mut().for_each(|x| *x = ST_UNK),
                        }
                    } else {
                        self.inst(i);
                    }
                    if self.called && self.assumes() {
                        self.assume_check(bi, ii + 1, None);
                    }
                }
                self.cur = (bi, b.insts.len());
                if self.forced {
                    self.forced_point(bi, b.insts.len());
                }
                self.term(&b.term);
            }
            self.spec = false;
        }
        if self.m.trace_eager && self.osr.is_none() {
            self.start("trace_unwind");
            // A callback can enable tracing after this invocation began.
            // When an exception unwinds the body it still gets a return
            // event with nil. trace_fire saves/restores the pending throw.
            self.cur_fr = "%fr".into();
            if !self.lazy_fr {
                self.line("store ptr %fr, ptr %th");
            }
            self.trace_exit(&NIL.to_string());
            self.line("br label %exit_undef");
        }
        let side = std::mem::take(&mut self.side);
        self.o.push_str(&side);
        let body = std::mem::take(&mut self.o);

        let mut o = String::new();
        let reg = self.reg_entry;
        let mut wrapper = String::new();
        if reg {
            let n = f.params.req;
            let ps: String = (0..n).map(|i| format!(", i64 %a{i}")).collect();
            let (x, attr) = if self.clone_copy { ("x", "alwaysinline ") } else { ("", "") };
            let _ = writeln!(o, "define internal i64 @{pre}f{fi}{x}r(ptr %th, i64 %self, i64 %blk, i64 %data{ps}) {attr}{{");
        }
        if reg && !self.clone_copy {
            let n = f.params.req;
            // public JdFn entry: arity check, argv -> registers
            let _ = writeln!(
                wrapper,
                "define internal i64 @{pre}f{fi}(ptr %th, i64 %self, i64 %argc, ptr %argv, i64 %blk, i64 %data) {{\nentry:\n  %fr = alloca %Frame, align 8\n  %ok = icmp eq i64 %argc, {n}\n  br i1 %ok, label %go, label %bad, !prof !2\ngo:"
            );
            let mut cs = String::new();
            for i in 0..n {
                let _ = writeln!(wrapper, "  %p{i} = getelementptr inbounds i64, ptr %argv, i64 {i}\n  %a{i} = load i64, ptr %p{i}");
                cs.push_str(&format!(", i64 %a{i}"));
            }
            let _ = writeln!(
                wrapper,
                "  %r = tail call i64 @{pre}f{fi}r(ptr %th, i64 %self, i64 %blk, i64 %data{cs})\n  ret i64 %r\nbad:\n  %prevfr = load ptr, ptr %th"
            );
            let vals = [
                ("ptr", "%prevfr".to_string()),
                ("i64", "%self".to_string()),
                ("i64", "%data".to_string()),
                ("i64", "%blk".to_string()),
                ("i64", NIL.to_string()),
                ("ptr", format!("@{pre}meta{fi}")),
                ("i32", f.line.to_string()),
                ("i32", "0".to_string()),
                ("i64", NIL.to_string()),
            ];
            for (k, (ty, v)) in vals.iter().enumerate() {
                let _ = writeln!(wrapper, "  %fp{k} = getelementptr inbounds %Frame, ptr %fr, i32 0, i32 {k}\n  store {ty} {v}, ptr %fp{k}");
            }
            let _ = writeln!(
                wrapper,
                "  store ptr %fr, ptr %th\n  %ae = call i64 @jd_rt_arity_error(ptr %th, ptr %fr, i64 %argc, i64 {n})\n  store ptr %prevfr, ptr %th\n  ret i64 {UNDEF}\n}}"
            );
        }
        if let Some(_) = self.osr {
            let _ = writeln!(o, "define i64 @{pre}osr{fi}(ptr %th, i64 %self, ptr %osrregs, i64 %blk, i64 %data, ptr %fr) {{");
        } else if !reg {
            let _ = writeln!(
                o,
                "define internal i64 @{pre}f{fi}{}(ptr %th, i64 %self, i64 %argc, ptr %argv, i64 %blk, i64 %data) {}{{",
                if self.clone_copy { "x" } else { "" },
                if self.clone_copy { "alwaysinline " } else if run_once_cold(f) { "noinline optnone " } else { "" }
            );
        }
        o.push_str("entry:\n");
        for r in 0..(f.nregs + self.nscratch).max(1) {
            let _ = writeln!(o, "  %r{r} = alloca i64");
            if self.info.is_some() {
                let _ = writeln!(o, "  %d{r} = alloca double");
            }
        }
        let _ = writeln!(o, "  %argbuf = alloca [{} x i64]", self.max_args);
        for s in 0..self.nspk {
            let _ = writeln!(o, "  %spk{s} = alloca [{} x i8], align 16", abi::rtfns::STACK_PROC_SLOT);
        }
        if self.ndeopt > 0 {
            let _ = writeln!(o, "  %dregs = alloca [{} x i64]", f.nregs.max(1));
        }
        let _ = writeln!(o, "  %amask = add i32 0, {}", self.amask);
        // entry assumption check (see `entry_stub`)
        let udep = !self.m.dep_names.is_empty();
        let pre_iv = self.m.pre.clone();
        let entry_check = |o: &mut String, target: &str| match (&entry_stub, self.amask) {
            (Some(stub), m) if m != 0 || udep => {
                let _ = writeln!(
                    o,
                    "  %eiv = load i32, ptr @{pre_iv}inval\n  %ec = icmp ne i32 %eiv, 0\n  br i1 %ec, label %{stub}, label %{target}, !prof !0"
                );
            }
            _ => {
                let _ = writeln!(o, "  br label %{target}");
            }
        };
        if self.osr.is_none() {
            o.push_str("  %fr = alloca %Frame, align 8\n");
            if self.m.trace_eager {
                if let Some(last) = self.m.trace_regs.get(&fi).and_then(|regs| regs.last()) {
                    let _ = writeln!(o, "  %trace_regs = alloca [{} x i64]\n  %trace_binding = alloca i64\n  store i64 {NIL}, ptr %trace_binding", last + 1);
                }
                self.trace_entry(&mut o, reg);
            }
        }
        // virtual frames of inlined callees, contiguous (jd_deopt takes them)
        if self.nslots > 0 {
            let _ = writeln!(o, "  %ifrs = alloca [{} x %Frame], align 8", self.nslots);
        }
        for s in 0..self.nslots {
            let _ = writeln!(o, "  %ifr{s} = getelementptr inbounds [{} x %Frame], ptr %ifrs, i32 0, i32 {s}", self.nslots);
        }
        if let Some(target) = self.osr {
            // take over the interpreter's registers and its linked frame
            // (only the interpreter's count: the optimised function may have
            // more registers, which start as nil)
            let have = if self.osr_nregs == 0 { f.nregs } else { self.osr_nregs.min(f.nregs) };
            for r in 0..have {
                let _ = writeln!(o, "  %oi{r} = getelementptr inbounds i64, ptr %osrregs, i64 {r}\n  %ov{r} = load i64, ptr %oi{r}\n  store i64 %ov{r}, ptr %r{r}");
            }
            for r in have..f.nregs + self.nscratch {
                let _ = writeln!(o, "  store i64 {NIL}, ptr %r{r}");
            }
            o.push_str("  %prevfr = load ptr, ptr %fr\n");
            o.push_str("  %frline = getelementptr inbounds %Frame, ptr %fr, i32 0, i32 6\n");
            let _ = writeln!(o, "  %redef = load ptr, ptr @{pre}redefp, !invariant.load !1");
            let _ = writeln!(o, "  %serial = load ptr, ptr @{pre}serialp, !invariant.load !1");
            let _ = writeln!(o, "  %core = load ptr, ptr @{pre}corep, !invariant.load !1");
            if matches!(f.kind, FuncKind::Block | FuncKind::Lambda | FuncKind::Eval) {
                let _ = writeln!(
                    o,
                    "  %dataptr = inttoptr i64 %data to ptr\n  %envp = getelementptr inbounds i8, ptr %dataptr, i64 {PROC_ENV_OFFSET}\n  %outer = load i64, ptr %envp"
                );
            } else {
                let _ = writeln!(o, "  %outer = add i64 {NIL}, 0");
            }
            if !f.env_slots.is_empty() {
                o.push_str("  %fp4 = getelementptr inbounds %Frame, ptr %fr, i32 0, i32 4\n  %myenv = load i64, ptr %fp4\n");
            } else {
                o.push_str("  %myenv = add i64 %outer, 0\n");
            }
            let l = osr_label.unwrap_or_else(|| format!("bb{target}"));
            entry_check(&mut o, &l);
            o.push_str(&body);
            o.push_str("exit_undef:\n");
            if f.catches_return {
                let _ = writeln!(o, "  %cr = call i64 @jd_rt_catch(ptr %th, ptr %fr, i64 {})", abi::THROW_RETURN);
                o.push_str("  store ptr %prevfr, ptr %th\n  ret i64 %cr\n");
            } else {
                let _ = writeln!(o, "  store ptr %prevfr, ptr %th\n  ret i64 {UNDEF}");
            }
            o.push_str("}\n");
            let extra = std::mem::take(&mut self.m.out);
            return format!("{extra}{o}");
        }
        for r in 0..f.nregs {
            let _ = writeln!(o, "  store i64 {NIL}, ptr %r{r}");
        }
        o.push_str("  %prevfr = load ptr, ptr %th\n");
        let fld = |o: &mut String, k: u32, ty: &str, v: &str| {
            let _ = writeln!(o, "  %fp{k} = getelementptr inbounds %Frame, ptr %fr, i32 0, i32 {k}");
            let _ = writeln!(o, "  store {ty} {v}, ptr %fp{k}");
        };
        let lnk = format!(
            "  call void @jd_lnk(ptr %th, ptr %fr, ptr %lkd, i64 %self, i64 %data, i64 %blk, ptr @{pre}meta{fi})\n"
        );
        if self.lazy_fr {
            assert!(NIL as u64 == 4, "jd_lnk stores nil as 4");
            o.push_str("  %lkd = alloca i1\n  store i1 false, ptr %lkd\n");
            let _ = writeln!(o, "  %lineloc = alloca i32\n  store i32 {}, ptr %lineloc", f.line);
        } else {
            fld(&mut o, 0, "ptr", "%prevfr");
            fld(&mut o, 1, "i64", "%self");
            fld(&mut o, 2, "i64", "%data");
            fld(&mut o, 3, "i64", "%blk");
            fld(&mut o, 4, "i64", &NIL.to_string());
            fld(&mut o, 5, "ptr", &format!("@{pre}meta{fi}"));
            fld(&mut o, 6, "i32", &f.line.to_string());
            fld(&mut o, 7, "i32", "0");
            fld(&mut o, 8, "i64", &NIL.to_string());
        }
        let lnk = if self.lazy_fr { lnk } else { String::new() };
        o.push_str("  %frline = getelementptr inbounds %Frame, ptr %fr, i32 0, i32 6\n");
        if !self.lazy_fr {
            o.push_str("  store ptr %fr, ptr %th\n");
        }
        let _ = writeln!(o, "  %redef = load ptr, ptr @{pre}redefp, !invariant.load !1");
        let _ = writeln!(o, "  %serial = load ptr, ptr @{pre}serialp, !invariant.load !1");
        let _ = writeln!(o, "  %core = load ptr, ptr @{pre}corep, !invariant.load !1");
        // outer env for closures
        let closure = matches!(f.kind, FuncKind::Block | FuncKind::Lambda | FuncKind::Eval);
        if closure {
            // data is the Proc; its captured env is at PROC_ENV_OFFSET.
            let _ = writeln!(
                o,
                "  %dataptr = inttoptr i64 %data to ptr\n  %envp = getelementptr inbounds i8, ptr %dataptr, i64 {PROC_ENV_OFFSET}\n  %outer = load i64, ptr %envp"
            );
        } else {
            let _ = writeln!(o, "  %outer = add i64 {NIL}, 0");
        }
        // parameters
        let pr = &f.params;
        let mut pc = String::new();
        if reg {
            for i in 0..pr.req {
                let _ = writeln!(pc, "  store i64 %a{i}, ptr %r{i}");
            }
        } else if pr.is_simple() {
            let lenient = f.kind == FuncKind::Block;
            let strict = matches!(f.kind, FuncKind::Method | FuncKind::Lambda);
            if strict {
                let _ = writeln!(pc, "  %arok = icmp eq i64 %argc, {}", pr.req);
                pc.push_str("  br i1 %arok, label %args, label %arity, !prof !2\narity:\n");
                pc.push_str(&lnk);
                let _ = writeln!(pc, "  %ae = call i64 @jd_rt_arity_error(ptr %th, ptr %fr, i64 %argc, i64 {})", pr.req);
                pc.push_str("  br label %exit_undef\nargs:\n");
            }
            for i in 0..pr.req {
                let _ = writeln!(pc, "  %ap{i} = getelementptr inbounds i64, ptr %argv, i64 {i}");
                if lenient {
                    let _ = writeln!(pc, "  %ah{i} = icmp ugt i64 %argc, {i}");
                    let _ = writeln!(pc, "  br i1 %ah{i}, label %ahy{i}, label %ahn{i}");
                    let _ = writeln!(pc, "ahy{i}:\n  %av{i} = load i64, ptr %ap{i}\n  store i64 %av{i}, ptr %r{i}\n  br label %ahn{i}\nahn{i}:");
                } else {
                    let _ = writeln!(pc, "  %av{i} = load i64, ptr %ap{i}\n  store i64 %av{i}, ptr %r{i}");
                }
            }
        } else {
            let n = pr.slot_count().max(1);
            let _ = writeln!(o, "  %locals = alloca [{n} x i64]");
            // Required/optional positionals, optional keywords and `&blk`, called
            // without keywords and with an argument count in range: the fast
            // path of args.rs bind_args, inline (no call, the frame stays
            // unlinked): ~10k of the ~11k binder calls of a Rails request.
            // A lenient block that may auto-splat its one argument, any
            // keyword flag and any other count take the call.
            if !pr.rest && pr.post == 0 && !pr.kw.iter().any(|&(_, required)| required)
                && !pr.kwrest && !pr.no_kwargs && !pr.forward_all && bind_inline_emit()
            {
                let (req, opt) = (pr.req, pr.opt);
                let _ = writeln!(pc, "  %bkw = getelementptr inbounds i8, ptr %th, i64 {THREAD_KW_OFFSET}");
                pc.push_str("  %bkv = load i8, ptr %bkw\n  %bk0 = icmp eq i8 %bkv, 0\n");
                let _ = writeln!(pc, "  %bge = icmp uge i64 %argc, {req}\n  %ble = icmp ule i64 %argc, {}", req + opt);
                pc.push_str("  %bc1 = and i1 %bk0, %bge\n  %bc2 = and i1 %bc1, %ble\n");
                let strict = matches!(f.kind, FuncKind::Method | FuncKind::Lambda);
                if !strict && (pr.autosplat || req + opt > 1) {
                    pc.push_str("  %bn1 = icmp ne i64 %argc, 1\n  %bc3 = and i1 %bc2, %bn1\n");
                } else {
                    pc.push_str("  %bc3 = and i1 %bc2, true\n");
                }
                pc.push_str("  br i1 %bc3, label %bfast, label %bslow, !prof !2\nbfast:\n");
                for i in 0..req + opt {
                    let _ = writeln!(pc, "  %bp{i} = getelementptr inbounds i64, ptr %argv, i64 {i}\n  %bl{i} = getelementptr inbounds i64, ptr %locals, i64 {i}");
                    if i < req {
                        let _ = writeln!(pc, "  %bv{i} = load i64, ptr %bp{i}\n  store i64 %bv{i}, ptr %bl{i}");
                    } else {
                        let _ = writeln!(pc, "  %bh{i} = icmp ugt i64 %argc, {i}\n  br i1 %bh{i}, label %bhy{i}, label %bhn{i}");
                        let _ = writeln!(pc, "bhy{i}:\n  %bv{i} = load i64, ptr %bp{i}\n  br label %bhj{i}\nbhn{i}:\n  br label %bhj{i}");
                        let _ = writeln!(pc, "bhj{i}:\n  %bo{i} = phi i64 [ %bv{i}, %bhy{i} ], [ {UNDEF}, %bhn{i} ]\n  store i64 %bo{i}, ptr %bl{i}");
                    }
                }
                // The call supplied no keywords. Leave their default
                // expressions to the Ruby prologue, exactly as bind_args does.
                let after_kw = req + opt + pr.kw.len() as u32;
                for i in req + opt..after_kw {
                    let _ = writeln!(pc, "  %bl{i} = getelementptr inbounds i64, ptr %locals, i64 {i}\n  store i64 {UNDEF}, ptr %bl{i}");
                }
                if pr.block {
                    let _ = writeln!(pc, "  %blb = getelementptr inbounds i64, ptr %locals, i64 {after_kw}\n  store i64 %blk, ptr %blb");
                }
                pc.push_str("  br label %bound\nbslow:\n");
            }
            pc.push_str(&lnk);
            let _ = writeln!(
                pc,
                "  %ba = call i64 @jd_rt_bind_args(ptr %th, ptr %fr, ptr @{pre}meta{fi}, i64 %argc, ptr %argv, ptr %locals)"
            );
            let _ = writeln!(pc, "  %bau = icmp eq i64 %ba, {UNDEF}");
            pc.push_str("  br i1 %bau, label %exit_undef, label %bound\nbound:\n");
            // Keyword slots are bound in required-first order (ABI); the
            // registers follow declaration order.
            let kwbase = pr.req + pr.opt + pr.rest as u32 + pr.post;
            let perm = kw_perm(pr);
            for i in 0..pr.slot_count() {
                let r = if i >= kwbase && i < kwbase + perm.len() as u32 {
                    kwbase + perm[(i - kwbase) as usize] as u32
                } else {
                    i
                };
                let _ = writeln!(pc, "  %lp{i} = getelementptr inbounds i64, ptr %locals, i64 {i}");
                let _ = writeln!(pc, "  %lv{i} = load i64, ptr %lp{i}\n  store i64 %lv{i}, ptr %r{r}");
            }
        }
        o.push_str(&pc);
        if stack_env_fn(f) {
            // yj7: frame Env (jdruby-runtime call.rs stack_env_make; the
            // runtime picks the heap when JDRUBY_STACK_ENV is off)
            let n = f.env_slots.len();
            let _ = writeln!(o, "  %senv = alloca [{} x i64], align 16", STACK_ENV_SLOTS_OFF / 8 + n + 1);
            let _ = writeln!(o, "  %myenv = call i64 @jd_rt_env_frame(ptr %th, ptr %senv, i64 %outer, i64 {n})");
            o.push_str("  store i64 %myenv, ptr %fp4\n");
        } else if !f.env_slots.is_empty() {
            let _ = writeln!(
                o,
                "  %myenv = call i64 @jd_rt_env_new(ptr %th, i64 %outer, i64 {})",
                f.env_slots.len()
            );
            o.push_str("  store i64 %myenv, ptr %fp4\n");
            if f.kind == FuncKind::Eval {
                // the driver adopts this env into the eval's Binding
                let _ = writeln!(o, "  store i64 %myenv, ptr @{pre}evalenv");
            }
        } else {
            o.push_str("  %myenv = add i64 %outer, 0\n");
        }
        let first = if self.info.as_ref().map(|i| i.in_loop[0]).unwrap_or(false) { "s0_0" } else { "bb0" };
        entry_check(&mut o, first);
        o.push_str(&body);
        o.push_str("exit_undef:\n");
        if f.catches_return {
            let _ = writeln!(o, "  %cr = call i64 @jd_rt_catch(ptr %th, ptr %fr, i64 {})", abi::THROW_RETURN);
            o.push_str("  store ptr %prevfr, ptr %th\n  ret i64 %cr\n");
        } else if self.lazy_fr {
            let _ = writeln!(o, "  call void @jd_unlnk(ptr %th, ptr %fr, ptr %lkd)\n  ret i64 {UNDEF}");
        } else {
            let _ = writeln!(o, "  store ptr %prevfr, ptr %th\n  ret i64 {UNDEF}");
        }
        o.push_str("}\n");
        let extra = std::mem::take(&mut self.m.out);
        if reg && !self.clone_copy && self.lazy_fr && self.osr.is_none() && self.dm.is_none() && leaf_split_on() {
            let name = format!("@{pre}f{fi}r");
            let args: String = (0..f.params.req).map(|i| format!(", i64 %a{i}")).collect();
            if let Some(w) = leaf_split(&o, &name, &format!("(ptr %th, i64 %self, i64 %blk, i64 %data{args})")) {
                // the full body stays out of line (else LLVM inlines it back
                // into its only caller, the wrapper); call sites inline the
                // wrapper instead
                let full = o.replacen(&format!("{name}("), &format!("{name}c("), 1).replacen(" {\n", " noinline {\n", 1);
                return format!("{extra}{wrapper}{w}{full}");
            }
        }
        format!("{extra}{wrapper}{o}")
    }
}

/// Unique-definition self-recursive direct calls (cg14, `direct_call`);
/// `JDRUBY_UNIQ_CALLS=0` disables.
/// Per-site fstring slots for frozen literals (`JDRUBY_FSTR_CACHE=0`: off;
/// same switch as jdruby-interp `fstr_cache`).
fn fstr_cache() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_FSTR_CACHE").as_deref() != Ok("0"))
}

/// Per-site slots for constant regexp literals (default on, `JDRUBY_RE_CACHE=0`: off;
/// same switch as jdruby-runtime `assume::re_cache`).
fn re_cache() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_RE_CACHE").as_deref() != Ok("0"))
}

fn uniq_calls() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_UNIQ_CALLS").as_deref() != Ok("0"))
}

fn leaf_split_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_LEAFSPLIT").as_deref() != Ok("0"))
}

/// Leaf split (cg13). From the LLVM text of a register-entry method
/// `name`, builds a small wrapper with the same name holding only its
/// *pure prefix*: the blocks reachable from the entry that have no effect
/// outside the activation (no call except a few pure intrinsics/helpers, no
/// store except to the activation's own allocas). Every edge leaving that
/// region becomes a tail call of the full function (renamed `{name}c` by the
/// caller) with the original arguments: since nothing observable happened
/// yet, restarting from the beginning is equivalent. Leaf paths (fib's
/// `n < 2`) then run without the callee-saved register saves and stack frame
/// the full body needs, and self-recursive call sites inline the wrapper so
/// a leaf call costs a compare. `JDRUBY_LEAFSPLIT=0` disables.
/// Returns None when the entry block is not pure or no `ret` is reachable
/// through pure blocks.
pub(crate) fn leaf_split(o: &str, name: &str, sig_args: &str) -> Option<String> {
    let mut lines = o.lines();
    let header = lines.next()?;
    if !header.starts_with("define ") || !header.contains(&format!("{name}(")) {
        return None;
    }
    // blocks: (label, lines)
    let mut blocks: Vec<(String, Vec<&str>)> = vec![(String::new(), vec![])];
    for l in lines {
        if l == "}" {
            break;
        }
        if !l.starts_with(' ') && l.ends_with(':') && !l.is_empty() {
            let lab = l[..l.len() - 1].to_string();
            if blocks.len() == 1 && blocks[0].1.is_empty() && blocks[0].0.is_empty() {
                blocks[0].0 = lab;
            } else {
                blocks.push((lab, vec![]));
            }
            continue;
        }
        if l.trim().is_empty() {
            continue;
        }
        blocks.last_mut()?.1.push(l);
    }
    // local pointers: allocas and GEPs of locals (text order, to a fixpoint)
    let mut local: std::collections::HashSet<String> = std::collections::HashSet::new();
    loop {
        let before = local.len();
        for (_, ls) in &blocks {
            for l in ls {
                let t = l.trim();
                if let Some((lhs, rhs)) = t.split_once(" = ") {
                    if rhs.starts_with("alloca ") {
                        local.insert(lhs.to_string());
                    } else if rhs.starts_with("getelementptr") {
                        if let Some(base) = rhs.split(", ptr ").nth(1).map(|s| s.split(',').next().unwrap_or("").trim()) {
                            if local.contains(base) {
                                local.insert(lhs.to_string());
                            }
                        }
                    }
                }
            }
        }
        if local.len() == before {
            break;
        }
    }
    const PURE: &[&str] = &[
        "@llvm.read_register",
        "@llvm.sadd.with.overflow",
        "@llvm.ssub.with.overflow",
        "@llvm.smul.with.overflow",
        "@llvm.expect",
        "@jd_class_of_inv(",
        "@jd_class_of(",
        "@jd_flo_unbox(",
        // a no-op while the frame is not linked, and linking (`jd_lnk`) is
        // not pure: inside the pure region it never does anything
        "@jd_unlnk(",
    ];
    let pure_line = |l: &str| -> bool {
        let t = l.trim();
        if t.contains("atomicrmw") || t.contains("cmpxchg") || t.starts_with("fence") || t.starts_with("switch") || t.contains("invoke ") {
            return false;
        }
        if t.contains("call ") {
            return PURE.iter().any(|p| t.contains(p));
        }
        if let Some(rest) = t.strip_prefix("store ") {
            if rest.starts_with("volatile") {
                return false;
            }
            let p = rest.rsplit(", ptr ").next().unwrap_or("").split(',').next().unwrap_or("").trim();
            return local.contains(p);
        }
        true
    };
    let idx: std::collections::HashMap<&str, usize> = blocks.iter().enumerate().map(|(i, (l, _))| (l.as_str(), i)).collect();
    let succs = |ls: &[&str]| -> Vec<String> {
        let t = ls.last().map(|s| s.trim()).unwrap_or("");
        t.split("label %").skip(1).map(|s| s.split(|c: char| c == ',' || c == ' ').next().unwrap_or("").to_string()).collect()
    };
    let pure: Vec<bool> = blocks.iter().map(|(_, ls)| ls.iter().all(|l| pure_line(l))).collect();
    if std::env::var_os("JDRUBY_LEAFSPLIT_DEBUG").is_some() {
        for (b, (lab, ls)) in blocks.iter().enumerate() {
            let bad: Vec<&&str> = ls.iter().filter(|l| !pure_line(l)).take(2).collect();
            eprintln!("leafsplit {name} {lab}: pure={} {:?}", pure[b], bad);
        }
    }
    if !pure[0] {
        return None;
    }
    let mut keep = vec![false; blocks.len()];
    keep[0] = true;
    let mut work = vec![0usize];
    let mut has_ret = false;
    while let Some(b) = work.pop() {
        let ls = &blocks[b].1;
        if ls.last().is_some_and(|t| t.trim().starts_with("ret ")) {
            has_ret = true;
        }
        for s in succs(ls) {
            if let Some(&j) = idx.get(s.as_str()) {
                if pure[j] && !keep[j] {
                    keep[j] = true;
                    work.push(j);
                }
            }
        }
    }
    if !has_ret || keep.iter().filter(|&&k| k).count() == blocks.len() {
        return None;
    }
    let kept: std::collections::HashSet<&str> =
        blocks.iter().zip(&keep).filter(|(_, &k)| k).map(|((l, _), _)| l.as_str()).collect();
    let mut w = String::new();
    // inlined into every call site (the self-recursive ones in the full body
    // included): a leaf call is then a few compares, no call at all
    match header.strip_suffix(" {") {
        Some(h) if std::env::var_os("JDRUBY_LEAFSPLIT_NOINLINE").is_none() => {
            w.push_str(h);
            w.push_str(" alwaysinline {");
        }
        _ => w.push_str(header),
    }
    w.push('\n');
    for (bi, (lab, ls)) in blocks.iter().enumerate() {
        if !keep[bi] {
            continue;
        }
        if !lab.is_empty() {
            w.push_str(lab);
            w.push_str(":\n");
        }
        for (k, l) in ls.iter().enumerate() {
            let t = l.trim();
            if k + 1 == ls.len() {
                // terminator: edges out of the pure region divert
                let mut parts = t.split("label %");
                let mut s = parts.next().unwrap_or("").to_string();
                for p in parts {
                    let end = p.find(|c: char| c == ',' || c == ' ').unwrap_or(p.len());
                    let (x, tail) = p.split_at(end);
                    s.push_str("label %");
                    s.push_str(if kept.contains(x) { x } else { "leafdivert" });
                    s.push_str(tail);
                }
                w.push_str("  ");
                w.push_str(&s);
                w.push('\n');
            } else if let Some((lhs, rhs)) = t.split_once(" = phi ") {
                // drop incoming values from blocks that are not kept
                let (ty, rest) = rhs.split_once(' ')?;
                let ents: Vec<&str> = rest.split("], [").collect();
                let mut out = vec![];
                for e in ents {
                    let e2 = e.trim().trim_start_matches('[').trim_end_matches(']').trim();
                    let pred = e2.rsplit(", %").next().unwrap_or("").trim();
                    if kept.contains(pred) {
                        out.push(format!("[ {} ]", e2));
                    }
                }
                if out.is_empty() {
                    return None;
                }
                let _ = writeln!(w, "  {lhs} = phi {ty} {}", out.join(", "));
            } else {
                w.push_str(l);
                w.push('\n');
            }
        }
    }
    let _ = writeln!(w, "leafdivert:\n  %leafr = tail call i64 {name}c{sig_args}\n  ret i64 %leafr\n}}");
    Some(w)
}

/// Blocks reachable only through a scalar-replacement exit (jdruby-opt
/// sroa.rs: the else-target of an inlining guard that only materialises
/// objects and jumps into the generic copy): the cold generic version.
fn generic_copy(f: &Function) -> Vec<bool> {
    let n = f.blocks.len();
    let mut exit = vec![false; n];
    for b in &f.blocks {
        if let (
            Some(Inst::InlineCheck { dst, .. } | Inst::NewCheck { dst, .. } | Inst::IsType { dst, .. }),
            Term::Branch { cond, els, .. },
        ) = (b.insts.last(), &b.term)
        {
            let e = &f.blocks[els.0 as usize];
            if dst == cond
                && matches!(e.term, Term::Jump(_))
                && e.insts.iter().all(|i| matches!(i, Inst::NewObj { .. } | Inst::IvarSetOf { .. } | Inst::Move { .. }))
            {
                exit[els.0 as usize] = true;
            }
        }
    }
    if !exit.iter().any(|&x| x) {
        return vec![false; n];
    }
    let mut seen = vec![false; n];
    let mut work = vec![0usize];
    seen[0] = true;
    while let Some(b) = work.pop() {
        if exit[b] {
            continue;
        }
        let blk = &f.blocks[b];
        let mut out = vec![];
        if let Some(h) = blk.handler {
            out.push(h.0 as usize);
        }
        match &blk.term {
            Term::Jump(t) => out.push(t.0 as usize),
            Term::Branch { then, els, .. } | Term::BranchUndef { then, els, .. } => {
                out.push(then.0 as usize);
                out.push(els.0 as usize);
            }
            _ => {}
        }
        for s in out {
            if s < n && !seen[s] {
                seen[s] = true;
                work.push(s);
            }
        }
    }
    seen.iter().map(|s| !s).collect()
}

/// `generic_copy` plus the raising side of every `#:` entry check (cg21):
/// it only builds a message and raises, so it is emitted compact (runtime
/// calls) or, with deopt, as a stub that finishes in the interpreter.
fn cold_blocks(f: &Function) -> Vec<bool> {
    let mut cold = generic_copy(f);
    for b in &f.blocks {
        if let (Some(Inst::IsType { dst, .. }), Term::Branch { cond, els, .. }) = (b.insts.last(), &b.term) {
            let e = els.0 as usize;
            if dst == cond && e < cold.len() && matches!(f.blocks[e].term, Term::Raise(_)) && f.blocks[e].handler.is_none() {
                cold[e] = true;
            }
        }
    }
    cold
}

/// Current frame slot at the entry of every block (`FramePush`/`FrameSet`
/// from inlining; the inliner keeps it consistent across predecessors) and
/// the number of virtual frame slots.
fn frame_states(f: &Function) -> (Vec<Option<u32>>, u32) {
    let n = f.blocks.len();
    let mut nslots = 0;
    for b in &f.blocks {
        for i in &b.insts {
            if let Inst::FramePush { slot, .. } = i {
                nslots = nslots.max(slot + 1);
            }
        }
    }
    if nslots == 0 || n == 0 {
        return (vec![None; n], 0);
    }
    let mut st: Vec<Option<Option<u32>>> = vec![None; n];
    st[0] = Some(None);
    let mut work = vec![0usize];
    while let Some(b) = work.pop() {
        let mut s = st[b].unwrap();
        let blk = &f.blocks[b];
        let mut out = vec![];
        if let Some(h) = blk.handler {
            out.push((h.0 as usize, s));
        }
        for i in &blk.insts {
            match i {
                Inst::FramePush { slot, .. } => s = Some(*slot),
                Inst::FrameSet { slot } => s = *slot,
                _ => {}
            }
        }
        match &blk.term {
            Term::Jump(t) => out.push((t.0 as usize, s)),
            Term::Branch { then, els, .. } | Term::BranchUndef { then, els, .. } => {
                out.push((then.0 as usize, s));
                out.push((els.0 as usize, s));
            }
            _ => {}
        }
        for (t, s) in out {
            if t < n && st[t].is_none() {
                st[t] = Some(s);
                work.push(t);
            }
        }
    }
    (st.into_iter().map(|x| x.flatten()).collect(), nslots)
}

/// Metadata nodes referenced by emitted code.
pub const METADATA: &str = "!0 = !{!\"branch_weights\", i32 1, i32 2000}\n!1 = !{}\n!2 = !{!\"branch_weights\", i32 2000, i32 1}\n!3 = !{!\"rsp\"}\n";

/// Top-level, class-body and eval code without loops runs once: compiling it
/// with `optnone` (fast instruction selection, no IR passes) saves most of
/// its compile time.
/// With JDRUBY_SELFINLINE=1, small methods that call themselves by name get an always-inline copy
/// (recursion unrolled once, `FnCx::dc_self`). Size-limited: the copy
/// doubles the method's IR (compile time).
fn self_inline_clone(p: &Program, fi: usize) -> bool {
    let f = &p.funcs[fi];
    // Off by default: measured on the box (same run, load ~50) the copy's
    // extra compile time outweighs the ~15% faster recursion on the bench
    // programs (fib.rb 141 vs 122 ms, binary_trees 1.08 vs 0.96 s). Worth it
    // only once a second tier compiles it for hot methods.
    if !matches!(f.kind, FuncKind::Method) || std::env::var_os("JDRUBY_SELFINLINE").is_none() {
        return false;
    }
    let mut n = 0;
    let mut selfcall = false;
    for b in &f.blocks {
        for i in &b.insts {
            n += 1;
            if let Inst::Send { name, flags, .. } = i {
                if flags.fcall && p.symbols[name.0 as usize] == f.name {
                    selfcall = true;
                }
            }
        }
    }
    selfcall && n <= 48
}

fn run_once_cold(f: &Function) -> bool {
    matches!(f.kind, FuncKind::Top | FuncKind::ClassBody | FuncKind::Eval) && !has_loop(f)
}

/// Any backward branch (block order is the lowering order: loops jump back).
fn has_loop(f: &Function) -> bool {
    !no_back_edge(f)
}

fn no_back_edge(f: &Function) -> bool {
    for (i, b) in f.blocks.iter().enumerate() {
        let back = |t: BlockId| (t.0 as usize) <= i;
        match b.term {
            Term::Jump(t) if back(t) => return false,
            Term::Branch { then, els, .. } | Term::BranchUndef { then, els, .. } if back(then) || back(els) => {
                return false
            }
            _ => {}
        }
    }
    true
}

/// Keyword order for `ParamSpec`: required keywords first (stable), as
/// declaration indices.
fn kw_perm(p: &Params) -> Vec<usize> {
    let mut v: Vec<usize> = (0..p.kw.len()).filter(|&i| p.kw[i].1).collect();
    v.extend((0..p.kw.len()).filter(|&i| !p.kw[i].1));
    v
}

fn special(s: Special) -> (u32, u32) {
    match s {
        Special::LastMatch => (0, 0),
        Special::NthMatch(n) => (1, n),
        Special::MatchAll => (2, 0),
        Special::PreMatch => (3, 0),
        Special::PostMatch => (4, 0),
        Special::LastParen => (5, 0),
        Special::LastLine => (6, 0),
    }
}
