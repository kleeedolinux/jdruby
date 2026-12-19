//! LLVM back end: JIT and ahead-of-time.
//!
//! `emit` turns a JDRuby `Program` into textual LLVM IR; this module parses
//! it with LLVM, runs the new-pass-manager pipeline and either JIT-compiles it
//! (MCJIT, runtime symbols registered by address) or writes an object file.

pub mod emit;
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
pub mod llvm_dl;
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
pub mod oop_link;
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
pub mod oop_server;

/// Whether libLLVM is mapped in this process (always true where it is
/// linked normally).
pub fn llvm_loaded() -> bool {
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    return llvm_dl::loaded();
    #[allow(unreachable_code)]
    true
}

/// Compiler idle: give libLLVM's code pages back (see `llvm_dl::trim`).
pub fn llvm_trim() {
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    llvm_dl::trim();
}

/// Whether JITs should compile in the out-of-process compile server
/// (`oop_server`; `JDRUBY_JIT_SERVER=0`: in-process).
pub fn jit_server_enabled() -> bool {
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    return oop_server::enabled();
    #[allow(unreachable_code)]
    false
}

/// Starts the compile server in the background (no-op when it is off), so
/// the first compile does not wait for its start and LLVM load.
pub fn jit_server_prestart(opt: u32) {
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    oop_server::prestart(std::env::var("JDRUBY_CGLEVEL").ok().and_then(|v| v.parse().ok()).unwrap_or(opt));
}

/// Call first in `main`: when this process is the compile server
/// (`--compile-server` with `oop_server::ENV` set), serves and exits.
pub fn compile_server_dispatch() {
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    if std::env::var_os(oop_server::ENV).is_some() && std::env::args_os().nth(1).is_some_and(|a| a == "--compile-server") {
        oop_server::server_main();
    }
}

pub use emit::{emit_module, EmitOpts};

use inkwell::context::Context;
use inkwell::execution_engine::ExecutionEngine;
use inkwell::memory_buffer::MemoryBuffer;
use inkwell::module::Module;
use inkwell::passes::PassBuilderOptions;
use inkwell::targets::{CodeModel, FileType, InitializationConfig, RelocMode, Target, TargetMachine};
use inkwell::OptimizationLevel;
use jdruby_abi::{FuncMeta, JdFn, ThreadHead, Value, RT_FNS};
use jdruby_ir::Program;
use std::path::Path;

// no-verify-fixpoint: one instcombine round is all we want here; the
// verifier aborted the process on fe_conditionals.rb (tier 1, low thresholds)
const LIGHT_PIPE: &str = "always-inline,function(sroa,early-cse,instcombine<no-verify-fixpoint>,simplifycfg),globaldce";

/// A sub-module (`EmitOpts::only`, no OSR entry) whose functions have no
/// control-flow cycle gets the light pass pipeline (`JDRUBY_LIGHT=0`: off).
fn light_ok(p: &Program, opts: &EmitOpts) -> bool {
    let Some((root, _)) = &opts.only else { return false };
    if opts.osr.is_some() || std::env::var("JDRUBY_LIGHT").as_deref() == Ok("0") {
        return false;
    }
    let under = |mut f: usize| loop {
        if f == *root {
            return true;
        }
        match p.funcs[f].parent {
            Some(q) => f = q.0 as usize,
            None => return false,
        }
    };
    (0..p.funcs.len()).filter(|&f| under(f)).all(|f| acyclic(&p.funcs[f]))
}

/// No cycle in the block graph (iterative DFS, three colours).
fn acyclic(f: &jdruby_ir::Function) -> bool {
    let n = f.blocks.len();
    let succ = |b: usize| {
        let mut v = vec![];
        let mut t = f.blocks[b].term.clone();
        t.map(&mut |r| r, &mut |x| {
            v.push(x.0 as usize);
            x
        });
        v.extend(f.blocks[b].handler.map(|h| h.0 as usize));
        v
    };
    let mut col = vec![0u8; n];
    for s in 0..n {
        if col[s] != 0 {
            continue;
        }
        let mut st: Vec<(usize, Vec<usize>)> = vec![(s, succ(s))];
        col[s] = 1;
        while let Some((b, rest)) = st.last_mut() {
            match rest.pop() {
                Some(x) if x < n => match col[x] {
                    0 => {
                        col[x] = 1;
                        let sx = succ(x);
                        st.push((x, sx));
                    }
                    1 => return false,
                    _ => {}
                },
                Some(_) => {}
                None => {
                    col[*b] = 2;
                    st.pop();
                }
            }
        }
    }
    true
}

/// Module text including metadata nodes.
pub fn llvm_text(p: &Program, opts: &EmitOpts) -> String {
    let mut s = emit_module(p, opts);
    s.push_str(emit::METADATA);
    s
}

fn level(o: u32) -> OptimizationLevel {
    match o {
        0 => OptimizationLevel::None,
        1 => OptimizationLevel::Less,
        2 => OptimizationLevel::Default,
        _ => OptimizationLevel::Aggressive,
    }
}

/// `JDRUBY_LLVM_OPTS="-a -b"`: LLVM command-line options (experiments).
fn llvm_cl_opts() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Ok(s) = std::env::var("JDRUBY_LLVM_OPTS") {
            let words: Vec<std::ffi::CString> = std::iter::once("jdruby")
                .chain(s.split_whitespace())
                .map(|w| std::ffi::CString::new(w).unwrap())
                .collect();
            let ptrs: Vec<*const std::ffi::c_char> = words.iter().map(|w| w.as_ptr()).collect();
            unsafe {
                inkwell::llvm_sys::support::LLVMParseCommandLineOptions(
                    ptrs.len() as i32,
                    ptrs.as_ptr(),
                    c"jdruby".as_ptr(),
                )
            };
        }
    });
}

fn machine(o: u32, reloc: RelocMode) -> Result<TargetMachine, String> {
    machine_cm(o, reloc, CodeModel::Default)
}

/// `machine` with a code model (the compile server: `Large` + static, the
/// code MCJIT generates: absolute 64-bit addresses, no GOT or PLT stubs).
fn machine_cm(o: u32, reloc: RelocMode, cm: CodeModel) -> Result<TargetMachine, String> {
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    llvm_dl::jd_llvm_load();
    Target::initialize_native(&InitializationConfig::default())?;
    llvm_cl_opts();
    let triple = TargetMachine::get_default_triple();
    let t = Target::from_triple(&triple).map_err(|e| e.to_string())?;
    let cpu = TargetMachine::get_host_cpu_name().to_string();
    let feat = TargetMachine::get_host_cpu_features().to_string();
    t.create_target_machine(&triple, &cpu, &feat, level(o), reloc, cm)
        .ok_or_else(|| "cannot create target machine".to_string())
}

fn parse_opt<'c>(ctx: &'c Context, text: &str, tm: &TargetMachine, o: u32, light: bool) -> Result<Module<'c>, String> {
    let tq = std::time::Instant::now();
    let buf = MemoryBuffer::create_from_memory_range_copy(text.as_bytes(), "jdruby");
    let m = ctx.create_module_from_ir(buf).map_err(|e| format!("LLVM parse: {e}"))?;
    m.set_triple(&tm.get_triple());
    m.set_data_layout(&tm.get_target_data().get_data_layout());
    m.verify().map_err(|e| format!("LLVM verify: {e}"))?;
    let pipeline = if o == 0 {
        "function(mem2reg)".to_string()
    } else if let Ok(p) = std::env::var("JDRUBY_PIPE") {
        p
    } else if light {
        // Loop-free code (a promoted method without loops and its blocks):
        // no loop passes to pay for. Measured on fib: passes 8.7 -> 4.0 ms,
        // same or better code (fib(32) 31.1 -> 29.5 ms in one run).
        LIGHT_PIPE.to_string()
    } else if o == 2 {
        // Measured (bench/, same run vs YJIT): the O1 pass pipeline produces
        // the same hot-loop code for our IR (the typed versions already did
        // the work O2's extra passes would) at ~60% of the O2 compile time.
        "default<O1>".to_string()
    } else {
        format!("default<O{}>", o.min(3))
    };
    let tp = std::time::Instant::now();
    m.run_passes(&pipeline, tm, PassBuilderOptions::create()).map_err(|e| e.to_string())?;
    if std::env::var_os("JDRUBY_CGTIME2").is_some() {
        eprintln!("jdruby parse+verify {:.1} ms, passes {:.1} ms", (tp - tq).as_secs_f64() * 1e3, tp.elapsed().as_secs_f64() * 1e3);
    }
    Ok(m)
}

/// Optimised LLVM IR text (for `--dump-llvm`).
pub fn optimized_text(p: &Program, opts: &EmitOpts, o: u32) -> Result<String, String> {
    let ctx = Context::create();
    let tm = machine(o, RelocMode::Default)?;
    let m = parse_opt(&ctx, &llvm_text(p, opts), &tm, o, false)?;
    Ok(m.print_to_string().to_string())
}

/// Ahead-of-time: writes an object file (position independent).
pub fn write_object(p: &Program, opts: &EmitOpts, o: u32, path: &Path) -> Result<(), String> {
    let ctx = Context::create();
    let tm = machine(o, RelocMode::PIC)?;
    let m = parse_opt(&ctx, &llvm_text(p, opts), &tm, o, false)?;
    tm.write_to_file(&m, FileType::Object, path).map_err(|e| e.to_string())
}

/// A compiled, initialised module.
pub struct Compiled {
    pub entry: JdFn,
    pub meta: *const FuncMeta,
    /// Env of the last run of an Eval-kind entry (see `ModuleNames::eval_env`).
    pub eval_env: *mut u64,
}

pub type Resolver = dyn Fn(&str) -> Option<usize>;

/// In-process JIT: one MCJIT engine, many modules (one per `Program`).
pub struct Jit {
    /// In-process LLVM (created on first local compile in remote mode).
    ctx: Option<&'static Context>,
    ee: Option<ExecutionEngine<'static>>,
    tm: Option<TargetMachine>,
    /// Compile in the compile server (`oop_server`) and link here; cleared
    /// when the server is unreachable (then everything compiles locally).
    remote: bool,
    /// `remote`: symbols of the module linked last.
    last_syms: std::collections::HashMap<String, usize>,
    n: u32,
    opt: u32,
    resolve: Box<Resolver>,
    /// Print optimised LLVM IR of each module to stderr.
    pub dump_llvm: bool,
    /// The driver registers pre-optimisation HIR for each owned unit,
    /// including its lazy subtrees, before running the generated code.
    pub trace_eager: bool,
    /// Record `(address, name)` of every compiled function (profiler).
    pub record_syms: bool,
    pub syms: Vec<(usize, String)>,
    /// Programs with lazily compiled methods, by module number.
    programs: Vec<Option<(Program, u32)>>,
    /// One MCJIT engine per module (the previous ones are kept alive): code
    /// of earlier modules may run on other threads while this one compiles
    /// (tier promotion on the interpreter's compiler thread), and MCJIT
    /// finalisation of a shared engine touches every module's memory.
    pub fresh_ee: bool,
    /// `fresh_ee`: the module of the last compile, until `drop_ir`.
    last_mod: Option<&'static Module<'static>>,
}

impl Jit {
    pub fn new(opt: u32, resolve: Box<Resolver>) -> Result<Jit, String> {
        let mut j = Self::blank(opt, resolve);
        j.local()?;
        Ok(j)
    }

    /// A JIT that compiles in the out-of-process compile server and never
    /// loads libLLVM here unless the server is unreachable (`oop_server`).
    /// Elsewhere than x86-64 Linux: the same as `new`.
    pub fn new_remote(opt: u32, resolve: Box<Resolver>) -> Result<Jit, String> {
        #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
        {
            let mut j = Self::blank(opt, resolve);
            j.remote = true;
            Ok(j)
        }
        #[cfg(not(all(target_arch = "x86_64", target_os = "linux")))]
        Self::new(opt, resolve)
    }

    fn blank(opt: u32, resolve: Box<Resolver>) -> Jit {
        Jit {
            ctx: None,
            ee: None,
            tm: None,
            remote: false,
            last_syms: Default::default(),
            n: 0,
            opt,
            resolve,
            dump_llvm: false,
            trace_eager: false,
            record_syms: false,
            syms: vec![],
            programs: vec![],
            fresh_ee: false,
            last_mod: None,
        }
    }

    /// Creates the in-process LLVM context and target machine.
    fn local(&mut self) -> Result<(), String> {
        if self.tm.is_none() {
            self.tm = Some(machine(self.opt, RelocMode::Default)?);
        }
        if self.ctx.is_none() {
            self.ctx = Some(Box::leak(Box::new(Context::create())));
        }
        Ok(())
    }

    /// Address of `name` in the module compiled last.
    fn addr(&self, name: &str) -> Result<usize, String> {
        if let Some(&a) = self.last_syms.get(name) {
            return Ok(a);
        }
        match &self.ee {
            Some(ee) if self.last_syms.is_empty() => ee.get_function_address(name).map_err(|e| e.to_string()),
            _ => Err(format!("no symbol {name}")),
        }
    }

    pub fn opt(&self) -> u32 {
        self.opt
    }

    /// Compiles `p`, runs its symbol init and returns the entry point. The
    /// runtime must already be initialised (`jd_rt_intern` is called).
    pub fn compile(&mut self, p: &Program) -> Result<Compiled, String> {
        self.compile_at(p, self.opt)
    }

    /// Like `compile`, with an explicit LLVM pass level for this module
    /// (internal preludes are compiled at 0: run once, compile time dominates).
    pub fn compile_at(&mut self, p: &Program, opt: u32) -> Result<Compiled, String> {
        Ok(self.prepare_at(p, opt)?.finish())
    }

    /// Emits, optimises and generates machine code for `p` without running
    /// anything (no runtime needed).
    pub fn prepare_at(&mut self, p: &Program, opt: u32) -> Result<Prepared, String> {
        let opts = EmitOpts { prefix: format!("jd{}_", self.n), ..Default::default() };
        self.n += 1;
        self.prepare_opts(p, opt, &opts)
    }

    /// Like `prepare_at`; big programs get lazily compiled methods
    /// (`emit::lazy_roots`), so the JIT keeps the program.
    pub fn prepare_owned(&mut self, p: Program, opt: u32) -> Result<Prepared, String> {
        let n = self.n;
        let lazy = (!emit::lazy_roots(&p).is_empty()).then_some(n);
        let opts = EmitOpts { prefix: format!("jd{n}_"), lazy, trace_eager: self.trace_eager, ..Default::default() };
        self.n += 1;
        let r = self.prepare_opts(&p, opt, &opts);
        if lazy.is_none() {
            return r;
        }
        while self.programs.len() <= n as usize {
            self.programs.push(None);
        }
        self.programs[n as usize] = Some((p, opt));
        r
    }

    pub fn compile_owned(&mut self, p: Program, opt: u32) -> Result<Compiled, String> {
        Ok(self.prepare_owned(p, opt)?.finish())
    }

    /// Compiles the lazily deferred method `token & 0xffff_ffff` of module
    /// `token >> 32` (and its blocks) in a module of its own; returns its
    /// code address. `metas` = the parent's metas of the subtree, ascending.
    pub fn compile_lazy(&mut self, token: u64, metas: *const u64) -> Result<usize, String> {
        let (n, fi) = ((token >> 32) as usize, (token & 0xffff_ffff) as usize);
        let (p, opt) = match self.programs.get_mut(n).and_then(|x| x.take()) {
            Some(x) => x,
            None => return Err(format!("lazy: unknown module {n}")),
        };
        let sub = emit::subtree(&p, fi);
        let addrs: Vec<(usize, u64)> =
            sub.iter().enumerate().map(|(i, &k)| (k, unsafe { *metas.add(i) })).collect();
        let opts = EmitOpts { prefix: format!("jd{}_", self.n), only: Some((fi, addrs)), trace_eager: self.trace_eager, ..Default::default() };
        self.n += 1;
        let pr = self.prepare_opts(&p, opt, &opts);
        self.programs[n] = Some((p, opt));
        let pr = pr?;
        let f = self.addr(&format!("{}f{fi}", opts.prefix))?;
        let _ = pr.finish();
        Ok(f)
    }

    /// Tier promotion (ADR-0002): compiles function `fi` of `p` and its
    /// blocks in a module of its own, using the existing metas `addrs`
    /// (`(func index, meta address)`, normally every function of `p`, so
    /// inlining guards can name any callee). Returns the code address.
    pub fn compile_sub(&mut self, p: &Program, fi: usize, addrs: &[(usize, u64)], opt: u32) -> Result<usize, String> {
        let (pr, f, _) = self.prepare_sub(p, fi, None, addrs, opt, &[])?;
        let _ = pr.finish();
        Ok(f)
    }

    /// `compile_sub` without running the module init (no runtime needed:
    /// can run on a compiler thread; `Prepared::finish` must run on a Ruby
    /// thread before the code is called). With `osr` = a block index, also
    /// the loop-entry variant (`EmitOpts::osr`). Returns the function and
    /// loop-entry (0 without `osr`) addresses. `osr` = (block, registers in
    /// the interpreter's array).
    pub fn prepare_sub(
        &mut self,
        p: &Program,
        fi: usize,
        osr: Option<(usize, u32)>,
        addrs: &[(usize, u64)],
        opt: u32,
        ban: &[(u32, u32, u32)],
    ) -> Result<(Prepared, usize, usize), String> {
        let opts = EmitOpts {
            prefix: format!("jd{}_", self.n),
            only: Some((fi, addrs.to_vec())),
            osr: osr.map(|x| x.0),
            osr_nregs: osr.map_or(0, |x| x.1),
            // (fi, MAX, MAX) in `ban`: an assumption of an earlier compile of
            // fi broke; compile it as guarded code (jdruby-interp jd_deopt)
            deopt: deopt_enabled() && !ban.contains(&(fi as u32, u32::MAX, u32::MAX)),
            ban: ban.to_vec(),
            ..Default::default()
        };
        self.n += 1;
        let pr = self.prepare_opts(p, opt, &opts)?;
        let f = self.addr(&format!("{}f{fi}", opts.prefix))?;
        let o = match osr {
            Some(_) => self.addr(&format!("{}osr{fi}", opts.prefix))?,
            None => 0,
        };
        self.drop_ir();
        Ok((pr, f, o))
    }

    /// `fresh_ee`: frees the IR of the module just compiled (its engine has
    /// generated and finalised all code, and nothing looks symbols up in it
    /// again); the machine code stays with the engine.
    fn drop_ir(&mut self) {
        let Some(m) = self.last_mod.take() else { return };
        if std::env::var_os("JDRUBY_KEEP_IR").is_some() {
            return;
        }
        if let Some(ee) = &self.ee {
            if ee.remove_module(m).is_ok() {
                // the module was leaked from a Box in `prepare_opts`
                drop(unsafe { Box::from_raw(m as *const Module<'static> as *mut Module<'static>) });
            }
        }
    }

    fn prepare_opts(&mut self, p: &Program, opt: u32, opts: &EmitOpts) -> Result<Prepared, String> {
        let opts = opts.clone();
        let t0 = std::time::Instant::now();
        let text = llvm_text(p, &opts);
        let t1 = std::time::Instant::now();
        // JDRUBY_RAW_IR=dir: every module's unoptimised text, for the IR diet
        if let Some(d) = std::env::var_os("JDRUBY_RAW_IR") {
            let _ = std::fs::write(Path::new(&d).join(format!("{}{}.ll", std::process::id(), opts.prefix)), &text);
        }
        let light = opt == 2 && light_ok(p, &opts);
        #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
        if self.remote {
            match self.prepare_remote(p, &text, opt, light, &opts, t0, t1) {
                Ok(r) => return r,
                Err(e) if oop_server::local_fallback() => {
                    if std::env::var_os("JDRUBY_JIT_SERVER_LOG").is_some() {
                        eprintln!("jdruby: {e}; compiling in-process from now on");
                    }
                    self.remote = false;
                }
                // never load LLVM here in production: the caller keeps the
                // code in the interpreter / baseline tier
                Err(e) => return Err(e),
            }
        }
        self.last_syms.clear();
        self.local()?;
        // in-process MCJIT: parent metas as absolute addresses again (the
        // external-symbol form is for the server + its code cache)
        let text = emit::abs_metas(text, &opts);
        let m = parse_opt(self.ctx.unwrap(), &text,self.tm.as_ref().unwrap(), opt, light)?;
        let t2 = std::time::Instant::now();
        if self.dump_llvm {
            eprintln!("{}", m.print_to_string().to_string());
        }
        let m: &'static Module<'static> = Box::leak(Box::new(m));
        if self.fresh_ee {
            // the old engine must live on (disposing it frees its code), but
            // its module's IR was dropped right after codegen (`drop_ir`)
            if let Some(old) = self.ee.take() {
                Box::leak(Box::new(old));
            }
            self.last_mod = Some(m);
        }
        let ee = match &self.ee {
            Some(ee) => {
                ee.add_module(m).map_err(|_| "add_module failed".to_string())?;
                ee
            }
            None => {
                let cgl = std::env::var("JDRUBY_CGLEVEL").ok().and_then(|v| v.parse().ok()).unwrap_or(self.opt);
                let te = std::time::Instant::now();
                let ee = m.create_jit_execution_engine(level(cgl)).map_err(|e| e.to_string())?;
                if std::env::var_os("JDRUBY_CGTIME2").is_some() {
                    eprintln!("jdruby create EE {:.1} ms", te.elapsed().as_secs_f64() * 1e3);
                }
                self.ee = Some(ee);
                self.ee.as_ref().unwrap()
            }
        };
        let mut missing = vec![];
        for f in jdruby_abi::rtfns::all_fns() {
            if let Some(fv) = m.get_function(f.name) {
                match (self.resolve)(f.name) {
                    Some(a) => ee.add_global_mapping(&fv, a),
                    None if {
                        use inkwell::values::BasicValue;
                        fv.as_global_value().as_pointer_value().get_first_use().is_some()
                    } =>
                    {
                        missing.push(f.name)
                    }
                    None => {}
                }
            }
        }
        if let Some(fv) = m.get_function("jd_cg_lazy") {
            ee.add_global_mapping(&fv, jd_cg_lazy as *const () as usize);
        }
        if let Some(fv) = m.get_function("jd_cg_count") {
            ee.add_global_mapping(&fv, jd_cg_count as *const () as usize);
        }
        if let Some(&(d, t, g)) = DEOPT_FNS.get() {
            if let Some(fv) = m.get_function("jd_guard_fail") {
                ee.add_global_mapping(&fv, g);
            }
            if let Some(fv) = m.get_function("jd_deopt") {
                ee.add_global_mapping(&fv, d);
            }
            if let Some(fv) = m.get_function("jd_deopt_tick") {
                ee.add_global_mapping(&fv, t);
            }
        }
        if !missing.is_empty() {
            return Err(format!("runtime does not provide: {}", missing.join(", ")));
        }
        if self.record_syms {
            for f in m.get_functions() {
                if f.count_basic_blocks() > 0 {
                    let n = f.get_name().to_string_lossy().into_owned();
                    if let Ok(a) = ee.get_function_address(&n) {
                        self.syms.push((a, n));
                    }
                }
            }
        }
        // JDRUBY_JIT_DUMP_MEM=dir (experiments): 4 KB of machine code at each
        // function of the module, read through /proc/self/mem
        if let Some(d) = std::env::var_os("JDRUBY_JIT_DUMP_MEM") {
            use std::os::unix::fs::FileExt;
            if let Ok(mem) = std::fs::File::open("/proc/self/mem") {
                for f in m.get_functions() {
                    if f.count_basic_blocks() > 0 {
                        let n = f.get_name().to_string_lossy().into_owned();
                        if let Ok(a) = ee.get_function_address(&n) {
                            let mut b = vec![0u8; 4096];
                            if let Ok(k) = mem.read_at(&mut b, a as u64) {
                                let _ = std::fs::write(Path::new(&d).join(format!("{n}.bin")), &b[..k]);
                            }
                        }
                    }
                }
            }
        }
        let names = emit::names(&opts);
        let tg = std::time::Instant::now();
        let init = ee.get_function_address(&names.init).map_err(|e| e.to_string())?;
        let entry = if opts.only.is_some() { 0 } else { ee.get_function_address(&names.entry).map_err(|e| e.to_string())? };
        if std::env::var_os("JDRUBY_CGTIME2").is_some() {
            eprintln!("jdruby machine code {:.1} ms", tg.elapsed().as_secs_f64() * 1e3);
        }
        if std::env::var_os("JDRUBY_CGTIME").is_some() {
            let t3 = std::time::Instant::now();
            eprintln!(
                "jdruby compile {}: emit {:.1} ms, llvm opt {:.1} ms, codegen {:.1} ms, {} bytes IR",
                p.file,
                (t1 - t0).as_secs_f64() * 1e3,
                (t2 - t1).as_secs_f64() * 1e3,
                (t3 - t2).as_secs_f64() * 1e3,
                text.len()
            );
        }
        let eval_env = ee.get_function_address(&names.eval_env).unwrap_or(0);
        Ok(Prepared { init, entry, eval_env })
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
impl Jit {
    /// The compile server's half of `prepare_opts`: `Err` = server
    /// unreachable (caller compiles locally), `Ok(r)` = the compile's result.
    #[allow(clippy::too_many_arguments)]
    fn prepare_remote(
        &mut self,
        p: &Program,
        text: &str,
        opt: u32,
        light: bool,
        opts: &EmitOpts,
        t0: std::time::Instant,
        t1: std::time::Instant,
    ) -> Result<Result<Prepared, String>, String> {
        let cgl = std::env::var("JDRUBY_CGLEVEL").ok().and_then(|v| v.parse().ok()).unwrap_or(self.opt);
        let obj = match oop_server::compile(text, cgl, opt, light, self.dump_llvm)? {
            oop_server::Reply::Object(o) => o,
            oop_server::Reply::Error(e) => return Ok(Err(e)),
        };
        let t2 = std::time::Instant::now();
        let deopt = DEOPT_FNS.get().copied();
        let resolve = |n: &str| -> Option<usize> {
            if let Some(a) = emit::ext_meta_addr(opts, n) {
                return Some(a);
            }
            match n {
                "jd_cg_lazy" => return Some(jd_cg_lazy as *const () as usize),
                "jd_cg_count" => return Some(jd_cg_count as *const () as usize),
                "jd_deopt" => return deopt.map(|d| d.0),
                "jd_deopt_tick" => return deopt.map(|d| d.1),
                "jd_guard_fail" => return deopt.map(|d| d.2),
                _ => {}
            }
            // as the in-process path: the resolver for the runtime's ABI
            // functions, the process symbol table (MCJIT's default) else
            if jdruby_abi::rtfns::all_fns().into_iter().any(|f| f.name == n) {
                return (self.resolve)(n);
            }
            oop_link::process_sym(n).or_else(|| (self.resolve)(n))
        };
        let l = match oop_link::link(&obj, &resolve) {
            Ok(l) => l,
            Err(e) if e.starts_with("runtime does not provide") => return Ok(Err(e)),
            Err(e) => return Err(e),
        };
        if self.record_syms {
            self.syms.extend(l.funcs.iter().cloned());
        }
        if oop_link::perf_map_on() {
            // `<prefix>f<index><suffix>` -> Ruby name (file)
            let pre = &opts.prefix;
            let pm: Vec<(usize, u64, String)> = l
                .funcs
                .iter()
                .zip(&l.fsizes)
                .map(|((a, n), &sz)| {
                    let rb = n.strip_prefix(pre.as_str()).and_then(|r| r.strip_prefix('f')).and_then(|r| {
                        let d: String = r.chars().take_while(|c| c.is_ascii_digit()).collect();
                        let f = p.funcs.get(d.parse::<usize>().ok()?)?;
                        Some(format!("{} [{}] ({})", f.name, n, p.file))
                    });
                    (*a, sz, rb.unwrap_or_else(|| n.clone()))
                })
                .collect();
            oop_link::perf_map_funcs(&pm);
        }
        // JDRUBY_JIT_DUMP_OBJ=dir: each object as dir/<mapping base>.o
        if let Some(d) = std::env::var_os("JDRUBY_JIT_DUMP_OBJ") {
            let _ = std::fs::write(Path::new(&d).join(format!("{:x}.o", l.base)), &obj);
        }
        if std::env::var_os("JDRUBY_CGTIME").is_some() {
            eprintln!(
                "jdruby compile {} (server): emit {:.1} ms, server {:.1} ms, link {:.1} ms, {} bytes IR, {} bytes object, {} bytes mapped",
                p.file,
                (t1 - t0).as_secs_f64() * 1e3,
                (t2 - t1).as_secs_f64() * 1e3,
                t2.elapsed().as_secs_f64() * 1e3,
                text.len(),
                obj.len(),
                l.bytes
            );
        }
        self.last_syms = l.syms;
        let names = emit::names(opts);
        let init = match self.last_syms.get(&names.init) {
            Some(&a) => a,
            None => return Ok(Err(format!("no symbol {}", names.init))),
        };
        let entry = if opts.only.is_some() {
            0
        } else {
            match self.last_syms.get(&names.entry) {
                Some(&a) => a,
                None => return Ok(Err(format!("no symbol {}", names.entry))),
            }
        };
        let eval_env = self.last_syms.get(&names.eval_env).copied().unwrap_or(0);
        Ok(Ok(Prepared { init, entry, eval_env }))
    }
}

/// Machine code of a module, not yet initialised (its symbol init has not
/// run, so it needs no runtime: `Jit::prepare_at` can run on another thread
/// while the runtime boots).
pub struct Prepared {
    init: usize,
    entry: usize,
    eval_env: usize,
}

impl Prepared {
    /// Runs the module's symbol init. The runtime must be initialised.
    pub fn finish(self) -> Compiled {
        unsafe { self.finish_eval(std::ptr::null()) }
    }

    /// Also link an eval root to the lexical scope used to compile it.
    ///
    /// # Safety
    /// `parent` must be null or valid metadata for the lifetime of this
    /// module. It must describe the environment passed to its entry.
    pub unsafe fn finish_eval(self, parent: *const FuncMeta) -> Compiled {
        unsafe {
            let init: unsafe extern "C" fn() -> *const FuncMeta = std::mem::transmute(self.init);
            let meta = init();
            let eval_env = if self.eval_env == 0 {
                std::ptr::null_mut()
            } else {
                std::mem::transmute::<usize, unsafe extern "C" fn(*const FuncMeta) -> *mut u64>(self.eval_env)(parent)
            };
            Compiled { entry: std::mem::transmute::<usize, JdFn>(self.entry), meta, eval_env }
        }
    }
}

/// `Jit` moved between threads as a whole (LLVM contexts may be used from
/// any one thread at a time; the CLI builds the JIT on a helper thread during
/// boot and hands it to the main thread).
pub struct SendJit(pub Jit);
unsafe impl Send for SendJit {}

/// Convenience for tests and simple drivers: call a compiled entry with
/// `self_` and no arguments.
pub unsafe fn call_entry(c: &Compiled, th: *mut ThreadHead, self_: Value) -> Value {
    (c.entry)(th, self_, 0, std::ptr::null(), Value::NIL, Value::NIL)
}

#[cfg(test)]
mod tests;

/// Compiles a lazily deferred method (see `emit::lazy_roots`); installed by
/// the driver with `set_lazy_hook` (it owns the `Jit`).
pub type LazyHook = fn(token: u64, metas: *const u64) -> Result<usize, String>;
static LAZY_HOOK: std::sync::OnceLock<LazyHook> = std::sync::OnceLock::new();
pub fn set_lazy_hook(h: LazyHook) {
    let _ = LAZY_HOOK.set(h);
}

/// Called by the stub of a lazily compiled method on its first call:
/// compiles it, stores the code address in the stub's slot and returns it.
extern "C" fn jd_cg_lazy(_th: *mut u8, slot: *mut usize, metas: *const u64, token: u64) -> usize {
    let r = match LAZY_HOOK.get() {
        Some(h) => h(token, metas),
        None => Err("no lazy hook".into()),
    };
    match r {
        Ok(f) => {
            unsafe { *slot = f };
            f
        }
        Err(e) => {
            eprintln!("jdruby: lazy compile failed: {e}");
            std::process::abort()
        }
    }
}

/// Addresses of the interpreter's deopt entry and forced-deopt tick
/// (`jdruby_interp::jd_deopt`, `jd_deopt_tick`; ADR-0003). Set by the driver;
/// code compiled with `EmitOpts::deopt` needs them.
static DEOPT_FNS: std::sync::OnceLock<(usize, usize, usize)> = std::sync::OnceLock::new();
pub fn set_deopt_fns(deopt: usize, tick: usize, guard_fail: usize) {
    let _ = DEOPT_FNS.set((deopt, tick, guard_fail));
}
/// Deopt-based speculation for tier-1 promoted code (ADR-0003):
/// `JDRUBY_DEOPT=1` (default off until it passes the forced-deopt suite).
pub fn deopt_enabled() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| DEOPT_FNS.get().is_some() && std::env::var("JDRUBY_DEOPT").as_deref() == Ok("1"))
}

/// Debug counter for side exits (`JDRUBY_SPECSTAT=1`): prints the first few
/// exits as (function, block, instruction).
extern "C" fn jd_cg_count(id: i64) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    if n < 20 || n.is_power_of_two() {
        eprintln!("spec exit #{n}: f{} bb{} inst {}", id >> 32, (id >> 16) & 0xffff, id & 0xffff);
    }
}
