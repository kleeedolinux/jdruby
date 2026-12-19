//! The `jdruby` command (`ruby`-compatible where the options overlap) and
//! the start-up of ahead-of-time executables (`aot_main`): one driver, so a
//! built executable loads, evals and tiers exactly like `jdruby` does.

use crate::prof;

use jdruby_codegen::{EmitOpts, Jit};
use jdruby_ir::Program;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{exit, Command};

const VERSION: &str = concat!("jdruby ", env!("CARGO_PKG_VERSION"), " (ruby 4.0.9 compatible) [x86_64-linux]");

#[derive(Default, Clone)]
struct Opts {
    script: Option<String>,
    inline: Vec<Vec<u8>>,
    args: Vec<String>,
    includes: Vec<String>,
    requires: Vec<String>,
    /// `$VERBOSE` from -W0 (nil) / -W1 (false) / -W2 -W -w -v (true)
    warn: Option<u8>,
    warning_categories: Vec<(String, bool)>,
    dump_ir: bool,
    dump_llvm: bool,
    opt: u32,
    build: bool,
    /// `jdruby build --with DIR` (embedded directories), `--strip`.
    with: Vec<String>,
    strip: bool,
    /// `jdruby build --release`: -O3 and every required file compiled ahead
    /// of time too (default build: only the main script).
    release: bool,
    /// `jdruby build --gem NAME[:VERSION]` / `--gemfile Gemfile[.lock]`.
    gem_names: Vec<String>,
    gemfile: Option<String>,
    output: Option<String>,
    native: String,
    allow_native: Vec<String>,
    /// Execution tier (ADR-0002): 0 interpreter only, 1 tiered, 2 compile
    /// everything (`--interp`, `--jit=tiered|eager`, `JDRUBY_TIER`).
    tier: u32,
    /// `--enable-gems` / `--disable-gems` (None: boot RubyGems when GEM_HOME,
    /// GEM_PATH or BUNDLE_GEMFILE is set, else lazily on a failed require).
    gems: Option<bool>,
    /// cg25: `-n` / `-p` (loop over `gets`), `-l` (chomp lines, `$\ = $/`),
    /// `-a` (`$F = $_.split`), `-S` (search PATH for the script).
    loop_n: bool,
    loop_p: bool,
    line_end: bool,
    autosplit: bool,
    search_path: bool,
    /// -i[extension], including the empty suffix for edits without a backup.
    inplace: Option<String>,
}

/// The main source as `-n` / `-p` / `-l` / `-a` make it (CRuby wraps the
/// parse tree; here the text, on the script's first and last lines so line
/// numbers stay; `BEGIN {}` inside the loop is not supported).
fn wrap_main(o: &Opts, src: Vec<u8>) -> Vec<u8> {
    if !o.loop_n && !o.loop_p {
        if o.line_end {
            let mut s = b"$\\ = $/;".to_vec();
            s.extend_from_slice(&src);
            return s;
        }
        return src;
    }
    let mut s: Vec<u8> = Vec::with_capacity(src.len() + 96);
    if o.line_end {
        s.extend_from_slice(b"$\\ = $/;");
    }
    s.extend_from_slice(b"__jd_loop_methods;while gets;");
    if o.line_end {
        s.extend_from_slice(b"$_.chomp!;");
    }
    if o.autosplit {
        s.extend_from_slice(b"$F = $_.split;");
    }
    // -p prints $_ at the end of each iteration (`next` skips it, as in
    // CRuby 4.0.9: `-pe 'next if /b/'` drops those lines)
    s.extend_from_slice(&src);
    s.extend_from_slice(if o.loop_p { b"\nprint $_;end\n" as &[u8] } else { b"\nend\n" });
    s
}

/// `-S`: a script name without a slash is looked up in RUBYPATH, then PATH.
fn search_script(f: &str) -> String {
    if f.contains('/') {
        return f.to_string();
    }
    for var in ["RUBYPATH", "PATH"] {
        if let Ok(v) = std::env::var(var) {
            for d in v.split(':').filter(|d| !d.is_empty()) {
                let p = Path::new(d).join(f);
                if p.is_file() {
                    return p.to_string_lossy().into_owned();
                }
            }
        }
    }
    f.to_string()
}

/// Switches from `JDRUBY_OPT` (jdruby switches: -O, --interp, --jit=, -I,
/// -r, -w) and `RUBYOPT` (-I -r -w -W -d -v; other words are ignored).
/// Level of `-W0`/`-W1`/`-W2` (`None` for other `-W...` forms).
fn w_level(s: &str) -> Option<u8> {
    match s {
        "-W0" => Some(0),
        "-W1" => Some(1),
        "-W2" | "-w" | "-W" | "-v" | "-d" => Some(2),
        _ => None,
    }
}
fn warning_switch(o: &mut Opts, s: &str) {
    if let Some(level) = w_level(s) {
        o.warn = Some(level);
        o.warning_categories.push(("deprecated".into(), level == 2));
        o.warning_categories.push(("experimental".into(), level != 0));
    } else if let Some(category) = s.strip_prefix("-W:") {
        let (name, enabled) = category.strip_prefix("no-").map_or((category, true), |name| (name, false));
        if jdruby_core::kernel::warning_category(name) {
            o.warning_categories.push((name.to_string(), enabled));
        } else {
            eprintln!("jdruby: warning: unknown warning category: `{category}'");
        }
    }
}

/// `--enable/--disable-frozen-string-literal`: default of literals without
/// a magic comment (jdruby-lower `FROZEN_STRING_LITERAL`; disabled =
/// plain mutable, not chilled).
fn fsl_set(on: bool) {
    jdruby_lower::FROZEN_STRING_LITERAL.store(if on { 1 } else { 2 }, std::sync::atomic::Ordering::Relaxed);
    jdruby_runtime::entry::NO_CHILL.store(!on, std::sync::atomic::Ordering::Relaxed);
}

fn set_backtrace_length(raw: &str) {
    match raw.parse::<i32>() {
        Ok(n) if n >= -1 => jdruby_runtime::set_backtrace_limit(n),
        _ => {
            eprintln!("jdruby: wrong limit for backtrace length (RuntimeError)");
            exit(1)
        }
    }
}

fn env_switches(o: &mut Opts, words: &[String], ruby: bool) {
    let mut it = words.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-I" => o.includes.extend(it.next().cloned()),
            "-r" => o.requires.extend(it.next().cloned()),
            s if s.starts_with("-W") || w_level(s).is_some() => warning_switch(o, s),
            s if s.starts_with("-I") => o.includes.push(s[2..].to_string()),
            s if s.starts_with("-r") => o.requires.push(s[2..].to_string()),
            s if !ruby && s.starts_with("-O") && s.len() == 3 => o.opt = s[2..].parse().unwrap_or(o.opt),
            s if !ruby && tier_switch(o, s) => {}
            "--disable-gems" | "--disable=gems" => o.gems = Some(false),
            "--enable-gems" | "--enable=gems" => o.gems = Some(true),
            "--enable-frozen-string-literal" | "--enable=frozen-string-literal" => fsl_set(true),
            "--disable-frozen-string-literal" | "--disable=frozen-string-literal" => fsl_set(false),
            "--backtrace-limit" => set_backtrace_length(it.next().map(String::as_str).unwrap_or("")),
            s if s.starts_with("--backtrace-limit=") => set_backtrace_length(&s["--backtrace-limit=".len()..]),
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

fn build_usage(code: i32) -> ! {
    let t = "Usage: jdruby build app.rb [options]
  One self-contained executable: the app, every file it requires with a
  literal name, jdruby's lib/ and the stdlib files and C extensions it uses,
  linked with the runtime, interpreter and baseline JIT (no libLLVM needed).
  -o FILE        output executable (default: script name without .rb)
  --release      -O3, and every embedded required .rb file is compiled ahead
                 of time with LLVM too (default: only the main script; the
                 rest runs in the interpreter + baseline tier: faster build)
  --with DIR     embed DIR as well (files loaded by computed names)
  --strip        strip symbols (smaller executable)
  --gem NAME[:VERSION]  embed an installed gem and its runtime dependencies
                 (from GEM_HOME/GEM_PATH; C extensions are embedded and
                 extracted to a cache directory on first require)
  --gemfile FILE embed every gem of FILE.lock (Gemfile.lock); default: the
                 Gemfile.lock next to the script, if any
  -I DIR         add DIR to the build-time and run-time $LOAD_PATH
  -O0..-O3       optimisation level of compiled code (default 2)
  -h, --help     this text
Environment: CC (linker driver, default cc), STRIP, JDRUBY_BUILD_LOG=1
(list embedded and compiled files), JDRUBY_BUILD_JOBS (parallel compiles).";
    if code == 0 {
        println!("{t}");
    } else {
        eprintln!("{t}");
    }
    exit(code)
}

fn usage() -> ! {
    eprintln!(
        "Usage: jdruby [switches] [--] [programfile] [arguments]\n       jdruby build app.rb [-o exe] [--release] [--with DIR]... [--strip] [-I dir] [-O0..3]
                 (one self-contained executable: app + required files embedded)\n  -e 'code'      one line of script\n  -I dir         add to $LOAD_PATH\n  -r lib         require lib before the script\n  -w             warnings on\n  -O0..-O3       optimisation level of compiled code (default 2)\n  --interp       interpret only (JDRUBY_TIER=0)\n  --jit=eager    compile everything up front (JDRUBY_TIER=2; default: tiered)\n  --dump-ir      print JDRuby IR and exit\n  --dump-llvm    print optimised LLVM IR and exit\n  --native=allow|deny  native (FFI) policy
  --allow-native=libs  libraries allowed under deny
  --backtrace-limit=N  show at most N caller frames per exception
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
                if a == "--version" || (it.peek().is_none() && o.inline.is_empty()) {
                    exit(0);
                }
                warning_switch(&mut o, "-v");
            }
            "-w" | "-W" => warning_switch(&mut o, &a),
            "-n" => o.loop_n = true,
            "-p" => o.loop_p = true,
            "-l" => o.line_end = true,
            "-a" => o.autosplit = true,
            "-S" => o.search_path = true,
            s if !o.build && s.starts_with("-i") => o.inplace = Some(s[2..].to_string()),
            // bundled single-letter switches: -we, -lane, -ne 'code', -wS
            s if s.len() > 2 && s.starts_with('-') && !s.starts_with("--") && matches!(s.as_bytes()[1], b'w' | b'n' | b'p' | b'l' | b'a' | b'S') => {
                let raw = it.last_raw();
                it.v.insert(it.i, [b"-".as_slice(), &raw[2..]].concat());
                it.v.insert(it.i, raw[..2].to_vec());
            }
            // -W0 / -W1 / -W2; -W:category forms are accepted as no-ops
            s if s.starts_with("-W:") || w_level(s).is_some() => warning_switch(&mut o, s),
            "--dump-ir" => o.dump_ir = true,
            "--dump-llvm" => o.dump_llvm = true,
            "-h" | "--help" if o.build => build_usage(0),
            "-h" | "--help" => usage(),
            "-e" => {
                it.next().unwrap_or_else(|| usage());
                o.inline.push(it.last_raw())
            }
            "-I" => o.includes.push(it.next().unwrap_or_else(|| usage())),
            "-r" => o.requires.push(it.next().unwrap_or_else(|| usage())),
            "-o" => o.output = Some(it.next().unwrap_or_else(|| usage())),
            "--with" if o.build => o.with.push(it.next().unwrap_or_else(|| usage())),
            "--strip" if o.build => o.strip = true,
            "--gem" if o.build => o.gem_names.push(it.next().unwrap_or_else(|| build_usage(1))),
            "--gemfile" if o.build => o.gemfile = Some(it.next().unwrap_or_else(|| build_usage(1))),
            "--release" if o.build => {
                o.opt = 3;
                o.release = true
            }
            "--" => {
                // -e code -- a b: everything after `--` is ARGV (ruby -e 'p ARGV' -- --seed 7)
                if !o.inline.is_empty() && !o.build {
                    o.args.extend(it.by_ref());
                    break;
                }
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
            "--enable-frozen-string-literal" => fsl_set(true),
            "--disable-frozen-string-literal" => fsl_set(false),
            "--backtrace-limit" => set_backtrace_length(it.next().as_deref().unwrap_or("")),
            s if s.starts_with("--backtrace-limit=") => set_backtrace_length(&s["--backtrace-limit=".len()..]),
            s if s == "--disable-gems" || s.starts_with("--disable=") || s.starts_with("--enable=") || s == "--enable-gems" => {
                let on = s.starts_with("--enable");
                let what = s.split_once('=').map(|x| x.1).unwrap_or("gems");
                // CRuby ruby.c feature names: a unique prefix is enough (`--disable=gem`,
                // used by rspec-support's library_wide_checks); `-` and `_` are the same
                let feature = |w: &str| -> String {
                    const NAMES: [&str; 9] = ["gems", "error_highlight", "did_you_mean", "syntax_suggest", "rubyopt", "frozen_string_literal", "yjit", "rjit", "all"];
                    let w = w.replace('-', "_");
                    let hits: Vec<&str> = NAMES.iter().copied().filter(|n| n.starts_with(w.as_str())).collect();
                    if hits.len() == 1 { hits[0].to_string() } else { w }
                };
                if what.split(',').any(|w| feature(w) == "frozen_string_literal") {
                    fsl_set(on);
                }
                if what.split(',').any(|w| { let f = feature(w); f == "gems" || f == "all" }) {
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
            _ => o.script = Some(if o.search_path { search_script(&a) } else { a }),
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
            // -r libraries run before parsing the main program. Their exit
            // hooks observe its SyntaxError in $! even if no code can run.
            if !o.requires.is_empty() && !o.build && !o.dump_ir && !o.dump_llvm {
                if tier() == 2 {
                    with_jit(|_| ());
                }
                boot_interpreted(file, o);
                let th = jdruby_runtime::main_thread();
                let msg = diags.iter().map(|d| d.to_string()).collect::<Vec<_>>().join("\n");
                raise_syntax_error(th, &msg);
                leave(jdruby_runtime::finish_main(th, true))
            }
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
/// Does the CFG of `f` contain a loop (a real back edge, found by DFS;
/// block order alone is not enough: `begin/rescue` puts its join before
/// the handler blocks without making a loop)?
fn has_cycle(f: &jdruby_ir::Function) -> bool {
    let n = f.blocks.len();
    // 0 = unvisited, 1 = on the stack, 2 = done
    let mut st = vec![0u8; n];
    let succ = |bi: usize| {
        let mut v = vec![];
        f.blocks[bi].term.clone().map(&mut |r| r, &mut |t| {
            v.push(t.0 as usize);
            t
        });
        if let Some(h) = f.blocks[bi].handler {
            v.push(h.0 as usize);
        }
        v
    };
    for root in 0..n {
        if st[root] != 0 {
            continue;
        }
        let mut stack = vec![(root, succ(root), 0usize)];
        st[root] = 1;
        while let Some((b, ss, i)) = stack.last_mut() {
            if *i < ss.len() {
                let t = ss[*i];
                *i += 1;
                if t >= n {
                    continue;
                }
                match st[t] {
                    1 => return true,
                    0 => {
                        st[t] = 1;
                        let s2 = succ(t);
                        stack.push((t, s2, 0));
                    }
                    _ => {}
                }
            } else {
                st[*b] = 2;
                stack.pop();
            }
        }
    }
    false
}
fn loop_free_main(p: &Program) -> bool {
    use jdruby_ir::{BlockArg, FuncKind, Inst};
    p.funcs.iter().filter(|f| f.kind == FuncKind::Top).all(|f| {
        let cyc = has_cycle(f);
        f.blocks.iter().all(|b| {
            let back = cyc;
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
        let cyc = has_cycle(f);
        f.blocks.iter().all(|b| {
            let back = cyc;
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
    // cpx4: JDRUBY_TIERSTATS also prints at runtime shutdown (servers that exit
    // through a signal never reach leave())
    if std::env::var_os("JDRUBY_TIERSTATS").is_some() && std::env::var_os("JDRUBY_MEM_STATS").is_none() {
        jdruby_runtime::vm::vm().shutdown_hooks.push(|_| eprintln!("{}", jdruby_interp::mem_report()));
    }
    if jdruby_runtime::class::dstats_on() {
        jdruby_runtime::vm::vm().shutdown_hooks.push(|_| eprint!("{}", jdruby_runtime::class::dispatch_stats_report()));
    }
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
    table.entry("jd_rt_core_classes").or_insert(crate::jd_rt_core_classes as *const () as usize);
    table.entry("jd_rt_const_serial").or_insert(crate::jd_rt_const_serial as *const () as usize);
    table.insert("jd_rt_inline_check", crate::jd_rt_inline_check as *const () as usize);
    table.insert("jd_rt_new_check", crate::jd_rt_new_check as *const () as usize);
    table.insert("jd_rt_obj_new", crate::jd_rt_obj_new as *const () as usize);
    table.insert("jd_rt_assume_dep", jdruby_runtime::assume::jd_rt_assume_dep as *const () as usize);
    table.insert("jd_rt_name_word", jdruby_runtime::assume::jd_rt_name_word as *const () as usize);
    table.insert("jd_interp_trace_mask", jdruby_interp::jd_interp_trace_mask as *const () as usize);
    table.insert("jd_interp_trace_enter", jdruby_interp::jd_interp_trace_enter as *const () as usize);
    table.insert("jd_interp_trace_event", jdruby_interp::jd_interp_trace_event as *const () as usize);
    table.entry("jd_rt_method_serial").or_insert(jdruby_runtime::jd_rt_method_serial as *const () as usize);
    // tier-2 compiles run in the compile server: libLLVM is never mapped
    // here (jdruby-codegen oop_server; JDRUBY_JIT_SERVER=0: in-process)
    let resolve: Box<jdruby_codegen::Resolver> = Box::new(move |n| table.get(n).copied());
    let jit = if jdruby_codegen::jit_server_enabled() { Jit::new_remote(opt, resolve) } else { Jit::new(opt, resolve) };
    let mut jit = jit.unwrap_or_else(|e| {
        eprintln!("jdruby: JIT init failed: {e}");
        exit(1)
    });
    // JDRUBY_DUMP_LLVM=1: print every module (also evals, requires) and run
    jit.dump_llvm = dump || std::env::var_os("JDRUBY_DUMP_LLVM").is_some();
    jit.record_syms = prof::enabled();
    jit.trace_eager = true;
    jit
}

/// Go straight to the interpreter for code loaded during observation.
/// Previously compiled JIT units test the event mask dynamically.
fn tracing() -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    jdruby_runtime::entry::COVERAGE_ON.load(Relaxed) || jdruby_runtime::entry::TRACE_MASK.load(Relaxed) != 0
}

/// Runtime loader hook: `require`/`load` of a .rb file compiles it with the
/// JIT and runs it at top level.
fn loader(th: &mut jdruby_runtime::Thread, path: &str) -> jdruby_runtime::R {
    use jdruby_runtime::vm;
    jdruby_runtime::register_source_path(path);
    if path.ends_with(".so") || path.ends_with(".bundle") {
        if let Some(d) = jdruby_runtime::vfs::get(path) {
            return match extract_ext(path, d) {
                Ok(real) => jdruby_capi::load_extension(th, &real),
                Err(e) => Err(th.raise(vm().c.load_error, format!("cannot extract embedded extension {path}: {e}"))),
            };
        }
        return jdruby_capi::load_extension(th, path);
    }
    // cg28: a warm require of an installed file (gems, stdlib) whose HIR cache entry
    // matches its size and mtime runs without reading the source: lazy defs re-read
    // it from disk on their first call anyway (LazySrc::Disk)
    if tier() != 2 && !tracing() && lazy_def_on() && AOT_FILES.get().is_none() {
        if let Some((p, size, mtime)) = hir_cache_nosrc(path) {
            let has_lazy = !p.lazy.is_empty();
            let m = jdruby_interp::load(p);
            if has_lazy {
                let ls = std::sync::Arc::new(LazySrc::Disk { path: PathBuf::from(path), size, mtime });
                // cg32: one path string shared by the relower and the lazy hook
                let pa: std::sync::Arc<str> = path.into();
                let (l2, p2) = (ls.clone(), pa.clone());
                jdruby_interp::set_relower(
                    m,
                    Box::new(move |part: Option<jdruby_interp::Partial>| {
                        if part.is_some() {
                            return None;
                        }
                        // cg32: the validated cache entry first (lowers on a miss)
                        lower_required_cached(&l2.get().ok()?, &p2).ok()
                    }),
                );
                if hir_cache_dir().is_some() && jdruby_runtime::vfs::get(path).is_none() {
                    jdruby_interp::set_relower_cached(m);
                }
                jdruby_interp::set_lazy_def(m, lazy_hook_for(pa, ls, None));
            } else {
                let src = match std::fs::read(path) {
                    Ok(s) => s,
                    Err(e) => return Err(th.raise(vm().c.load_error, format!("cannot load such file -- {path} ({e})"))),
                };
                jdruby_interp::set_relower(m, relower_for(path, &src, false));
            }
            let (r, _) = unsafe { jdruby_interp::run_entry(m, th.head_ptr(), vm().main_obj, vm().top_cref) };
            return jdruby_runtime::chk(r);
        }
    }
    let src = match jdruby_runtime::vfs::get(path).map(|d| Ok(d.to_vec())).unwrap_or_else(|| std::fs::read(path)) {
        Ok(s) => s,
        Err(e) => return Err(th.raise(vm().c.load_error, format!("cannot load such file -- {path} ({e})"))),
    };
    if jdruby_runtime::COVERAGE_ON.load(std::sync::atomic::Ordering::Relaxed) {
        return covered_load(th, path, &src, vm().main_obj, vm().top_cref);
    }
    // compiled ahead of time by `jdruby build --release`
    if tier() != 0 && !tracing() {
        if let Some((init, entry)) = aot_file(path, &src) {
            let r = unsafe {
                let _ = init();
                entry(th.head_ptr(), vm().main_obj, 0, std::ptr::null(), jdruby_abi::Value::NIL, vm().top_cref)
            };
            return jdruby_runtime::chk(r);
        }
    }
    let lazy = lazy_def_on() && (tier() != 2 || tracing());
    let p = match if lazy { lower_required_cached(&src, path) } else { lower_required_opts(&src, path, false) } {
        Ok(p) => p,
        Err(_) => {
            let lopts = jdruby_lower::LowerOptions { file: path.to_string(), ..Default::default() };
            let d = jdruby_lower::lower(&src, &lopts).err().unwrap_or_default();
            let msg: Vec<String> = d.iter().map(|d| d.to_string()).collect();
            return Err(raise_syntax_error(th, &msg.join("\n")));
        }
    };
    if tier() != 2 || tracing() {
        if lazy {
            // cg24: method bodies are lowered on their first call
            let has_lazy = !p.lazy.is_empty();
            let m = jdruby_interp::load(p);
            if has_lazy {
                // the source is kept (or re-read: `LazySrc`) only for files
                // with lazy defs; a released run-once body is relowered from
                // it the same lazy way (same function numbering)
                let ls = std::sync::Arc::new(LazySrc::for_file(path, src));
                // cg32: one path string shared by the relower and the lazy hook
                let pa: std::sync::Arc<str> = path.into();
                let (l2, p2) = (ls.clone(), pa.clone());
                jdruby_interp::set_relower(
                    m,
                    Box::new(move |part: Option<jdruby_interp::Partial>| {
                        if part.is_some() {
                            return None;
                        }
                        // cg32: the validated cache entry first (lowers on a miss)
                        lower_required_cached(&l2.get().ok()?, &p2).ok()
                    }),
                );
                if hir_cache_dir().is_some() && jdruby_runtime::vfs::get(path).is_none() {
                    jdruby_interp::set_relower_cached(m);
                }
                jdruby_interp::set_lazy_def(m, lazy_hook_for(pa, ls, None));
            } else {
                jdruby_interp::set_relower(m, relower_for(path, &src, false));
            }
            let (r, _) = unsafe { jdruby_interp::run_entry(m, th.head_ptr(), vm().main_obj, vm().top_cref) };
            return jdruby_runtime::chk(r);
        }
        let m = jdruby_interp::load(p);
        jdruby_interp::set_relower(m, relower_for(path, &src, false));
        jdruby_interp::release_lazy(m);
        let (r, _) = unsafe { jdruby_interp::run_entry(m, th.head_ptr(), vm().main_obj, vm().top_cref) };
        return jdruby_runtime::chk(r);
    }
    let lvl = JIT.with(|j| j.borrow().as_ref().map(|j| j.opt()).unwrap_or(2));
    let c = JIT.with(|j| j.borrow_mut().as_mut().expect("jit").compile_owned(p.clone(), lvl));
    match c {
        Ok(c) => {
            let r = unsafe {
                jdruby_interp::register_eager(c.meta, jdruby_ir::ser::encode(&p));
                (c.entry)(th.head_ptr(), vm().main_obj, 0, std::ptr::null(), jdruby_abi::Value::NIL, vm().top_cref)
            };
            jdruby_runtime::chk(r)
        }
        Err(e) => {
            // cg26: compile server unreachable / LLVM missing: interpret
            jit_fallback_note(path, &e);
            let m = jdruby_interp::load(p);
            jdruby_interp::set_relower(m, relower_for(path, &src, false));
            let (r, _) = unsafe { jdruby_interp::run_entry(m, th.head_ptr(), vm().main_obj, vm().top_cref) };
            jdruby_runtime::chk(r)
        }
    }
}

/// Instrument the same compilation that is executed, with its actual
/// binding and line offset. In particular this covers class_eval too.
fn lower_for_execution(
    src: &[u8], opts: &jdruby_lower::LowerOptions, anonymous_eval: bool, binding: jdruby_abi::Value,
) -> Result<(Program, Option<jdruby_ir::coverage::Plan>), Vec<jdruby_lower::Diagnostic>> {
    let modes = jdruby_interp::coverage::modes(&opts.file, opts.is_eval).map(|mut modes| {
        if anonymous_eval {
            modes.lines = false;
            modes.branches = false;
        }
        modes
    });
    if !binding.is_nil() {
        let mut plan = modes.map(|modes| jdruby_ir::coverage::Plan { modes, ..Default::default() });
        let mut accesses = Vec::new();
        let result = jdruby_lower::lower_eval(src, opts, plan.as_mut(), &mut accesses);
        jdruby_runtime::binding_eval_accesses(binding, &accesses);
        result.map(|p| (p, plan))
    } else if let Some(modes) = modes {
        jdruby_lower::lower_covered(src, opts, modes).map(|(p, plan)| (p, Some(plan)))
    } else {
        jdruby_lower::lower(src, opts).map(|p| (p, None))
    }
}

fn covered_load(th: &mut jdruby_runtime::Thread, path: &str, src: &[u8], self_: jdruby_abi::Value, cref: jdruby_abi::Value) -> jdruby_runtime::R {
    let opts = jdruby_lower::LowerOptions { file: path.into(), ..Default::default() };
    let (mut p, plan) = lower_for_execution(src, &opts, false, jdruby_abi::Value::NIL).map_err(|e| {
        raise_syntax_error(th, &e.iter().map(|d| d.to_string()).collect::<Vec<_>>().join("\n"))
    })?;
    if let Some(e) = p.entry {
        p.funcs[e.0 as usize].name = "<top (required)>".into();
    }
    let m = jdruby_interp::load(p);
    if let Some(plan) = plan {
        jdruby_interp::coverage::register(m, plan, src, 1, false);
    }
    jdruby_interp::set_relower(m, relower_for(path, src, false));
    let (r, _) = unsafe { jdruby_interp::run_entry(m, th.head_ptr(), self_, cref) };
    jdruby_runtime::chk(r)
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
    eval_with_origin(th, src, file, line, self_, binding, false)
}

fn eval_with_origin(
    th: &mut jdruby_runtime::Thread,
    src: &[u8],
    file: &str,
    line: i64,
    self_: jdruby_abi::Value,
    binding: jdruby_abi::Value,
    anonymous: bool,
) -> jdruby_runtime::R {
    use jdruby_runtime::*;
    let (env, cref, scopes, isolated_scopes) = if binding.is_nil() {
        (Value::NIL, Value::NIL, None, 0)
    } else {
        match binding_eval_info(binding) {
            Some((env, cref, scopes, isolated)) => (env, cref, Some(scopes), isolated),
            None => return Err(th.raise(vm().c.type_error, "wrong argument type (expected binding)")),
        }
    };
    // cg24: defs of string evals without a binding (module_eval/class_eval
    // code generators) are lowered on their first call too
    // cg29: also evals with a binding (`class_eval(str)` passes the caller's,
    // e.g. ActiveSupport `delegate`): a def body never sees outer locals.
    // `JDRUBY_LAZY_EVAL_BINDING=0`: only binding-free evals.
    static LEB: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let leb = *LEB.get_or_init(|| std::env::var("JDRUBY_LAZY_EVAL_BINDING").as_deref() != Ok("0"));
    let lazy = (binding.is_nil() || leb) && lazy_def_on() && (tier() != 2 || tracing()) && !jdruby_runtime::entry::COVERAGE_ON.load(std::sync::atomic::Ordering::Relaxed);
    // Take the lexical parent with the scope snapshot above. The binding
    // can adopt more locals during a script_compiled hook or a later eval.
    // Only immutable, VM-lifetime metadata is linked into the new module.
    let parent = binding_payload(binding).map_or(std::ptr::null(), |b| b.meta);
    let lopts = jdruby_lower::LowerOptions {
        file: file.to_string(),
        is_eval: true,
        line: line as i32,
        outer_scope: scopes,
        isolated_scopes,
        eval_yield: match binding_payload(binding) {
            Some(b) if b.method.is_nil() => jdruby_lower::EvalYield::OutsideMethod,
            Some(b) if b.isolated_yield || isolated_scopes != 0 => jdruby_lower::EvalYield::Isolated,
            _ => jdruby_lower::EvalYield::Method,
        },
        lazy,
        ..Default::default()
    };
    // cg26: binding-free evals come from the eval cache when warm
    let ekey = (binding.is_nil() && !jdruby_runtime::entry::COVERAGE_ON.load(std::sync::atomic::Ordering::Relaxed)).then(|| eval_cache_key(src, file, line, lazy));
    let cached = ekey.as_deref().and_then(|k| eval_cache_get(k, file));
    let (p, plan) = match cached {
        Some(mut p) => {
            p.file = file.to_string();
            (p, None)
        }
        None => match lower_for_execution(src, &lopts, anonymous, binding) {
            Ok((p, plan)) => {
                if let Some(k) = &ekey {
                    eval_cache_put(k, &p);
                }
                (p, plan)
            }
            Err(d) => {
                let msg: Vec<String> = d.iter().map(|d| d.to_string()).collect();
                return Err(raise_syntax_error(th, &msg.join("\n")));
            }
        },
    };
    if trace_on(trace_ev::SCRIPT_COMPILED) {
        let mut caller = th.head.frame;
        while !caller.is_null() && unsafe { (*caller).meta.is_null() } {
            caller = unsafe { (*caller).prev };
        }
        trace_fire(th, trace_ev::SCRIPT_COMPILED, caller, str_new(src))?;
    }
    if tier() == 2 && !tracing() {
        // internal preludes run once: compile time dominates, use the baseline level
        let lvl = if file.starts_with("<internal:") { 0 } else { JIT.with(|j| j.borrow().as_ref().map(|j| j.opt()).unwrap_or(2)) };
        // cg26: a failed compile (compile server unreachable, LLVM missing)
        // falls back to the interpreter instead of raising LoadError
        let c = JIT.with(|j| j.borrow_mut().as_mut().expect("jit").prepare_owned(p.clone(), lvl));
        match c {
            Ok(c) => {
                let c = unsafe { c.finish_eval(parent) };
                unsafe { jdruby_interp::register_eager(c.meta, jdruby_ir::ser::encode(&p)) };
                let data = eval_data(th, env, self_, cref);
                binding_svar_home(th, binding, data);
                let blk = if binding.is_nil() { Value::NIL } else { jdruby_runtime::binding_block(binding) };
                let r = unsafe { (c.entry)(th.head_ptr(), self_, 0, std::ptr::null(), blk, data) };
                let created = if c.eval_env.is_null() { Value::NIL } else { Value(unsafe { c.eval_env.replace(0) }) };
                binding_finish_eval(data, binding, created, c.meta);
                return chk(r);
            }
            Err(e) => jit_fallback_note("eval", &e),
        }
    }
    let has_lazy = !p.lazy.is_empty();
    let m = unsafe { jdruby_interp::load_eval(p, parent) };
    if let Some(plan) = plan {
        jdruby_interp::coverage::register(m, plan, src, line as i32, true);
    }
    if has_lazy {
        jdruby_interp::set_lazy_def(m, lazy_hook_for(file, std::sync::Arc::new(LazySrc::mem(src.to_vec())), Some(line as i32)));
    }
    let data = eval_data(th, env, self_, cref);
    binding_svar_home(th, binding, data);
    let blk = if binding.is_nil() { Value::NIL } else { jdruby_runtime::binding_block(binding) };
    let (r, e) = unsafe { jdruby_interp::run_entry_blk(m, th.head_ptr(), self_, data, blk) };
    binding_finish_eval(data, binding, e, m.entry_meta());
    chk(r)
}

/// A SyntaxError of `eval` / `require` source: backtrace and
/// backtrace_locations from the caller frames (CRuby 4.0.9).
fn raise_syntax_error(th: &mut jdruby_runtime::Thread, msg: &str) -> jdruby_runtime::Exc {
    use jdruby_runtime::*;
    let e = exc_new(vm().c.syntax_error, msg);
    raise_value(th, e)
}

/// cg26: tier-2 compile of a loaded file / eval failed; it is interpreted.
/// Silent like CRuby's JIT; `JDRUBY_JIT_WARN=1` reports each one.
fn jit_fallback_note(what: &str, e: &str) {
    if std::env::var_os("JDRUBY_JIT_WARN").is_some() {
        eprintln!("jdruby: tier-2 compile of {what} failed, interpreting it: {e}");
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

// ---------------------------------------------------------------------------
// `jdruby build` (cg18): one self-contained executable
//
// The executable = the compiled main program (LLVM, ahead of time; its C
// `main` calls `jdruby_aot_start` -> `aot_main`) + libjdruby_aot.a (runtime,
// core library, interpreter, baseline JIT; libLLVM is only ever dlopen'ed and
// an AOT executable never promotes unless JDRUBY_AOT_JIT=1) + an archive of
// source files appended to the file (jdruby_runtime::vfs): the main script,
// every file it requires with a literal name (transitively), jdruby's lib/,
// the `--with` directories. Embedded files keep their build-time absolute
// path under `/jdruby-embedded/`, so require_relative, __dir__ and relative
// paths between them behave as on the build machine. Required files run in
// the interpreter + baseline tier; with `--release` (cg19) every scanned
// required file is LLVM-compiled too (`aot_compile_files`: module prefix
// `jdp<key>_`, object cache ~/.cache/jdruby-build keyed by path + source +
// level + compiler build) and registered by a C table constructor
// (`jdruby_aot_register`); `loader` runs the compiled entry once per file
// when the source hash matches (`aot_file`), else lowers the source.
// `--gem`/`--gemfile` add gem require paths + jdruby-built extension dirs
// as `-I` + `--with` (`with_gems`); `$0` is the embedded main path
// (`AOT_MAIN`). `jdruby build-lib` (`build_lib`) compiles lib/ + the stdlib
// into jdruby-precomp.so next to the binary, dlopen'ed at start-up
// (`load_precomp`), refused unless built by this very binary (`exe_id`).

/// Embedded path of build-time file `p`.
fn embed_name(p: &Path) -> String {
    let abs = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    format!("{}{}", jdruby_runtime::vfs::PREFIX, abs.to_string_lossy().trim_start_matches('/'))
}

/// Literal `require`/`require_relative`/`autoload` targets of a source file
/// (kind 0 require, 1 require_relative). A best-effort scan: dynamic
/// requires are found at run time on the real file system only.
fn literal_requires(src: &[u8]) -> Vec<(u8, String)> {
    let s = String::from_utf8_lossy(src);
    let mut out = vec![];
    for line in s.lines() {
        let l = line.trim_start();
        let (kind, rest) = if let Some(r) = l.strip_prefix("require_relative") {
            (1, r)
        } else if let Some(r) = l.strip_prefix("require") {
            (0, r)
        } else if let Some(r) = l.strip_prefix("autoload") {
            // autoload :Name, "path"
            match r.split_once(',') {
                Some((_, p)) => (0, p),
                None => continue,
            }
        } else {
            continue;
        };
        let r = rest.trim_start_matches([' ', '(']);
        let q = match r.chars().next() {
            Some(c @ ('\'' | '"')) => c,
            _ => continue,
        };
        let body = &r[1..];
        if let Some(end) = body.find(q) {
            let name = &body[..end];
            if !name.is_empty() && !name.contains("#{") {
                out.push((kind, name.to_string()));
            }
        }
    }
    out
}

/// Files to embed: (absolute build-time path, contents).
fn collect_embedded(script: &Path, o: &Opts, load_path: &[String]) -> (Vec<(PathBuf, Vec<u8>)>, std::collections::HashSet<PathBuf>) {
    use std::collections::BTreeMap;
    let mut files: BTreeMap<PathBuf, Vec<u8>> = BTreeMap::new();
    let mut todo: Vec<PathBuf> = vec![];
    let canon = |p: &Path| std::fs::canonicalize(p).ok();
    let add_tree = |dir: &Path, scan: bool, todo: &mut Vec<PathBuf>, files: &mut BTreeMap<PathBuf, Vec<u8>>| {
        let mut st = vec![dir.to_path_buf()];
        while let Some(d) = st.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    st.push(p);
                } else if let (Some(c), Ok(b)) = (canon(&p), std::fs::read(&p)) {
                    if scan && c.extension().is_some_and(|x| x == "rb") {
                        todo.push(c.clone());
                    }
                    files.insert(c, b);
                }
            }
        }
    };
    // jdruby's own lib/ (small: replacements of stdlib parts, loaded by core)
    let repo_lib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../lib");
    for d in load_path.iter().map(PathBuf::from).chain(std::iter::once(repo_lib)) {
        if d.join("jdruby").join("tracepoint.rb").exists() {
            // not scanned: only what the app reaches pulls in stdlib files
            add_tree(&d, false, &mut todo, &mut files);
        }
    }
    for w in &o.with {
        match canon(Path::new(w)) {
            Some(d) if d.is_dir() => add_tree(&d, true, &mut todo, &mut files),
            _ => {
                eprintln!("jdruby build: --with {w}: not a directory");
                exit(1)
            }
        }
    }
    if let Some(c) = canon(script) {
        todo.push(c);
    }
    let mut seen = std::collections::HashSet::new();
    while let Some(f) = todo.pop() {
        if !seen.insert(f.clone()) {
            continue;
        }
        let Ok(src) = std::fs::read(&f) else { continue };
        for (kind, name) in literal_requires(&src) {
            let hit = if kind == 1 {
                let base = f.parent().unwrap_or(Path::new("/")).join(&name);
                let rb = if name.ends_with(".rb") { base } else { PathBuf::from(format!("{}.rb", base.display())) };
                canon(&rb).filter(|p| p.is_file())
            } else {
                let find = |n: &str| -> Option<PathBuf> {
                    if Path::new(n).is_absolute() {
                        canon(Path::new(n)).filter(|p| p.is_file())
                    } else {
                        load_path.iter().find_map(|d| canon(&Path::new(d).join(n)).filter(|p| p.is_file()))
                    }
                };
                let rb = if name.ends_with(".so") { None } else { find(&if name.ends_with(".rb") { name.clone() } else { format!("{name}.rb") }) };
                // C extension (e.g. stdlib json/ext/parser.so): embedded as is,
                // extracted to a cache directory when required (`loader`)
                if rb.is_none() && !name.ends_with(".rb") {
                    if let Some(so) = find(&if name.ends_with(".so") { name.clone() } else { format!("{name}.so") }) {
                        // what the extension requires from C is invisible
                        // here: its same-named directory (json/ext/generator/
                        // for generator.so) comes along
                        if let Ok(rd) = std::fs::read_dir(so.with_extension("")) {
                            for e in rd.flatten() {
                                if e.path().extension().is_some_and(|x| x == "rb") {
                                    todo.extend(canon(&e.path()));
                                }
                            }
                        }
                        if let Ok(b) = std::fs::read(&so) {
                            files.insert(so, b);
                        }
                    }
                }
                rb
            };
            if let Some(h) = hit {
                todo.push(h);
            }
        }
        files.insert(f, src);
    }
    (files.into_iter().collect(), seen)
}

/// Build-time `$LOAD_PATH`: `-I` dirs, then the default one (jdruby's lib/
/// and the stdlib copy found by this `jdruby`).
fn build_load_path(o: &Opts) -> Vec<String> {
    let mut v: Vec<String> = o.includes.iter().map(|i| std::fs::canonicalize(i).map(|p| p.to_string_lossy().into_owned()).unwrap_or(i.clone())).collect();
    for d in jdruby_core::misc::default_load_path() {
        if !v.contains(&d) {
            v.push(d);
        }
    }
    // cg29: bundled gems (stdlib-4.0/gems/<abi>/gems/<name>-<ver>/lib, as
    // installed by CRuby): an executable has no RubyGems activation, so the
    // highest version's lib/ of each joins the build load path (ostruct, logger...)
    let mut extra = vec![];
    for d in v.clone() {
        let Ok(abis) = std::fs::read_dir(Path::new(&d).join("gems")) else { continue };
        for abi in abis.flatten() {
            let Ok(gems) = std::fs::read_dir(abi.path().join("gems")) else { continue };
            let mut best: std::collections::BTreeMap<String, (Vec<(u64, String)>, PathBuf)> = Default::default();
            for g in gems.flatten() {
                let n = g.file_name().to_string_lossy().into_owned();
                let Some((name, ver)) = n.rsplit_once('-') else { continue };
                let lib = g.path().join("lib");
                if !lib.is_dir() {
                    continue;
                }
                let k = version_key(ver);
                if best.get(name).is_none_or(|(bk, _)| *bk < k) {
                    best.insert(name.to_string(), (k, lib));
                }
            }
            for (_, (_, lib)) in best {
                let s = std::fs::canonicalize(&lib).unwrap_or(lib).to_string_lossy().into_owned();
                if !v.contains(&s) && !extra.contains(&s) {
                    extra.push(s);
                }
            }
        }
    }
    v.extend(extra);
    v
}

/// Archive member with the executable's `$LOAD_PATH` (one embedded dir per line).
const AOT_LOAD_PATH: &str = ".jdruby/load_path";
/// Archive member with the embedded path of the main script (`$0`, so that
/// `__FILE__ == $0` holds as when the script is run by `jdruby app.rb`).
const AOT_MAIN: &str = ".jdruby/main";

/// Installed gem directories (`GEM_HOME`, then `GEM_PATH`).
fn gem_homes() -> Vec<PathBuf> {
    let mut v = vec![];
    for k in ["GEM_HOME", "GEM_PATH"] {
        if let Ok(s) = std::env::var(k) {
            v.extend(s.split(':').filter(|x| !x.is_empty()).map(PathBuf::from));
        }
    }
    v
}

/// Numeric-aware version order ("1.10" > "1.9").
fn version_key(v: &str) -> Vec<(u64, String)> {
    v.split('.').map(|p| (p.parse().unwrap_or(0), p.to_string())).collect()
}

/// (home, "name-version") of gem `name` (`version`: exact, else the highest).
fn find_gem(homes: &[PathBuf], name: &str, version: Option<&str>) -> Option<(PathBuf, String)> {
    let mut best: Option<(PathBuf, String, String)> = None;
    for h in homes {
        let Ok(rd) = std::fs::read_dir(h.join("specifications")) else { continue };
        for e in rd.flatten() {
            let f = e.file_name().to_string_lossy().into_owned();
            let Some(full) = f.strip_suffix(".gemspec") else { continue };
            let Some(ver) = full.strip_prefix(name).and_then(|r| r.strip_prefix('-')) else { continue };
            // "rack-cache-1.0" is not a version of "rack"; platform gems: "x-1.0-x86_64-linux"
            if !ver.starts_with(|c: char| c.is_ascii_digit()) || version.is_some_and(|w| ver != w && !ver.starts_with(&format!("{w}-"))) {
                continue;
            }
            if best.as_ref().is_none_or(|b| version_key(ver) > version_key(&b.2)) {
                best = Some((h.clone(), full.to_string(), ver.to_string()));
            }
        }
    }
    best.map(|b| (b.0, b.1))
}

/// `require_paths` and runtime dependency names of an installed gemspec
/// (the generated form `s.require_paths = [..]`, `s.add_runtime_dependency(%q<x>...)`).
fn gemspec_info(spec: &str) -> (Vec<String>, Vec<String>) {
    let q = |l: &str| -> Vec<String> {
        let mut v = vec![];
        let mut r = l;
        while let Some(i) = r.find('"') {
            let rest = &r[i + 1..];
            let Some(j) = rest.find('"') else { break };
            v.push(rest[..j].to_string());
            r = &rest[j + 1..];
        }
        v
    };
    let (mut paths, mut deps) = (vec![], vec![]);
    for l in spec.lines() {
        let l = l.trim();
        if l.contains(".require_paths =") {
            paths = q(l);
        } else if l.contains(".add_runtime_dependency(") || l.contains(".add_dependency(") {
            if let Some(n) = l.split_once("%q<").and_then(|(_, r)| r.split_once('>')).map(|x| x.0.to_string()) {
                deps.push(n);
            }
        }
    }
    if paths.is_empty() {
        paths.push("lib".into());
    }
    (paths, deps)
}

/// Gems of a Gemfile.lock: (name, exact version) from its `specs:` sections.
fn lockfile_gems(lock: &str) -> Vec<(String, String)> {
    let mut v = vec![];
    let mut in_specs = false;
    for l in lock.lines() {
        if l.trim_end() == "  specs:" {
            in_specs = true;
            continue;
        }
        if !l.starts_with("  ") {
            in_specs = false;
        }
        // exactly four spaces: a gem (six: its dependency constraints)
        if in_specs && l.starts_with("    ") && !l.starts_with("     ") {
            if let Some((n, r)) = l.trim().split_once(" (") {
                let ver = r.trim_end_matches(')');
                v.push((n.to_string(), ver.to_string()));
            }
        }
    }
    v
}

/// `jdruby build --gem/--gemfile` (and a Gemfile.lock next to the script):
/// the gems' require paths and built extension directories become `-I`
/// and `--with` directories (embedded, on the executable's `$LOAD_PATH`).
fn with_gems(script: &str, o: &Opts) -> Opts {
    let mut o = o.clone();
    let lock = match &o.gemfile {
        Some(g) => {
            let l = if g.ends_with(".lock") { g.clone() } else { format!("{g}.lock") };
            match std::fs::read_to_string(&l) {
                Ok(s) => Some(s),
                Err(e) => {
                    eprintln!("jdruby build: --gemfile {g}: cannot read {l}: {e} (run `bundle lock` first)");
                    exit(1)
                }
            }
        }
        None => std::fs::read_to_string(Path::new(script).parent().unwrap_or(Path::new(".")).join("Gemfile.lock")).ok(),
    };
    let mut want: Vec<(String, Option<String>)> =
        o.gem_names.iter().map(|g| g.split_once(':').map(|(n, v)| (n.to_string(), Some(v.to_string()))).unwrap_or((g.clone(), None))).collect();
    if let Some(l) = &lock {
        want.extend(lockfile_gems(l).into_iter().map(|(n, v)| (n, Some(v))));
    }
    if want.is_empty() {
        return o;
    }
    let homes = gem_homes();
    let mut seen = std::collections::HashSet::new();
    let explicit: std::collections::HashSet<String> = want.iter().map(|w| w.0.clone()).collect();
    while let Some((name, ver)) = want.pop() {
        if name == "bundler" || !seen.insert(name.clone()) {
            continue;
        }
        let Some((home, full)) = find_gem(&homes, &name, ver.as_deref()) else {
            // dependencies may be default gems (part of the stdlib)
            if explicit.contains(&name) {
                eprintln!(
                    "jdruby build: gem {name}{} not installed (searched GEM_HOME/GEM_PATH: {})",
                    ver.map(|v| format!(" ({v})")).unwrap_or_default(),
                    homes.iter().map(|h| h.display().to_string()).collect::<Vec<_>>().join(":")
                );
                exit(1)
            }
            continue;
        };
        let spec = std::fs::read_to_string(home.join("specifications").join(format!("{full}.gemspec"))).unwrap_or_default();
        let (paths, deps) = gemspec_info(&spec);
        let gdir = home.join("gems").join(&full);
        if !gdir.is_dir() {
            // a default gem (spec only): its files are in the stdlib
            continue;
        }
        for p in paths {
            let d = gdir.join(p);
            if d.is_dir() {
                o.includes.push(d.to_string_lossy().into_owned());
                o.with.push(d.to_string_lossy().into_owned());
            }
        }
        // built C extensions: <home>/extensions/<platform>/<abi>/<name-version>
        if let Ok(rd) = std::fs::read_dir(home.join("extensions")) {
            let mut plats: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
            // extensions built by jdruby (against its headers) live under
            // jdruby's `Gem::Platform.local` ("x86_64-unknown"); CRuby builds
            // (x86_64-linux) only as a fallback
            plats.sort_by_key(|p| !p.ends_with("x86_64-unknown"));
            'p: for plat in plats {
                for abi in std::fs::read_dir(&plat).into_iter().flatten().flatten() {
                    let d = abi.path().join(&full);
                    if d.join("gem.build_complete").exists() {
                        o.includes.push(d.to_string_lossy().into_owned());
                        o.with.push(d.to_string_lossy().into_owned());
                        break 'p;
                    }
                }
            }
        }
        if std::env::var_os("JDRUBY_BUILD_LOG").is_some() {
            eprintln!("jdruby build: gem {full}");
        }
        if lock.is_none() {
            want.extend(deps.into_iter().map(|d| (d, None)));
        }
    }
    o
}

fn build(p: &Program, script: &str, o: &Opts) {
    let o = &with_gems(script, o);
    let out = o.output.clone().unwrap_or_else(|| {
        Path::new(script).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or("a.out".into())
    });
    let obj = std::env::temp_dir().join(format!("jdruby-{}-{}.o", std::process::id(), out.replace('/', "_")));
    let eo = EmitOpts { prefix: "jd_".into(), aot_main: true, ..Default::default() };
    if let Err(e) = jdruby_codegen::write_object(p, &eo, o.opt, &obj) {
        // the main program cannot be compiled ahead of time: embed it and
        // `load` it in the interpreter from a compiled stub
        eprintln!("jdruby build: main program not compiled ahead of time ({e}); it runs interpreted");
        let stub = format!("load {:?}\n", embed_name(Path::new(script)));
        let lopts = jdruby_lower::LowerOptions { file: embed_name(Path::new(script)), is_main: true, ..Default::default() };
        let sp = jdruby_lower::lower(stub.as_bytes(), &lopts).unwrap_or_else(|_| exit(1));
        if let Err(e) = jdruby_codegen::write_object(&sp, &eo, o.opt, &obj) {
            eprintln!("jdruby build: {e}");
            exit(1)
        }
    }
    let lp = build_load_path(o);
    let (embedded, scanned) = collect_embedded(Path::new(script), o, &lp);
    let main_c = std::fs::canonicalize(script).ok();
    let mut objs = vec![obj.clone()];
    let mut temps = vec![obj.clone()];
    if o.release {
        let todo: Vec<&(PathBuf, Vec<u8>)> = embedded
            .iter()
            .filter(|(p, _)| p.extension().is_some_and(|x| x == "rb") && scanned.contains(p) && Some(p) != main_c.as_ref())
            .collect();
        let tag = format!("{}-{}", std::process::id(), out.replace('/', "_"));
        let (l, t) = aot_compile_files(&todo, o.opt, &tag, &|p| embed_name(p));
        objs.extend(l);
        temps.extend(t);
    }
    let mut members: Vec<(String, Vec<u8>)> =
        embedded.iter().map(|(p, d)| (embed_name(p).trim_start_matches(jdruby_runtime::vfs::PREFIX).to_string(), d.clone())).collect();
    let lp_embedded: Vec<String> = lp.iter().map(|d| embed_name(Path::new(d))).collect();
    members.push((AOT_LOAD_PATH.into(), lp_embedded.join("\n").into_bytes()));
    members.push((AOT_MAIN.into(), embed_name(Path::new(script)).into_bytes()));
    if std::env::var_os("JDRUBY_BUILD_LOG").is_some() {
        for (p, d) in &members {
            eprintln!("jdruby build: embed {p} ({} bytes)", d.len());
        }
    }
    let lib = find_staticlib().unwrap_or_else(|| {
        eprintln!("jdruby build: libjdruby_aot.a not found next to the jdruby executable");
        exit(1)
    });
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let st = Command::new(&cc)
        .args(&objs)
        // whole archive + gc-sections: every exported C-API function (rb_*) is
        // linked for C extensions, everything unreferenced is dropped
        .arg("-Wl,--whole-archive")
        .arg(&lib)
        .arg("-Wl,--no-whole-archive")
        // --gc-sections: as the jdruby binary is linked (unused inkwell code
        // would reference LLVM functions without lazy stubs, llvm_dl.rs)
        .args(["-o", &out, "-Wl,--gc-sections", "-Wl,--export-dynamic-symbol=rb_*", "-Wl,--export-dynamic-symbol=ruby_*", "-Wl,--export-dynamic-symbol=st_*", "-lm", "-lpthread", "-ldl", "-lrt", "-lgcc_s", "-lc"])
        .status();
    for f in &temps {
        let _ = std::fs::remove_file(f);
    }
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
    // strip before appending the archive (strip drops bytes outside sections)
    if o.strip {
        match Command::new(std::env::var("STRIP").unwrap_or_else(|_| "strip".into())).arg(&out).status() {
            Ok(s) if s.success() => {}
            _ => {
                eprintln!("jdruby build: strip failed");
                exit(1)
            }
        }
    }
    if let Err(e) = append_archive(Path::new(&out), &members) {
        eprintln!("jdruby build: cannot write {out}: {e}");
        exit(1)
    }
}

/// FNV-1a 64 of a source file (key of an ahead-of-time compiled file: a
/// stale entry falls back to lowering the source).
fn src_hash(d: &[u8]) -> u64 {
    d.iter().fold(0xcbf29ce484222325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

/// Lowers a required file as `loader` does (entry named `<top (required)>`).
fn lower_required(src: &[u8], file: &str) -> Result<Program, String> {
    lower_required_opts(src, file, false)
}

/// cg24 lazy defs: required files (and string evals without a binding) are
/// lowered with their method bodies as stubs, lowered on the first call
/// (`lazy_hook_for`). Default on; `JDRUBY_LAZY_DEF=0` lowers everything at
/// load (and turns the HIR cache off).
fn lazy_def_on() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_LAZY_DEF").as_deref() != Ok("0"))
}

/// `JDRUBY_LAZY_DEF=2` (testing): also an interpreted main script.
fn lazy_def_main() -> bool {
    std::env::var("JDRUBY_LAZY_DEF").as_deref() == Ok("2")
}

fn lazy_check() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_LAZY_CHECK").as_deref() == Ok("1"))
}

/// `jdruby_interp::LazyHook` of a required file: lowers one def from the
/// file's source kept in memory (`src`). With `JDRUBY_LAZY_CHECK=1` the
/// result is compared with the same def of an eager lowering of the whole
/// file (abort on difference).
/// Where a lazy def's source comes from at its first call.
enum LazySrc {
    /// Kept in memory (app code, evals, embedded files).
    Mem(std::sync::Arc<[u8]>),
    /// Installed code (gems, the stdlib) is read again from disk when its
    /// size and mtime are unchanged (else the first call raises); the last
    /// files read are kept in a small cache (`LAZY_SRC_LRU`).
    Disk { path: PathBuf, size: u64, mtime: i64 },
}

/// Recently read sources of `LazySrc::Disk` files by (path, size, mtime),
/// most recent last.
#[allow(clippy::type_complexity)]
static LAZY_SRC_LRU: std::sync::Mutex<Vec<((PathBuf, u64, i64), std::sync::Arc<[u8]>)>> = std::sync::Mutex::new(Vec::new());

impl LazySrc {
    /// For required file `path` read as `src`: `Disk` for installed files
    /// (path under a `gems` or stdlib directory; `JDRUBY_LAZY_SRC=mem|disk`
    /// forces one way).
    fn for_file(path: &str, src: Vec<u8>) -> LazySrc {
        use std::os::unix::fs::MetadataExt;
        let mode = std::env::var("JDRUBY_LAZY_SRC").unwrap_or_default();
        let installed = match mode.as_str() {
            "mem" => false,
            "disk" => true,
            _ => path.contains("/gems/") || path.contains("/stdlib") || path.contains("/lib/ruby/"),
        };
        if installed && Path::new(path).is_absolute() && jdruby_runtime::vfs::get(path).is_none() {
            if let Ok(m) = std::fs::metadata(path) {
                if m.len() == src.len() as u64 {
                    return LazySrc::Disk { path: PathBuf::from(path), size: m.len(), mtime: m.mtime() * 1_000_000_000 + m.mtime_nsec() };
                }
            }
        }
        LAZY_SRC_BYTES.fetch_add(src.len(), std::sync::atomic::Ordering::Relaxed);
        LazySrc::Mem(src.into())
    }
    fn mem(src: Vec<u8>) -> LazySrc {
        LAZY_SRC_BYTES.fetch_add(src.len(), std::sync::atomic::Ordering::Relaxed);
        LazySrc::Mem(src.into())
    }
    fn get(&self) -> Result<std::sync::Arc<[u8]>, String> {
        use std::os::unix::fs::MetadataExt;
        match self {
            LazySrc::Mem(a) => Ok(a.clone()),
            LazySrc::Disk { path, size, mtime } => {
                let mut c = LAZY_SRC_LRU.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(i) = c.iter().position(|(k, _)| k.0 == *path && k.1 == *size && k.2 == *mtime) {
                    let e = c.remove(i);
                    let a = e.1.clone();
                    c.push(e);
                    return Ok(a);
                }
                let m = std::fs::metadata(path).map_err(|e| format!("cannot read its source again ({e})"))?;
                if m.len() != *size || m.mtime() * 1_000_000_000 + m.mtime_nsec() != *mtime {
                    return Err("its source file changed since it was loaded".into());
                }
                let d: std::sync::Arc<[u8]> = std::fs::read(path).map_err(|e| format!("cannot read its source again ({e})"))?.into();
                if d.len() as u64 != *size {
                    return Err("its source file changed since it was loaded".into());
                }
                LAZY_SRC_READS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if c.len() >= 8 {
                    c.remove(0);
                }
                c.push(((path.clone(), *size, *mtime), d.clone()));
                Ok(d)
            }
        }
    }
}

/// `LazySrc::Disk` reads (`JDRUBY_MEM_STATS`).
static LAZY_SRC_READS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

// ---- per-def HIR cache (cg25) ----------------------------------------------
//
// The program a lazy def lowers to on its first call is cached too, so a warm
// run neither reads nor parses the def's source. One side file per source
// file identity: `<fnv(identity)>.defs` next to the `.hir` entries, where the
// identity is the file's `hir_cache_key` + its mtime (installed files, whose
// size + mtime were checked at load) or its content hash (files kept in
// memory). Records are appended (one write each, O_APPEND) as
// `JDDF klen key plen fnv(payload) payload`, key = the `LazyDef` fields,
// payload = `jdruby_ir::ser::encode`; a torn or corrupt record ends the scan.
// The side file is read once per process at the first lazy call into that
// file. Evals are not cached. Off with the HIR cache (`JDRUBY_HIR_CACHE=0`)
// or alone with `JDRUBY_DEF_CACHE=0`; `JDRUBY_LAZY_CHECK=1` checks hits too.

/// Hits, misses, appended records (`JDRUBY_MEM_STATS`).
static DEF_CACHE_STATS: [std::sync::atomic::AtomicUsize; 3] = [const { std::sync::atomic::AtomicUsize::new(0) }; 3];

// cg26: only the index stays live (key -> payload offset, length, hash); each
// payload is read from the file when its def is first called and dropped after
// decoding (the whole side files were held for the process lifetime: ~12 MB
// on the Rails server). The file is append-only, so offsets stay valid; a
// payload whose hash no longer matches (rewritten or truncated file) is a miss.
// cg32: the index holds a hash of each key, not the key (32 B per record
// instead of ~90): a read checks the key bytes stored in the file before the
// payload, so a hash collision or a rewritten file is a miss, never another
// def's program (the side-file format is unchanged).
struct DefIdx {
    file: PathBuf,
    map: std::collections::HashMap<u64, DefRec>,
}

/// One record of a side file: offset of its key, key and payload lengths,
/// payload hash (`off == u64::MAX`: appended by this process, not readable).
#[derive(Clone, Copy)]
struct DefRec {
    off: u64,
    kl: u32,
    pl: u32,
    h: u64,
}

impl DefIdx {
    fn get(&self, key: &[u8]) -> Option<DefRec> {
        self.map.get(&src_hash(key)).copied().filter(|r| r.kl as usize == key.len() && r.off != u64::MAX)
    }
    /// Marks `key` as appended by this process; false when it was known.
    fn mark(&mut self, key: &[u8]) -> bool {
        use std::collections::hash_map::Entry;
        match self.map.entry(src_hash(key)) {
            Entry::Occupied(_) => false,
            Entry::Vacant(v) => {
                v.insert(DefRec { off: u64::MAX, kl: key.len() as u32, pl: 0, h: 0 });
                true
            }
        }
    }
    fn payload(&self, key: &[u8], r: DefRec) -> Option<Vec<u8>> {
        // opened per read: holding ~900 side files open would eat the fd limit
        let f = std::fs::File::open(&self.file).ok()?;
        rec_read(&f, key, r)
    }
}

/// Key bytes, payload length + hash, payload of record `r` (layout of
/// `def_idx_append`): the payload when the key and the hash match.
fn rec_read(f: &std::fs::File, key: &[u8], r: DefRec) -> Option<Vec<u8>> {
    use std::os::unix::fs::FileExt;
    let (kl, pl) = (r.kl as usize, r.pl as usize);
    let mut b = vec![0u8; kl + 12 + pl];
    f.read_exact_at(&mut b, r.off).ok()?;
    if &b[..kl] != key || u32::from_le_bytes(b[kl..kl + 4].try_into().ok()?) as usize != pl || u64::from_le_bytes(b[kl + 4..kl + 12].try_into().ok()?) != r.h {
        return None;
    }
    b.drain(..kl + 12);
    (src_hash(&b) == r.h).then_some(b)
}

// cg26: lowered programs of binding-free string evals (`class_eval` /
// `module_eval` / `instance_eval` code generators: Rails runs thousands at
// boot), in one append-only side file per binary (`<id>.evals.defs`, same
// record format as the def cache), keyed by source, file, line and the lower
// options. Its index is read once; payloads are read with one kept fd.
// `JDRUBY_EVAL_CACHE=0` turns it off.
struct EvalCache {
    idx: DefIdx,
    fd: Option<std::fs::File>,
}

static EVAL_CACHE: std::sync::Mutex<Option<Option<EvalCache>>> = std::sync::Mutex::new(None);
/// Hits, misses, appended records.
static EVAL_CACHE_STATS: [std::sync::atomic::AtomicUsize; 3] = [const { std::sync::atomic::AtomicUsize::new(0) }; 3];

fn eval_cache_key(src: &[u8], file: &str, line: i64, lazy: bool) -> Vec<u8> {
    let mut k = hir_cache_key(file, src.len() as u64);
    k.extend_from_slice(format!("eval {line} {lazy} ").as_bytes());
    k.extend_from_slice(&src_hash(src).to_le_bytes());
    // a second, differently seeded hash of the source against collisions
    k.extend_from_slice(&src.iter().fold(0x84222325cbf29ce4u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100000001b3)).rotate_left(17).to_le_bytes());
    k
}

fn with_eval_cache<T>(f: impl FnOnce(&mut EvalCache) -> Option<T>) -> Option<T> {
    let mut g = EVAL_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let c = g.get_or_insert_with(|| {
        if std::env::var("JDRUBY_EVAL_CACHE").as_deref() == Ok("0") {
            return None;
        }
        let dir = hir_cache_dir()?;
        let file = dir.join(format!("{:016x}.evals.defs", src_hash(hir_cache_key("<evals>", 0).as_slice())));
        // a file past 64 MB starts over (records of old sources pile up)
        if std::fs::metadata(&file).is_ok_and(|m| m.len() > 64 << 20) {
            let _ = std::fs::remove_file(&file);
        }
        let idx = def_idx_load(file);
        let fd = std::fs::File::open(&idx.file).ok();
        Some(EvalCache { idx, fd })
    });
    c.as_mut().and_then(f)
}

/// The cached program of an eval (None: not cached / unreadable).
fn eval_cache_get(key: &[u8], file: &str) -> Option<Program> {
    let p = with_eval_cache(|c| {
        let r = c.idx.get(key)?;
        let b = rec_read(c.fd.as_ref()?, key, r)?;
        jdruby_ir::ser::decode(&b).filter(|p| p.file == file && p.entry.is_some())
    });
    EVAL_CACHE_STATS[if p.is_some() { 0 } else { 1 }].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    p
}

fn eval_cache_put(key: &[u8], p: &Program) {
    with_eval_cache(|c| {
        // once per process and key (the same text evaluated again is a miss
        // until the next process reads the index)
        if !c.idx.mark(key) {
            return None;
        }
        def_idx_append(&c.idx.file, key, &jdruby_ir::ser::encode(p));
        EVAL_CACHE_STATS[2].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Some(())
    });
}

fn def_cache_on() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_DEF_CACHE").as_deref() != Ok("0"))
}

fn def_key(d: &jdruby_ir::LazyDef) -> Vec<u8> {
    let mut k = Vec::with_capacity(24);
    k.extend_from_slice(&d.start.to_le_bytes());
    k.extend_from_slice(&d.end.to_le_bytes());
    k.extend_from_slice(&d.line.to_le_bytes());
    k.extend_from_slice(&d.col.to_le_bytes());
    k.push(d.hints);
    if let Some(s) = &d.sig {
        k.push(1);
        k.extend_from_slice(s.as_bytes());
    }
    k
}

/// Reads side file `file` into an index (missing: empty).
fn def_idx_load(file: PathBuf) -> DefIdx {
    let data = std::fs::read(&file).unwrap_or_default();
    let mut map = std::collections::HashMap::new();
    let mut i = 0usize;
    let u32at = |b: &[u8], i: usize| -> Option<usize> { Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize) };
    while i + 4 <= data.len() && &data[i..i + 4] == b"JDDF" {
        let Some(kl) = u32at(&data, i + 4) else { break };
        let ks = i + 8;
        let Some(pl) = u32at(&data, ks + kl) else { break };
        let hs = ks + kl + 4;
        let ps = hs + 8;
        if ps + pl > data.len() {
            break;
        }
        let h = u64::from_le_bytes(data[hs..hs + 8].try_into().unwrap());
        if src_hash(&data[ps..ps + pl]) != h {
            break;
        }
        map.insert(src_hash(&data[ks..ks + kl]), DefRec { off: ks as u64, kl: kl as u32, pl: pl as u32, h });
        i = ps + pl;
    }
    map.shrink_to_fit();
    DefIdx { file, map }
}

fn def_idx_append(file: &Path, key: &[u8], payload: &[u8]) {
    use std::io::Write;
    let mut r = Vec::with_capacity(payload.len() + key.len() + 20);
    r.extend_from_slice(b"JDDF");
    r.extend_from_slice(&(key.len() as u32).to_le_bytes());
    r.extend_from_slice(key);
    r.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    r.extend_from_slice(&src_hash(payload).to_le_bytes());
    r.extend_from_slice(payload);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        if f.write_all(&r).is_ok() {
            DEF_CACHE_STATS[2].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            hir_cache_prune(file.parent().unwrap_or(Path::new(".")), r.len() as u64);
        }
    }
}

/// The side file of `path` loaded with `src` (None: not cacheable).
fn def_cache_file(path: &str, src: &LazySrc) -> Option<PathBuf> {
    if !def_cache_on() || !Path::new(path).is_absolute() || jdruby_runtime::vfs::get(path).is_some() {
        return None;
    }
    let dir = hir_cache_dir()?;
    let mut id = match src {
        LazySrc::Disk { size, mtime, .. } => {
            let mut k = hir_cache_key(path, *size);
            k.extend_from_slice(format!("m{mtime}").as_bytes());
            k
        }
        LazySrc::Mem(a) => {
            let mut k = hir_cache_key(path, a.len() as u64);
            k.extend_from_slice(format!("h{}", src_hash(a)).as_bytes());
            k
        }
    };
    id.extend_from_slice(b" defs");
    Some(dir.join(format!("{:016x}.defs", src_hash(&id))))
}

fn lazy_hook_for(path: impl Into<std::sync::Arc<str>>, src: std::sync::Arc<LazySrc>, eval_line: Option<i32>) -> jdruby_interp::LazyHook {
    let path: std::sync::Arc<str> = path.into();
    let idx: std::sync::Mutex<Option<Option<DefIdx>>> = std::sync::Mutex::new(None);
    Box::new(move |d: &jdruby_ir::LazyDef| {
        let key = def_key(d);
        let mut cached: Option<Program> = None;
        if eval_line.is_none() {
            let mut g = idx.lock().unwrap_or_else(|e| e.into_inner());
            let ix = g.get_or_insert_with(|| def_cache_file(&path, &src).map(def_idx_load));
            if let Some(ix) = ix.as_ref() {
                if let Some(b) = ix.get(&key).and_then(|r| ix.payload(&key, r)) {
                    if let Some(mut p) = jdruby_ir::ser::decode(&b).filter(|p| p.file == *path && p.entry.is_some()) {
                        p.file = path.to_string();
                        cached = Some(p);
                    }
                }
            }
        }
        let hit = cached.is_some();
        if hit && !lazy_check() {
            DEF_CACHE_STATS[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return Ok(cached.unwrap());
        }
        let src = src.get()?;
        let p = jdruby_lower::lower_def(&src, &path, d).map_err(|e| e.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("; "))?;
        if hit {
            DEF_CACHE_STATS[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let c = cached.as_ref().unwrap();
            let (a, b) = (jdruby_ir::canon(c, c.entry.unwrap()), jdruby_ir::canon(&p, p.entry.unwrap()));
            if a != b {
                eprintln!("jdruby: lazy def check: cached program of {}:{} differs from its lowering\n--- cached\n{a}\n--- lowered\n{b}", path, d.line);
                std::process::abort();
            }
        } else if eval_line.is_none() {
            let g = idx.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(Some(ix)) = g.as_ref() {
                DEF_CACHE_STATS[1].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                def_idx_append(&ix.file, &key, &jdruby_ir::ser::encode(&p));
            }
        }
        if lazy_check() {
            // (source identity, eager program)
            static EAGER: std::sync::Mutex<Option<(usize, Program)>> = std::sync::Mutex::new(None);
            let mut g = EAGER.lock().unwrap_or_else(|e| e.into_inner());
            let id = src_hash(&src) as usize ^ src.len();
            if g.as_ref().map(|x| x.0) != Some(id) {
                let lopts = jdruby_lower::LowerOptions {
                    file: path.to_string(),
                    record_defs: true,
                    is_eval: eval_line.is_some(),
                    line: eval_line.unwrap_or(0),
                    ..Default::default()
                };
                let q = jdruby_lower::lower(&src, &lopts).map_err(|_| "lazy check: the file no longer lowers".to_string())?;
                *g = Some((id, q));
            }
            let q = &g.as_ref().unwrap().1;
            let Some(&(_, fid)) = q.def_starts.iter().find(|x| x.0 == d.start) else {
                eprintln!("jdruby: lazy def check: no eager def at {}:{} (offset {})", path, d.line, d.start);
                std::process::abort();
            };
            let a = jdruby_ir::canon(q, jdruby_ir::FuncId(fid));
            let b = jdruby_ir::canon(&p, p.entry.unwrap());
            if a != b {
                eprintln!("jdruby: lazy def check: {}:{} lowers differently from its slice\n--- eager\n{a}\n--- lazy\n{b}", path, d.line);
                std::process::abort();
            }
        }
        Ok(p)
    })
}

// ---- on-disk cache of load-time HIR (cg24 part 2) ---------------------------
//
// With lazy defs a required file needs at load only its top-level / class
// body HIR and the stub table. That program is cached per file in
// `$XDG_CACHE_HOME|~/.cache/jdruby-hir/<fnv(path)>.hir`: header (this
// binary's identity, the frozen-string-literal default, path, source size,
// mtime, FNV hash) + `jdruby_ir::ser::encode`. A warm load neither parses nor
// lowers the file (its syntax was checked when the entry was written); stubs
// still lower their slice on the first call. Size + mtime equal: hit; same
// size, other mtime: hit when the hash matches. Writes go to a temp file then
// rename; total size is capped (`JDRUBY_HIR_CACHE_MB`, default 256: the oldest
// entries are pruned). `JDRUBY_HIR_CACHE=0` disables; any I/O error (read-only
// or missing directory) just means no cache.

fn hir_cache_dir() -> Option<&'static PathBuf> {
    static D: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    D.get_or_init(|| {
        if std::env::var("JDRUBY_HIR_CACHE").as_deref() == Ok("0") {
            return None;
        }
        let base = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
            .filter(|p| p.is_absolute())?;
        let d = base.join("jdruby-hir");
        std::fs::create_dir_all(&d).ok()?;
        Some(d)
    })
    .as_ref()
}

/// Cache counters: hits, misses, writes (`JDRUBY_MEM_STATS`).
static HIR_CACHE_STATS: [std::sync::atomic::AtomicUsize; 3] = [const { std::sync::atomic::AtomicUsize::new(0) }; 3];

fn hir_cache_key(abs: &str, size: u64) -> Vec<u8> {
    use std::io::Write;
    let mut h = Vec::new();
    let fsl = jdruby_lower::FROZEN_STRING_LITERAL.load(std::sync::atomic::Ordering::Relaxed);
    let _ = write!(h, "jdhir {} {} {} {fsl} {}\n{abs}\n", jdruby_ir::ser::VERSION, exe_id_cached(), size, jdruby_lower::lazy_min() + (jdruby_lower::fwd_direct() as usize) * 1_000_000_007 + (jdruby_lower::kwflat_on() as usize) * 2_000_000_011 + (jdruby_lower::kwflat_yield_on() as usize) * 3_000_000_019 + (jdruby_lower::kwflat_new_on() as usize) * 5_000_000_029 + jdruby_lower::al3_lower_bits() * 7_000_000_001);
    h
}

fn exe_id_cached() -> &'static str {
    static E: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    E.get_or_init(exe_id)
}

/// cg28: the cached lazy program of installed file `path` (the LazySrc::Disk rule:
/// absolute, under a gems / stdlib directory, not embedded) when its entry was
/// written for exactly this size and mtime, with them; None = read the source and
/// go through lower_required_cached. `JDRUBY_REQUIRE_NOSRC=0`: always read.
fn hir_cache_nosrc(path: &str) -> Option<(Program, u64, i64)> {
    use std::os::unix::fs::MetadataExt;
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let on = *ON.get_or_init(|| {
        std::env::var("JDRUBY_REQUIRE_NOSRC").as_deref() != Ok("0") && !matches!(std::env::var("JDRUBY_LAZY_SRC").as_deref(), Ok("mem"))
    });
    let installed = path.contains("/gems/") || path.contains("/stdlib") || path.contains("/lib/ruby/");
    if !on || !installed || !Path::new(path).is_absolute() || jdruby_runtime::vfs::get(path).is_some() {
        return None;
    }
    let dir = hir_cache_dir()?;
    let m = std::fs::metadata(path).ok()?;
    let (size, mtime) = (m.len(), m.mtime() * 1_000_000_000 + m.mtime_nsec());
    let key = hir_cache_key(path, size);
    let file = dir.join(format!("{:016x}.hir", src_hash(&key)));
    let d = std::fs::read(&file).ok()?;
    if d.len() <= key.len() + 24 || !d.starts_with(&key) {
        return None;
    }
    let k = key.len();
    let em = i64::from_le_bytes(d[k..k + 8].try_into().ok()?);
    let (body, tail) = d[k + 16..].split_at(d.len() - k - 24);
    if em != mtime || u64::from_le_bytes(tail.try_into().ok()?) != src_hash(body) {
        return None;
    }
    let p = jdruby_ir::ser::decode(body)?;
    if p.file != path {
        return None;
    }
    HIR_CACHE_STATS[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Some((p, size, mtime))
}

/// The lazy program of required file `path` (source `src`), from the cache
/// or lowered (and then written to the cache).
fn lower_required_cached(src: &[u8], path: &str) -> Result<Program, String> {
    use std::os::unix::fs::MetadataExt;
    let Some(dir) = hir_cache_dir().filter(|_| jdruby_runtime::vfs::get(path).is_none()) else {
        return lower_required_opts(src, path, true);
    };
    let abs = if Path::new(path).is_absolute() { PathBuf::from(path) } else { std::env::current_dir().map(|d| d.join(path)).unwrap_or_else(|_| PathBuf::from(path)) };
    let abs_s = abs.to_string_lossy().into_owned();
    let (size, mtime) = match std::fs::metadata(&abs) {
        Ok(m) => (m.len(), m.mtime() * 1_000_000_000 + m.mtime_nsec()),
        Err(_) => return lower_required_opts(src, path, true),
    };
    if size != src.len() as u64 {
        return lower_required_opts(src, path, true);
    }
    let key = hir_cache_key(&abs_s, size);
    // cg25: named by the whole key (binary identity included), not the path
    // alone: several jdruby binaries sharing ~/.cache (other builds on the
    // same machine) overwrote each other's entries for the same files, so a
    // "warm" boot after another binary ran was cold again
    let file = dir.join(format!("{:016x}.hir", src_hash(&key)));
    if let Ok(d) = std::fs::read(&file) {
        // key, then mtime (8) + hash (8), then the program
        // crash1: the program is followed by its hash (a truncated or corrupt
        // entry is a miss: decode checks ids, not register numbers or values)
        if d.len() > key.len() + 24 && d.starts_with(&key) {
            let k = key.len();
            let em = i64::from_le_bytes(d[k..k + 8].try_into().unwrap());
            let eh = u64::from_le_bytes(d[k + 8..k + 16].try_into().unwrap());
            let (body, tail) = d[k + 16..].split_at(d.len() - k - 24);
            let sealed = u64::from_le_bytes(tail.try_into().unwrap()) == src_hash(body);
            if sealed && (em == mtime || src_hash(src) == eh) {
                if let Some(mut p) = jdruby_ir::ser::decode(body) {
                    if p.file == path {
                        HIR_CACHE_STATS[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        p.file = path.to_string();
                        return Ok(p);
                    }
                }
            }
        }
    }
    HIR_CACHE_STATS[1].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let p = lower_required_opts(src, path, true)?;
    let mut out = key;
    out.extend_from_slice(&mtime.to_le_bytes());
    out.extend_from_slice(&src_hash(src).to_le_bytes());
    let body = jdruby_ir::ser::encode(&p);
    out.extend_from_slice(&body);
    out.extend_from_slice(&src_hash(&body).to_le_bytes());
    let tmp = dir.join(format!(".{:016x}.{}.tmp", src_hash(abs_s.as_bytes()), std::process::id()));
    if std::fs::write(&tmp, &out).is_ok() {
        if std::fs::rename(&tmp, &file).is_ok() {
            HIR_CACHE_STATS[2].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            hir_cache_prune(dir, out.len() as u64);
        } else {
            let _ = std::fs::remove_file(&tmp);
        }
    }
    Ok(p)
}

/// Keeps the cache under its cap: checked once per process after the first
/// write and then every 64 MB written; drops the oldest entries down to 3/4.
fn hir_cache_prune(dir: &Path, wrote: u64) {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    static SINCE: AtomicU64 = AtomicU64::new(u64::MAX);
    let cap = std::env::var("JDRUBY_HIR_CACHE_MB").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(256) << 20;
    let s = SINCE.load(Relaxed);
    if s != u64::MAX && s.saturating_add(wrote) < 64 << 20 {
        SINCE.store(s + wrote, Relaxed);
        return;
    }
    SINCE.store(0, Relaxed);
    // cg27: the directory scan costs ~80 ms with a full cache and ran in every
    // process that wrote one entry (a script requiring one new file took 85
    // ms instead of 5): scan at most every 10 minutes per cache directory
    // (stamp file mtime) unless this process already wrote 64 MB.
    // `JDRUBY_HIR_PRUNE_ALWAYS=1`: scan on every first write (old behaviour).
    let stamp = dir.join(".prune-stamp");
    if s == u64::MAX && std::env::var("JDRUBY_HIR_PRUNE_ALWAYS").as_deref() != Ok("1") {
        let fresh = std::fs::metadata(&stamp).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age < std::time::Duration::from_secs(600));
        if fresh {
            return;
        }
    }
    let _ = std::fs::write(&stamp, b"");
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut es: Vec<(std::time::SystemTime, u64, PathBuf)> = rd
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".hir") || e.file_name().to_string_lossy().ends_with(".defs"))
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
    let total: u64 = es.iter().map(|e| e.1).sum();
    if total <= cap {
        return;
    }
    es.sort();
    let mut t = total;
    for (_, n, p) in es {
        if t <= cap / 4 * 3 {
            break;
        }
        if std::fs::remove_file(&p).is_ok() {
            t -= n;
        }
    }
}

/// Source bytes kept for lazy defs (`JDRUBY_MEM_STATS`).
static LAZY_SRC_BYTES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn lower_required_opts(src: &[u8], file: &str, lazy: bool) -> Result<Program, String> {
    let lopts = jdruby_lower::LowerOptions { file: file.to_string(), lazy, ..Default::default() };
    match jdruby_lower::lower(src, &lopts) {
        Ok(mut p) => {
            if let Some(e) = p.entry {
                p.funcs[e.0 as usize].name = "<top (required)>".into();
            }
            Ok(p)
        }
        Err(d) => Err(d.iter().map(|d| d.to_string()).collect::<Vec<_>>().join("; ")),
    }
}

/// `jdruby build --release`: compiles every required file ahead of time
/// (module prefix `jdp<i>_`, in parallel: `JDRUBY_BUILD_JOBS`, default
/// min(cores, 8)), plus a table object whose constructor registers
/// (embedded path, source hash, init, entry) with `jdruby_aot_register`.
/// A file that does not compile stays embedded only (interpreted). Prints
/// the coverage. Returns the object files to link.
fn aot_compile_files(files: &[&(PathBuf, Vec<u8>)], opt: u32, tag: &str, name_of: &(dyn Fn(&Path) -> String + Sync)) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let cache = obj_cache_dir();
    let exe_id = exe_id();
    let key = |name: &str, src: &[u8]| src_hash(&[name.as_bytes(), b"|", src, format!("|{opt}|{exe_id}").as_bytes()].concat());
    let hits = AtomicUsize::new(0);
    use std::sync::atomic::{AtomicUsize, Ordering};
    let jobs = std::env::var("JDRUBY_BUILD_JOBS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(8))
        .max(1);
    let log = std::env::var_os("JDRUBY_BUILD_LOG").is_some();
    let next = AtomicUsize::new(0);
    let t0 = std::time::Instant::now();
    // per file: Ok((object, funcs)) or Err((reason, funcs))
    let results: Vec<std::sync::Mutex<Option<Result<(PathBuf, usize), (String, usize)>>>> =
        files.iter().map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|s| {
        for _ in 0..jobs.min(files.len().max(1)) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some((path, src)) = files.get(i).map(|x| (&x.0, &x.1)) else { break };
                let name = name_of(path);
                let k = key(&name, src);
                let co = cache.as_ref().map(|d| d.join(format!("{k:016x}.o")));
                if let Some(c) = co.as_ref().filter(|c| c.exists()) {
                    hits.fetch_add(1, Ordering::Relaxed);
                    let nf = std::fs::read(c.with_extension("n")).ok().and_then(|b| String::from_utf8(b).ok()?.trim().parse().ok()).unwrap_or(0);
                    *results[i].lock().unwrap() = Some(Ok((c.clone(), nf)));
                    continue;
                }
                let r = match lower_required(src, &name) {
                    Err(e) => Err((format!("syntax: {e}"), 0)),
                    Ok(mut p) => {
                        jdruby_opt::optimize(&mut p, opt);
                        let nf = p.funcs.len();
                        let tmpo = std::env::temp_dir().join(format!("jdruby-{tag}-{i}.o"));
                        let eo = EmitOpts { prefix: format!("jdp{k:016x}_"), ..Default::default() };
                        match jdruby_codegen::write_object(&p, &eo, opt, &tmpo) {
                            // into the cache: written to a private name, then renamed
                            Ok(()) => match co.as_ref().filter(|c| std::fs::copy(&tmpo, c.with_extension(format!("o.{}", std::process::id()))).is_ok() && std::fs::rename(c.with_extension(format!("o.{}", std::process::id())), c).is_ok()) {
                                Some(c) => {
                                    let _ = std::fs::write(c.with_extension("n"), nf.to_string());
                                    let _ = std::fs::remove_file(&tmpo);
                                    Ok((c.clone(), nf))
                                }
                                None => Ok((tmpo, nf)),
                            },
                            Err(e) => Err((e, nf)),
                        }
                    }
                };
                *results[i].lock().unwrap() = Some(r);
            });
        }
    });
    let mut objs = vec![];
    let mut temps = vec![];
    let mut c = String::from(
        "typedef struct { const char *path; unsigned long len; unsigned long long hash; void *init; void *entry; } E;\n",
    );
    let mut rows = vec![];
    let (mut nfun, mut cfun) = (0usize, 0usize);
    for (i, r) in results.into_iter().enumerate() {
        let (path, src) = (&files[i].0, &files[i].1);
        match r.into_inner().unwrap() {
            Some(Ok((o, nf))) => {
                nfun += nf;
                cfun += nf;
                if !cache.as_ref().is_some_and(|d| o.starts_with(d)) {
                    temps.push(o.clone());
                }
                objs.push(o);
                let name = name_of(path);
                let k = key(&name, src);
                let lit: String = name.bytes().map(|b| format!("\\{b:03o}")).collect();
                c.push_str(&format!("extern void *jdp{k:016x}_init(void); extern long jdp{k:016x}_main(void);\n"));
                rows.push(format!("{{\"{lit}\", {}, 0x{:016x}ULL, (void*)jdp{k:016x}_init, (void*)jdp{k:016x}_main}}", name.len(), src_hash(src)));
                if log {
                    eprintln!("jdruby build: compiled {} ({nf} functions)", path.display());
                }
            }
            Some(Err((e, nf))) => {
                nfun += nf;
                eprintln!("jdruby build: {} not compiled ahead of time ({e}); it runs interpreted", path.display());
            }
            None => {}
        }
    }
    eprintln!(
        "jdruby build: {} of {} required files compiled ahead of time ({cfun} of {nfun} functions, {:.1} s, {jobs} jobs, {} cached)",
        objs.len(),
        files.len(),
        t0.elapsed().as_secs_f64(),
        hits.load(Ordering::Relaxed)
    );
    if rows.is_empty() {
        return (objs, temps);
    }
    c.push_str(&format!(
        "static const E t[] = {{\n{}\n}};\nextern void jdruby_aot_register(const E *, unsigned long, const char *);\n__attribute__((constructor)) static void jdruby_aot_reg(void) {{ jdruby_aot_register(t, {}, \"{}\"); }}\n",
        rows.join(",\n"),
        rows.len(),
        exe_id
    ));
    let cf = std::env::temp_dir().join(format!("jdruby-{tag}-table.c"));
    let co = std::env::temp_dir().join(format!("jdruby-{tag}-table.o"));
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let ok = std::fs::write(&cf, c).is_ok() && Command::new(&cc).args(["-c", "-fPIC", "-O1", "-o"]).arg(&co).arg(&cf).status().is_ok_and(|s| s.success());
    let _ = std::fs::remove_file(&cf);
    if !ok {
        eprintln!("jdruby build: cannot compile the table of compiled files with {cc}");
        exit(1)
    }
    objs.push(co.clone());
    temps.push(co);
    (objs, temps)
}

/// Cache of compiled objects (`$XDG_CACHE_HOME|~/.cache/jdruby-build`), keyed by
/// path + source + level + this jdruby binary (`JDRUBY_BUILD_CACHE=0`: off).
fn obj_cache_dir() -> Option<PathBuf> {
    if std::env::var("JDRUBY_BUILD_CACHE").as_deref() == Ok("0") {
        return None;
    }
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .filter(|p| p.is_absolute())?;
    let d = base.join("jdruby-build");
    std::fs::create_dir_all(&d).ok()?;
    Some(d)
}

/// Identity of this jdruby binary (size + mtime): objects compiled by
/// another build of the compiler are not reused.
fn exe_id() -> String {
    use std::os::unix::fs::MetadataExt;
    std::env::current_exe().and_then(std::fs::metadata).map(|m| format!("{}-{}", m.len(), m.mtime())).unwrap_or_default()
}

/// Default location of the precompiled library: next to the jdruby binary.
fn precomp_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("JDRUBY_PRECOMP") {
        return (p != "0").then(|| PathBuf::from(p));
    }
    Some(std::env::current_exe().ok()?.parent()?.join("jdruby-precomp.so"))
}

/// `jdruby build-lib [-o FILE] [-O0..3]`: the precompiled library (chat
/// 24237): every .rb file of jdruby's lib/ and of the stdlib on the default
/// `$LOAD_PATH` compiled once (object cache shared with `jdruby build
/// --release`) into one shared object whose constructor registers the table
/// (real path, source hash, init, entry). `jdruby` dlopens it at start-up
/// (`load_precomp`); `require` of a listed file whose source hash matches
/// runs the compiled code instead of lowering + interpreting the file.
fn build_lib(args: &[String]) -> ! {
    let mut out = precomp_path().unwrap_or_else(|| PathBuf::from("jdruby-precomp.so"));
    let mut opt = 2;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" => out = PathBuf::from(it.next().unwrap_or_else(|| build_usage(1))),
            s if s.starts_with("-O") && s.len() == 3 => opt = s[2..].parse().unwrap_or(2),
            s => {
                eprintln!("jdruby build-lib: unknown option {s} (usage: jdruby build-lib [-o FILE] [-O0..3])");
                exit(1)
            }
        }
    }
    let mut files: Vec<(PathBuf, Vec<u8>)> = vec![];
    let mut seen = std::collections::HashSet::new();
    for d in jdruby_core::misc::default_load_path() {
        let mut st = vec![PathBuf::from(&d)];
        while let Some(d) = st.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    st.push(p);
                } else if p.extension().is_some_and(|x| x == "rb") {
                    if let (Ok(c), Ok(b)) = (std::fs::canonicalize(&p), std::fs::read(&p)) {
                        if seen.insert(c.clone()) {
                            files.push((c, b));
                        }
                    }
                }
            }
        }
    }
    files.sort();
    let refs: Vec<&(PathBuf, Vec<u8>)> = files.iter().collect();
    let tag = format!("lib-{}", std::process::id());
    let (objs, temps) = aot_compile_files(&refs, opt, &tag, &|p| p.to_string_lossy().into_owned());
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let tmp_out = out.with_extension(format!("so.{}", std::process::id()));
    let ok = Command::new(&cc).arg("-shared").arg("-o").arg(&tmp_out).args(&objs).status().is_ok_and(|s| s.success())
        && std::fs::rename(&tmp_out, &out).is_ok();
    for f in &temps {
        let _ = std::fs::remove_file(f);
    }
    if !ok {
        eprintln!("jdruby build-lib: linking {} with {cc} failed", out.display());
        exit(1)
    }
    eprintln!("jdruby build-lib: wrote {} ({} KB)", out.display(), std::fs::metadata(&out).map(|m| m.len() / 1024).unwrap_or(0));
    exit(0)
}

/// Loads the precompiled library (`build_lib`) when it exists.
fn load_precomp() {
    extern "C" {
        fn dlopen(f: *const std::ffi::c_char, mode: i32) -> *mut u8;
        fn dlerror() -> *const std::ffi::c_char;
    }
    let Some(p) = precomp_path().filter(|p| p.exists()) else { return };
    let _ = PRECOMP_EXPECT.set(exe_id());
    let Ok(c) = std::ffi::CString::new(p.to_string_lossy().as_bytes()) else { return };
    // RTLD_NOW: a library from another jdruby build fails here, not later
    let h = unsafe { dlopen(c.as_ptr(), 2) };
    if h.is_null() && std::env::var_os("JDRUBY_PRECOMP_LOG").is_some() {
        eprintln!("jdruby: precompiled library {} not loaded: {:?}", p.display(), unsafe { std::ffi::CStr::from_ptr(dlerror()) });
    }
}

/// Ahead-of-time compiled required file (row of the table emitted by
/// `aot_compile_files`).
#[repr(C)]
pub struct AotFile {
    path: *const u8,
    len: usize,
    hash: u64,
    init: unsafe extern "C" fn() -> *const jdruby_abi::FuncMeta,
    entry: jdruby_abi::JdFn,
}

struct AotTable(&'static [AotFile]);
unsafe impl Sync for AotTable {}
unsafe impl Send for AotTable {}
static AOT_FILES: std::sync::OnceLock<AotTable> = std::sync::OnceLock::new();
/// Set while the precompiled library is loaded: the build id it must carry.
static PRECOMP_EXPECT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
/// Rows whose module init already ran (a second `load` interprets).
static AOT_USED: std::sync::Mutex<Vec<bool>> = std::sync::Mutex::new(Vec::new());

/// # Safety
/// Called once by the table object's constructor with a static table.
#[no_mangle]
pub unsafe extern "C" fn jdruby_aot_register(t: *const AotFile, n: usize, id: *const std::ffi::c_char) {
    // the precompiled library must come from this very jdruby build (same
    // runtime layout); an AOT executable links its table statically
    if let Some(want) = PRECOMP_EXPECT.get() {
        let got = std::ffi::CStr::from_ptr(id).to_string_lossy();
        if *want != got {
            if std::env::var_os("JDRUBY_PRECOMP_LOG").is_some() {
                eprintln!("jdruby: precompiled library ignored: built by jdruby {got}, this is {want} (run jdruby build-lib)");
            }
            return;
        }
    }
    let _ = AOT_FILES.set(AotTable(std::slice::from_raw_parts(t, n)));
}

/// The compiled entry of required file `path` (contents `src`), at most once
/// per row; None: not compiled, stale, already run, or tracing/coverage on.
fn aot_file(path: &str, src: &[u8]) -> Option<(unsafe extern "C" fn() -> *const jdruby_abi::FuncMeta, jdruby_abi::JdFn)> {
    let t = AOT_FILES.get()?.0;
    let i = t.iter().position(|f| unsafe { std::slice::from_raw_parts(f.path, f.len) } == path.as_bytes())?;
    if t[i].hash != src_hash(src) || std::env::var_os("JDRUBY_AOT_NOLIB").is_some() {
        return None;
    }
    let mut used = AOT_USED.lock().unwrap();
    if used.len() < t.len() {
        used.resize(t.len(), false);
    }
    if std::mem::replace(&mut used[i], true) {
        return None;
    }
    if std::env::var_os("JDRUBY_PRECOMP_LOG").is_some() {
        eprintln!("jdruby: precompiled {path}");
    }
    Some((t[i].init, t[i].entry))
}

/// Real path of embedded C extension `path` (contents `d`): dlopen needs a
/// file, so it is written once to `$XDG_CACHE_HOME|~/.cache|$TMPDIR/
/// jdruby-ext/<content hash>/<file name>` (written to a temporary name and
/// renamed: concurrent processes see a complete file or none).
fn extract_ext(path: &str, d: &[u8]) -> std::io::Result<String> {
    // FNV-1a 64 of the contents
    let h = d.iter().fold(0xcbf29ce484222325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .filter(|p| p.is_absolute())
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("jdruby-ext").join(format!("{h:016x}"));
    let name = Path::new(path).file_name().unwrap_or_default();
    let f = dir.join(name);
    if std::fs::metadata(&f).map(|m| m.len() == d.len() as u64).unwrap_or(false) {
        return Ok(f.to_string_lossy().into_owned());
    }
    std::fs::create_dir_all(&dir)?;
    let tmp = dir.join(format!(".{}.{}", name.to_string_lossy(), std::process::id()));
    std::fs::write(&tmp, d)?;
    std::fs::rename(&tmp, &f)?;
    Ok(f.to_string_lossy().into_owned())
}

fn append_archive(exe: &Path, members: &[(String, Vec<u8>)]) -> std::io::Result<()> {
    use std::io::Write;
    let blob = jdruby_runtime::vfs::pack(members);
    let mut f = std::fs::OpenOptions::new().append(true).open(exe)?;
    let mut off = f.metadata()?.len();
    // page-align the archive: it is mapped at start-up
    let pad = (4096 - off % 4096) % 4096;
    f.write_all(&vec![0u8; pad as usize])?;
    off += pad;
    f.write_all(&blob)?;
    f.write_all(&off.to_le_bytes())?;
    f.write_all(&(blob.len() as u64).to_le_bytes())?;
    f.write_all(jdruby_runtime::vfs::MAGIC)?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(exe, std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}

/// Start-up of an AOT executable (`jdruby_aot_start`): the embedded files,
/// then the same boot as `jdruby` in the tiered mode with the main program
/// already compiled. Without JDRUBY_AOT_JIT=1 nothing is promoted to LLVM
/// (libLLVM is not needed and never loaded): loaded files and evals run in
/// the interpreter and the baseline tier.
pub fn aot_main(program: String, args: Vec<String>, init: unsafe extern "C" fn() -> *const jdruby_abi::FuncMeta, entry: jdruby_abi::JdFn) -> i32 {
    tune_malloc();
    let mut program = program;
    if jdruby_runtime::vfs::install_from_exe() {
        if let Some(m) = jdruby_runtime::vfs::get(&format!("{}{AOT_MAIN}", jdruby_runtime::vfs::PREFIX)) {
            program = String::from_utf8_lossy(m).into_owned();
        }
        if let Some(lp) = jdruby_runtime::vfs::get(&format!("{}{AOT_LOAD_PATH}", jdruby_runtime::vfs::PREFIX)) {
            jdruby_runtime::vfs::set_load_path(String::from_utf8_lossy(lp).lines().filter(|l| !l.is_empty()).map(String::from).collect());
        }
    }
    let jit = std::env::var("JDRUBY_AOT_JIT").as_deref() == Ok("1");
    TIER.store(1, std::sync::atomic::Ordering::Relaxed);
    jdruby_interp::set_tier(if std::env::var("JDRUBY_TIER").as_deref() == Ok("0") { 0 } else { 1 });
    let _ = jdruby_opt::envdemote::REDEFINED.set(jdruby_runtime::assume::core_iter_redefined);
    let o = Opts { args: args.clone(), opt: 2, tier: 1, gems: Some(false), ..Default::default() };
    jdruby_runtime::register_source_path(&program);
    crate::boot(&program, args);
    jdruby_runtime::set_loader(loader);
    jdruby_runtime::vm().hooks.eval = Some(eval_hook);
    if jit {
        jdruby_codegen::set_lazy_hook(|tok, metas| with_jit(|j| j.compile_lazy(tok, metas)).unwrap_or_else(|| Err("no JIT".into())));
        interp_hooks();
    } else {
        // tracing still swaps compiled entries back to the interpreter
        let _ = jdruby_runtime::entry::TRACE_HOOK.set(jdruby_interp::trace_changed);
    }
    jdruby_capi::init();
    startup(&o);
    let meta = unsafe { init() };
    let code = jdruby_runtime::run_main(entry, meta);
    leave(code)
}

/// A library loaded via -r may have started coverage between the initial
/// compilation and execution of the main script. Reuse exactly the same
/// bytes, even if the library changed the working directory or the file.
fn run_covered_main(src: &[u8], file: &str) {
    let Some(mut modes) = jdruby_interp::coverage::modes(file, false) else { return };
    if matches!(file, "-e" | "-") {
        modes.lines = false;
        modes.branches = false;
    }
    let opts = jdruby_lower::LowerOptions { file: file.into(), is_main: true, ..Default::default() };
    let Ok((program, plan)) = jdruby_lower::lower_covered(src, &opts, modes) else { return };
    let m = jdruby_interp::load(program);
    jdruby_interp::coverage::register(m, plan, src, 1, false);
    let (entry, meta) = jdruby_interp::main_entry(m);
    leave(jdruby_runtime::run_main(entry, meta))
}

/// Tiers 0/1: boot, interpret the main program; LLVM is initialised only
/// when something gets hot.
fn boot_interpreted(file: &str, o: &Opts) {
    crate::boot(file, o.args.clone());
    jdruby_runtime::set_loader(loader);
    jdruby_runtime::vm().hooks.eval = Some(eval_hook);
    jdruby_codegen::set_lazy_hook(|tok, metas| with_jit(|j| j.compile_lazy(tok, metas)).unwrap_or_else(|| Err("no JIT".into())));
    interp_hooks();
    jdruby_capi::init();
    startup(o);
}

fn run_interpreted(p: Program, file: &str, o: &Opts, src: &[u8]) -> ! {
    boot_interpreted(file, o);
    run_covered_main(src, file);
    if lazy_def_main() && file != "-e" && file != "-" && !tracing() && !jdruby_runtime::entry::COVERAGE_ON.load(std::sync::atomic::Ordering::Relaxed) {
        if let Some(src) = main_source(file, o) {
            let lopts = jdruby_lower::LowerOptions { file: file.to_string(), is_main: true, lazy: true, ..Default::default() };
            if let Ok(q) = jdruby_lower::lower(&src, &lopts) {
                drop(p);
                let src: std::sync::Arc<[u8]> = src.into();
                let m = jdruby_interp::load(q);
                jdruby_interp::set_lazy_def(m, lazy_hook_for(file, std::sync::Arc::new(LazySrc::Mem(src)), None));
                let (entry, meta) = jdruby_interp::main_entry(m);
                let code = jdruby_runtime::run_main(entry, meta);
                leave(code)
            }
        }
    }
    let m = jdruby_interp::load(p);
    if let Some(src) = main_source(file, o) {
        jdruby_interp::set_relower(m, relower_for(file, &src, true));
        jdruby_interp::release_lazy(m);
    }
    let (entry, meta) = jdruby_interp::main_entry(m);
    let code = jdruby_runtime::run_main(entry, meta);
    leave(code)
}

/// `jdruby_interp::Relower` of a loaded file (cg19): reads `path` again
/// (embedded or on disk) and lowers it as the first load did when its
/// source hash is unchanged. `-e` code is kept (it has no file).
fn relower_for(path: &str, src: &[u8], is_main: bool) -> jdruby_interp::Relower {
    let (path, h) = (path.to_string(), src_hash(src));
    let inline = (path == "-e" || path.starts_with("<internal:")).then(|| src.to_vec());
    // a relative path is read again from the directory of the first load
    // (the program may chdir before a lazily lowered method is called)
    let disk = if std::path::Path::new(&path).is_relative() && jdruby_runtime::vfs::get(&path).is_none() {
        std::env::current_dir().map(|d| d.join(&path)).unwrap_or_else(|_| PathBuf::from(&path))
    } else {
        PathBuf::from(&path)
    };
    Box::new(move |part: Option<jdruby_interp::Partial>| {
        let s = match &inline {
            Some(s) => s.clone(),
            None => jdruby_runtime::vfs::get(&path).map(|d| d.to_vec()).or_else(|| std::fs::read(&disk).ok())?,
        };
        if src_hash(&s) != h {
            return None;
        }
        if is_main {
            let lopts = jdruby_lower::LowerOptions { file: path.clone(), is_main: true, partial: part, ..Default::default() };
            jdruby_lower::lower(&s, &lopts).ok()
        } else {
            let lopts = jdruby_lower::LowerOptions { file: path.clone(), partial: part, ..Default::default() };
            let mut p = jdruby_lower::lower(&s, &lopts).ok()?;
            if let Some(e) = p.entry {
                p.funcs[e.0 as usize].name = "<top (required)>".into();
            }
            Some(p)
        }
    })
}

/// Source of the main script for `relower_for` (None: read from stdin).
fn main_source(file: &str, o: &Opts) -> Option<Vec<u8>> {
    match file {
        "-e" => Some(wrap_main(o, o.inline.join(&b'\n'))),
        "-" => None,
        f => std::fs::read(f).ok().map(|s| wrap_main(o, s)),
    }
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
    if jdruby_runtime::class::dstats_on() {
        eprint!("{}", jdruby_runtime::class::dispatch_stats_report());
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
    // Keep the embedded methods' own source locations, and let backtraces
    // identify this source unit as builtins at the Ruby caller's site.
    let opts = jdruby_lower::LowerOptions { file: "<internal:jdruby/kernel>".into(), ..Default::default() };
    let kernel = jdruby_interp::load(jdruby_lower::lower(include_bytes!("kernel.rb"), &opts).expect("invalid embedded kernel.rb"));
    jdruby_runtime::register_kernel_source(unsafe { (*kernel.entry_meta()).file });
    let (result, _) = unsafe { jdruby_interp::run_entry(kernel, main_thread().head_ptr(), vm().main_obj, vm().top_cref) };
    if chk(result).is_err() {
        exit(handle_toplevel(main_thread()));
    }
    def_private(vm().c.kernel, "__jd_parse_errors", 3, |th, _, a, _| {
        let src = expect_str(th, a[0])?;
        let file = expect_string(th, a[1])?;
        let line = expect_int(th, a[2])? as i32;
        let errors = jdruby_lower::parse_errors(&rstr(src).s, &file, line);
        let _scope = root_scope();
        let rows = root(ary_new(Vec::with_capacity(errors.len())));
        for (line, column, message) in errors {
            let text = root(str_from(message));
            ary_push(rows, ary_new(vec![Value::fixnum(line as i64), Value::fixnum(column as i64), text]));
        }
        Ok(rows)
    });
    def_private(vm().c.kernel, "__jd_syntax_nodes", 3, |th, _, a, _| {
        let src = expect_str(th, a[0])?;
        let file = expect_string(th, a[1])?;
        let line = expect_int(th, a[2])? as i32;
        let nodes = jdruby_lower::syntax_nodes(&rstr(src).s, &file, line);
        let _scope = root_scope();
        let rows = root(ary_new(Vec::with_capacity(nodes.len())));
        for (kind, start, end, line, column, depth) in nodes {
            let number = |v| Value::fixnum(v as i64);
            ary_push(rows, ary_new(vec![intern(kind), number(start), number(end), Value::fixnum(line as i64), number(column), number(depth)]));
        }
        Ok(rows)
    });
    jdruby_interp::coverage::install();
    let _ = jdruby_runtime::COVERAGE_LOAD.set(covered_load);
    let _ = jdruby_runtime::COVERAGE_ANON_EVAL.set(|th, src, file, line, self_, binding| {
        eval_with_origin(th, src, file, line, self_, binding, true)
    });
    // Coverage.line_stub uses the same points without running the file.
    let _ = jdruby_runtime::EXEC_LINES_HOOK.set(|src, path| {
        let lopts = jdruby_lower::LowerOptions { file: path.to_string(), ..Default::default() };
        let modes = jdruby_ir::coverage::Modes { lines: true, ..Default::default() };
        jdruby_lower::lower_covered(src, &lopts, modes)
            .map(|(_, plan)| plan.lines())
            .map_err(|errors| errors.iter().map(|d| d.to_string()).collect::<Vec<_>>().join("\n"))
    });
    use jdruby_runtime::*;
    let lp = gvar_raw("$LOAD_PATH");
    if is_array(lp) {
        // CRuby ruby_incpush_expand: one -I value is a ':'-separated path list
        // (rspec-support's shell_out passes "-I#{$LOAD_PATH.join(':')}")
        let parts: Vec<String> = o.includes.iter().flat_map(|i| i.split(':').filter(|s| !s.is_empty()).map(String::from).collect::<Vec<_>>()).collect();
        for i in parts.iter().rev() {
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
    // compat9: CRuby always defines Gem; lazy RubyGems keeps it an autoload until first use
    if o.gems != Some(false) && const_get_own(vm().c.object, intern("Gem")).is_none() && resolve_feature("rubygems").is_some() {
        let _ = call(th, vm().c.object, intern("autoload"), &[intern("Gem"), str_from("rubygems")]);
    }
    if let Some(l) = o.warn {
        let v = match l {
            0 => Value::NIL,
            1 => Value::from_bool(false),
            _ => Value::from_bool(true),
        };
        let _ = gvar_set(th, intern("$VERBOSE"), v);
    }
    for (name, enabled) in &o.warning_categories {
        let _ = call(th, vm().c.warning, intern("[]="), &[intern(name), Value::from_bool(*enabled)]);
    }
    if let Some(ext) = &o.inplace {
        if gvar_set(th, intern("$-i"), str_from(ext)).is_err() {
            exit(handle_toplevel(th));
        }
    }
    for r in &o.requires {
        if require(th, r).is_err() {
            leave(finish_main(th, true));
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
    {
        let l = |i: usize| HIR_CACHE_STATS[i].load(std::sync::atomic::Ordering::Relaxed);
        eprintln!(
            "JDMEM hir_cache hits={} misses={} writes={} lazydef_eager={} lazydef_src={:.1} lazydef_src_reads={} def_cache hits={} misses={} appends={} eval_cache hits={} misses={} appends={}",
            l(0),
            l(1),
            l(2),
            jdruby_lower::LAZY_EAGER.load(std::sync::atomic::Ordering::Relaxed),
            LAZY_SRC_BYTES.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1048576.0,
            LAZY_SRC_READS.load(std::sync::atomic::Ordering::Relaxed),
            DEF_CACHE_STATS[0].load(std::sync::atomic::Ordering::Relaxed),
            DEF_CACHE_STATS[1].load(std::sync::atomic::Ordering::Relaxed),
            DEF_CACHE_STATS[2].load(std::sync::atomic::Ordering::Relaxed),
            EVAL_CACHE_STATS[0].load(std::sync::atomic::Ordering::Relaxed),
            EVAL_CACHE_STATS[1].load(std::sync::atomic::Ordering::Relaxed),
            EVAL_CACHE_STATS[2].load(std::sync::atomic::Ordering::Relaxed)
        );
    }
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
    if std::env::var_os("JDRUBY_MI_STATS").is_some() {
        mi_size_class_stats();
    }
}

/// cg31 `JDRUBY_MI_STATS=1` (with JDRUBY_MEM_STATS): mimalloc v3's main
/// heap (shared by all threads) per block size: pages, blocks in use, bytes used vs
/// committed vs reserved, so fragmentation / retained free pages show.
fn mi_size_class_stats() {
    #[repr(C)]
    struct Area {
        blocks: *mut u8,
        reserved: usize,
        committed: usize,
        used: usize,
        block_size: usize,
        full_block_size: usize,
    }
    extern "C" {
        fn mi_heap_main() -> *mut u8;
        fn mi_heap_visit_blocks(
            heap: *const u8,
            visit_all: bool,
            f: extern "C" fn(*const u8, *const Area, *mut u8, usize, *mut u8) -> bool,
            arg: *mut u8,
        ) -> bool;
        fn mi_collect(force: bool);
    }
    // block_size -> (pages, used blocks, used bytes, committed, reserved)
    type M = std::collections::BTreeMap<usize, [usize; 5]>;
    extern "C" fn visit(_h: *const u8, a: *const Area, b: *mut u8, _s: usize, arg: *mut u8) -> bool {
        if b.is_null() && !a.is_null() {
            let a = unsafe { &*a };
            let m = unsafe { &mut *(arg as *mut M) };
            let e = m.entry(a.block_size).or_default();
            e[0] += 1;
            e[1] += a.used;
            e[2] += a.used * a.block_size;
            e[3] += a.committed;
            e[4] += a.reserved;
        }
        true
    }
    let run = |tag: &str| {
        let mut m: M = Default::default();
        unsafe { mi_heap_visit_blocks(mi_heap_main(), false, visit, &mut m as *mut M as *mut u8) };
        let mb = |x: usize| x as f64 / 1048576.0;
        let (mut tu, mut tc, mut tr) = (0, 0, 0);
        for (bs, e) in &m {
            tu += e[2];
            tc += e[3];
            tr += e[4];
            if e[3] >= 64 * 1024 || e[2] >= 64 * 1024 {
                eprintln!(
                    "JDMI {tag} bs={bs} pages={} blocks={} used={:.2} committed={:.2} reserved={:.2}",
                    e[0],
                    e[1],
                    mb(e[2]),
                    mb(e[3]),
                    mb(e[4])
                );
            }
        }
        eprintln!("JDMI {tag} total used={:.1} committed={:.1} reserved={:.1} classes={}", mb(tu), mb(tc), mb(tr), m.len());
    };
    run("before_collect");
    unsafe { mi_collect(true) };
    run("after_collect");
    // mimalloc's own counters (process-wide, all threads)
    extern "C" {
        fn mi_stats_print_out(out: extern "C" fn(*const std::ffi::c_char, *mut u8), arg: *mut u8);
    }
    extern "C" fn out(msg: *const std::ffi::c_char, _arg: *mut u8) {
        let s = unsafe { std::ffi::CStr::from_ptr(msg) }.to_string_lossy();
        for l in s.lines() {
            if !l.trim().is_empty() {
                eprintln!("JDMI stats {l}");
            }
        }
    }
    unsafe { mi_stats_print_out(out, std::ptr::null_mut()) };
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

pub fn main() {
    jdruby_codegen::compile_server_dispatch();
    std::hint::black_box(crate::premain::keep());
    tune_malloc();
    // args_os: a non-UTF-8 argv element made std::env::args() panic (cg26)
    let argv: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    if argv.first().is_some_and(|a| a == "build-lib") {
        build_lib(&argv[1..]);
    }
    let o = parse();
    if !o.build && o.tier != 0 && !o.dump_ir && !o.dump_llvm {
        load_precomp();
    }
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
                    eprintln!("jdruby build: no script given");
                    build_usage(1)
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
    let src = wrap_main(&o, src);
    // an AOT executable sees its main script at its embedded path
    let file = if o.build { embed_name(Path::new(&file)) } else { file };
    if !o.build {
        jdruby_runtime::register_source_path(&file);
    }
    let mut p = lower(&src, &file, &o, false);
    // cg25: a main script that enables tracing itself runs interpreted in
    // tier 1: compiled code fires no :line/:call events and cannot leave a
    // running activation when a TracePoint is enabled (no deopt on enable yet)
    let traces = tier() == 1 && !o.build && [&b"TracePoint"[..], b"set_trace_func"].iter().any(|w| src.windows(w.len()).any(|x| x == *w));
    let interp_main = interp_main() || traces || (tier() == 1 && !o.dump_ir && !o.dump_llvm && !o.build && main_auto() && loop_free_main(&p));
    let auto = tier() == 1 && !o.dump_ir && !o.dump_llvm && !o.build && main_auto() && !interp_main;
    let orig = if auto { Some(p.clone()) } else { None };
    // Calls observed by a TracePoint need the original prologue, source
    // positions and registers, before inlining and scalar replacement.
    let trace_hir = if interp_main || o.dump_ir || o.dump_llvm || o.build { vec![] } else { jdruby_ir::ser::encode(&p) };
    if !interp_main || o.dump_ir {
        // mem1: the main module will likely be compiled: start the compile
        // server (process start + LLVM load) while the optimiser runs
        if !o.dump_ir && !o.dump_llvm && !o.build {
            jdruby_codegen::jit_server_prestart(o.opt);
        }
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
            run_interpreted(orig, &file, &o, &src);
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
            run_interpreted(orig, &file, &o, &src);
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
        build(&p, o.script.as_deref().unwrap_or(&file), &o);
        return;
    }
    if interp_main {
        run_interpreted(p, &file, &o, &src);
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
    crate::boot(&file, o.args.clone());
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
    run_covered_main(&src, &file);
    let c = match prepared {
        Ok(p) => p.finish(),
        // mem1: no compile server (never LLVM in-process): interpret
        Err(e) if e.starts_with("compile server unavailable") => {
            if std::env::var_os("JDRUBY_JIT_SERVER_LOG").is_some() {
                eprintln!("jdruby: {e}: interpreting the main program");
            }
            let m = jdruby_interp::load(lower(&src, &file, &o, false));
            if let Some(s) = main_source(&file, &o) {
                jdruby_interp::set_relower(m, relower_for(&file, &s, true));
                jdruby_interp::release_lazy(m);
            }
            let (entry, meta) = jdruby_interp::main_entry(m);
            leave(jdruby_runtime::run_main(entry, meta))
        }
        Err(e) => {
            eprintln!("jdruby: {e}");
            exit(1)
        }
    };
    unsafe { jdruby_interp::register_eager(c.meta, trace_hir) };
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
