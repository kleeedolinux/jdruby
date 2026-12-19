use crate::*;

static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn th() -> &'static mut Thread {
    crate::init(vec![])
}
fn i(n: i64) -> Value {
    Value::fixnum(n)
}
fn s(x: &str) -> Value {
    str_from(x)
}
fn send(r: Value, m: &str, a: &[Value]) -> Value {
    let th = main_thread();
    match call(th, r, intern(m), a) {
        Ok(v) => v,
        Err(_) => {
            let e = th.clear_pending();
            panic!("{}#{} raised {}", inspect_str(th, r).unwrap_or_default(), m, format_exception(th, e));
        }
    }
}
fn insp(v: Value) -> String {
    let th = main_thread();
    inspect_str(th, v).unwrap()
}
fn err_msg(r: Value, m: &str, a: &[Value]) -> (String, String) {
    let th = main_thread();
    assert!(call(th, r, intern(m), a).is_err(), "{} should raise", m);
    let e = th.clear_pending();
    (class_name(obj_class(e)), exc_message(th, e))
}
fn eval_str(v: Value) -> String {
    let th = main_thread();
    str_lossy(to_s(th, v).unwrap())
}

#[test]
fn io_alias_cannot_close_a_replacement_descriptor() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _th = th();
    let _roots = root_scope();
    let file = vm().c.file;
    let io = vm().c.io;
    let path = root(s("/dev/null"));
    let mode = root(s("r+"));
    let original = root(send(file, "open", &[path, mode]));
    let fd = send(original, "fileno", &[]);
    let alias = root(send(io, "for_fd", &[fd]));
    let other = root(send(io, "for_fd", &[fd]));
    send(alias, "close", &[]);
    let replacement = root(send(file, "open", &[path, mode]));
    assert_eq!(send(replacement, "fileno", &[]), fd);
    // Even an identical file and fd number belong to a new generation.
    send(original, "close", &[]);
    send(other, "close", &[]);
    assert_eq!(send(replacement, "syswrite", &[s("x")]), i(1));
    send(replacement, "close", &[]);

    let owner = root(send(file, "open", &[path, mode]));
    let alias = root(send(io, "for_fd", &[send(owner, "fileno", &[])]));
    send(owner, "autoclose=", &[Value::FALSE]);
    send(owner, "close", &[]);
    assert_eq!(send(alias, "syswrite", &[s("x")]), i(1));
    send(alias, "close", &[]);
}

#[test]
fn tls_reopen_detaches_the_old_handle() {
    use std::os::fd::IntoRawFd;
    use std::os::unix::net::UnixStream;

    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let th = th();
    let _roots = root_scope();
    crate::tls::define(th).unwrap();
    let tls = const_get_own(vm().c.object, intern("JDTLS")).unwrap();
    let pair = || {
        let (a, b) = UnixStream::pair().unwrap();
        let io = root(crate::io::new_io_fd(vm().c.io, a.into_raw_fd(), true, true, None));
        crate::io::io(io).unwrap().own_descriptors();
        (io, b)
    };
    let (socket, _peer) = pair();
    let (replacement, mut other_peer) = pair();
    let handle = root(send(tls, "new", &[socket, s("localhost"), Value::FALSE, Value::NIL, Value::NIL]));
    assert_eq!(send(tls, "attached?", &[handle, socket]), Value::TRUE);
    let fd = send(socket, "fileno", &[]);
    send(socket, "reopen", &[replacement]);
    assert_eq!(send(socket, "fileno", &[]), fd);
    assert_eq!(send(tls, "attached?", &[handle, socket]), Value::FALSE);
    assert_eq!(err_msg(tls, "handshake", &[handle, Value::TRUE]).0, "IOError");
    send(tls, "close", &[handle]);
    send(replacement, "close", &[]);
    other_peer.set_nonblocking(true).unwrap();
    let mut byte = [0u8];
    use std::io::Read;
    assert_eq!(other_peer.read(&mut byte).unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    assert_eq!(send(socket, "syswrite", &[s("x")]), i(1));
    assert_eq!(other_peer.read(&mut byte).unwrap(), 1);
    assert_eq!(&byte, b"x");
    send(socket, "close", &[]);
}

#[test]
fn inspect_formats() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let th = th();
    let h = hash_new();
    hash_set(th, h, intern("a"), i(1)).unwrap();
    hash_set(th, h, s("b"), i(2)).unwrap();
    hash_set(th, h, i(3), ary_new(vec![Value::NIL, Value::TRUE])).unwrap();
    assert_eq!(insp(h), r#"{a: 1, "b" => 2, 3 => [nil, true]}"#);
    assert_eq!(insp(intern("foo bar")), r#":"foo bar""#);
    assert_eq!(insp(intern("foo?")), ":foo?");
    assert_eq!(insp(intern("+")), ":+");
    assert_eq!(insp(s("a\tb\u{e9}\0")), r#""a\tbé\u0000""#);
    assert_eq!(insp(range_new(i(1), i(2), false)), "1..2");
    assert_eq!(insp(range_new(i(1), Value::NIL, true)), "1...");
    assert_eq!(insp(float_new(1e20)), "1.0e+20");
    assert_eq!(insp(float_new(2.5)), "2.5");
    let o = new_object(vm().c.object);
    assert!(insp(o).starts_with("#<Object:0x"));
    let big = send(i(2), "**", &[i(100)]);
    assert_eq!(insp(big), "1267650600228229401496703205376");
    let r = send(i(1), "/", &[i(3)]);
    assert_eq!(insp(r), "0");
    let q = send(i(2), "**", &[i(-1)]);
    assert_eq!(insp(q), "(1/2)");
}

#[test]
fn error_messages() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let th = th();
    assert_eq!(err_msg(i(1), "zork", &[]), ("NoMethodError".into(), "undefined method 'zork' for an instance of Integer".into()));
    assert_eq!(err_msg(Value::NIL, "zork", &[]).1, "undefined method 'zork' for nil");
    let oc = vm().c.object;
    assert_eq!(err_msg(oc, "zork", &[]).1, "undefined method 'zork' for class Object");
    assert_eq!(err_msg(i(1), "+", &[s("a")]), ("TypeError".into(), "String can't be coerced into Integer".into()));
    assert_eq!(err_msg(i(1), "/", &[i(0)]), ("ZeroDivisionError".into(), "divided by 0".into()));
    let a = ary_new(vec![]);
    assert_eq!(err_msg(a, "fetch", &[i(3)]).1, "index 3 outside of array bounds: 0...0");
    let h = hash_new();
    assert_eq!(err_msg(h, "fetch", &[intern("x")]), ("KeyError".into(), "key not found: :x".into()));
    let fs = freeze(s("a"));
    assert_eq!(err_msg(fs, "<<", &[s("b")]), ("FrozenError".into(), "can't modify frozen String: \"a\"".into()));
    let k = vm().c.kernel;
    assert_eq!(err_msg(k, "Integer", &[s("x")]).1, "invalid value for Integer(): \"x\"");
    assert_eq!(err_msg(i(1), "<", &[s("a")]).1, "comparison of Integer with String failed");
}

#[test]
fn strings() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let th = th();
    let x = s("Hello, World");
    let r = send(x, "upcase", &[]);
    assert_eq!(str_lossy(r), "HELLO, WORLD");
    let parts = send(x, "split", &[s(", ")]);
    assert_eq!(insp(parts), r#"["Hello", "World"]"#);
    let re = send(vm().c.regexp, "new", &[s("o(.)")]);
    let g = send(x, "gsub", &[re, s("0\\1")]);
    assert_eq!(str_lossy(g), "Hell0, W0rld");
    let m = send(x, "=~", &[re]);
    assert_eq!(m, i(4));
    let f = send(s("%05.2f|%-4s|%x|%+d"), "%", &[ary_new(vec![float_new(3.14159), s("ab"), i(255), i(5)])]);
    assert_eq!(str_lossy(f), "03.14|ab  |ff|+5");
    assert_eq!(str_lossy(send(s("az"), "succ", &[])), "ba");
    assert_eq!(str_lossy(send(s("zz"), "succ", &[])), "aaa");
    assert_eq!(str_lossy(send(s("hello"), "tr", &[s("el"), s("ip")])), "hippo");
    assert_eq!(send(s("héllo"), "length", &[]), i(5));
    assert_eq!(str_lossy(send(s("héllo"), "[]", &[i(1)])), "é");
    assert_eq!(str_lossy(send(s("  x "), "strip", &[])), "x");
    let sc = send(s("a1b22c333"), "scan", &[send(vm().c.regexp, "new", &[s("\\d+")])]);
    assert_eq!(insp(sc), r#"["1", "22", "333"]"#);
    assert_eq!(str_lossy(send(s("abc"), "center", &[i(7), s("*")])), "**abc**");
}

#[test]
fn arrays_hashes_enumerable() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let th = th();
    let a = ary_new(vec![i(3), i(1), i(2)]);
    assert_eq!(insp(send(a, "sort", &[])), "[1, 2, 3]");
    assert_eq!(send(a, "sum", &[]), i(6));
    assert_eq!(send(a, "max", &[]), i(3));
    let r = range_new(i(1), i(10), false);
    let ev = send(r, "each_slice", &[i(3)]);
    let ea = send(ev, "to_a", &[]);
    assert_eq!(insp(ea), "[[1, 2, 3], [4, 5, 6], [7, 8, 9], [10]]");
    let even = sym_to_proc(intern("even?"));
    let sel = call_blk(th, r, intern("select"), &[], even).unwrap();
    assert_eq!(insp(sel), "[2, 4, 6, 8, 10]");
    let t = call_blk(th, ary_new(vec![s("a"), s("b"), s("a")]), intern("tally"), &[], Value::NIL).unwrap();
    assert_eq!(insp(t), r#"{"a" => 2, "b" => 1}"#);
    let g = call_blk(th, r, intern("group_by"), &[], sym_to_proc(intern("odd?"))).unwrap();
    assert_eq!(insp(g), "{true => [1, 3, 5, 7, 9], false => [2, 4, 6, 8, 10]}");
    assert_eq!(send(r, "sum", &[]), i(55));
    let fl = send(ary_new(vec![i(1), ary_new(vec![i(2), ary_new(vec![i(3)])])]), "flatten", &[]);
    assert_eq!(insp(fl), "[1, 2, 3]");
    let z = send(ary_new(vec![i(1), i(2)]), "zip", &[ary_new(vec![s("a"), s("b")])]);
    assert_eq!(insp(z), r#"[[1, "a"], [2, "b"]]"#);
    let j = send(ary_new(vec![i(1), s("x"), Value::NIL]), "join", &[s("-")]);
    assert_eq!(str_lossy(j), "1-x-");
    let e = send(ary_new(vec![i(1), i(2), i(3)]), "each", &[]);
    assert_eq!(send(e, "next", &[]), i(1));
    assert_eq!(send(e, "next", &[]), i(2));
    let mi = send(ary_new(vec![i(5), i(3), i(9)]), "min", &[i(2)]);
    assert_eq!(insp(mi), "[3, 5]");
    let st = send(vm().c.struct_, "new", &[intern("a"), intern("b")]);
    let sv = send(st, "new", &[i(1), i(2)]);
    assert_eq!(insp(sv), "#<struct a=1, b=2>");
    assert_eq!(send(sv, "b", &[]), i(2));
    let lz = send(range_new(i(1), Value::NIL, false), "lazy", &[]);
    let lz2 = call_blk(th, lz, intern("map"), &[], sym_to_proc(intern("succ"))).unwrap();
    let f3 = send(lz2, "first", &[i(3)]);
    assert_eq!(insp(f3), "[2, 3, 4]");
}

#[test]
fn numeric_semantics() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let th = th();
    assert_eq!(send(i(7), "/", &[i(-2)]), i(-4));
    assert_eq!(send(i(-7), "%", &[i(3)]), i(2));
    assert_eq!(eval_str(send(float_new(1.0), "/", &[i(3)])), "0.3333333333333333");
    assert_eq!(eval_str(send(float_new(2.675), "round", &[i(2)])), "2.68");
    assert_eq!(send(float_new(2.5), "round", &[]), i(3));
    assert_eq!(eval_str(send(i(255), "to_s", &[i(2)])), "11111111");
    let big = send(i(10), "**", &[i(30)]);
    let back = send(big, "/", &[send(i(10), "**", &[i(29)])]);
    assert_eq!(back, i(10));
    assert_eq!(send(i(10), "gcd", &[i(4)]), i(2));
    assert_eq!(eval_str(send(float_new(1e100), "to_s", &[])), "1.0e+100");
    assert_eq!(send(i(3), "<=>", &[float_new(3.5)]), i(-1));
    let k = vm().c.kernel;
    assert_eq!(send(k, "Integer", &[s("0x1A")]), i(26));
    assert_eq!(send(k, "Integer", &[s(" 1_000 ")]), i(1000));
}

#[test]
fn exceptions_and_backtrace_labels() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let th = th();
    let e = exc_new(vm().c.runtime_error, "boom");
    assert_eq!(insp(e), "#<RuntimeError: boom>");
    let m = send(e, "message", &[]);
    assert_eq!(str_lossy(m), "boom");
    let k = vm().c.kernel;
    assert!(call(th, k, intern("raise"), &[vm().c.argument_error, s("bad")]).is_err());
    let p = th.clear_pending();
    assert!(is_a(p, vm().c.standard_error));
    assert_eq!(exc_message(th, p), "bad");
    let bt = ivar_get(p, sym::IV_BT);
    assert!(is_array(bt));
    // catch/throw through a native block
    let tag = intern("done");
    fn thrower(th: &mut Thread, _p: Value, _a: &[Value], _b: Value) -> R {
        let k = vm().c.kernel;
        call(th, k, intern("throw"), &[intern("done"), Value::fixnum(42)])
    }
    let blk = native_proc(thrower, Value::NIL, -1, false);
    let r = call_blk(th, k, intern("catch"), &[tag], blk).unwrap();
    assert_eq!(r, i(42));
    assert_eq!(err_msg(k, "throw", &[intern("nope")]), ("UncaughtThrowError".into(), "uncaught throw :nope".into()));
    let fe = format_exception(th, exc_new(vm().c.type_error, "tt"));
    assert_eq!(fe, "tt (TypeError)\n");
}

#[test]
fn classes_and_modules() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let th = th();
    let cm = vm().c.comparable;
    let ints = send(vm().c.integer, "ancestors", &[]);
    assert_eq!(insp(ints), "[Integer, Numeric, Comparable, Object, Kernel, BasicObject]");
    assert_eq!(send(vm().c.integer, "include?", &[cm]), Value::TRUE);
    let c = send(vm().c.class, "new", &[]);
    const_set(vm().c.object, intern("CoreTestK"), c);
    assert_eq!(insp(c), "CoreTestK");
    send(c, "attr_accessor", &[intern("x")]);
    let o = send(c, "new", &[]);
    send(o, "x=", &[i(5)]);
    assert_eq!(send(o, "x", &[]), i(5));
    assert!(insp(o).ends_with(" @x=5>"));
    assert_eq!(send(o, "respond_to?", &[intern("x")]), Value::TRUE);
    let sc = send(o, "singleton_class", &[]);
    assert!(insp(sc).starts_with("#<Class:#<CoreTestK:0x"));
    let mo = send(i(1), "method", &[intern("+")]);
    assert_eq!(send(mo, "call", &[i(2)]), i(3));
    assert_eq!(insp(mo), "#<Method: Integer#+(_)>");
}

// ---- compiled-code protocol, emulated with hand-written JdFn functions ----
static FILE: &[u8] = b"t.rb";
static M_NAME: &[u8] = b"each2";
fn meta(name: &'static [u8], kind: FuncKind, req: u32) -> &'static FuncMeta {
    Box::leak(Box::new(FuncMeta {
        name: StrRef { ptr: name.as_ptr(), len: name.len() },
        file: Box::leak(Box::new(StrRef { ptr: FILE.as_ptr(), len: FILE.len() })),
        line: 1,
        kind,
        params: ParamSpec { req, opt: 0, post: 0, rest_slot: -1, kw_names: std::ptr::null(), kw_count: 0, kw_required: 0, kwrest_slot: -1, block_slot: -1, flags: 0 },
        env_slots: 0,
        env_names: std::ptr::null(),
        flags: 0,
        param_names: std::ptr::null(),
        parent: std::ptr::null(),
    }))
}
static mut META_M: *const FuncMeta = std::ptr::null();
static mut META_B: *const FuncMeta = std::ptr::null();
static mut META_T: *const FuncMeta = std::ptr::null();
fn frame(th: *mut ThreadHead, s: Value, data: Value, blk: Value, meta: *const FuncMeta, line: u32) -> Frame {
    Frame { prev: unsafe { (*th).frame }, self_: s, data, blk, env: Value::NIL, meta, line, flags: 0, specials: Value::NIL }
}
// def each2; yield 1; yield 2; :done; end
unsafe extern "C" fn c_each2(th: *mut ThreadHead, s: Value, _n: usize, _a: *const Value, blk: Value, data: Value) -> Value {
    let mut fr = frame(th, s, data, blk, META_M, 2);
    (*th).frame = &mut fr;
    let mut r = Value::NIL;
    for x in [1, 2] {
        let v = Value::fixnum(x);
        r = jd_rt_yield(th, &mut fr, 1, &v, 0);
        if r.is_undef() {
            break;
        }
    }
    (*th).frame = fr.prev;
    if r.is_undef() { r } else { intern("done") }
}
// { |x| break x * 10 if x == 2; raise "never" if x > 2 }
unsafe extern "C" fn c_block(th: *mut ThreadHead, s: Value, n: usize, a: *const Value, blk: Value, data: Value) -> Value {
    let mut fr = frame(th, s, data, blk, META_B, 5);
    (*th).frame = &mut fr;
    let mut locals = [Value::NIL; 1];
    let mut r = jd_rt_bind_args(th, &mut fr, META_B, n, a, locals.as_mut_ptr());
    if !r.is_undef() {
        r = if locals[0] == Value::fixnum(2) { jd_rt_throw(th, &mut fr, THROW_BREAK, Value::fixnum(20)) } else { Value::NIL };
    }
    (*th).frame = fr.prev;
    r
}
// top: Obj.new.each2 { ... }  => 20
unsafe extern "C" fn c_top(th: *mut ThreadHead, s: Value, _n: usize, _a: *const Value, blk: Value, data: Value) -> Value {
    let mut fr = frame(th, s, data, blk, META_T, 7);
    (*th).frame = &mut fr;
    let name = intern("each2");
    let m = jd_rt_def_method(th, &mut fr, name, c_each2, META_M);
    assert_eq!(m, name);
    let b = jd_rt_make_proc(th, &mut fr, c_block, META_B, Value::NIL, 0);
    let mut cc = CallCache { words: [0; 4] };
    let mut r = jd_rt_send(th, s, name, 0, std::ptr::null(), b, CALL_FCALL, &mut cc);
    if r.is_undef() {
        r = jd_rt_catch(th, &mut fr, THROW_BREAK);
    }
    (*th).frame = fr.prev;
    r
}
// def boom; raise ArgumentError, "bad"; end, called from top
unsafe extern "C" fn c_boom(th: *mut ThreadHead, s: Value, _n: usize, _a: *const Value, blk: Value, data: Value) -> Value {
    let mut fr = frame(th, s, data, blk, META_M, 12);
    (*th).frame = &mut fr;
    let k = vm().c.kernel;
    let args = [vm().c.argument_error, str_from("bad")];
    let r = jd_rt_send(th, k, intern("raise"), 2, args.as_ptr(), Value::NIL, 0, std::ptr::null_mut());
    (*th).frame = fr.prev;
    r
}
unsafe extern "C" fn c_top2(th: *mut ThreadHead, s: Value, _n: usize, _a: *const Value, blk: Value, data: Value) -> Value {
    let mut fr = frame(th, s, data, blk, META_T, 20);
    (*th).frame = &mut fr;
    jd_rt_def_method(th, &mut fr, intern("boom"), c_boom, META_M);
    let r = jd_rt_send(th, s, intern("boom"), 0, std::ptr::null(), Value::NIL, CALL_FCALL, std::ptr::null_mut());
    (*th).frame = fr.prev;
    r
}

#[test]
fn compiled_protocol_break_and_backtrace() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let th = th();
    unsafe {
        META_M = meta(M_NAME, FuncKind::Method, 0);
        META_B = meta(b"", FuncKind::Block, 1);
        META_T = meta(b"<main>", FuncKind::Top, 0);
        let r = c_top(th.head_ptr(), vm().main_obj, 0, std::ptr::null(), Value::NIL, top_cref());
        assert_eq!(r, Value::fixnum(20), "break value");
        assert!(th.pending().is_nil());
        let r = c_top2(th.head_ptr(), vm().main_obj, 0, std::ptr::null(), Value::NIL, top_cref());
        assert!(r.is_undef());
        let e = jd_rt_exc_take(th.head_ptr());
        assert!(is_a(e, vm().c.argument_error));
        let rep = format_exception(th, e);
        assert_eq!(rep, "t.rb:12:in 'Object#boom': bad (ArgumentError)\n\tfrom t.rb:20:in '<main>'\n");
        assert_eq!(jd_rt_exc_match(th.head_ptr(), e, vm().c.standard_error), Value::TRUE);
        assert_eq!(jd_rt_exc_match(th.head_ptr(), e, vm().c.type_error), Value::FALSE);
    }
}
