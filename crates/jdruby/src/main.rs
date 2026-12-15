//! The `jdruby` command: `ruby`-compatible where the options overlap.

mod prof;

use jdruby_codegen::{EmitOpts, Jit};
use jdruby_ir::Program;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{exit, Command};

const VERSION: &str = concat!("jdruby ", env!("CARGO_PKG_VERSION"), " (ruby 4.0.9 compatible) [x86_64-linux]");

#[derive(Default)]
struct Opts {
    script: Option<String>,
    inline: Vec<Vec<u8>>,
    args: Vec<String>,
    includes: Vec<String>,
    requires: Vec<String>,
    warn: bool,
    dump_ir: bool,
    dump_llvm: bool,
    opt: u32,
    build: bool,
    output: Option<String>,
    native: String,
    allow_native: Vec<String>,
    /// Execution tier (ADR-0002): 0 interpreter only, 1 tiered, 2 compile
    /// everything (`--interp`, `--jit=tiered|eager`, `JDRUBY_TIER`).
    tier: u32,
    /// `--enable-gems` / `--disable-gems` (None: boot RubyGems when GEM_HOME,
    /// GEM_PATH or BUNDLE_GEMFILE is set, else lazily on a failed require).
    gems: Option<bool>,
}

/// Switches from `JDRUBY_OPT` (jdruby switches: -O, --interp, --jit=, -I,
/// -r, -w) and `RUBYOPT` (-I -r -w -W -d -v; other words are ignored).
fn env_switches(o: &mut Opts, words: &[String], ruby: bool) {
    let mut it = words.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-I" => o.includes.extend(it.next().cloned()),
            "-r" => o.requires.extend(it.next().cloned()),
            "-w" | "-W" | "-v" | "-d" => o.warn = true,
            s if s.starts_with("-W") => o.warn = true,
            s if s.starts_with("-I") => o.includes.push(s[2..].to_string()),
            s if s.starts_with("-r") => o.requires.push(s[2..].to_string()),
            s if !ruby && s.starts_with("-O") && s.len() == 3 => o.opt = s[2..].parse().unwrap_or(o.opt),
            s if !ruby && tier_switch(o, s) => {}
            "--disable-gems" | "--disable=gems" => o.gems = Some(false),
            "--enable-gems" | "--enable=gems" => o.gems = Some(true),
            _ => {}
        }
    }
}

fn tier_switch(o: &mut Opts, s: &str) -> bool {
    o.tier = match s {
        "--interp" => 0,
        "--jit=tiered" | "--jit" => 1,
        "--jit=eager" => 2,
        _ => return false,
    };
    true
}

fn usage() -> ! {
    eprintln!(
        "Usage: jdruby [switches] [--] [programfile] [arguments]\n       jdruby build file.rb [-o exe] [-O0..3]\n  -e 'code'      one line of script\n  -I dir         add to $LOAD_PATH\n  -r lib         require lib before the script\n  -w             warnings on\n  -O0..-O3       optimisation level of compiled code (default 2)\n  --interp       interpret only (JDRUBY_TIER=0)\n  --jit=eager    compile everything up front (JDRUBY_TIER=2; default: tiered)\n  --dump-ir      print JDRuby IR and exit\n  --dump-llvm    print optimised LLVM IR and exit\n  --native=allow|deny  native (FFI) policy
  --allow-native=libs  libraries allowed under deny
  -v, --version  print the version"
    );
    exit(1)
}

/// argv words, lossily as Strings; `last_raw` gives the exact bytes of the
/// word returned last.
struct Args {
    v: Vec<Vec<u8>>,
    i: usize,
}
impl Args {
    fn peek(&self) -> Option<String> {
        self.v.get(self.i).map(|b| String::from_utf8_lossy(b).into_owned())
    }
    fn last_raw(&self) -> Vec<u8> {
        self.v[self.i - 1].clone()
    }
}
impl Iterator for Args {
    type Item = String;
    fn next(&mut self) -> Option<String> {
        let s = self.peek()?;
        self.i += 1;
        Some(s)
    }
}

fn parse() -> Opts {
    let mut o = Opts { opt: 2, tier: jdruby_interp::tier(), ..Default::default() };
    for (k, ruby) in [("JDRUBY_OPT", false), ("RUBYOPT", true)] {
        if let Ok(v) = std::env::var(k) {
            let w: Vec<String> = v.split_whitespace().map(String::from).collect();
            env_switches(&mut o, &w, ruby);
        }
    }
    let env_inc = std::mem::take(&mut o.includes);
    // argv may hold non-UTF-8 bytes: `-e` code is kept as bytes (its encoding
    // comes from a magic comment), everything else is converted lossily.
    let raw: Vec<Vec<u8>> = {
        use std::os::unix::ffi::OsStringExt;
        std::env::args_os().skip(1).map(|a| a.into_vec()).collect()
    };
    let mut it = Args { v: raw, i: 0 };
    if it.peek().map(|s| s == "build").unwrap_or(false) {
        o.build = true;
        it.next();
    }
    while let Some(a) = it.next() {
        if !o.build && (o.script.is_some() || (!o.inline.is_empty() && !a.starts_with('-'))) {
            o.args.push(a);
            o.args.extend(it.by_ref());
            break;
        }
        match a.as_str() {
            "-v" | "--version" => {
                println!("{VERSION}");
                if a == "--version" || it.peek().is_none() {
                    exit(0);
                }
                o.warn = true;
            }
            "-w" | "-W" => o.warn = true,
            "--dump-ir" => o.dump_ir = true,
            "--dump-llvm" => o.dump_llvm = true,
            "-h" | "--help" => usage(),
            "-e" => {
                it.next().unwrap_or_else(|| usage());
                o.inline.push(it.last_raw())
            }
            "-I" => o.includes.push(it.next().unwrap_or_else(|| usage())),
            "-r" => o.requires.push(it.next().unwrap_or_else(|| usage())),
            "-o" => o.output = Some(it.next().unwrap_or_else(|| usage())),
            "--" => {
                if let Some(s) = it.next() {
                    o.script = Some(s);
                }
            }
            s if s.starts_with("--native=") => o.native = s[9..].to_string(),
            s if s.starts_with("--allow-native=") => {
                o.allow_native.extend(s[15..].split(',').filter(|x| !x.is_empty()).map(String::from))
            }
            "-" => o.script = Some("-".into()),
            s if s.starts_with("-O") && s.len() == 3 => o.opt = s[2..].parse().unwrap_or_else(|_| usage()),
            s if tier_switch(&mut o, s) => {}
            s if s.starts_with("-e") => o.inline.push(it.last_raw()[2..].to_vec()),
            s if s == "--disable-gems" || s.starts_with("--disable=") || s.starts_with("--enable=") || s == "--enable-gems" => {
                let on = s.starts_with("--enable");
                let what = s.split_once('=').map(|x| x.1).unwrap_or("gems");
                if what.split(',').any(|w| w == "gems" || w == "all") {
                    o.gems = Some(on);
                }
            }
            // CRuby's per-feature forms (`--disable-did-you-mean`, ...): the
            // features we do not boot (did_you_mean, error_highlight,
            // syntax_suggest) and the JIT switches are accepted as no-ops
            s if matches!(
                s.strip_prefix("--disable-").or_else(|| s.strip_prefix("--enable-")).map(|f| f.replace('-', "_")).as_deref(),
                Some("did_you_mean" | "error_highlight" | "syntax_suggest" | "yjit" | "rjit" | "jit")
            ) => {}
            "--yjit" => {}
            s if s.starts_with("-I") => o.includes.push(s[2..].to_string()),
            s if s.starts_with("-r") => o.requires.push(s[2..].to_string()),
            s if s.starts_with('-') => {
                eprintln!("jdruby: invalid option {s}  (-h will show valid options) (RuntimeError)");
                exit(1)
            }
            _ => o.script = Some(a),
        }
    }
    // $LOAD_PATH order: -I, then RUBYOPT/JDRUBY_OPT -I, then RUBYLIB
    o.includes.extend(env_inc);
    if let Ok(v) = std::env::var("RUBYLIB") {
        o.includes.extend(v.split(':').filter(|x| !x.is_empty()).map(String::from));
    }
    o
}

fn lower(src: &[u8], file: &str, o: &Opts, optimize: bool) -> Program {
    let lopts = jdruby_lower::LowerOptions { file: file.to_string(), is_main: true, ..Default::default() };
    let _ = o.warn;
    match jdruby_lower::lower(src, &lopts) {
        Ok(mut p) => {
            if optimize {
                jdruby_opt::optimize(&mut p, o.opt);
            }
            p
        }
        Err(diags) => {
            for d in diags {
                eprintln!("{file}: {d}");
            }
            eprintln!("{file}: compile error (SyntaxError)");
            exit(1)
        }
    }
}

thread_local! {
    static JIT: RefCell<Option<Jit>> = const { RefCell::new(None) };
}

/// Tier and compiled-tier level of this process (set once in `main`).
static TIER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(2);
static OPT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(2);
fn tier() -> u32 {
    TIER.load(std::sync::atomic::Ordering::Relaxed)
}
/// Is the main script interpreted? Tier 0 always; tier 1 only with
/// `JDRUBY_TIER_MAIN=interp`: by default the tiered mode compiles the main
/// script eagerly on a helper thread during boot (as tier 2 does: its compile
/// overlaps the boot and its hot loops get the full pipeline incl. scalar
/// replacement), and interprets everything loaded later (require, load,
/// eval: libraries, gems, specs), compiling what gets hot.
fn interp_main() -> bool {
    match tier() {
        0 => true,
        1 => std::env::var("JDRUBY_TIER_MAIN").as_deref() == Ok("interp"),
        _ => false,
    }
}
/// Tiered default (`JDRUBY_TIER_MAIN` unset or `auto`; `eager` = always
/// compile the main script): interpret a main script whose top level has no
/// loop (`while`/`until`, back edges) and passes no literal block (`n.times
/// do`, `each { }`): its time is in methods, which get compiled when hot, so
/// the eager compile of the whole script is off the critical path (fib.rb:
/// 0.073 -> 0.068 s, same run). Scripts with top-level loops stay eager
/// (their loops get the full pipeline incl. scalar replacement).
fn main_auto() -> bool {
    std::env::var("JDRUBY_TIER_MAIN").as_deref() != Ok("eager")
}
/// Eager-main size limit in optimised HIR instructions (see `main`;
/// `JDRUBY_MAIN_MAXINSTS` overrides). Measured (cg10): nbody 634 (eager
/// 1.14 s, interpreted 0.84 s), alloc 396 / spectral_norm 296 (eager
/// faster), everything else in bench/ below 160.
const MAIN_MAXINSTS: usize = 500;
fn loop_free_main(p: &Program) -> bool {
    use jdruby_ir::{BlockArg, FuncKind, Inst};
    p.funcs.iter().filter(|f| f.kind == FuncKind::Top).all(|f| {
        f.blocks.iter().enumerate().all(|(bi, b)| {
            let mut back = false;
            b.term.clone().map(&mut |r| r, &mut |t| {
                back |= (t.0 as usize) <= bi;
                t
            });
            !back && !b.insts.iter().any(|i| matches!(i, Inst::Send { blk: Some(BlockArg::Literal(_)), .. }))
        })
    })
}
/// After optimisation: no back edge in the main program or its blocks
/// (functions outside any method or class body; inlined `times`/`each`
/// loops are back edges; the remaining literal-block sends run their
/// blocks from the builtin).
fn loop_free_main_opt(p: &Program) -> bool {
    use jdruby_ir::FuncKind;
    let script = |f: &jdruby_ir::Function| {
        let mut c = Some(f);
        while let Some(g) = c {
            match g.kind {
                FuncKind::Top => return true,
                FuncKind::Block | FuncKind::Lambda => c = g.parent.map(|x| &p.funcs[x.0 as usize]),
                _ => return false,
            }
        }
        false
    };
    // ... and defines no methods or classes: those compile with the main
    // module and get hot from its blocks (binary_trees eager 0.731 s,
    // interpreted main 0.770 s)
    use jdruby_ir::Inst;
    p.funcs.iter().filter(|f| script(f)).all(|f| {
        f.blocks.iter().enumerate().all(|(bi, b)| {
            let mut back = false;
            b.term.clone().map(&mut |r| r, &mut |t| {
                back |= (t.0 as usize) <= bi;
                t
            });
            !back
                && !b.insts.iter().any(|i| {
                    matches!(i, Inst::DefMethod { .. } | Inst::DefSingletonMethod { .. } | Inst::DefClass { .. } | Inst::DefModule { .. })
                })
        })
    })
}
fn opt_level() -> u32 {
    OPT.load(std::sync::atomic::Ordering::Relaxed)
}

/// Runs `k` with the JIT, creating it on first use (interpreted tiers do
/// not initialise LLVM until the first promotion).
fn with_jit<T>(k: impl FnOnce(&mut Jit) -> T) -> Option<T> {
    JIT.try_with(|j| {
        let mut j = j.borrow_mut();
        if j.is_none() {
            *j = Some(make_jit(opt_level(), false));
        }
        k(j.as_mut().unwrap())
    })
    .ok()
}

fn interp_hooks() {
    let _ = jdruby_runtime::entry::TRACE_HOOK.set(jdruby_interp::trace_changed);
    jdruby_interp::set_idle_hook(jdruby_codegen::llvm_trim);
    jdruby_codegen::set_deopt_fns(jdruby_interp::jd_deopt as usize, jdruby_interp::jd_deopt_tick as usize, jdruby_interp::jd_guard_fail as usize);
    jdruby_interp::set_hooks(jdruby_interp::Hooks {
        optimize: |p| {
            let mut q = p.clone();
            jdruby_opt::optimize(&mut q, opt_level());
            q
        },
        optimize_osr: |p, fi| {
            let mut q = p.clone();
            jdruby_opt::optimize_osr(&mut q, fi, opt_level());
            q
        },
        // runs on the interpreter's compiler thread (its own JIT instance)
        compile: |p, fi, osr: Option<(usize, u32)>, addrs, ban| {
            let (pr, f, o) = with_jit(|j| {
                j.fresh_ee = true;
                j.prepare_sub(p, fi, osr, addrs, opt_level(), ban)
            })
            .unwrap_or_else(|| Err("no JIT".into()))?;
            Ok(Box::new(move || {
                let _ = pr.finish();
                (f, o)
            }))
        },
    });
}

fn make_jit(opt: u32, dump: bool) -> Jit {
    let mut table: HashMap<&'static str, usize> = jdruby_runtime::rt_symbols().into_iter().collect();
    // TODO(cg): drop once rt_symbols() lists it.
    table.entry("jd_rt_core_classes").or_insert(jdruby_aot::jd_rt_core_classes as *const () as usize);
    table.entry("jd_rt_const_serial").or_insert(jdruby_aot::jd_rt_const_serial as *const () as usize);
    table.insert("jd_rt_inline_check", jdruby_aot::jd_rt_inline_check as *const () as usize);
    table.insert("jd_rt_new_check", jdruby_aot::jd_rt_new_check as *const () as usize);
    table.insert("jd_rt_obj_new", jdruby_aot::jd_rt_obj_new as *const () as usize);
    table.insert("jd_rt_assume_dep", jdruby_runtime::assume::jd_rt_assume_dep as *const () as usize);
    table.insert("jd_rt_name_word", jdruby_runtime::assume::jd_rt_name_word as *const () as usize);
    table.entry("jd_rt_method_serial").or_insert(jdruby_runtime::jd_rt_method_serial as *const () as usize);
    let mut jit = Jit::new(opt, Box::new(move |n| table.get(n).copied())).unwrap_or_else(|e| {
        eprintln!("jdruby: JIT init failed: {e}");
        exit(1)
    });
    // JDRUBY_DUMP_LLVM=1: print every module (also evals, requires) and run
    jit.dump_llvm = dump || std::env::var_os("JDRUBY_DUMP_LLVM").is_some();
    jit.record_syms = prof::enabled();
    jit
}

/// Coverage or a TracePoint is on: code loaded now is interpreted even under
/// `JDRUBY_TIER=2` (eagerly compiled code fires no line/call events; the
/// interpreter and the baseline tier fire them).
fn tracing() -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    jdruby_runtime::entry::COVERAGE_ON.load(Relaxed) || jdruby_runtime::entry::TRACE_MASK.load(Relaxed) != 0
}

/// Runtime loader hook: `require`/`load` of a .rb file compiles it with the
/// JIT and runs it at top level.
fn loader(th: &mut jdruby_runtime::Thread, path: &str) -> jdruby_runtime::R {
    use jdruby_runtime::vm;
    if path.ends_with(".so") || path.ends_with(".bundle") {
        return jdruby_capi::load_extension(th, path);
    }
    let src = match std::fs::read(path) {
        Ok(s) => s,
        Err(e) => return Err(th.raise(vm().c.load_error, format!("cannot load such file -- {path} ({e})"))),
    };
    let lopts = jdruby_lower::LowerOptions { file: path.to_string(), ..Default::default() };
    let p = match jdruby_lower::lower(&src, &lopts) {
        Ok(mut p) => {
            if let Some(e) = p.entry {
                p.funcs[e.0 as usize].name = "<top (required)>".into();
            }
            p
        }
        Err(d) => {
            let msg: Vec<String> = d.iter().map(|d| d.to_string()).collect();
            return Err(th.raise(vm().c.syntax_error, msg.join("
")));
        }
    };
    // Coverage (spec6, chat 23636): report the file's executable lines
    if jdruby_runtime::entry::COVERAGE_ON.load(std::sync::atomic::Ordering::Relaxed) {
        let ls = jdruby_lower::executable_lines(&p);
        jdruby_runtime::entry::script_loaded(th, path, &ls);
    }
    if tier() != 2 || tracing() {
        let m = jdruby_interp::load(p);
        let (r, _) = unsafe { jdruby_interp::run_entry(m, th.head_ptr(), vm().main_obj, vm().top_cref) };
        return jdruby_runtime::chk(r);
    }
    let lvl = JIT.with(|j| j.borrow().as_ref().map(|j| j.opt()).unwrap_or(2));
    let c = JIT.with(|j| j.borrow_mut().as_mut().expect("jit").compile_owned(p, lvl));
    match c {
        Ok(c) => {
            let r = unsafe {
                (c.entry)(th.head_ptr(), vm().main_obj, 0, std::ptr::null(), jdruby_abi::Value::NIL, vm().top_cref)
            };
            jdruby_runtime::chk(r)
        }
        Err(e) => Err(th.raise(vm().c.load_error, format!("jdruby: {path}: {e}"))),
    }
}

/// Runtime eval hook (`Kernel#eval`, `instance_eval(str)`, `Binding#eval`):
/// compiles `src` as an Eval-kind function with the binding's local scopes
/// and runs it with a Proc-layout `data` carrying env, self and cref.
fn eval_hook(
    th: &mut jdruby_runtime::Thread,
    src: &[u8],
    file: &str,
    line: i64,
    self_: jdruby_abi::Value,
    binding: jdruby_abi::Value,
) -> jdruby_runtime::R {
    use jdruby_runtime::*;
    let (env, cref, scopes) = if binding.is_nil() {
        (Value::NIL, Value::NIL, None)
    } else {
        match binding_info(binding) {
            Some((env, cref, scopes)) => (env, cref, Some(scopes)),
            None => return Err(th.raise(vm().c.type_error, "wrong argument type (expected binding)")),
        }
    };
    let lopts = jdruby_lower::LowerOptions {
        file: file.to_string(),
        is_eval: true,
        line: line as i32,
        outer_scope: scopes,
        ..Default::default()
    };
    let p = match jdruby_lower::lower(src, &lopts) {
        Ok(p) => p,
        Err(d) => {
            let msg: Vec<String> = d.iter().map(|d| d.to_string()).collect();
            return Err(th.raise(vm().c.syntax_error, msg.join("\n")));
        }
    };
    if tier() != 2 || tracing() {
        let m = jdruby_interp::load(p);
        let data = eval_data(th, env, self_, cref);
        let (r, e) = unsafe { jdruby_interp::run_entry(m, th.head_ptr(), self_, data) };
        if !binding.is_nil() && e.0 != 0 && e.is_heap() {
            binding_adopt(binding, e, m.entry_meta());
        }
        return chk(r);
    }
    // internal preludes run once: compile time dominates, use the baseline level
    let lvl = if file.starts_with("<internal:") { 0 } else { JIT.with(|j| j.borrow().as_ref().map(|j| j.opt()).unwrap_or(2)) };
    let c = JIT.with(|j| j.borrow_mut().as_mut().expect("jit").compile_owned(p, lvl));
    match c {
        Ok(c) => {
            let data = eval_data(th, env, self_, cref);
            if !c.eval_env.is_null() {
                unsafe { *c.eval_env = 0 };
            }
            let r = unsafe { (c.entry)(th.head_ptr(), self_, 0, std::ptr::null(), Value::NIL, data) };
            // locals created by this eval stay visible to later evals on the
            // same binding
            if !binding.is_nil() && !c.eval_env.is_null() {
                let e = Value(unsafe { *c.eval_env });
                if e.0 != 0 && e.is_heap() {
                    binding_adopt(binding, e, c.meta);
                }
            }
            chk(r)
        }
        Err(e) => Err(th.raise(vm().c.load_error, format!("jdruby: eval: {e}"))),
    }
}

fn find_staticlib() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    for d in [dir.to_path_buf(), dir.join("..")] {
        let p = d.join("libjdruby_aot.a");
        if p.exists() {
            return Some(p);
        }
    }
    None
}

fn build(p: &Program, script: &str, o: &Opts) {
    let out = o.output.clone().unwrap_or_else(|| {
        Path::new(script).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or("a.out".into())
    });
    let obj = std::env::temp_dir().join(format!("jdruby-{}-{}.o", std::process::id(), out.replace('/', "_")));
    let eo = EmitOpts { prefix: "jd_".into(), aot_main: true, ..Default::default() };
    if let Err(e) = jdruby_codegen::write_object(p, &eo, o.opt, &obj) {
        eprintln!("jdruby build: {e}");
        exit(1)
    }
    let lib = find_staticlib().unwrap_or_else(|| {
        eprintln!("jdruby build: libjdruby_aot.a not found next to the jdruby executable");
        exit(1)
    });
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let st = Command::new(&cc)
        .arg(&obj)
        .arg(&lib)
        .args(["-o", &out, "-lm", "-lpthread", "-ldl", "-lrt", "-lgcc_s", "-lc"])
        .status();
    let _ = std::fs::remove_file(&obj);
    match st {
        Ok(s) if s.success() => {}
        Ok(s) => {
            eprintln!("jdruby build: linker {cc} failed ({s})");
            exit(1)
        }
        Err(e) => {
            eprintln!("jdruby build: cannot run {cc}: {e}");
            exit(1)
        }
    }
}

/// Tiers 0/1: boot, interpret the main program; LLVM is initialised only
/// when something gets hot.
fn run_interpreted(p: Program, file: &str, o: &Opts) -> ! {
    jdruby_aot::boot(file, o.args.clone());
    jdruby_runtime::set_loader(loader);
    jdruby_runtime::vm().hooks.eval = Some(eval_hook);
    jdruby_codegen::set_lazy_hook(|tok, metas| with_jit(|j| j.compile_lazy(tok, metas)).unwrap_or_else(|| Err("no JIT".into())));
    interp_hooks();
    jdruby_capi::init();
    startup(o);
    let m = jdruby_interp::load(p);
    let (entry, meta) = jdruby_interp::main_entry(m);
    let code = jdruby_runtime::run_main(entry, meta);
    leave(code)
}

/// `exit`, or `_exit` after flushing when the interpreter's compiler thread
/// is inside LLVM (see `jdruby_interp::quiesce`).
fn leave(code: i32) -> ! {
    if std::env::var_os("JDRUBY_STATS").is_some() {
        let (n, ns, bytes, mapped) = jdruby_interp::baseline_stats();
        eprintln!(
            "jdruby stats: baseline {n} functions, {:.1} us compiling, {bytes} bytes code ({mapped} mapped); libLLVM loaded: {}",
            ns as f64 / 1e3,
            jdruby_codegen::llvm_loaded()
        );
    }
    if std::env::var_os("JDRUBY_MEM_STATS").is_some() {
        mem_stats_line();
    }
    if jdruby_interp::quiesce() {
        extern "C" {
            fn fflush(f: *mut u8) -> i32;
            fn _exit(code: i32) -> !;
        }
        use std::io::Write;
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
        unsafe {
            fflush(std::ptr::null_mut());
            _exit(code)
        }
    }
    exit(code)
}

/// Native policy, -I, -r (shared by both drivers).
fn startup(o: &Opts) {
    jdruby_native::init(&jdruby_native::Options { policy: o.native.clone(), allow: o.allow_native.clone() });
    use jdruby_runtime::*;
    let lp = gvar_raw("$LOAD_PATH");
    if is_array(lp) {
        for i in o.includes.iter().rev() {
            let abs = std::fs::canonicalize(i).map(|p| p.to_string_lossy().into_owned()).unwrap_or(i.clone());
            ary(lp).insert(0, str_from(abs));
        }
    }
    let th = main_thread();
    if o.gems == Some(false) {
        set_gems_disabled(true);
    }
    let gem_env = ["GEM_HOME", "GEM_PATH", "BUNDLE_GEMFILE"].iter().any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()));
    if o.gems == Some(true) || (o.gems.is_none() && gem_env) {
        if rubygems_boot(th).is_err() {
            exit(handle_toplevel(th));
        }
    }
    for r in &o.requires {
        if require(th, r).is_err() {
            exit(handle_toplevel(th));
        }
    }
}

extern "C" {
    /// mimalloc's option setter (linked through the `mimalloc` crate).
    fn mi_option_set(option: i32, value: std::ffi::c_long);
}

/// Memory settings for mimalloc (rt14, approved by main): return freed pages
/// to the OS after 1 ms instead of 10 ms and do not eagerly commit arenas.
/// Environment variables `MIMALLOC_PURGE_DELAY` / `MIMALLOC_ARENA_EAGER_COMMIT`
/// still win. Indices are `mi_option_arena_eager_commit` (4) and
/// `mi_option_purge_delay` (15) of mimalloc v2/v3 `mimalloc.h`.
/// `JDRUBY_MEM_STATS` (cg17): the interpreter's per-function data, then the
/// Rust heap (mimalloc commit) and the C heap (glibc: libLLVM, extensions).
fn mem_stats_line() {
    #[repr(C)]
    #[derive(Default)]
    struct MallInfo2 {
        arena: usize,
        ordblks: usize,
        smblks: usize,
        hblks: usize,
        hblkhd: usize,
        usmblks: usize,
        fsmblks: usize,
        uordblks: usize,
        fordblks: usize,
        keepcost: usize,
    }
    extern "C" {
        fn mi_process_info(
            elapsed: *mut usize,
            user: *mut usize,
            sys: *mut usize,
            rss: *mut usize,
            peak_rss: *mut usize,
            commit: *mut usize,
            peak_commit: *mut usize,
            faults: *mut usize,
        );
        fn mallinfo2() -> MallInfo2;
    }
    eprintln!("{}", jdruby_interp::mem_report());
    let mut v = [0usize; 8];
    let p = v.as_mut_ptr();
    let mi = unsafe {
        mi_process_info(p, p.add(1), p.add(2), p.add(3), p.add(4), p.add(5), p.add(6), p.add(7));
        mallinfo2()
    };
    let mb = |x: usize| x as f64 / 1048576.0;
    eprintln!(
        "JDMEM heaps rust_commit={:.1} rust_peak_commit={:.1} c_inuse={:.1} c_mmap={:.1} c_free={:.1} llvm_loaded={}",
        mb(v[5]),
        mb(v[6]),
        mb(mi.uordblks),
        mb(mi.hblkhd),
        mb(mi.fordblks),
        jdruby_codegen::llvm_loaded()
    );
}

fn tune_malloc() {
    unsafe {
        if std::env::var_os("MIMALLOC_ARENA_EAGER_COMMIT").is_none() {
            mi_option_set(4, 0);
        }
        if std::env::var_os("MIMALLOC_PURGE_DELAY").is_none() {
            mi_option_set(15, 1);
        }
    }
}

fn main() {
    tune_malloc();
    let o = parse();
    TIER.store(if o.build || o.dump_llvm { 2 } else { o.tier.min(2) }, std::sync::atomic::Ordering::Relaxed);
    OPT.store(o.opt, std::sync::atomic::Ordering::Relaxed);
    jdruby_interp::set_tier(tier());
    let _ = jdruby_opt::envdemote::REDEFINED.set(jdruby_runtime::assume::core_iter_redefined);
    let (file, src) = if !o.inline.is_empty() {
        ("-e".to_string(), o.inline.join(&b'\n'))
    } else {
        match o.script.as_deref() {
            None | Some("-") => {
                if o.build {
                    usage()
                }
                let mut s = Vec::new();
                let _ = std::io::stdin().read_to_end(&mut s);
                ("-".to_string(), s)
            }
            Some(f) => match std::fs::read(f) {
                Ok(s) => (f.to_string(), s),
                Err(_) => {
                    eprintln!("jdruby: No such file or directory -- {f} (LoadError)");
                    exit(1)
                }
            },
        }
    };
    let mut p = lower(&src, &file, &o, false);
    let interp_main = interp_main() || (tier() == 1 && !o.dump_ir && !o.dump_llvm && !o.build && main_auto() && loop_free_main(&p));
    let auto = tier() == 1 && !o.dump_ir && !o.dump_llvm && !o.build && main_auto() && !interp_main;
    let orig = if auto { Some(p.clone()) } else { None };
    if !interp_main || o.dump_ir {
        jdruby_opt::optimize(&mut p, o.opt);
    }
    // A main script whose optimised program is very large waits longer for
    // its eager compile than its loops gain from it (nbody: 490 ms wait,
    // 1.14 s eager vs 0.84 s interpreted + OSR): interpret it instead.
    if let Some(orig) = orig {
        let n: usize = p.funcs.iter().map(|f| f.blocks.iter().map(|b| b.insts.len() + 1).sum::<usize>()).sum();
        let max = std::env::var("JDRUBY_MAIN_MAXINSTS").ok().and_then(|v| v.parse().ok()).unwrap_or(MAIN_MAXINSTS);
        if std::env::var_os("JDRUBY_TIERLOG").is_some() {
            eprintln!("jdruby tier: main program {n} optimised instructions (eager limit {max})");
        }
        if n > max {
            run_interpreted(orig, &file, &o);
        }
        // Literal blocks the optimiser did not turn into loops of the main
        // program (`400_000.times { s << .. }` left as a send: the block is
        // called by the builtin, and promoted on its own when hot) gain
        // nothing from the eager compile but its wait. Measured (cg11):
        // string_build eager 0.316 s (56 ms wait), interpreted 0.268 s.
        if loop_free_main_opt(&p) && std::env::var("JDRUBY_MAIN_OPTLOOPS").as_deref() != Ok("0") {
            if std::env::var_os("JDRUBY_TIERLOG").is_some() {
                eprintln!("jdruby tier: optimised main program has no loop: interpreting it");
            }
            run_interpreted(orig, &file, &o);
        }
    }
    if o.dump_ir {
        print!("{}", jdruby_ir::print::print_program(&p));
        return;
    }
    if o.dump_llvm {
        match jdruby_codegen::optimized_text(&p, &EmitOpts { prefix: "jd_".into(), ..Default::default() }, o.opt) {
            Ok(t) => print!("{t}"),
            Err(e) => {
                eprintln!("jdruby: {e}");
                exit(1)
            }
        }
        return;
    }
    if o.build {
        build(&p, &file, &o);
        return;
    }
    if interp_main {
        run_interpreted(p, &file, &o);
    }
    // LLVM work on the main program needs no runtime: build the JIT and
    // generate the main module's code on a helper thread while the runtime
    // and core library boot (saves min(boot, compile) on every run).
    let opt = o.opt;
    // JDRUBY_PROF=1 JDRUBY_PROF_BOOT=1: also sample boot and the main
    // module's compile (the compiler is linked in: its symbols resolve)
    let prof_boot = prof::enabled() && std::env::var_os("JDRUBY_PROF_BOOT").is_some();
    if prof_boot {
        prof::start();
    }
    let helper = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let mut jit = make_jit(opt, false);
            let r = jit.prepare_owned(p, opt);
            (jdruby_codegen::SendJit(jit), r)
        })
        .expect("thread");
    let tb = std::time::Instant::now();
    jdruby_aot::boot(&file, o.args.clone());
    let tb1 = std::time::Instant::now();
    jdruby_runtime::set_loader(loader);
    jdruby_runtime::vm().hooks.eval = Some(eval_hook);
    interp_hooks();
    jdruby_codegen::set_lazy_hook(|tok, metas| JIT.with(|j| j.borrow_mut().as_mut().expect("jit").compile_lazy(tok, metas)));
    jdruby_capi::init();
    let (jit, prepared) = helper.join().unwrap_or_else(|_| exit(1));
    JIT.with(|j| *j.borrow_mut() = Some(jit.0));
    if std::env::var_os("JDRUBY_CGTIME").is_some() {
        eprintln!(
            "jdruby boot {:.1} ms, waited for main module {:.1} ms",
            (tb1 - tb).as_secs_f64() * 1e3,
            tb1.elapsed().as_secs_f64() * 1e3
        );
    }
    startup(&o);
    let c = prepared.map(|p| p.finish()).unwrap_or_else(|e| {
        eprintln!("jdruby: {e}");
        exit(1)
    });
    // the eager main compile is done: give libLLVM's text pages back like
    // the interpreter's compiler thread does when it goes idle (clean file
    // pages: a later promotion faults them back in)
    jdruby_codegen::llvm_trim();
    let profiling = prof::enabled();
    if profiling && !prof_boot {
        prof::start();
    }
    let code = jdruby_runtime::run_main(c.entry, c.meta);
    if profiling {
        JIT.with(|j| prof::report(&j.borrow().as_ref().unwrap().syms));
    }
    leave(code)
}
