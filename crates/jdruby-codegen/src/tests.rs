//! Codegen tests against a tiny mock runtime defined in this test binary.

use super::*;
use jdruby_abi::{Frame, Value};
use jdruby_ir::*;
use std::sync::Mutex;

static SYMS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static REDEF: u32 = 0;
static LOCK: Mutex<()> = Mutex::new(());

fn sym_name(v: Value) -> String {
    SYMS.lock().unwrap()[v.sym_id() as usize].clone()
}

unsafe extern "C" fn intern(p: *const u8, n: usize) -> Value {
    let s = String::from_utf8_lossy(std::slice::from_raw_parts(p, n)).to_string();
    let mut t = SYMS.lock().unwrap();
    let i = t.iter().position(|x| *x == s).unwrap_or_else(|| {
        t.push(s);
        t.len() - 1
    });
    Value::static_sym(i as u64)
}
static SERIAL: u64 = 1;
unsafe extern "C" fn method_serial(_th: *mut ThreadHead) -> *const u64 {
    &SERIAL
}
unsafe extern "C" fn redef_flags(_th: *mut ThreadHead) -> *const u32 {
    &REDEF
}
unsafe extern "C" fn send(
    th: *mut ThreadHead,
    recv: Value,
    name: Value,
    argc: usize,
    argv: *const Value,
    _blk: Value,
    _flags: u64,
    cache: *mut u64,
) -> Value {
    assert!(!cache.is_null());
    let fr = (*th).frame;
    assert!(!fr.is_null(), "frame linked");
    match sym_name(name).as_str() {
        "double" => {
            assert_eq!(argc, 1);
            Value::fixnum((*argv).as_fixnum() * 2)
        }
        "self_in_frame" => Value::from_bool((*fr).self_ == recv),
        "call" => {
            let code: JdFn = std::mem::transmute(*((recv.0 + 40) as *const usize));
            code(th, Value::NIL, argc, argv, Value::NIL, recv)
        }
        "boom" => {
            (*th).pending = Value::fixnum(99);
            Value::UNDEF
        }
        n => panic!("mock send: {n}"),
    }
}
unsafe extern "C" fn op_add(_th: *mut ThreadHead, _a: Value, _b: Value) -> Value {
    Value::fixnum(777)
}
unsafe extern "C" fn exc_take(th: *mut ThreadHead) -> Value {
    let v = (*th).pending;
    (*th).pending = Value::NIL;
    v
}
unsafe extern "C" fn raise(th: *mut ThreadHead, e: Value) -> Value {
    (*th).pending = e;
    Value::UNDEF
}
unsafe extern "C" fn float_new(_th: *mut ThreadHead, _d: f64) -> Value {
    Value::fixnum(-1)
}
static CORE: [u64; jdruby_abi::CORE_CLASS_COUNT] = [0x1000; jdruby_abi::CORE_CLASS_COUNT];
unsafe extern "C" fn core_classes(_th: *mut ThreadHead) -> *const u64 {
    CORE.as_ptr()
}
static CSERIAL: u64 = 1;
unsafe extern "C" fn const_serial(_th: *mut ThreadHead) -> *const u64 {
    &CSERIAL
}
unsafe extern "C" fn stub() -> Value {
    panic!("mock stub called")
}
unsafe extern "C" fn env_new(_th: *mut ThreadHead, parent: Value, n: usize) -> Value {
    let mut v = vec![0u64, 0, parent.0, n as u64];
    v.extend(std::iter::repeat(Value::NIL.0).take(n));
    Value(Box::leak(v.into_boxed_slice()).as_ptr() as u64)
}
/// yj7: the mock keeps heap Envs (header flags 0: no forward)
unsafe extern "C" fn env_frame(th: *mut ThreadHead, _buf: *mut u64, parent: Value, n: usize) -> Value {
    env_new(th, parent, n)
}
/// Fake Proc: env at byte 24 (as the real runtime), code at byte 40.
unsafe extern "C" fn make_proc(
    _th: *mut ThreadHead,
    _fr: *mut Frame,
    code: usize,
    _meta: usize,
    env: Value,
    _lambda: u64,
) -> Value {
    // yj7: env at the real PROC_ENV_OFFSET (OBJ_BASE_SIZE changed; was 24)
    let mut v = vec![0u64; 6];
    v[jdruby_abi::PROC_ENV_OFFSET / 8] = env.0;
    v[5] = code as u64;
    Value(Box::leak(v.into_boxed_slice()).as_ptr() as u64)
}

fn resolver() -> Box<Resolver> {
    Box::new(|n| {
        Some(match n {
            "jd_rt_intern" => intern as *const () as usize,
            "jd_rt_redef_flags" => redef_flags as *const () as usize,
            "jd_rt_method_serial" => method_serial as *const () as usize,
            "jd_rt_core_classes" => core_classes as *const () as usize,
            "jd_rt_const_serial" => const_serial as *const () as usize,
            "jd_rt_send" => send as *const () as usize,
            "jd_rt_op_add" => op_add as *const () as usize,
            "jd_rt_exc_take" => exc_take as *const () as usize,
            "jd_rt_raise" => raise as *const () as usize,
            "jd_rt_float_new" => float_new as *const () as usize,
            "jd_rt_env_new" => env_new as *const () as usize,
            "jd_rt_env_frame" => env_frame as *const () as usize,
            "jd_rt_make_proc" => make_proc as *const () as usize,
            "jd_rt_array_new" => return None,
            _ => stub as *const () as usize,
        })
    })
}

fn func(nregs: u32, blocks: Vec<Block>) -> Function {
    Function {
        name: "<main>".into(),
        kind: FuncKind::Top,
        line: 1,
        parent: None,
        params: Default::default(),
        nregs,
        env_slots: vec![],
        full_env: false,
        catches_return: false,
        blocks,
    }
}
fn blk(insts: Vec<Inst>, term: Term) -> Block {
    Block { insts, term, handler: None }
}

fn run(p: &Program, self_: Value) -> (Value, ThreadHead) {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut jit = Jit::new(2, resolver()).unwrap();
    let c = jit.compile(p).unwrap_or_else(|e| panic!("{e}\n{}", llvm_text(p, &EmitOpts::default())));
    let mut th = ThreadHead { frame: std::ptr::null_mut::<Frame>(), pending: Value::NIL, interrupt: 0 };
    let v = unsafe { call_entry(&c, &mut th, self_) };
    (v, th)
}

fn prog(funcs: Vec<Function>, syms: &[&str]) -> Program {
    Program {
        file: "t.rb".into(),
        funcs,
        entry: Some(FuncId(0)),
        symbols: syms.iter().map(|s| s.to_string()).collect(),
        strings: vec![],
        annots: vec![],
        def_spans: vec![],
        ..Default::default()
    }
}

/// The mask changes after code generation, both before entering the
/// function and during its execution. Position is not a line event.
#[test]
fn trace_mask_changes_in_compiled_code() {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static MASK: AtomicU32 = AtomicU32::new(0);
    static EVENTS: AtomicU32 = AtomicU32::new(0);
    static RETURNS: AtomicU32 = AtomicU32::new(0);
    static FAIL_AT: AtomicU32 = AtomicU32::new(0);
    unsafe extern "C" fn mask(metas: *const *const FuncMeta, n: usize) -> *const u32 {
        if n != 1 || metas.is_null() || (*metas).is_null() {
            return std::ptr::null();
        }
        MASK.as_ptr()
    }
    unsafe extern "C" fn enable(_th: *mut ThreadHead, _name: Value) -> Value {
        MASK.store(jdruby_abi::trace_ev::LINE | jdruby_abi::trace_ev::RETURN, Relaxed);
        Value::NIL
    }
    unsafe extern "C" fn enter(
        _th: *mut ThreadHead, self_: Value, _argc: usize, _argv: *const Value,
        _blk: Value, _data: Value, _meta: *const FuncMeta, _fi: usize,
    ) -> Value {
        self_
    }
    unsafe extern "C" fn event(
        th: *mut ThreadHead, fr: *mut Frame, event: u64, value: Value, fi: usize,
        regs: *mut Value, count: usize, _binding: *mut Value,
    ) -> Value {
        if (*th).frame != fr || (*fr).line != 3 || fi != 0 || count != 1 {
            return Value::UNDEF;
        }
        let event = event as u32;
        if event == jdruby_abi::trace_ev::LINE {
            EVENTS.fetch_add(1, Relaxed);
            *regs = Value::fixnum((*regs).as_fixnum() + 1);
        } else if event == jdruby_abi::trace_ev::RETURN {
            let expected = if (*th).pending.is_nil() { Value::fixnum(7) } else { Value::NIL };
            if value == expected && *regs == Value::fixnum(7) {
                RETURNS.fetch_add(1, Relaxed);
            }
        }
        if FAIL_AT.load(Relaxed) == event {
            (*th).pending = Value::fixnum(event as i64);
            return Value::UNDEF;
        }
        Value::NIL
    }
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = resolver();
    let mut jit = Jit::new(2, Box::new(move |symbol| match symbol {
        "jd_interp_trace_mask" => Some(mask as *const () as usize),
        "jd_interp_trace_enter" => Some(enter as *const () as usize),
        "jd_interp_trace_event" => Some(event as *const () as usize),
        "jd_rt_gvar_get" => Some(enable as *const () as usize),
        _ => base(symbol),
    })).unwrap();
    jit.trace_eager = true;
    let f = func(2, vec![blk(vec![
        Inst::Int(0, 6),
        Inst::GvarGet { dst: 1, name: SymId(0) },
        Inst::Position(2),
        Inst::Line(3),
    ], Term::Return(0))]);
    let mut p = prog(vec![f], &["$enable"]);
    p.funcs[0].kind = FuncKind::Method;
    p.register_locals.push((0, vec![(0, "n".into())]));
    let c = jit.compile_owned(p, 2).unwrap();
    let mut th = ThreadHead { frame: std::ptr::null_mut(), pending: Value::NIL, interrupt: 0 };
    for expected in [7, 23, 7] {
        if expected == 7 {
            MASK.store(0, Relaxed);
        }
        let v = unsafe { call_entry(&c, &mut th, Value::fixnum(23)) };
        assert_eq!(v, Value::fixnum(expected));
        assert!(th.frame.is_null());
    }
    for ev in [jdruby_abi::trace_ev::LINE, jdruby_abi::trace_ev::RETURN] {
        MASK.store(0, Relaxed);
        FAIL_AT.store(ev, Relaxed);
        th.pending = Value::NIL;
        let v = unsafe { call_entry(&c, &mut th, Value::fixnum(23)) };
        assert_eq!(v, Value::UNDEF);
        assert_eq!(th.pending, Value::fixnum(ev as i64));
        assert!(th.frame.is_null());
    }
    assert_eq!(EVENTS.load(Relaxed), 4);
    assert_eq!(RETURNS.load(Relaxed), 4);
}

/// sum = 0; i = 0; while i < n; sum = sum + i; i = i + 1; end; sum
#[test]
fn loop_fixnum() {
    let f = func(
        5,
        vec![
            blk(vec![Inst::Int(0, 0), Inst::Int(1, 0), Inst::Int(2, 100_000), Inst::Int(4, 1)], Term::Jump(BlockId(1))),
            blk(
                vec![Inst::Send { dst: 3, recv: 1, name: SymId(0), args: vec![2], blk: None, flags: CallFlags::default() }],
                Term::Branch { cond: 3, then: BlockId(2), els: BlockId(3) },
            ),
            blk(
                vec![
                    Inst::Poll,
                    Inst::Send { dst: 0, recv: 0, name: SymId(1), args: vec![1], blk: None, flags: CallFlags::default() },
                    Inst::Send { dst: 1, recv: 1, name: SymId(1), args: vec![4], blk: None, flags: CallFlags::default() },
                ],
                Term::Jump(BlockId(1)),
            ),
            blk(vec![], Term::Return(0)),
        ],
    );
    let (v, th) = run(&prog(vec![f], &["<", "+"]), Value::NIL);
    assert_eq!(v.as_fixnum(), 4_999_950_000);
    assert!(th.frame.is_null(), "frame unlinked");
}

#[test]
fn overflow_goes_slow() {
    let f = func(
        3,
        vec![blk(
            vec![
                Inst::Int(0, jdruby_abi::FIXNUM_MAX),
                Inst::Int(1, 1),
                Inst::Send { dst: 2, recv: 0, name: SymId(0), args: vec![1], blk: None, flags: CallFlags::default() },
            ],
            Term::Return(2),
        )],
    );
    let (v, _) = run(&prog(vec![f], &["+"]), Value::NIL);
    assert_eq!(v.as_fixnum(), 777);
}

#[test]
fn float_add() {
    let f = func(
        3,
        vec![blk(
            vec![
                Inst::Float(0, 1.5),
                Inst::Float(1, 2.25),
                Inst::Send { dst: 2, recv: 0, name: SymId(0), args: vec![1], blk: None, flags: CallFlags::default() },
            ],
            Term::Return(2),
        )],
    );
    let (v, _) = run(&prog(vec![f], &["+"]), Value::NIL);
    assert!(v.is_flonum());
    assert_eq!(v.as_flonum(), 3.75);
}

#[test]
fn send_and_frame() {
    let fl = CallFlags { fcall: true, ..Default::default() };
    let f = func(
        4,
        vec![blk(
            vec![
                Inst::Int(0, 21),
                Inst::SelfVal(1),
                Inst::Send { dst: 2, recv: 1, name: SymId(0), args: vec![0], blk: None, flags: fl },
                Inst::Send { dst: 3, recv: 1, name: SymId(1), args: vec![], blk: None, flags: fl },
                Inst::Array { dst: 3, elems: vec![] },
            ],
            Term::Return(2),
        )],
    );
    // Array is not in the mock: the compile must fail cleanly because it is used.
    let p = prog(vec![f], &["double", "self_in_frame"]);
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut jit = Jit::new(2, resolver()).unwrap();
    let e = jit.compile(&p).err().expect("missing rt fn reported");
    assert!(e.contains("jd_rt_array_new"), "{e}");
    drop(_g);
    let mut p = p;
    p.funcs[0].blocks[0].insts.pop();
    let (v, _) = run(&p, Value::fixnum(5));
    assert_eq!(v.as_fixnum(), 42);
}

#[test]
fn undef_goes_to_handler() {
    let fl = CallFlags { fcall: true, ..Default::default() };
    let mut b0 = blk(
        vec![
            Inst::SelfVal(1),
            Inst::Send { dst: 0, recv: 1, name: SymId(0), args: vec![], blk: None, flags: fl },
        ],
        Term::Return(0),
    );
    b0.handler = Some(BlockId(1));
    let f = func(2, vec![b0, blk(vec![Inst::ExcTake(0)], Term::Return(0))]);
    let (v, th) = run(&prog(vec![f], &["boom"]), Value::NIL);
    assert_eq!(v.as_fixnum(), 99);
    assert!(th.pending.is_nil());
}

#[test]
fn raise_without_handler_returns_undef() {
    let f = func(1, vec![blk(vec![Inst::Int(0, 5)], Term::Raise(0))]);
    let (v, th) = run(&prog(vec![f], &[]), Value::NIL);
    assert!(v.is_undef());
    assert_eq!(th.pending.as_fixnum(), 5);
    assert!(th.frame.is_null());
}

#[test]
fn not_and_branch() {
    let f = func(
        2,
        vec![
            blk(vec![Inst::Nil(0), Inst::Not { dst: 1, src: 0 }], Term::Branch { cond: 1, then: BlockId(1), els: BlockId(2) }),
            blk(vec![Inst::Int(0, 1)], Term::Return(0)),
            blk(vec![Inst::Int(0, 2)], Term::Return(0)),
        ],
    );
    let (v, _) = run(&prog(vec![f], &[]), Value::NIL);
    assert_eq!(v.as_fixnum(), 1);
}

/// x = 5; l = -> { x + 1 }; x = 6; l.call  (closure reads the method env)
#[test]
fn closure_env() {
    let mut top = func(
        3,
        vec![blk(
            vec![
                Inst::Int(0, 5),
                Inst::EnvSet { depth: 0, slot: 0, src: 0 },
                Inst::MakeProc { dst: 1, func: FuncId(1), lambda: true },
                Inst::Int(0, 6),
                Inst::EnvSet { depth: 0, slot: 0, src: 0 },
                Inst::Send { dst: 2, recv: 1, name: SymId(0), args: vec![], blk: None, flags: CallFlags::default() },
            ],
            Term::Return(2),
        )],
    );
    top.env_slots = vec!["x".into()];
    let mut lam = func(
        3,
        vec![blk(
            vec![
                Inst::EnvGet { dst: 0, depth: 1, slot: 0 },
                Inst::Int(1, 1),
                Inst::Send { dst: 2, recv: 0, name: SymId(1), args: vec![1], blk: None, flags: CallFlags::default() },
            ],
            Term::Return(2),
        )],
    );
    lam.kind = FuncKind::Lambda;
    lam.parent = Some(FuncId(0));
    let (v, _) = run(&prog(vec![top, lam], &["call", "+"]), Value::NIL);
    assert_eq!(v.as_fixnum(), 7);
}

fn binop_int(op: &str, a: i64, b: i64) -> Value {
    let f = func(
        3,
        vec![blk(
            vec![
                Inst::Int(0, a),
                Inst::Int(1, b),
                Inst::Send { dst: 2, recv: 0, name: SymId(0), args: vec![1], blk: None, flags: CallFlags::default() },
            ],
            Term::Return(2),
        )],
    );
    run(&prog(vec![f], &[op]), Value::NIL).0
}

#[test]
fn int_ops_match_ruby() {
    for (a, b) in [(-7i64, 2i64), (7, -2), (7, 2), (-7, -2), (6, 3), (0, 5)] {
        assert_eq!(binop_int("/", a, b).as_fixnum(), ((a as f64) / (b as f64)).floor() as i64,"{a}/{b}");
        let m = ((a % b) + b) % b;
        assert_eq!(binop_int("%", a, b).as_fixnum(), m, "{a}%{b}");
        assert_eq!(binop_int("&", a, b).as_fixnum(), a & b);
        assert_eq!(binop_int("|", a, b).as_fixnum(), a | b);
        assert_eq!(binop_int("^", a, b).as_fixnum(), a ^ b);
        assert_eq!(binop_int("-", a, b).as_fixnum(), a - b);
        assert_eq!(binop_int("*", a, b).as_fixnum(), a * b);
        assert_eq!(binop_int("<=", a, b), Value::from_bool(a <= b));
    }
}

/// Leaf split (emit.rs `leaf_split`): the wrapper keeps the pure prefix,
/// diverts at the first block that calls out or stores outside the
/// activation, and drops phi inputs from removed blocks.
#[test]
fn leaf_split_keeps_pure_prefix() {
    let f = "define internal i64 @m_f1r(ptr %th, i64 %self, i64 %blk, i64 %data, i64 %a0) {\n\
entry:\n  %fr = alloca i64\n  %g = getelementptr inbounds i64, ptr %fr, i64 0\n  store i64 1, ptr %g\n  %c = icmp slt i64 %a0, 5\n  br i1 %c, label %leaf, label %rec, !prof !2\n\
rec:\n  store ptr %fr, ptr %th\n  %r = call i64 @m_f1r(ptr %th, i64 %self, i64 %blk, i64 %data, i64 %a0)\n  br label %join\n\
leaf:\n  br label %join\n\
join:\n  %v = phi i64 [ %r, %rec ], [ %a0, %leaf ]\n  ret i64 %v\n}\n";
    let w = crate::emit::leaf_split(f, "@m_f1r", "(ptr %th, i64 %self, i64 %blk, i64 %data, i64 %a0)").expect("split");
    assert!(w.contains("label %leaf, label %leafdivert"), "{w}");
    assert!(w.contains("%v = phi i64 [ %a0, %leaf ]"), "{w}");
    assert!(!w.contains("rec:") && !w.contains("store ptr %fr, ptr %th"), "{w}");
    assert!(w.contains("tail call i64 @m_f1rc(ptr %th"), "{w}");
    // an entry that stores outside the activation is not split
    let g = f.replace("store i64 1, ptr %g", "store i64 1, ptr %th");
    assert!(crate::emit::leaf_split(&g, "@m_f1r", "(ptr %th)").is_none());
}
