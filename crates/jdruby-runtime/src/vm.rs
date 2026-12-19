//! VM and thread state, class bootstrap, globals and the embedding API.
use crate::fx::FxHashMap;
use crate::*;

/// Runtime thread. Starts with the ABI `ThreadHead` so compiled code can
/// address `frame`/`pending`/`interrupt` at fixed offsets.
#[repr(C)]
pub struct Thread {
    pub head: ThreadHead,
    /// The current call passes keyword arguments in its last (Hash) argument.
    /// Offset 24 ([`THREAD_KW_OFFSET`]): compiled direct calls store 0 here.
    pub kw: bool,
    /// Lowest native stack address we allow before SystemStackError.
    /// Offset 32 ([`THREAD_STACK_LIMIT_OFFSET`]), read by compiled prologues.
    pub stack_limit: usize,
    /// Offset 40 (`THREAD_TLAB_OFFSET`): JDGC TLAB of the OS thread running
    /// this Thread (`jdruby_gc::tlab_words`), for inline allocation.
    pub tlab: *mut u64,
    /// `$!`
    pub errinfo: Value,
    /// Active `catch` tags (innermost last).
    pub catch_tags: Vec<Value>,
    pub thread_obj: Value,
    /// Scratch roots for Values held only in Rust heap containers (see
    /// [`root_scope`]); stack-held Values are found by the conservative scan.
    pub roots: RootList,
    /// Native block procs of active `with_block` iterations (innermost last).
    pub iter_stack: Vec<Value>,
    /// Safety net for Rust builtins: while `rooting` is set (a builtin or
    /// native proc is running, and during boot) every allocation is pushed
    /// on `temps`, so Values a builtin keeps only in heap `Vec`s survive.
    /// Compiled code runs with `rooting == false` and pays nothing; `temps`
    /// is truncated when the outermost builtin returns to compiled code.
    /// Builtins that root precisely (`root_scope`) may still rely on this.
    pub rooting: bool,
    pub temps: RootList,
}

/// A push/truncate root list (`Thread::roots`, `Thread::temps`) that young
/// pauses need not rescan whole (`RootList::visit`):
/// * `old`: every entry below it pointed to an old object when a young pause
///   last looked (old objects die only in full cycles, which scan
///   everything). A builtin that pushes 400k Strings (`split`) would
///   otherwise rescan all of them in each young pause.
/// * `scan` (valid in young collection `epoch`): entries below it were
///   visited by this collection, so their objects are marked until it ends;
///   an incremental young collection visits a long list over several
///   pauses (`Visitor::root_quota`).
/// Both are only valid for entries that were not replaced since: `low` is
/// the smallest length since the last visit, maintained by `truncate` and
/// `clear` (the only operations that remove entries), so no caller has to
/// adjust anything. Read access derefs to the slice.
/// Old entries one bounded young pause may skip per list (~3.5 ns each).
const SKIP_QUOTA: usize = 32 << 10;

#[derive(Default)]
pub struct RootList {
    v: Vec<Value>,
    low: usize,
    old: usize,
    scan: usize,
    epoch: u64,
}
impl RootList {
    pub const fn new() -> RootList {
        RootList { v: Vec::new(), low: 0, old: 0, scan: 0, epoch: 0 }
    }
    #[inline]
    pub fn push(&mut self, x: Value) {
        self.v.push(x);
    }
    #[inline]
    pub fn truncate(&mut self, n: usize) {
        self.v.truncate(n);
        self.low = self.low.min(n);
        // A builtin that pushed 400k results (`split`) must not keep a
        // multi-MB list resident for the rest of the run.
        if self.v.capacity() > 1 << 16 && n < self.v.capacity() / 8 {
            self.v.shrink_to((n * 2).max(4096));
        }
    }
    pub fn clear(&mut self) {
        self.truncate(0);
    }
    /// Entries not replaced since the last visit.
    fn stable(&mut self) -> usize {
        let len = self.v.len();
        let low = self.low.min(len);
        self.low = len;
        low
    }
    /// GC root visit (`vm_roots`): from the old prefix (young pauses) or the
    /// part this collection already visited, at most `Visitor::root_quota`
    /// entries; the verifier visits everything.
    pub(crate) unsafe fn visit(&mut self, v: &mut jdruby_gc::Visitor) {
        let low = self.stable();
        self.old = self.old.min(low);
        self.scan = self.scan.min(low);
        let ep = v.epoch();
        if ep == 0 {
            // the verifier: everything
            for x in self.v.iter() {
                v.visit_value(*x);
            }
            return;
        }
        let len = self.v.len();
        let mut k = 0;
        if v.is_young() {
            // the skip is bounded too in a bounded pause: 400k old entries
            // (split's results, promoted at once) cost 1.4 ms of header
            // reads; the rest is visited (or skipped) by later pauses
            let lim = if v.root_quota_left() > usize::MAX / 2 { len } else { (self.old + SKIP_QUOTA).min(len) };
            k = self.old;
            while k < lim && v.is_old(self.v[k]) {
                k += 1;
            }
            self.old = k;
        }
        let s0 = if self.epoch == ep { self.scan } else { 0 };
        self.epoch = ep;
        let start = k.max(s0);
        let n = v.root_quota(len - start);
        for x in &self.v[start..start + n] {
            v.visit_value(*x);
        }
        self.scan = start + n;
    }
}
impl Extend<Value> for RootList {
    fn extend<I: IntoIterator<Item = Value>>(&mut self, it: I) {
        self.v.extend(it);
    }
}
impl std::ops::Deref for RootList {
    type Target = [Value];
    #[inline]
    fn deref(&self) -> &[Value] {
        &self.v
    }
}
pub const THREAD_KW_OFFSET: usize = 24;
pub const THREAD_STACK_LIMIT_OFFSET: usize = 32;
const _: () = assert!(std::mem::offset_of!(Thread, kw) == THREAD_KW_OFFSET);
const _: () = assert!(std::mem::offset_of!(Thread, tlab) == jdruby_abi::THREAD_TLAB_OFFSET);
const _: () = assert!(std::mem::offset_of!(Thread, stack_limit) == THREAD_STACK_LIMIT_OFFSET);

/// Scoped GC rooting for Values that live only in Rust heap memory (a `Vec`
/// being filled, a snapshot of pairs) while the builtin allocates or calls
/// Ruby code. Values in locals/arguments need nothing (the native stack is
/// scanned conservatively). Usage:
/// ```ignore
/// let _g = root_scope();
/// for x in .. { let s = str_from(..); root(s); out.push(s); }
/// // or root_all(&snapshot) for an existing slice
/// ```
/// Everything rooted since the scope opened is released when the guard drops.
pub struct RootScope {
    n: usize,
}
impl Drop for RootScope {
    #[inline]
    fn drop(&mut self) {
        let th = main_thread();
        th.roots.truncate(self.n);
    }
}
#[inline]
pub fn root_scope() -> RootScope {
    RootScope { n: main_thread().roots.len() }
}
/// Roots `v` until the innermost [`root_scope`] guard drops.
#[inline]
pub fn root(v: Value) -> Value {
    if v.is_heap() {
        main_thread().roots.push(v);
    }
    v
}
pub fn root_all(vs: &[Value]) {
    main_thread().roots.extend(vs.iter().copied().filter(|v| v.is_heap()));
}
/// Snapshot of the live heap for `ObjectSpace.each_object` (stop-the-world
/// walk, jdruby-gc `heap_objects`): every object for which `keep` is true,
/// rooted until the caller's innermost [`root_scope`] guard drops, so the
/// caller may then allocate and call Ruby code per object. Internal objects
/// (buffers, Envs, include classes) are never passed to `keep`. `keep` must
/// not allocate (it may read the class / kind / flags).
pub fn heap_objects(mut keep: impl FnMut(Value) -> bool) -> Vec<Value> {
    let v = jdruby_gc::heap_objects(&mut |p| {
        let k = unsafe { (*p).kind_bits() } as u8;
        public_heap_kind(k) && keep(Value(p as u64))
    });
    root_all(&v);
    v
}

#[inline]
fn public_heap_kind(k: u8) -> bool {
    k != Kind::Internal as u8 && k != Kind::Env as u8 && k != Kind::IClass as u8
}

/// The same visibility rules as `heap_objects`, applied once per kind.
pub fn heap_kind_counts() -> [i64; KIND_COUNT] {
    let raw = jdruby_gc::heap_kind_counts();
    std::array::from_fn(|k| if public_heap_kind(k as u8) { raw[k] as i64 } else { 0 })
}

pub fn root_pairs(vs: &[(Value, Value)]) {
    let r = &mut main_thread().roots;
    for &(a, b) in vs {
        r.push(a);
        r.push(b);
    }
}

impl Thread {
    #[inline(always)]
    pub fn from_head<'a>(th: *mut ThreadHead) -> &'a mut Thread {
        unsafe { &mut *(th as *mut Thread) }
    }
    #[inline(always)]
    pub fn head_ptr(&mut self) -> *mut ThreadHead {
        self as *mut Thread as *mut ThreadHead
    }
    #[inline(always)]
    pub fn frame(&self) -> *mut Frame {
        self.head.frame
    }
    #[inline(always)]
    pub fn pending(&self) -> Value {
        self.head.pending
    }
    /// Takes the keyword flag of the current call (consumed once).
    #[inline(always)]
    pub fn take_kw(&mut self) -> bool {
        std::mem::replace(&mut self.kw, false)
    }
}

pub type LoaderFn = fn(&mut Thread, &str) -> R;

pub struct Gvar {
    pub val: Value,
    pub get: Option<fn(&mut Thread) -> R>,
    pub set: Option<fn(&mut Thread, Value) -> R<()>>,
    pub alias: Option<u64>,
    pub readonly: bool,
}

macro_rules! classes {
    (modules { $($mf:ident = $mname:literal),* $(,)? }
     classes { $($cf:ident = $cname:literal < $sup:ident),* $(,)? }) => {
        #[derive(Default)]
        pub struct Classes {
            pub basic_object: Value, pub object: Value, pub module: Value, pub class: Value,
            $(pub $mf: Value,)*
            $(pub $cf: Value,)*
        }
        impl Classes {
            fn boot_rest(&mut self) {
                $(self.$mf = define_module($mname);)*
                $(self.$cf = define_class($cname, self.$sup);)*
            }
            pub fn all(&self) -> Vec<Value> {
                vec![self.basic_object, self.object, self.module, self.class, $(self.$mf,)* $(self.$cf,)*]
            }
        }
    };
}

classes! {
    modules {
        kernel = "Kernel", comparable = "Comparable", enumerable = "Enumerable", math = "Math",
        object_space = "ObjectSpace", gc = "GC", process = "Process", errno = "Errno", marshal = "Marshal",
        signal = "Signal", warning = "Warning",
    }
    classes {
        nil = "NilClass" < object, true_ = "TrueClass" < object, false_ = "FalseClass" < object,
        numeric = "Numeric" < object, integer = "Integer" < numeric, float = "Float" < numeric,
        rational = "Rational" < numeric, complex = "Complex" < numeric,
        string = "String" < object, symbol = "Symbol" < object, array = "Array" < object,
        hash = "Hash" < object, range = "Range" < object, proc_ = "Proc" < object,
        method = "Method" < object, unbound_method = "UnboundMethod" < object,
        struct_ = "Struct" < object, regexp = "Regexp" < object, match_data = "MatchData" < object,
        time = "Time" < object, io = "IO" < object, file = "File" < io, dir = "Dir" < object,
        enumerator = "Enumerator" < object, encoding = "Encoding" < object, binding = "Binding" < object,
        thread = "Thread" < object, random = "Random" < object, set = "Set" < object,
        exception = "Exception" < object,
        no_memory_error = "NoMemoryError" < exception, script_error = "ScriptError" < exception,
        load_error = "LoadError" < script_error, not_implemented_error = "NotImplementedError" < script_error,
        syntax_error = "SyntaxError" < script_error, security_error = "SecurityError" < exception,
        signal_exception = "SignalException" < exception, interrupt = "Interrupt" < signal_exception,
        system_exit = "SystemExit" < exception, system_stack_error = "SystemStackError" < exception,
        standard_error = "StandardError" < exception,
        argument_error = "ArgumentError" < standard_error, uncaught_throw_error = "UncaughtThrowError" < argument_error,
        encoding_error = "EncodingError" < standard_error, fiber_error = "FiberError" < standard_error,
        io_error = "IOError" < standard_error, eof_error = "EOFError" < io_error,
        index_error = "IndexError" < standard_error, key_error = "KeyError" < index_error,
        stop_iteration = "StopIteration" < index_error, closed_queue_error = "ClosedQueueError" < stop_iteration,
        local_jump_error = "LocalJumpError" < standard_error,
        name_error = "NameError" < standard_error, no_method_error = "NoMethodError" < name_error,
        range_error = "RangeError" < standard_error, float_domain_error = "FloatDomainError" < range_error,
        regexp_error = "RegexpError" < standard_error, runtime_error = "RuntimeError" < standard_error,
        frozen_error = "FrozenError" < runtime_error, system_call_error = "SystemCallError" < standard_error,
        thread_error = "ThreadError" < standard_error, type_error = "TypeError" < standard_error,
        zero_division_error = "ZeroDivisionError" < standard_error,
        no_matching_pattern_error = "NoMatchingPatternError" < standard_error,
        no_matching_pattern_key_error = "NoMatchingPatternKeyError" < no_matching_pattern_error,
    }
}

pub struct Vm {
    pub c: Classes,
    pub booted: bool,
    pub method_serial: u64,
    pub const_serial: u64,
    pub hier_serial: u64,
    pub redef: u32,
    pub globals: FxHashMap<u64, Gvar>,
    /// Interpolated /o sites, keyed by module identity and source offset.
    /// Keep active owners separate so thread exit only scans unfinished sites.
    pub(crate) regexp_once: FxHashMap<(usize, u64), Value>,
    pub(crate) regexp_owners: FxHashMap<(usize, u64), Value>,
    pub main_obj: Value,
    pub top_cref: Value,
    pub main_thread: *mut Thread,
    pub loader: Option<LoaderFn>,
    pub at_exit: Vec<Value>,
    pub shutdown_hooks: Vec<fn(&mut Thread)>,
    // Weak address -> id mapping. Addresses stay fixed while live, but can be
    // reused immediately after a sweep. Only young keys need a nursery check.
    object_ids: FxHashMap<u64, u64>,
    young_ids: Vec<u64>,
    next_object_id: u64,
    pub args: Vec<String>,
    /// Extra GC roots registered by runtime/core code.
    pub roots: Vec<Value>,
    /// TracePoint callbacks belong to the Ractor that enabled them.
    pub(crate) trace_hooks: FxHashMap<usize, crate::entry::TraceHooks>,
    /// Aliases when a TracePoint observes an eager JIT function through
    /// its interpreter counterpart. Both keys are permanent FuncMetas.
    pub(crate) eval_aliases: FxHashMap<usize, usize>,
    /// Outer lexical slots assigned by compiling eval. Keys are permanent
    /// FuncMeta addresses and slot indices, with no Ruby references.
    pub(crate) eval_writes: FxHashMap<(usize, usize), u8>,
    /// Additional outer variables learned when a block runs eval.
    pub(crate) eval_captures: FxHashMap<usize, Vec<crate::binding::OuterVariable>>,
    /// Called method entries and their counts, held only while measuring
    /// methods. An invoked method survives redefinition until Coverage clears.
    pub coverage_methods: Vec<(Value, i64)>,
    /// Builtin features satisfied without a file (`require "set"`).
    pub builtin_features: FxHashMap<String, fn(&mut Thread) -> R<()>>,
    /// Hook installed by core: `inspect` of any value without dispatch loops.
    pub hooks: Hooks,
}

/// Querying the descriptor of a live IO does not materialize RFILE.
pub struct IoDescriptor {
    pub initialized: bool,
    pub fd: i32,
}

/// Native extension view from include/ruby/io.h. Only the core IO owns
/// this allocation. It is never a cast of a Ruby heap address.
#[derive(Default)]
#[repr(C)]
pub struct RbIoT {
    pub self_: Value,
    pub stdio_file: *mut std::ffi::c_void,
    pub fd: i32,
    pub mode: i32,
    pub pathv: Value,
    pub enc: *mut std::ffi::c_void,
    pub enc2: *mut std::ffi::c_void,
    pub ecflags: i32,
    pub ecopts: Value,
}
#[derive(Default)]
#[repr(C)]
pub struct RbFile {
    pub fptr: *mut RbIoT,
    pub info: RbIoT,
}

/// Functions jdruby-core provides back to the runtime.
#[derive(Default)]
pub struct Hooks {
    /// Compile a regexp literal independently of the Ruby method Regexp.new.
    pub regexp_literal: Option<fn(&mut Thread, &[Value]) -> R>,
    /// Release finalized IO on the VM thread, outside the GC heap lock.
    pub drain_io: Option<fn()>,
    /// Native IO status bypasses overridden Ruby methods. Only legacy
    /// RFILE and GetOpenFile requests need a materialized C view.
    pub io_descriptor: Option<fn(Value) -> Option<IoDescriptor>>,
    pub io_rfile: Option<fn(&mut Thread, Value) -> R<*mut RbFile>>,
    /// An IO global for a non-main Ractor. This hook cannot call Ruby.
    pub ractor_stdio: Option<fn(usize) -> Option<Value>>,
    pub ractor_set_stdio: Option<fn(usize, Value) -> bool>,
    /// Publish assignments from the main Ractor to the rb_std* C globals.
    pub set_stdio: Option<fn(usize, Value)>,
    /// Called by uncaught-exception reporting and `p`-style output.
    pub write_stderr: Option<fn(&[u8])>,
    pub write_stdout: Option<fn(&[u8])>,
    /// Installed by the CLI: compile and run `src` as eval code with
    /// `self_` and `binding` (a Binding or nil); see `call::eval_data`.
    pub eval: Option<EvalFn>,
}
pub type EvalFn = fn(th: &mut Thread, src: &[u8], file: &str, line: i64, self_: Value, binding: Value) -> R;

static mut VM: *mut Vm = std::ptr::null_mut();

#[inline(always)]
pub fn vm() -> &'static mut Vm {
    unsafe { &mut *VM }
}
pub fn vm_ready() -> bool {
    unsafe { !VM.is_null() }
}
/// The main thread.
pub fn main_thread() -> &'static mut Thread {
    unsafe { &mut *vm().main_thread }
}

fn bootstrap(vm: &mut Vm) {
    use crate::class::{ClassData, RClass};
    // BasicObject, Object, Module, Class form a cycle; build by hand.
    let mk = |sup: Value| {
        let v = alloc_raw(std::mem::size_of::<RClass>(), Kind::Class, Value::NIL);
        let d = Box::new(ClassData { superclass: sup, attached: Value::NIL, lexical_parent: Value::NIL, ..Default::default() });
        let d = Box::into_raw(d);
        unsafe { (*(v.as_ptr() as *mut RClass)).d = d };
        crate::class::register_class_data(d);
        v
    };
    let bo = mk(Value::NIL);
    let ob = mk(bo);
    let md = mk(ob);
    let cl = mk(md);
    for c in [bo, ob, md, cl] {
        hdr(c).class = cl;
    }
    class_push(bo, |d| &mut d.subclasses, ob);
    class_push(ob, |d| &mut d.subclasses, md);
    class_push(md, |d| &mut d.subclasses, cl);
    vm.c.basic_object = bo;
    vm.c.object = ob;
    vm.c.module = md;
    vm.c.class = cl;
    let alloc_obj: AllocFn = alloc_object;
    cdata(bo).alloc = Some(alloc_obj);
    cdata(ob).alloc = Some(alloc_obj);
    for (c, n) in [(bo, "BasicObject"), (ob, "Object"), (md, "Module"), (cl, "Class")] {
        const_set(ob, intern(n), c);
    }
    // metaclasses so class methods inherit along the core chain
    singleton_class_of(cl);
    vm.c.boot_rest();
    include_module_raw(ob, vm.c.kernel);
    let alloc_exc: AllocFn = |_, c| Ok(new_object_kind(c, Kind::Exception));
    cdata(vm.c.exception).alloc = Some(alloc_exc);
    for c in vm.c.all() {
        if is_class(c) && is_a_class(c, vm.c.exception) {
            cdata(c).alloc = Some(alloc_exc);
        }
    }
    for c in [vm.c.integer, vm.c.float, vm.c.symbol, vm.c.nil, vm.c.true_, vm.c.false_] {
        cdata(c).alloc = None;
    }
}
/// Default allocator of Object and its subclasses.
pub fn alloc_object(_th: &mut Thread, c: Value) -> R {
    Ok(new_object(c))
}
fn include_module_raw(c: Value, m: Value) {
    class_push(c, |d| &mut d.includes, m);
    vm().hier_serial += 1;
}
fn is_a_class(c: Value, sup: Value) -> bool {
    ancestors(c).contains(&sup)
}

unsafe fn vm_roots(v: &mut jdruby_gc::Visitor) {
    if VM.is_null() {
        return;
    }
    let vm = &mut *VM;
    for c in vm.c.all() {
        v.visit_value(c);
    }
    v.visit_value(vm.main_obj);
    v.visit_value(vm.top_cref);
    for g in vm.globals.values_mut() {
        v.visit_slot(&mut g.val);
    }
    for re in vm.regexp_once.values_mut() {
        v.visit_slot(re);
    }
    for &owner in vm.regexp_owners.values() {
        v.visit_value(owner);
    }
    for hooks in vm.trace_hooks.values_mut() {
        hooks.trace(v);
    }
    for x in vm.at_exit.iter().chain(vm.roots.iter()) {
        v.visit_value(*x);
    }
    for (me, _) in &vm.coverage_methods {
        v.visit_value(*me);
    }
    let th = &mut *vm.main_thread;
    v.visit_value(th.head.pending);
    v.visit_value(th.errinfo);
    v.visit_value(th.thread_obj);
    for x in th.catch_tags.iter().chain(th.iter_stack.iter()) {
        v.visit_value(*x);
    }
    th.roots.visit(v);
    th.temps.visit(v);
}

/// Initializes the runtime (idempotent). `jdruby_core::init` calls this and
/// then installs the builtin methods; embedders normally call that instead.
pub fn init(args: Vec<String>) -> &'static mut Thread {
    unsafe {
        if !VM.is_null() {
            ensure_thread_registered();
            return main_thread();
        }
    }
    let mb = |k: &str| std::env::var(k).ok().and_then(|s| s.parse::<usize>().ok()?.checked_mul(1 << 20));
    crate::cpx::init();
    crate::entry::vm_start();
    let d = jdruby_gc::Config::default();
    jdruby_gc::init(jdruby_gc::Config {
        stress: std::env::var_os("JDRUBY_GC_STRESS").is_some(),
        initial_heap: mb("JDRUBY_GC_HEAP_MB").unwrap_or(d.initial_heap),
        young_size: mb("JDRUBY_GC_YOUNG_MB").unwrap_or(d.young_size),
        old_growth_pct: std::env::var("JDRUBY_GC_OLD_GROWTH").ok().and_then(|s| s.parse().ok()).unwrap_or(d.old_growth_pct),
        young_age: std::env::var("JDRUBY_GC_AGE").ok().and_then(|s| s.parse().ok()).unwrap_or(2),
        ..d
    });
    if std::env::var_os("JDRUBY_SEGV_BT").is_some() {
        install_segv_backtrace();
    }
    if std::env::var_os("JDRUBY_ALLOC_STATS").is_some() {
        jdruby_gc::allocstats::set_site_hook(alloc_site);
        jdruby_gc::allocstats::set_site_namer(alloc_site_name);
    }
    obj::install_gc_hooks();
    #[cfg(debug_assertions)]
    obj::install_debug_panic_hook();
    let th = Box::into_raw(Box::new(Thread {
        head: ThreadHead { frame: std::ptr::null_mut(), pending: Value::NIL, interrupt: 0 },
        kw: false,
        errinfo: Value::NIL,
        catch_tags: Vec::new(),
        stack_limit: 0,
        tlab: std::ptr::null_mut(),
        thread_obj: Value::NIL,
        roots: RootList::new(),
        iter_stack: Vec::new(),
        rooting: true,
        temps: RootList::new(),
    }));
    let vm = Box::into_raw(Box::new(Vm {
        c: Classes::default(),
        booted: false,
        method_serial: 1,
        const_serial: 1,
        hier_serial: 1,
        redef: 0,
        globals: FxHashMap::default(),
        regexp_once: FxHashMap::default(),
        regexp_owners: FxHashMap::default(),
        main_obj: Value::NIL,
        top_cref: Value::NIL,
        main_thread: th,
        loader: None,
        at_exit: Vec::new(),
        shutdown_hooks: Vec::new(),
        object_ids: FxHashMap::default(),
        young_ids: Vec::new(),
        next_object_id: 0,
        args,
        roots: Vec::new(),
        trace_hooks: FxHashMap::default(),
        eval_aliases: Default::default(),
        eval_writes: Default::default(),
        eval_captures: Default::default(),
        coverage_methods: Vec::new(),
        builtin_features: FxHashMap::default(),
        hooks: Hooks::default(),
    }));
    unsafe { VM = vm };
    let vm = unsafe { &mut *vm };
    ensure_thread_registered();
    // Register the roots before the first allocation: under stress (or with a
    // small heap) bootstrap itself collects, and the class table / main object
    // are only reachable from the Vm struct, not from the stack.
    jdruby_gc::add_root_provider(vm_roots);
    jdruby_gc::add_weak_callback(object_ids_weak);
    bootstrap(vm);
    vm.main_obj = new_object(vm.c.object);
    vm.top_cref = cref_new(vm.c.object, Value::NIL);
    rcref(vm.top_cref).visi = Visi::Private;
    unsafe { &mut *th }
}
/// `JDRUBY_ALLOC_STATS` site key (jdruby-gc allocstats.rs): the innermost
/// Ruby frame's meta + line, and the method entry of the allocating builtin
/// (innermost frame without meta), if any. Must not allocate.
fn alloc_site() -> (u64, u32, u64) {
    let th = main_thread();
    let mut f = th.head.frame;
    let mut builtin = 0u64;
    let mut n = 0;
    while !f.is_null() && n < 10_000 {
        let fr = unsafe { &*f };
        if !fr.meta.is_null() {
            return (fr.meta as u64, fr.line, builtin);
        }
        if builtin == 0 && is_internal(fr.data, INT_ME) {
            builtin = fr.data.0;
        }
        f = fr.prev;
        n += 1;
    }
    (0, 0, builtin)
}
/// Text of an `alloc_site` key (at exit): `file:line` and `[Builtin#name]`.
fn alloc_site_name(k: (u64, u32, u64)) -> String {
    let loc = if k.0 == 0 { "<no Ruby frame>".to_string() } else { format!("{}:{}", crate::exc::meta_file(k.0 as *const FuncMeta), k.1) };
    if k.2 != 0 && jdruby_gc::is_heap_object(k.2) {
        format!("{loc} [{}]", crate::exc::me_label(Value(k.2)))
    } else {
        loc
    }
}
/// Debug aid (`JDRUBY_SEGV_BT=1`): print a Rust backtrace on SIGSEGV/SIGBUS.
/// Not async-signal-safe; only meant for diagnosing crashes without gdb.
fn install_segv_backtrace() {
    #[cfg(unix)]
    {
        extern "C" {
            fn signal(sig: i32, h: usize) -> usize;
            fn _exit(code: i32) -> !;
        }
        extern "C" fn on_segv(sig: i32) {
            let bt = std::backtrace::Backtrace::force_capture();
            eprintln!("jdruby: fatal signal {sig}\n{bt}");
            unsafe { _exit(139) }
        }
        unsafe {
            signal(11, on_segv as usize);
            signal(7, on_segv as usize);
        }
    }
}
struct Registration(bool);
impl Drop for Registration {
    fn drop(&mut self) {
        // the process main thread is torn down by exit(); JDGC's own TLS may
        // already be gone then, so only worker OS threads unregister
        if self.0 && std::thread::current().name() != Some("main") {
            main_thread().tlab = std::ptr::null_mut();
            unsafe { jdruby_gc::unregister_thread(vm().main_thread as *mut ThreadHead) };
        }
    }
}
thread_local! {
    static REGISTERED: std::cell::RefCell<Registration> = const { std::cell::RefCell::new(Registration(false)) };
}
/// Registers the calling OS thread (running the main Ruby thread) with JDGC.
/// The main `Thread` is only ever run by one OS thread at a time.
pub fn ensure_thread_registered() {
    REGISTERED.with(|r| {
        let mut r = r.borrow_mut();
        if !r.0 {
            let marker = 0u8;
            let here = &marker as *const u8 as usize;
            // The scan range must end inside the mapped stack: a guessed
            // `here + 4096` ran past the top of the main stack when ASLR put
            // the frame close to it (intermittent SIGSEGV in the GC scan).
            let base = stack_top().filter(|&t| t > here).unwrap_or(here + 256);
            let th = main_thread();
            th.stack_limit = here.saturating_sub(stack_size_hint());
            unsafe { jdruby_gc::register_thread(th.head_ptr(), base as *const u8) };
            th.tlab = jdruby_gc::tlab_words();
            r.0 = true;
        }
    });
}
/// Highest address of the calling thread's stack mapping (exclusive).
fn stack_top() -> Option<usize> {
    #[cfg(target_os = "linux")]
    unsafe {
        extern "C" {
            fn pthread_self() -> usize;
            fn pthread_getattr_np(t: usize, attr: *mut u64) -> i32;
            fn pthread_attr_getstack(attr: *const u64, addr: *mut usize, size: *mut usize) -> i32;
            fn pthread_attr_destroy(attr: *mut u64) -> i32;
        }
        let mut attr = [0u64; 16];
        if pthread_getattr_np(pthread_self(), attr.as_mut_ptr()) != 0 {
            return None;
        }
        let (mut addr, mut size) = (0usize, 0usize);
        let ok = pthread_attr_getstack(attr.as_ptr(), &mut addr, &mut size) == 0;
        pthread_attr_destroy(attr.as_mut_ptr());
        if ok && size > 0 {
            return Some(addr + size);
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    None
}
/// Native stack budget for Ruby code on the main thread.
fn stack_size_hint() -> usize {
    std::env::var("JDRUBY_STACK_KB").ok().and_then(|s| s.parse::<usize>().ok()?.checked_mul(1024)).unwrap_or(7 << 20)
}
/// Marks the end of core setup; later definitions of core operators set the
/// redefinition flags.
pub fn finish_boot() {
    vm().booted = true;
    crate::call::leaf_init();
    let th = main_thread();
    th.rooting = false;
    th.temps = RootList::new();
}
/// Lets the CLI provide "compile and run this file" for require/load.
pub fn set_loader(f: LoaderFn) {
    vm().loader = Some(f);
}
/// Runs `f` (Rust code) with builtin rooting on; truncates `temps` when
/// returning to compiled code.
#[inline(always)]
pub fn in_rust<T>(th: &mut Thread, f: impl FnOnce(&mut Thread) -> T) -> T {
    let prev = std::mem::replace(&mut th.rooting, true);
    let mark = th.temps.len();
    let r = f(th);
    th.rooting = prev;
    // cpx: most builtins push no temp: compare the length inline instead of
    // calling RootList::truncate (20 instructions x ~50k builtin calls per Rails request)
    if !prev && th.temps.len() != mark {
        th.temps.truncate(mark);
    }
    r
}
/// Runs compiled code from Rust: its allocations are not pushed on `temps`.
#[inline(always)]
pub fn in_compiled<T>(th: &mut Thread, f: impl FnOnce(&mut Thread) -> T) -> T {
    let prev = std::mem::replace(&mut th.rooting, false);
    let r = f(th);
    th.rooting = prev;
    r
}
pub fn add_root(v: Value) {
    vm().roots.push(v);
}

// ---- globals -----------------------------------------------------------------
fn gvar_resolve(name: Value) -> u64 {
    let mut k = name.0;
    for _ in 0..8 {
        match vm().globals.get(&k).and_then(|g| g.alias) {
            Some(a) => k = a,
            None => break,
        }
    }
    k
}
/// compat9: set once a non-main Ractor was created (lib/jdruby/ractor.rb); from then on a
/// plain global read or written goes through `RACTOR_GV_HOOK` (CRuby: "can not access global
/// variable $x from non-main Ractor"). Globals with hooks ($stdout, $~ ...) are Ractor-local.
pub static RACTOR_SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub static RACTOR_GV_HOOK: std::sync::OnceLock<fn(&mut Thread, Value) -> R<()>> = std::sync::OnceLock::new();
/// compat11: isolation checks of non-main Ractors once a Ractor exists (kind 0 class variable
/// read, 1 constant read, 2 constant write; `base` the owner, `v` the value): the hook
/// (jdruby-core misc.rs -> Ractor.__jd_iso_check) raises Ractor::IsolationError.
pub static RACTOR_ISO_HOOK: std::sync::OnceLock<fn(&mut Thread, u8, Value, Value, Value) -> R<()>> = std::sync::OnceLock::new();
#[inline]
pub fn ractor_seen() -> bool {
    RACTOR_SEEN.load(std::sync::atomic::Ordering::Relaxed)
}
/// A Ractor is a shared handle with mutable instance variables. Only
/// the main Ractor may read or write them. Data handles cannot use
/// the generated code's inline ivar path for plain objects.
#[inline]
pub fn ractor_ivar_check(th: &mut Thread, obj: Value, name: Value) -> R<()> {
    if is_kind(obj, Kind::Data) && !is_frozen(obj) && current_ractor_id() != 1 {
        ractor_iso_check(th, 4, obj, name, obj)?;
    }
    Ok(())
}
#[cold]
pub fn ractor_iso_check(th: &mut Thread, kind: u8, base: Value, name: Value, v: Value) -> R<()> {
    // immediates, classes/modules and frozen plain Strings are shareable: no Ruby call
    if !v.is_heap() || is_class_or_module(v) || (is_string(v) && is_frozen(v) && ivar_list(v).is_empty()) {
        return Ok(());
    }
    match RACTOR_ISO_HOOK.get() {
        Some(f) => f(th, kind, base, name, v),
        None => Ok(()),
    }
}
#[cold]
fn ractor_gv_check(th: &mut Thread, name: Value) -> R<()> {
    let s = sym_str(name);
    const LOCAL: &[&str] = &["$VERBOSE", "$-v", "$-w", "$DEBUG", "$-d", "$stdin", "$stdout", "$stderr", "$>", "$<", "$,", "$/", "$-0", "$\\", "$;", "$-F", "$0", "$PROGRAM_NAME", "$LOAD_PATH", "$:", "$-I", "$LOADED_FEATURES", "$\"", "$FILENAME", "$*"];
    // punctuation specials ($. $; $! ...) and $-x switches are Ractor-local/hooked in CRuby
    let b = s.as_bytes();
    let special = (b.len() == 2 && !b[1].is_ascii_alphanumeric() && b[1] != b'_') || (b.len() == 3 && b[1] == b'-');
    if special || s.contains('%') || LOCAL.contains(&s) {
        return Ok(());
    }
    match RACTOR_GV_HOOK.get() {
        Some(f) => f(th, name),
        None => Ok(()),
    }
}
pub fn gvar_get(th: &mut Thread, name: Value) -> R {
    let k = gvar_resolve(name);
    match vm().globals.get(&k) {
        Some(g) => match g.get {
            Some(f) => f(th),
            None => {
                if RACTOR_SEEN.load(std::sync::atomic::Ordering::Relaxed) {
                    ractor_gv_check(th, name)?;
                }
                Ok(vm().globals.get(&k).map_or(Value::NIL, |g| g.val))
            }
        },
        None => {
            // CRuby rb_gvar_get on an undefined global: rb_warning (only with $VERBOSE true)
            // (rspec-support StdErrSplitter spec: `true unless $undefined` must warn)
            // (not for the runtime's hidden `$%...` globals, e.g. range literals)
            if gvar_raw("$VERBOSE") == Value::TRUE && !sym_str(name).contains('%') {
                let site = backtrace(th, 0).first().map(|l| l.split(":in ").next().unwrap_or(l).to_string());
                let pre = site.map(|s| format!("{}: ", s)).unwrap_or_default();
                let msg = format!("{pre}warning: global variable '{}' not initialized\n", sym_str(name));
                call(th, vm().c.warning, intern("warn"), &[str_from(msg)])?;
            }
            Ok(Value::NIL)
        }
    }
}
pub fn gvar_set(th: &mut Thread, name: Value, val: Value) -> R {
    let k = gvar_resolve(name);
    if let Some(g) = vm().globals.get(&k) {
        if g.readonly {
            // the message names the variable as written (an alias of $& etc.)
            return Err(raise_name_error(th, format!("{} is a read-only variable", sym_str(name)), name, Value::NIL));
        }
        if let Some(f) = g.set {
            f(th, val)?;
            gvar_trace(th, k, val)?;
            return Ok(val);
        }
    }
    if RACTOR_SEEN.load(std::sync::atomic::Ordering::Relaxed) {
        ractor_gv_check(th, name)?;
    }
    vm().globals.entry(k).or_insert(Gvar { val: Value::NIL, get: None, set: None, alias: None, readonly: false }).val = val;
    gvar_trace(th, k, val)?;
    Ok(val)
}
/// Kernel#trace_var: set while any global is traced; the hook (jdruby-core kernel.rs)
/// runs the trace procs of the assigned (alias-resolved) global.
pub static GVAR_TRACED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub static GVAR_TRACE_HOOK: std::sync::OnceLock<fn(&mut Thread, Value, Value) -> R<()>> = std::sync::OnceLock::new();
#[inline]
fn gvar_trace(th: &mut Thread, k: u64, val: Value) -> R<()> {
    if GVAR_TRACED.load(std::sync::atomic::Ordering::Relaxed) {
        if let Some(h) = GVAR_TRACE_HOOK.get() {
            return h(th, Value(k), val);
        }
    }
    Ok(())
}
/// Defines a global with optional hooks (`$stdout`, `$0`, `$;`...).
pub fn gvar_define(name: &str, val: Value, get: Option<fn(&mut Thread) -> R>, set: Option<fn(&mut Thread, Value) -> R<()>>) {
    vm().globals.insert(intern(name).0, Gvar { val, get, set, alias: None, readonly: false });
}
pub fn gvar_readonly(name: &str, get: fn(&mut Thread) -> R) {
    vm().globals.insert(intern(name).0, Gvar { val: Value::NIL, get: Some(get), set: None, alias: None, readonly: true });
}
/// Assign the stream itself, without running Ruby assignment hooks. Used
/// directly by rb_ractor_std*_set and after validation by the IO globals.
pub fn set_standard_stream(index: usize, value: Value) {
    if ractor_seen() && vm().hooks.ractor_set_stdio.is_some_and(|set| set(index, value)) {
        return;
    }
    let key = intern(["$stdin", "$stdout", "$stderr"][index]).0;
    vm().globals.get_mut(&key).unwrap().val = value;
    if let Some(set) = vm().hooks.set_stdio {
        set(index, value);
    }
}
pub fn gvar_raw(name: &str) -> Value {
    // Fast builtin output and the C API use raw reads. Keep them in sync
    // with Ruby's virtual globals without executing arbitrary get hooks.
    if ractor_seen() {
        let index = match name {
            "$stdin" => Some(0),
            "$stdout" | "$>" => Some(1),
            "$stderr" => Some(2),
            _ => None,
        };
        if let (Some(i), Some(get)) = (index, vm().hooks.ractor_stdio) {
            if let Some(v) = get(i) { return v; }
        }
    }
    let name = if name == "$>" { "$stdout" } else { name };
    vm().globals.get(&intern(name).0).map(|g| g.val).unwrap_or(Value::NIL)
}
pub fn gvar_alias(new: Value, old: Value) {
    let e = vm().globals.entry(new.0).or_insert(Gvar { val: Value::NIL, get: None, set: None, alias: None, readonly: false });
    e.alias = Some(old.0);
}
pub fn gvar_defined(name: Value) -> bool {
    vm().globals.contains_key(&gvar_resolve(name))
}

unsafe fn object_ids_weak(cx: &jdruby_gc::WeakCtx) {
    let Vm { object_ids, young_ids, .. } = vm();
    if cx.young_gc() {
        young_ids.retain(|&key| {
            if cx.is_alive(Value(key)) {
                cx.stays_young(Value(key))
            } else {
                object_ids.remove(&key);
                false
            }
        });
    } else {
        young_ids.clear();
        object_ids.retain(|&key, _| {
            let alive = cx.is_alive(Value(key));
            if alive && cx.stays_young(Value(key)) {
                young_ids.push(key);
            }
            alive
        });
    }
}

/// Tagged immediates use their signed word. Heap ids are multiples of eight
/// and independent of the object's address, including after address reuse.
pub fn object_id(v: Value) -> Value {
    if v.is_static_sym() {
        // JD's symbol table is zero-based. The public id 0x0c is reserved.
        return int_from_i64(Value::static_sym(v.sym_id() + 1).0 as i64);
    }
    if !v.is_heap() {
        return int_from_i64(v.0 as i64);
    }
    let v = block_escape(v);
    let vm = vm();
    let id = *vm.object_ids.entry(v.0).or_insert_with(|| {
        jdruby_gc::pin_permanent(v);
        if jdruby_gc::value_is_young(v) {
            vm.young_ids.push(v.0);
        }
        vm.next_object_id += 8;
        vm.next_object_id
    });
    int_from_i64(id as i64)
}

/// Resolve the deprecated ObjectSpace._id2ref without ever dereferencing a
/// caller-supplied number. Keep the uncommon reverse lookup off the hot path.
pub fn object_from_id(th: &mut Thread, id: i64) -> R {
    let tag = Value(id as u64);
    if tag.is_fixnum() || tag.is_flonum() || matches!(tag, Value::TRUE | Value::FALSE | Value::NIL) {
        return Ok(tag);
    }
    if tag.is_static_sym() {
        if (1..=sym_count() as u64).contains(&tag.sym_id()) {
            return Ok(Value::static_sym(tag.sym_id() - 1));
        }
        return Err(th.range_error(format!("{:#018x} is not a symbol id value", tag.0)));
    }
    if tag.is_heap() && id <= vm().next_object_id as i64 {
        if let Some((&key, _)) = vm().object_ids.iter().find(|&(_, &n)| n == id as u64) {
            return Ok(Value(key));
        }
        return Err(th.range_error(format!("{id} is a recycled object")));
    }
    Err(th.range_error(format!("{id} is not an id value")))
}
