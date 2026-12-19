//! BasicObject, Kernel, Object, main, NilClass, TrueClass, FalseClass.
use crate::io::{write_err, write_out};
use crate::util::*;
use jdruby_runtime::*;

fn caller_frame(th: &Thread) -> *mut Frame {
    let f = th.frame();
    if f.is_null() { f } else { unsafe { (*f).prev } }
}

// ---- output ------------------------------------------------------------------
/// Arrays whose elements `puts` is writing (recursion guard; one VM thread).
static mut PUTS_SEEN: Vec<u64> = Vec::new();
fn puts_val(th: &mut Thread, v: Value, out: &mut Vec<u8>, depth: usize) -> R<()> {
    let start = out.len();
    if is_string(v) {
        out.extend_from_slice(&rstr(v).s);
    } else if is_array(v) {
        // CRuby io_puts_ary runs under rb_exec_recursive: an Array already being
        // written prints "[...]" (compat7: core/io/puts_spec recursive array)
        let seen = unsafe { &mut *(&raw mut PUTS_SEEN) };
        if depth > 2_000 || seen.contains(&v.bits()) || crate::array::in_inspect(v) {
            out.extend_from_slice(b"[...]\n");
            return Ok(());
        }
        seen.push(v.bits());
        let n = ary(v).len();
        let mut r = Ok(());
        for i in 0..n {
            let x = match ary(v).get(i) {
                Some(x) => *x,
                None => break,
            };
            r = puts_val(th, x, out, depth + 1);
            if r.is_err() {
                break;
            }
        }
        let seen = unsafe { &mut *(&raw mut PUTS_SEEN) };
        if let Some(p) = seen.iter().rposition(|&b| b == v.bits()) {
            seen.remove(p);
        }
        return r;
    } else if let Some(a) = if v.is_heap() && !is_string(v) { check_ary(th, v)? } else { None } {
        return puts_val(th, a, out, depth);
    } else {
        let s = to_s(th, v)?;
        out.extend_from_slice(&rstr(s).s);
    }
    if out.len() == start || out.last() != Some(&b'\n') {
        out.push(b'\n');
    }
    Ok(())
}
pub fn puts_bytes(th: &mut Thread, a: &[Value]) -> R<Vec<u8>> {
    let mut out = Vec::new();
    if a.is_empty() {
        out.push(b'\n');
    }
    for &v in a {
        puts_val(th, v, &mut out, 0)?;
    }
    Ok(out)
}
fn k_puts(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    // CRuby rb_f_puts forwards to $stdout.puts: a redefined puts (mocks, wrappers) sees it
    let so = gvar_raw("$stdout");
    let pm = intern("puts");
    let mine = find_method(class_of(so), pm);
    if mine.is_some() && mine != find_method(vm().c.io, pm) {
        return call(th, so, pm, a);
    }
    let out = puts_bytes(th, a)?;
    write_out(th, &out)?;
    Ok(Value::NIL)
}
/// Kernel#print = $stdout.print: no arguments prints $_; $, between arguments, $\ after
/// (cg25: `-l` sets $\, so `print` must honour it)
fn k_print(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let mut out = Vec::new();
    let ofs = gvar_raw("$,");
    let line;
    let a = if a.is_empty() {
        line = [last_line(th)];
        &line[..]
    } else {
        a
    };
    for (k, &v) in a.iter().enumerate() {
        if k > 0 && !ofs.is_nil() {
            let s = to_s(th, ofs)?;
            out.extend_from_slice(&rstr(s).s);
        }
        let s = to_s(th, v)?;
        out.extend_from_slice(&rstr(s).s);
    }
    let ors = gvar_raw("$\\");
    if !ors.is_nil() {
        let s = to_s(th, ors)?;
        out.extend_from_slice(&rstr(s).s);
    }
    write_out(th, &out)?;
    Ok(Value::NIL)
}
fn k_p(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let mut out = Vec::new();
    for &v in a {
        out.extend_from_slice(&inspect_bytes(th, v)?);
        out.push(b'\n');
    }
    write_out(th, &out)?;
    if let Some(io) = crate::io::io(gvar_raw("$stdout")) {
        io.flush().map_err(|e| crate::exception::raise_errno_at(th, e, "", "<STDOUT>"))?;
    }
    Ok(match a.len() {
        0 => Value::NIL,
        1 => a[0],
        _ => ary_new(a.to_vec()),
    })
}

// ---- conversions ------------------------------------------------------------------
/// `exception:` keyword of Integer()/Float()/Rational()/Complex(): true (default) or false.
pub fn exception_kw(th: &mut Thread, kw: Option<Value>) -> R<bool> {
    match kw_get(th, kw, "exception")? {
        None => Ok(true),
        Some(v) if v == Value::TRUE => Ok(true),
        Some(v) if v == Value::FALSE => Ok(false),
        Some(v) => {
            let i = inspect_str(th, v)?;
            Err(th.arg_error(format!("expected true or false as exception: {}", i)))
        }
    }
}
pub fn parse_int_strict(s: &str, base: u32) -> Option<Value> {
    let t = s.trim_matches(|c: char| c.is_ascii_whitespace());
    if t.is_empty() || t.contains("__") || t.starts_with('_') || t.ends_with('_') {
        return None;
    }
    let body = t.trim_start_matches(['+', '-']);
    if body.starts_with('_') || t.len() - body.len() > 1 {
        return None;
    }
    let ok = body.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !ok {
        return None;
    }
    // radix prefixes are case-insensitive ("0X10", "-0B1", "0O7")
    let bb = body.as_bytes();
    // base 10 accepts its own "0d" prefix (CRuby rb_int_parse_cstr)
    if base == 10 && bb.len() > 2 && bb[0] == b'0' && matches!(bb[1], b'd' | b'D') && bb[2] != b'_' {
        let sign = &t[..t.len() - body.len()];
        return parse_int(&format!("{}{}", sign, &body[2..]), 10).map(int_from_big);
    }
    if bb.len() >= 2 && bb[0] == b'0' && matches!(bb[1], b'X' | b'B' | b'O' | b'D') {
        let sign = &t[..t.len() - body.len()];
        let fixed = format!("{}0{}{}", sign, (bb[1] as char).to_ascii_lowercase(), &body[2..]);
        return parse_int(&fixed, base).map(int_from_big);
    }
    parse_int(t, base).map(int_from_big)
}
fn k_integer(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    let exc = crate::kernel::exception_kw(th, kw)?;
    check_args(th, &a, 1, 2)?;
    let v = a[0];
    let base = if a.len() > 1 && !a[1].is_nil() { expect_int(th, a[1])? } else { 0 };
    if base == 1 || base > 36 || base < -36 {
        return Err(th.arg_error(format!("invalid radix {}", base)));
    }
    let base = base.unsigned_abs() as u32;
    let r = (|| -> R<Option<Value>> {
        if is_string(v) {
            return Ok(parse_int_strict(&str_lossy(v), base));
        }
        if a.len() > 1 {
            return Err(th.arg_error("base specified for non string value"));
        }
        if is_integer(v) {
            return Ok(Some(v));
        }
        if is_float(v) {
            let f = float_val(v);
            return match f64_to_int(f) {
                Some(i) => Ok(Some(i)),
                None => Err(th.raise(vm().c.float_domain_error, float_to_s(f))),
            };
        }
        if v.is_nil() {
            return Err(th.type_error("can't convert nil into Integer"));
        }
        // CRuby rb_convert_to_integer: to_int (if it gives an Integer), then to_str
        // (parsed as a String), then to_i (which must give an Integer)
        if let Some(i) = call_opt(th, v, sym::TO_INT, &[])? {
            if is_integer(i) {
                return Ok(Some(i));
            }
        }
        if let Some(s) = call_opt(th, v, sym::TO_STR, &[])? {
            if is_string(s) {
                return Ok(parse_int_strict(&str_lossy(s), base));
            }
        }
        let cn = class_name(obj_class(v));
        match call_opt(th, v, sym::TO_I, &[])? {
            Some(i) if is_integer(i) => Ok(Some(i)),
            Some(i) => Err(th.type_error(format!("can't convert {} to Integer ({}#to_i gives {})", cn, cn, class_name(obj_class(i))))),
            None => Err(th.type_error(format!("can't convert {} into Integer", cn))),
        }
    })();
    match r {
        Ok(Some(i)) => Ok(i),
        Ok(None) if !exc => Ok(Value::NIL),
        Ok(None) => {
            let ins = str_inspect(v);
            Err(th.arg_error(format!("invalid value for Integer(): {}", ins)))
        }
        Err(e) => {
            if exc {
                Err(e)
            } else {
                th.clear_pending();
                Ok(Value::NIL)
            }
        }
    }
}
/// Kernel#Float string syntax (CRuby rb_cstr_to_dbl, strict): optional sign, decimal digits
/// with single underscores between digits, optional `.digits` (".5" allowed, "5." not),
/// optional exponent; or a hexadecimal `0x` mantissa with optional `.hex` and `p` exponent.
pub fn parse_float_strict(s: &str) -> Option<f64> {
    let t = s.trim_matches(|c: char| c.is_ascii_whitespace());
    let b = t.as_bytes();
    let mut i = 0;
    let neg = match b.first() {
        Some(b'-') => { i += 1; true }
        Some(b'+') => { i += 1; false }
        _ => false,
    };
    // digits with '_' only between two digits; returns the digits without '_'
    let digits = |i: &mut usize, hex: bool| -> Option<String> {
        let ok = |c: u8| if hex { c.is_ascii_hexdigit() } else { c.is_ascii_digit() };
        let mut out = String::new();
        while *i < b.len() {
            let c = b[*i];
            if ok(c) {
                out.push(c as char);
                *i += 1;
            } else if c == b'_' && !out.is_empty() && *i + 1 < b.len() && ok(b[*i + 1]) {
                *i += 1;
            } else {
                break;
            }
        }
        Some(out)
    };
    if b.len() > i + 1 && b[i] == b'0' && (b[i + 1] == b'x' || b[i + 1] == b'X') {
        i += 2;
        let int = digits(&mut i, true)?;
        let mut frac = String::new();
        if i < b.len() && b[i] == b'.' {
            i += 1;
            frac = digits(&mut i, true)?;
            if frac.is_empty() {
                return None;
            }
        }
        if int.is_empty() && frac.is_empty() {
            return None;
        }
        let mut exp: i32 = 0;
        if i < b.len() && (b[i] == b'p' || b[i] == b'P') {
            i += 1;
            let eneg = match b.get(i) {
                Some(b'-') => { i += 1; true }
                Some(b'+') => { i += 1; false }
                _ => false,
            };
            let e = digits(&mut i, false)?;
            if e.is_empty() {
                return None;
            }
            exp = e.parse::<i32>().unwrap_or(i32::MAX / 2);
            if eneg {
                exp = -exp;
            }
        }
        if i != b.len() {
            return None;
        }
        let mut m = 0f64;
        for c in int.chars().chain(frac.chars()) {
            m = m * 16.0 + c.to_digit(16).unwrap() as f64;
        }
        let v = m * 2f64.powi(exp - 4 * frac.len() as i32);
        return Some(if neg { -v } else { v });
    }
    let int = digits(&mut i, false)?;
    let mut txt = int.clone();
    if i < b.len() && b[i] == b'.' {
        i += 1;
        let frac = digits(&mut i, false)?;
        // 3.4+: "1." and "1.e5" are allowed, a lone "." is not
        if frac.is_empty() && int.is_empty() {
            return None;
        }
        txt.push('.');
        txt.push_str(if frac.is_empty() { "0" } else { &frac });
    } else if int.is_empty() {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        txt.push('e');
        match b.get(i) {
            Some(b'-') => { txt.push('-'); i += 1; }
            Some(b'+') => i += 1,
            _ => {}
        }
        let e = digits(&mut i, false)?;
        if e.is_empty() {
            return None;
        }
        txt.push_str(&e);
    }
    if i != b.len() {
        return None;
    }
    let v: f64 = if txt.starts_with('.') { format!("0{}", txt) } else { txt }.parse().ok()?;
    Some(if neg { -v } else { v })
}
fn k_float(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    let exc = crate::kernel::exception_kw(th, kw)?;
    check_args(th, &a, 1, 1)?;
    let v = a[0];
    if is_string(v) {
        return match parse_float_strict(&str_lossy(v)) {
            Some(f) => Ok(float_new(f)),
            None if !exc => Ok(Value::NIL),
            None => {
                let ins = str_inspect(v);
                Err(th.arg_error(format!("invalid value for Float(): {}", ins)))
            }
        };
    }
    // rb_convert_type(Float): the Float itself / the object #to_f returned
    if is_float(v) {
        return Ok(v);
    }
    if v.is_heap() && !is_integer(v) && !is_string(v) && respond_to(v, intern("to_f"), true) && !is_a(v, vm().c.numeric) {
        match call_str(th, v, "to_f", &[]) {
            Ok(f) if is_float(f) => return Ok(f),
            Ok(f) => {
                let (a1, a2) = (class_name(obj_class(v)), class_name(obj_class(f)));
                let e = th.type_error(format!("can't convert {} to Float ({}#to_f gives {})", a1, a1, a2));
                if exc {
                    return Err(e);
                }
                th.clear_pending();
                return Ok(Value::NIL);
            }
            Err(e) => {
                if exc {
                    return Err(e);
                }
                th.clear_pending();
                return Ok(Value::NIL);
            }
        }
    }
    match expect_f64(th, v) {
        Ok(f) => Ok(float_new(f)),
        Err(e) => {
            if exc {
                Err(e)
            } else {
                th.clear_pending();
                Ok(Value::NIL)
            }
        }
    }
}
fn k_string(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let v = a[0];
    if is_string(v) {
        return Ok(v);
    }
    let cn = |v: Value| class_name(obj_class(v));
    if let Some(s) = call_opt(th, v, sym::TO_STR, &[])? {
        if is_string(s) {
            return Ok(s);
        }
        if !s.is_nil() {
            return Err(th.type_error(format!("can't convert {} to String ({}#to_str gives {})", cn(v), cn(v), cn(s))));
        }
    }
    // rb_check_funcall: a redefined #respond_to? answering false means "no #to_s";
    // a NoMethodError from a missing #to_s is a conversion failure (TypeError)
    let rt = intern("respond_to?");
    let k = class_of(v);
    let custom_rt = find_method(k, rt) != find_method(vm().c.object, rt);
    if custom_rt && !call(th, v, rt, &[sym::TO_S, Value::TRUE])?.truthy() {
        return Err(th.type_error(format!("can't convert {} into String", cn(v))));
    }
    let r = if custom_rt || find_method(k, sym::TO_S).is_none() {
        if find_method(k, sym::TO_S).is_some() {
            Some(call(th, v, sym::TO_S, &[])?)
        } else {
            // check_funcall_missing: #method_missing, a NoMethodError from it means "none"
            match call(th, v, intern("method_missing"), &[sym::TO_S]) {
                Ok(x) => Some(x),
                Err(e) => {
                    let p = th.pending();
                    if is_exception(p) && is_a(p, vm().c.no_method_error) {
                        th.clear_pending();
                        None
                    } else {
                        return Err(e);
                    }
                }
            }
        }
    } else {
        call_opt(th, v, sym::TO_S, &[])?
    };
    let Some(s) = r else {
        return Err(th.type_error(format!("can't convert {} into String", cn(v))));
    };
    if !is_string(s) {
        return Err(th.type_error(format!("can't convert {} to String ({}#to_s gives {})", cn(v), cn(v), cn(s))));
    }
    Ok(s)
}
fn k_array(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let v = a[0];
    if v.is_nil() {
        return Ok(ary_new(vec![]));
    }
    if let Some(x) = check_ary(th, v)? {
        return Ok(x);
    }
    if let Some(x) = call_opt(th, v, sym::TO_A, &[])? {
        if is_array(x) {
            return Ok(x);
        }
        // compat11: rb_check_to_array: a non-nil non-Array result is a TypeError
        if !x.is_nil() {
            let (c, xc) = (class_name(obj_class(v)), class_name(obj_class(x)));
            return Err(th.type_error(format!("can't convert {} to Array ({}#to_a gives {})", c, c, xc)));
        }
    }
    Ok(ary_new(vec![v]))
}
fn k_hash(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let v = a[0];
    if v.is_nil() || is_array(v) && ary(v).is_empty() {
        return Ok(hash_new());
    }
    match check_hash(th, v)? {
        Some(h) => Ok(h),
        // object.c rb_Hash: "can't convert X into Hash" (not the implicit-conversion text;
        // dry-types constrained_spec). compat5
        None => Err(th.type_error(format!("can't convert {} into Hash", class_name(obj_class(v))))),
    }
}

// ---- raise / control ------------------------------------------------------------------
pub fn make_exception(th: &mut Thread, a: &[Value]) -> R {
    if a.is_empty() {
        let e = th.errinfo;
        if e.truthy() {
            return Ok(e);
        }
        return Ok(exc_new(vm().c.runtime_error, ""));
    }
    let first = a[0];
    let e = if is_string(first) {
        if a.len() > 1 {
            return Err(th.type_error("exception class/object expected"));
        }
        let e = new_object_kind(vm().c.runtime_error, Kind::Exception);
        call(th, e, sym::INITIALIZE, &[first])?;
        e
    } else {
        let r = match call_opt(th, first, sym::EXCEPTION, &a[1..a.len().min(2)])? {
            Some(r) => r,
            None => return Err(th.type_error("exception class/object expected")),
        };
        if !is_exception(r) {
            return Err(th.type_error("exception object expected"));
        }
        r
    };
    if a.len() > 2 && !a[2].is_nil() {
        // as Exception#set_backtrace: Strings leave backtrace_locations nil, Locations keep it
        call(th, e, intern("set_backtrace"), &[a[2]])?;
    }
    Ok(e)
}
fn k_raise(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let (mut a, kw) = kwargs(th, a);
    let cause = kw_get(th, kw, "cause")?;
    // eval.c rb_f_raise: only `cause:` is taken out; other keywords stay a
    // Hash argument (the message of `raise E, k: v`)
    if let Some(h) = kw {
        let rest = call(th, h, intern("dup"), &[])?;
        call(th, rest, intern("delete"), &[intern("cause")])?;
        if hash_len(rest) > 0 {
            a.push(rest);
        }
    }
    if cause.is_some() && a.is_empty() {
        return Err(th.arg_error("only cause is given with no arguments"));
    }
    if let Some(c) = cause {
        if !c.is_nil() && !is_exception(c) {
            return Err(th.type_error("exception object expected"));
        }
    }
    let e = make_exception(th, &a)?;
    // eval.c exc_setup_cause: a nil or self cause never replaces an existing one
    // (but still stops the automatic $! cause); a cycle raises ArgumentError
    if let Some(c) = cause {
        if c.is_nil() || c == e {
            if !ivar_defined(e, sym::IV_CAUSE) {
                ivar_set_raw(e, sym::IV_CAUSE, Value::NIL);
            }
        } else {
            let mut x = c;
            let mut guard = 0;
            while is_exception(x) && guard < 100_000 {
                guard += 1;
                if x == e {
                    return Err(th.arg_error("circular causes"));
                }
                x = ivar_get(x, sym::IV_CAUSE);
            }
            ivar_set_raw(e, sym::IV_CAUSE, c);
        }
    }
    Err(raise_value(th, e))
}
fn k_loop(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    if b.is_nil() {
        return enum_for(th, s, "loop", &[]);
    }
    loop {
        // a time-slice point like yield_ (call_proc has none): `loop { x += 1 }` must let
        // other threads run and take Thread#raise/Timeout (tests/stdlib/compat6_timeout_*.rb)
        let r = match sched_tick(th) {
            Ok(()) => call_proc(th, b, &[], Value::NIL),
            Err(e) => Err(e),
        };
        if let Err(e) = r {
            let p = th.pending();
            if is_exception(p) && is_a(p, vm().c.stop_iteration) {
                th.clear_pending();
                return Ok(ivar_get(p, sym::IV_RESULT));
            }
            return Err(e);
        }
    }
}
fn k_lambda(th: &mut Thread, _s: Value, _a: &[Value], b: Value) -> R {
    if b.is_nil() {
        return Err(th.arg_error("tried to create Proc object without a block"));
    }
    if rproc(b).lambda {
        return Ok(b);
    }
    if rproc(b).forwarded {
        return Err(th.arg_error("the lambda method requires a literal block"));
    }
    let p = proc_dup(b);
    rproc(p).lambda = true;
    Ok(p)
}
fn k_proc(th: &mut Thread, _s: Value, _a: &[Value], b: Value) -> R {
    if b.is_nil() {
        return Err(th.arg_error("tried to create Proc object without a block"));
    }
    Ok(b)
}
fn k_block_given(th: &mut Thread, _s: Value, _a: &[Value], _b: Value) -> R {
    Ok(bool_v(frame_block(caller_frame(th)).truthy()))
}
fn k_catch(th: &mut Thread, _s: Value, a: &[Value], b: Value) -> R {
    let tag = if a.is_empty() { new_object(vm().c.object) } else { a[0] };
    th.catch_tags.push(tag);
    // a throw out of a rescue clause skips its $! restore: restore it here (compat5)
    let errinfo = th.errinfo;
    let r = yield1(th, b, tag);
    th.catch_tags.pop();
    match r {
        Ok(v) => Ok(v),
        Err(e) => {
            if let Some(t) = pending_throw(th) {
                if t.kind == THROW_CATCH && t.tag == tag {
                    let v = t.val;
                    th.clear_pending();
                    th.errinfo = errinfo;
                    return Ok(v);
                }
            }
            Err(e)
        }
    }
}
fn k_throw(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 2)?;
    let tag = a[0];
    let val = arg(a, 1);
    if !th.catch_tags.iter().any(|&t| t == tag) {
        let ins = inspect_str(th, tag)?;
        let e = exc_new(vm().c.uncaught_throw_error, &format!("uncaught throw {}", ins));
        ivar_set_raw(e, sym::IV_TAG, tag);
        ivar_set_raw(e, sym::IV_VALUE, val);
        return Err(raise_value(th, e));
    }
    th.head.pending = throw_new(THROW_CATCH, std::ptr::null_mut(), Value::NIL, tag, val);
    Err(Exc)
}
fn exit_status(th: &mut Thread, v: Option<Value>, default: i64) -> R<i64> {
    Ok(match v {
        None => default,
        Some(Value::TRUE) => 0,
        Some(Value::FALSE) => 1,
        Some(x) => expect_int(th, x)?,
    })
}
fn k_exit(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let st = exit_status(th, argo(a, 0), 0)?;
    let e = exc_new(vm().c.system_exit, "exit");
    ivar_set_raw(e, sym::IV_STATUS, fix(st));
    Err(raise_value(th, e))
}
fn k_exit_bang(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let st = exit_status(th, argo(a, 0), 1)?;
    shutdown(th);
    // _exit, like CRuby: `exit` would run C++ static destructors (LLVM's)
    // under a JIT compiler thread that may still be compiling -> SIGABRT.
    extern "C" {
        fn fflush(f: *mut u8) -> i32;
        fn _exit(code: i32) -> !;
    }
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    unsafe {
        fflush(std::ptr::null_mut());
        _exit(st as i32)
    }
}
fn k_abort(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let msg = if a.is_empty() { String::new() } else { expect_string(th, a[0])? };
    if !msg.is_empty() {
        write_err(th, format!("{}\n", msg).as_bytes())?;
    }
    let e = exc_new(vm().c.system_exit, if msg.is_empty() { "exit" } else { &msg });
    ivar_set_raw(e, sym::IV_STATUS, fix(1));
    Err(raise_value(th, e))
}
fn k_at_exit(th: &mut Thread, _s: Value, _a: &[Value], b: Value) -> R {
    if b.is_nil() {
        return Err(th.arg_error("called without a block"));
    }
    // pinned procs (Fiber scheduler close, trap(:EXIT)) stay last, i.e. run first
    let v = &mut vm().at_exit;
    let mut n = v.len();
    while n > 0 && is_pinned(v[n - 1]) {
        n -= 1;
    }
    v.insert(n, b);
    Ok(b)
}
static mut PINNED: Vec<u64> = Vec::new();
fn is_pinned(p: Value) -> bool {
    unsafe { (*(&raw const PINNED)).contains(&p.0) }
}
/// Register an at_exit proc that runs before every handler registered with at_exit
/// (CRuby closes the Fiber scheduler and runs trap(:EXIT) before the end procs).
pub fn pin_at_exit(p: Value) {
    unsafe { (*(&raw mut PINNED)).push(p.0) };
    vm().at_exit.push(p);
}
fn k_require(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let n = path_arg(th, a[0])?;
    // a C-extension feature recorded as given (CRuby's boot-provided "enumerator.so" ...)
    if [".so", ".bundle", ".o"].iter().any(|e| n.ends_with(e)) {
        let lf = gvar_raw("$LOADED_FEATURES");
        if is_array(lf) && ary(lf).iter().any(|&x| is_string(x) && str_bytes(x) == n.as_bytes()) {
            return Ok(Value::FALSE);
        }
    }
    // `require "x.so"` / `"x.bundle"` names a C extension: map it to the built-in
    // feature `x` when jdruby provides one natively.
    for ext in [".so", ".bundle", ".o"] {
        if let Some(base) = n.strip_suffix(ext) {
            let key = format!("{}.so", base);
            if let Some(f) = vm().builtin_features.get(&key).copied() {
                return builtin_so(th, &key, f);
            }
            if vm().builtin_features.contains_key(base) {
                return Ok(bool_v(require(th, base)?));
            }
        }
    }
    // a C extension with no .rb wrapper in the stdlib (e.g. "strscan", "etc")
    if !n.ends_with(".rb") && !vm().builtin_features.contains_key(n.as_str()) {
        let key = format!("{}.so", n);
        if let Some(f) = vm().builtin_features.get(&key).copied() {
            if resolve_feature(&n).is_none() {
                return builtin_so(th, &key, f);
            }
        }
    }
    Ok(bool_v(require(th, &n)?))
}
/// Built-in replacement of a C extension, registered in `vm().builtin_features`
/// under "<name>.so" and recorded as "<name>.so" in `$LOADED_FEATURES` (see lib/README.md).
pub(crate) fn builtin_so(th: &mut Thread, key: &str, f: fn(&mut Thread) -> R<()>) -> R {
    let lf = gvar_raw("$LOADED_FEATURES");
    if is_array(lf) && ary(lf).iter().any(|&x| is_string(x) && str_bytes(x) == key.as_bytes()) {
        return Ok(Value::FALSE);
    }
    if is_array(lf) {
        ary_push(lf, str_from(key));
    }
    f(th)?;
    Ok(Value::TRUE)
}
/// String or object with `to_path` (Pathname), as `require` accepts.
pub fn path_arg(th: &mut Thread, v: Value) -> R<String> {
    if !is_string(v) && respond_to(v, intern("to_path"), true) {
        let p = call(th, v, intern("to_path"), &[])?;
        return expect_string(th, p);
    }
    expect_string(th, v)
}
fn k_require_relative(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let n = path_arg(th, a[0])?;
    // the builtin frame of require_relative is innermost; locate the caller file
    let saved = th.frame();
    th.head.frame = caller_frame(th);
    let r = require_relative(th, &n);
    th.head.frame = saved;
    Ok(bool_v(r?))
}
fn k_load(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    // CRuby: #to_path, then #to_str; the name is used as given (no extension added)
    let n = path_arg(th, a[0])?;
    // The working directory fallback comes after the $LOAD_PATH search.
    let p = resolve_load_path_for(th, &n)?.unwrap_or_else(|| n.clone());
    let embedded = jdruby_runtime::vfs::get(&p);
    if embedded.is_none() && !std::path::Path::new(&p).is_file() {
        let e = exc_new(vm().c.load_error, &format!("cannot load such file -- {}", n));
        ivar_set_raw(e, intern("@path"), str_from(n.clone()));
        return Err(raise_value(th, e));
    }
    let wrap = arg(a, 1);
    if wrap.truthy() {
        register_source_path(&p);
        // load(file, wrap): run under an anonymous (or the given) module as cref, self a
        // clone of main extended with it; top-level methods become the module's
        let m = if is_class_or_module(wrap) && !is_class(wrap) { wrap } else { module_new() };
        let _g = root_scope();
        root(m);
        let main = vm().main_obj;
        let me = call_str(th, main, "clone", &[])?;
        root(me);
        ivar_set_raw(me, intern("__jd_main_wrap"), m);
        call_str(th, me, "extend", &[m])?;
        let src = match embedded.map_or_else(|| std::fs::read(&p), |s| Ok(s.to_vec())) {
            Ok(b) => b,
            Err(e) => return Err(th.raise(vm().c.load_error, format!("cannot load such file -- {} ({})", n, e))),
        };
        if let Some(load) = COVERAGE_LOAD.get() {
            let cref = root(cref_new(m, vm().top_cref));
            rcref(cref).visi = Visi::Private;
            load(th, &p, &src, me, cref)?;
            return Ok(Value::TRUE);
        }
        let src = root(str_from_vec(src, ENC_UTF8));
        eval_string(th, src, me, Some(m), Value::NIL, Some(str_from(p.clone())), Some(Value::fixnum(1)))?;
        return Ok(Value::TRUE);
    }
    load_file(th, &p)?;
    Ok(Value::TRUE)
}
fn k_caller(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    if let Some(bt) = caller_lines_streamed(th, a)? {
        return Ok(ary_collect(bt.into_iter().map(|l| str_from(l.line))));
    }
    let all = backtrace(th, 1);
    let Some((start, n)) = caller_range(th, a, all.len())? else { return Ok(Value::NIL) };
    Ok(ary_collect(all.into_iter().skip(start).take(n).map(str_from)))
}
fn k_method_name(th: &mut Thread, _s: Value, _a: &[Value], _b: Value) -> R {
    let me = method_name_me(th);
    Ok(if is_internal(me, INT_ME) { rme(me).orig_name } else { Value::NIL })
}
/// compat11: the method entry __method__/__callee__ report: frames of send/__send__/
/// public_send and of eval strings are looked through (CRuby skips C frames).
fn method_name_me(th: &Thread) -> Value {
    let is_b = |me: Value, names: &[&str]| is_internal(me, INT_ME) && rme(me).kind == MeKind::Builtin && names.iter().any(|n| *n == sym_str(rme(me).name));
    let mut fr = caller_frame(th);
    for _ in 0..8 {
        if fr.is_null() {
            return Value::NIL;
        }
        let me = frame_me(fr);
        let prev = unsafe { (*fr).prev };
        if is_b(me, &["send", "__send__", "public_send"]) {
            fr = prev;
            continue;
        }
        if me.is_nil() && !prev.is_null() && is_b(frame_me(prev), &["eval"]) {
            fr = unsafe { (*prev).prev };
            continue;
        }
        return me;
    }
    Value::NIL
}
// Deadlines (Timeout.timeout without threads): a stack of [monotonic_deadline, exception]
// pairs in the hidden global `$%deadlines`; blocking waits (sleep, IO.select ...) stop at
// the earliest deadline and raise its exception.
fn mono_now() -> f64 {
    let mut ts = [0i64; 2];
    extern "C" {
        fn clock_gettime(id: i32, ts: *mut [i64; 2]) -> i32;
    }
    unsafe { clock_gettime(1, &mut ts) };
    ts[0] as f64 + ts[1] as f64 / 1e9
}
/// Earliest pending deadline: (seconds from now, exception).
pub fn next_deadline() -> Option<(f64, Value)> {
    let d = gvar_raw("$%deadlines");
    if !is_array(d) {
        return None;
    }
    let now = mono_now();
    let mut best: Option<(f64, Value)> = None;
    for &e in ary_ref(d).iter() {
        if !is_array(e) || ary_ref(e).len() < 2 {
            continue;
        }
        let t = ary_ref(e)[0];
        let t = if is_float(t) { float_val(t) } else { continue };
        if best.is_none_or(|b| t - now < b.0) {
            best = Some((t - now, ary_ref(e)[1]));
        }
    }
    best
}
/// Sleeps `secs` (None = forever) unless a deadline comes first (then raises).
pub fn sleep_until_deadline(th: &mut Thread, secs: Option<f64>) -> R<()> {
    let dl = next_deadline();
    match (secs, dl) {
        (s, Some((d, exc))) if s.is_none_or(|s| d < s) => {
            if d > 0.0 {
                crate::conc::sleep_for(th, Some(std::time::Duration::from_secs_f64(d)))?;
            }
            Err(raise_value(th, exc))
        }
        (Some(s), _) => crate::conc::sleep_for(th, Some(std::time::Duration::from_secs_f64(s))),
        (None, _) => crate::conc::sleep_for(th, None),
    }
}
fn with_deadline(th: &mut Thread, _s: Value, a: &[Value], b: Value) -> R {
    let secs = expect_f64(th, a[0])?;
    let d = gvar_raw("$%deadlines");
    let entry = ary_new(vec![float_new(mono_now() + secs), a[1]]);
    ary_push(d, entry);
    let r = yield_(th, b, &[]);
    let d = gvar_raw("$%deadlines");
    let v = ary(d);
    if let Some(p) = v.iter().rposition(|&x| x == entry) {
        v.remove(p);
    }
    r
}
fn k_sleep(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let t0 = std::time::Instant::now();
    // a non-blocking fiber under a Fiber scheduler sleeps through scheduler.kernel_sleep
    let sch = crate::conc::current_scheduler();
    if !sch.is_nil() {
        call_str(th, sch, "kernel_sleep", a)?;
        return Ok(fix(t0.elapsed().as_secs_f64().round() as i64));
    }
    match argo(a, 0) {
        None => sleep_until_deadline(th, None)?,
        Some(v) if v.is_nil() => sleep_until_deadline(th, None)?,
        Some(v) => {
            if !(is_integer(v) || is_float(v) || respond_to(v, intern("divmod"), true)) {
                return Err(th.type_error(format!("can't convert {} into time interval", class_name(obj_class(v)))));
            }
            let f = if is_integer(v) || is_float(v) {
                expect_f64(th, v)?
            } else {
                // time.c time_timespec: any object answering divmod(1) -> [sec, subsec]
                let p = call(th, v, intern("divmod"), &[Value::fixnum(1)])?;
                if !is_array(p) || ary(p).len() != 2 {
                    return Err(th.type_error(format!("can't convert {} into time interval", class_name(obj_class(v)))));
                }
                let (x, y) = (ary(p)[0], ary(p)[1]);
                expect_f64(th, x)? + expect_f64(th, y)?
            };
            if f < 0.0 {
                return Err(th.arg_error("time interval must not be negative"));
            }
            sleep_until_deadline(th, Some(f))?;
        }
    }
    Ok(fix(t0.elapsed().as_secs_f64().round() as i64))
}
// ---- caller_locations ---------------------------------------------------------------
/// Thread::Backtrace::Location from a "path:line:in 'label'" string.
/// yj8: Thread::Backtrace::Location = an Object whose only (hidden) ivar
/// `__line` is its backtrace line; path/lineno/label are parsed when asked
/// and Strings made only then (was an Object + 3-4 Strings per frame:
/// BacktraceCleaner per SQL query). Not a typed payload: no malloc, no
/// finalizer (gcx2 25537). `JDRUBY_LOC_IVARS=1`: the old eager ivar object.
fn loc_class() -> Value {
    static C: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let c = C.load(std::sync::atomic::Ordering::Relaxed);
    if c != 0 {
        return Value(c);
    }
    let c = const_get_own(vm().c.thread, intern("Backtrace")).and_then(|b| const_get_own(b, intern("Location"))).unwrap();
    C.store(c.0, std::sync::atomic::Ordering::Relaxed);
    c
}
fn sym_loc_line() -> Value {
    static S: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    Value(*S.get_or_init(|| intern("__line").0))
}
fn loc_ivars() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("JDRUBY_LOC_IVARS").as_deref() == Ok("1"))
}
/// (path, lineno, label) of a backtrace line.
pub fn loc_parts(line: &str) -> (&str, i64, &str) {
    // "(eval at FILE:LINE)" paths contain ':' themselves
    let skip = if line.starts_with("(eval at ") { line.find(')').map_or(0, |i| i + 1) } else { 0 };
    // the path ends at the first ":<digits>" followed by ':' or the end ("c:/x.rb:27:in ..."
    // has a drive-letter colon)
    let b = line.as_bytes();
    let mut cut = None;
    let mut i = skip;
    while let Some(j) = line[i..].find(':').map(|j| i + j) {
        let mut k = j + 1;
        while k < b.len() && b[k].is_ascii_digit() {
            k += 1;
        }
        if k > j + 1 && (k == b.len() || b[k] == b':') {
            cut = Some(j);
            break;
        }
        i = j + 1;
    }
    let cut = cut.or_else(|| line[skip..].find(':').map(|j| skip + j));
    let (path, rest) = match cut {
        Some(i) => (&line[..i], &line[i + 1..]),
        None => (line, ""),
    };
    let (lno, rest) = match rest.find(':') {
        Some(i) => (&rest[..i], &rest[i + 1..]),
        None => (rest, ""),
    };
    let label = rest.strip_prefix("in ").map(|l| l.trim_matches('\'').trim_matches('`')).unwrap_or("");
    (path, lno.parse().unwrap_or(0), label)
}
pub fn location_from_record(record: &TraceLine) -> Value {
    let _g = root_scope();
    let loc = root(location_new(&record.line));
    if record.evaluated {
        ivar_set_raw(loc, evaluated_line_key(), Value::TRUE);
    }
    loc
}
pub fn location_new(line: &str) -> Value {
    let c = loc_class();
    if !loc_ivars() {
        let _g = root_scope();
        let o = root(new_object(c));
        // the line text is interned (a frozen String shared by every
        // Location of the same frame line: backtraces repeat per request)
        ivar_set_raw(o, sym_loc_line(), jdruby_runtime::entry::fstring(line.as_bytes(), ENC_UTF8));
        return o;
    }
    let o = new_object(c);
    let (path, lno, label) = loc_parts(line);
    ivar_set_raw(o, intern("@path"), str_from(path));
    ivar_set_raw(o, intern("@lineno"), fix(lno));
    ivar_set_raw(o, intern("@label"), if label.is_empty() { Value::NIL } else { str_from(label) });
    ivar_set_raw(o, intern("@to_s"), str_from(line));
    o
}
/// The backtrace line of a Location (None: not a Location).
pub fn location_line(v: Value) -> Option<String> {
    let l = ivar_get(v, sym_loc_line());
    if is_string(l) {
        return Some(str_lossy(l));
    }
    let t = ivar_get(v, intern("@to_s"));
    if is_string(t) { Some(str_lossy(t)) } else { None }
}
fn loc_get(s: Value, which: u8) -> Value {
    let l = ivar_get(s, sym_loc_line());
    if is_string(l) {
        let line = str_lossy(l);
        let (path, lno, label) = loc_parts(&line);
        return match which {
            0 => str_from(path),
            1 => fix(lno),
            2 => if label.is_empty() { Value::NIL } else { str_from(label) },
            _ => str_from(&line),
        };
    }
    ivar_get(s, intern(["@path", "@lineno", "@label", "@to_s"][which as usize]))
}
/// (start, count) of `caller(*a)` / `caller_locations(*a)` over `total` frames (CRuby
/// ec_backtrace_range): negative level/size raise, nil size = all, a negative range
/// end counts from the outermost frame. None: start beyond the stack (-> nil).
pub fn caller_range(th: &mut Thread, a: &[Value], total: usize) -> R<Option<(usize, usize)>> {
    if a.len() > 2 {
        return Err(raise_argc(th, a.len(), 0, 2));
    }
    let (start, n) = match a.first() {
        Some(&r) if is_kind(r, Kind::Range) || is_a(r, vm().c.range) => {
            let b = call_str(th, r, "begin", &[])?;
            let e = call_str(th, r, "end", &[])?;
            let excl = call_str(th, r, "exclude_end?", &[])?.truthy();
            let s = if b.is_nil() { 0 } else { expect_int(th, b)? };
            if s < 0 {
                return Err(th.arg_error(format!("negative level ({})", s)));
            }
            let n = if e.is_nil() {
                usize::MAX
            } else {
                let e = expect_int(th, e)?;
                let e = if e < 0 { e + total as i64 } else { e };
                (e + if excl { 0 } else { 1 } - s).max(0) as usize
            };
            (s as usize, n)
        }
        Some(&v) => {
            let s = expect_int(th, v)?;
            if s < 0 {
                return Err(th.arg_error(format!("negative level ({})", s)));
            }
            let n = match a.get(1) {
                Some(&l) if !l.is_nil() => {
                    let l = expect_int(th, l)?;
                    if l < 0 {
                        return Err(th.arg_error(format!("negative size ({})", l)));
                    }
                    l as usize
                }
                _ => usize::MAX,
            };
            (s as usize, n)
        }
        None => (1, usize::MAX),
    };
    Ok(if start > total { None } else { Some((start, n)) })
}
/// cg27: `caller(start, n)` / `caller_locations(start, n)` with Integer
/// arguments build only the lines they return (Rails boot calls
/// `caller_locations(1, 1)` constantly; the full backtrace with a lossy
/// file-name conversion per frame was ~2% of boot). None = take the full path
/// (Range argument, or no line at all, which may mean nil).
fn caller_lines_streamed(th: &mut Thread, a: &[Value]) -> R<Option<Vec<TraceLine>>> {
    if a.len() > 2 || a.first().is_some_and(|v| !v.is_fixnum()) || a.get(1).is_some_and(|v| !v.is_fixnum() && !v.is_nil()) {
        return Ok(None);
    }
    let start = match a.first() { Some(v) => v.as_fixnum(), None => 1 };
    let n = match a.get(1) { Some(v) if v.is_fixnum() => v.as_fixnum(), _ => i64::MAX };
    if start < 0 || n < 0 {
        return Ok(None);
    }
    let mut out = Vec::new();
    let mut left = n as u64;
    if left > 0 {
        let _: Result<(), ()> = backtrace_walk(th.head.frame, 1 + start as usize, |l| {
            out.push(l);
            left -= 1;
            Ok(left > 0)
        });
    }
    Ok(if out.is_empty() { None } else { Some(out) })
}
fn k_caller_locations(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    if let Some(bt) = caller_lines_streamed(th, a)? {
        let _g = root_scope();
        let out = root(ary_new(vec![]));
        for l in bt {
            let loc = location_from_record(&l);
            ary_push(out, loc);
        }
        return Ok(out);
    }
    let all = backtrace_records(th.head.frame, 1);
    let Some((start, n)) = caller_range(th, a, all.len())? else { return Ok(Value::NIL) };
    let _g = root_scope();
    let out = root(ary_new(vec![]));
    for l in all.iter().skip(start).take(n) {
        let loc = location_from_record(l);
        ary_push(out, loc);
    }
    Ok(out)
}
fn loc_base_label(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let value = loc_get(s, 2);
    if !is_string(value) {
        return Ok(value);
    }
    let label = str_lossy(value);
    let mut base = label.as_str();
    while let Some((prefix, rest)) = base.split_once(" in ") {
        if matches!(prefix, "block" | "rescue" | "ensure") || prefix.starts_with("block (") && prefix.ends_with(" levels)") {
            base = rest;
        } else {
            break;
        }
    }
    if !base.starts_with('<') {
        base = base.rsplit(['#', '.']).next().unwrap_or(base);
    }
    Ok(str_from(base))
}
pub fn init_location() {
    let _ = call(main_thread(), vm().c.object, intern("autoload"), &[intern("TracePoint"), str_from("jdruby/tracepoint")]);
    // IO::Buffer is pure Ruby (lib/jdruby/io_buffer.rb), loaded on first use.
    if let Ok(io) = call(main_thread(), vm().c.object, intern("const_get"), &[intern("IO")]) {
        let _ = call(main_thread(), io, intern("autoload"), &[intern("Buffer"), str_from("jdruby/io_buffer")]);
    }
    // Count physical and executable lines from the same read of the file.
    def_s(vm().c.object_space, "__coverage_line_stub", 1, |th, _, a, _| {
        let path = crate::io::path_arg(th, a[0])?;
        let Some(hook) = EXEC_LINES_HOOK.get() else {
            return Err(th.raise(vm().c.not_implemented_error, "no compiler hook"));
        };
        let disk;
        let src = if let Some(bytes) = jdruby_runtime::vfs::get(&path) {
            bytes
        } else {
            disk = std::fs::read(&path).map_err(|e| crate::exception::raise_errno_at(th, e.raw_os_error().unwrap_or(0), "rb_sysopen", &path))?;
            &disk
        };
        let executable = hook(src, &path).map_err(|msg| th.raise(vm().c.syntax_error, msg))?;
        let mut lines = vec![Value::NIL; src.split_inclusive(|&b| b == b'\n').count()];
        for n in executable {
            if let Some(line) = lines.get_mut(n as usize - 1) {
                *line = Value::fixnum(0);
            }
        }
        Ok(ary_new(lines))
    });
    // Encoding::Converter is pure Ruby too (lib/jdruby/encoding_converter.rb).
    if let Ok(enc) = call(main_thread(), vm().c.object, intern("const_get"), &[intern("Encoding")]) {
        let _ = call(main_thread(), enc, intern("autoload"), &[intern("Converter"), str_from("jdruby/encoding_converter")]);
    }
    let tc = vm().c.thread;
    let bt = define_class_under(tc, "Backtrace", vm().c.object);
    undef_method(singleton_class_of(bt).unwrap(), sym::NEW);
    def_s(bt, "limit", 0, |_, _, _, _| Ok(fix(backtrace_limit() as i64)));
    let loc = define_class_under(bt, "Location", vm().c.object);
    undef_method(singleton_class_of(loc).unwrap(), sym::NEW);
    for (n, f) in [
        ("path", (|_, s, _, _| Ok(loc_get(s, 0))) as RFn),
        ("absolute_path", |_, s, _, _| {
            if ivar_get(s, evaluated_line_key()).truthy() {
                return Ok(Value::NIL);
            }
            let path = loc_get(s, 0);
            Ok(if is_string(path) { source_realpath(&str_lossy(path)).map_or(Value::NIL, str_from) } else { Value::NIL })
        }),
        ("lineno", |_, s, _, _| Ok(loc_get(s, 1))),
        ("label", |_, s, _, _| Ok(loc_get(s, 2))),
        ("base_label", loc_base_label),
        ("to_s", |_, s, _, _| Ok(loc_get(s, 3))),
        ("inspect", |th, s, _, _| { let t = loc_get(s, 3); call_str(th, t, "inspect", &[]) }),
    ] {
        def(loc, n, 0, f);
    }
    gvar_define("$%deadlines", ary_new(vec![]), None, None);
    const_set(vm().c.object, intern("TOPLEVEL_BINDING"), binding_of_frame(std::ptr::null_mut()));
    // FileTest: module functions forwarding to File's singleton predicates
    let ft = define_module("FileTest");
    macro_rules! ft_fns {
        ($($n:literal),*) => { $( def_mf(ft, $n, -1, |th, _, a, _| { let f = vm().c.file; call(th, f, intern($n), a) }); )* };
    }
    ft_fns!("exist?", "file?", "directory?", "symlink?", "pipe?", "socket?", "blockdev?", "chardev?", "empty?", "size?", "size", "readable?", "readable_real?", "writable?", "writable_real?", "executable?", "executable_real?", "world_readable?", "world_writable?", "setuid?", "setgid?", "sticky?", "owned?", "grpowned?", "identical?");
    def_alias(ft, "zero?", "empty?");
    def_alias(singleton_class_of(ft).unwrap(), "zero?", "empty?");
    // English.rb aliases ($PREMATCH etc.) need real globals behind the back-refs
    gvar_define("$&", Value::NIL, Some(|th| { let m = last_match(th); if m.is_nil() { return Ok(m); } call_str(th, m, "[]", &[fix(0)]) }), None);
    gvar_define("$`", Value::NIL, Some(|th| { let m = last_match(th); if m.is_nil() { return Ok(m); } call_str(th, m, "pre_match", &[]) }), None);
    gvar_define("$'", Value::NIL, Some(|th| { let m = last_match(th); if m.is_nil() { return Ok(m); } call_str(th, m, "post_match", &[]) }), None);
    gvar_define("$+", Value::NIL, Some(|th| { let m = last_match(th); if m.is_nil() { return Ok(m); } let caps = call_str(th, m, "captures", &[])?; Ok(ary_ref(caps).iter().rev().find(|v| !v.is_nil()).copied().unwrap_or(Value::NIL)) }), None);
    // back-references are read-only, also through an alias (`alias $x $&; $x = 1`)
    for n in ["$&", "$`", "$'", "$+"] {
        if let Some(g) = vm().globals.get_mut(&intern(n).0) {
            g.readonly = true;
        }
    }
    let jd = define_module("JDRuby");
    def_s(jd, "with_deadline", 2, with_deadline);
}

// ---- random ------------------------------------------------------------------------
thread_local! {
    static RNG: std::cell::Cell<u64> = std::cell::Cell::new(seed0());
    static SEED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}
fn seed0() -> u64 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(42);
    t ^ 0x9e37_79b9_7f4a_7c15
}
pub fn rand_u64() -> u64 {
    ((crate::random::rand_u32() as u64) << 32) | crate::random::rand_u32() as u64
}
pub fn rand_f64() -> f64 {
    crate::random::rand_float()
}
pub fn rand_value(th: &mut Thread, lim: Option<Value>) -> R {
    match lim {
        None | Some(Value::NIL) => Ok(float_new(rand_f64())),
        Some(v) if is_float(v) => {
            let f = float_val(v);
            if f == 0.0 { Ok(float_new(rand_f64())) } else { Ok(float_new(rand_f64() * f)) }
        }
        Some(v) if is_range(v) => {
            let r = rrange(v);
            if is_float(r.beg) || is_float(r.end) {
                let (lo, hi) = (expect_f64(th, r.beg)?, expect_f64(th, r.end)?);
                return Ok(float_new(lo + rand_f64() * (hi - lo)));
            }
            let lo = expect_int(th, r.beg)?;
            let hi = expect_int(th, r.end)? - if r.excl { 1 } else { 0 };
            if hi < lo {
                return Ok(Value::NIL);
            }
            Ok(fix(lo + (rand_u64() % ((hi - lo + 1) as u64)) as i64))
        }
        Some(v) => {
            let n = expect_int(th, v)?.abs();
            if n == 0 {
                return Ok(float_new(rand_f64()));
            }
            Ok(fix((rand_u64() % n as u64) as i64))
        }
    }
}
fn k_rand(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 0, 1)?;
    crate::random::rand_with(th, Value::NIL, argo(a, 0), true)
}
fn k_srand(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    crate::random::k_srand(th, s, a, b)
}

// ---- object identity / copying ----------------------------------------------------------
pub fn obj_dup(th: &mut Thread, v: Value) -> R {
    obj_copy(th, v, None, false)
}
/// Ractor move relocates an existing object. It must not run user
/// initialize_clone/initialize_copy hooks or change the frozen state.
pub(crate) fn obj_for_move(th: &mut Thread, v: Value) -> R {
    let n = obj_copy(th, v, Some(None), true)?;
    Ok(if is_frozen(v) { freeze(n) } else { n })
}
/// dup (clone = None) or clone (Some(freeze: kwarg)) of `v`: the copy, then
/// initialize_dup or initialize_clone.
fn obj_copy(th: &mut Thread, v: Value, clone: Option<Option<Value>>, moving: bool) -> R {
    if !v.is_heap() || is_bignum(v) || is_float(v) || is_kind(v, Kind::Method) && false {
        return Ok(v);
    }
    if v == vm().c.basic_object {
        return Err(th.type_error("can't copy the root class"));
    }
    let cls = obj_class(v);
    let n = match kind_of_heap(v) {
        k if k == Kind::String as u8 => {
            // yj9: a long source is shared copy-on-write (obj.rs str_sub_shared_class)
            let n = jdruby_runtime::obj::str_sub_shared_class(v, 0, rstr(v).s.len(), str_enc(v), cls);
            // #clone keeps a chilled String chilled (#dup does not)
            if clone.is_some() && clone != Some(Some(Value::FALSE)) {
                jdruby_gc::fl_set(n, hdr(v).flags & (jdruby_runtime::entry::FL_CHILLED | jdruby_runtime::entry::FL_CHILLED_SYM));
            }
            n
        }
        // yj8: one copy, read after the allocation (it may collect);
        // yj9: a long source is shared copy-on-write (obj.rs ary_sub_shared)
        k if k == Kind::Array as u8 => jdruby_runtime::obj::ary_sub_shared(v, 0, ary_ref(v).len(), cls),
        k if k == Kind::Hash as u8 => {
            // sized for the copy (inline storage up to 8 entries, no buffer regrowth)
            let h = jdruby_runtime::obj::hash_with_capacity_class(rhash(v).h.entries().len(), cls);
            hash_copy_into(h, v);
            hash_set_default(h, rhash(v).h.default);
            hash_set_default_proc(h, rhash(v).h.default_proc);
            h
        }
        k if k == Kind::Range as u8 => {
            let r = rrange(v);
            let n = range_new(r.beg, r.end, r.excl);
            hdr(n).class = cls;
            jdruby_gc::fl_clear(n, FL_FROZEN);
            n
        }
        k if k == Kind::Proc as u8 => {
            let n = proc_dup(v);
            hdr(n).class = cls;
            wb(n, cls);
            n
        }
        k if k == Kind::Class as u8 || k == Kind::Module as u8 => {
            let n = crate::module::module_dup(th, v)?;
            crate::misc::fin::copy(n, v);
            return Ok(n);
        }
        k if k == Kind::Object as u8 && is_a(v, vm().c.thread) => {
            return Err(th.type_error(format!("allocator undefined for {}", class_name(cls))));
        }
        // A Fiber copy has no execution stack. Ordinary ivars are copied
        // below, but neither the coroutine nor its thread can be reused.
        k if k == Kind::Fiber as u8 => coro_alloc(cls),
        k if k == Kind::Object as u8 || k == Kind::Exception as u8 => new_object_kind(cls, if k == Kind::Exception as u8 { Kind::Exception } else { Kind::Object }),
        // (yj9: inline or boxed payload)
        k => match jdruby_runtime::obj::typed_dup(v, cls) {
            Some(n) => n,
            None => {
                if k == Kind::Internal as u8 || k == Kind::Env as u8 {
                    return Ok(v);
                }
                if typed::<crate::enumerator::ArithSeq>(v).is_some() {
                    return Err(th.type_error(format!("allocator undefined for {}", class_name(cls))));
                }
                return Err(th.type_error(format!("can't dup {}", class_name(cls))));
            }
        },
    };
    if is_kind(v, Kind::Fiber) || is_kind(v, Kind::Object) && crate::conc::sync_class(cls) {
        for (name, value) in ivar_list(v) {
            ivar_set_raw(n, name, value);
        }
    } else {
        ivar_copy(n, v);
    }
    // String#dup takes CRuby's data-only path for a plain String.
    if !(clone.is_none() && cls == vm().c.string && hdr(v).flags & (FL_EXIVAR | FL_SINGLETON) == 0) {
        crate::misc::fin::copy(n, v);
    }
    // rb_obj_clone: the singleton class is copied before initialize_clone/_copy runs,
    // so the copy's initialize_copy sees singleton methods and extended modules (compat5)
    if clone.is_some() && hdr(v).flags & FL_SINGLETON != 0 && !is_class_or_module(v) {
        let _g = root_scope();
        root(n);
        let sc = singleton_class_of(v).unwrap();
        let nsc = singleton_class_of(n).unwrap();
        for (k, me) in cdata(sc).mtable.clone() {
            // the copy is owned by the new singleton class (CRuby rb_method_entry_clone), so
            // `super` from it continues along the clone's ancestors (rspec DSL matchers:
            // singleton `matches?` calls super into the included @user_method_defs)
            let m = jdruby_runtime::class::me_dup(me);
            rme(m).owner = nsc;
            wb(m, nsc);
            cdata(nsc).mtable.insert(k, m);
        }
        cdata(nsc).includes = cdata(sc).includes.clone();
        // prepended modules and the singleton class's own ivars come along too (CRuby
        // rb_singleton_class_clone copies the whole class: rspec DSL matchers keep their
        // method module in `class << self; @user_method_defs; end`; compat6)
        cdata(nsc).prepends = cdata(sc).prepends.clone();
        ivar_copy(nsc, sc);
        for (k, c) in cdata(sc).consts.clone() {
            cdata(nsc).consts.insert(k, c);
        }
        remember_obj(nsc);
        vm().hier_serial += 1;
        vm().method_serial += 1;
    }
    if moving {
        return Ok(n);
    }
    // rb_obj_dup: initialize_dup (whose default calls initialize_copy); clone uses
    // initialize_clone instead (k_clone)
    match clone {
        Some(kw) => {
            let _g = root_scope();
            root(n);
            match kw {
                Some(f) => {
                    let h = hash_new();
                    hash_set(th, h, intern("freeze"), f)?;
                    call_kw(th, n, intern("initialize_clone"), &[v, h], Value::NIL, true)?;
                }
                None => {
                    call(th, n, intern("initialize_clone"), &[v])?;
                }
            }
        }
        None => {
            // cpx7: CRuby rb_str_dup_m: a bare String (class String itself, no ivars)
            // is duplicated without initialize_dup / initialize_copy, even redefined
            if kind_of_heap(v) == Kind::String as u8 && class_of(v) == vm().c.string && jdruby_runtime::class::ivar_list(v).is_empty() {
                return Ok(n);
            }
            // cg27: the default Kernel#initialize_dup only calls initialize_copy:
            // call that directly (Rails: ~770k dup per server run, two lookups
            // each). Not while c_call/c_return are traced (the event would go).
            static IDUP: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
            let idup = Value(*IDUP.get_or_init(|| intern("initialize_dup").0));
            static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            let fast = *ON.get_or_init(|| !std::env::var("JDRUBY_DUP_FAST").is_ok_and(|v| v == "0"))
                && !trace_on(trace_ev::C_CALL | trace_ev::C_RETURN)
                && find_method(class_of(n), idup).is_some_and(|me| rme(me).kind == MeKind::Builtin && rme(me).owner == vm().c.kernel);
            let fast_me = if fast { find_method(class_of(n), sym::INITIALIZE_COPY) } else { None };
            // cpx6: the builtin initialize_copy of String / Array and Kernel's default
            // have nothing left to do on the copy made above (String#initialize_copy
            // = replace even un-shared the copy-on-write dup and copied the bytes
            // twice): not called. cpx7: default OFF (JDRUBY_DUP_SKIP_ICOPY=1 enables):
            // -195 instr per Object#dup, but no gain on the fixed Rails load (46.98 M/req
            // both ways) once bare String#dup skips initialize_copy as CRuby does (above)
            static SK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            let fast_me = match fast_me {
                Some(me) if *SK.get_or_init(|| std::env::var("JDRUBY_DUP_SKIP_ICOPY").is_ok_and(|v| v == "1")) && rme(me).kind == MeKind::Builtin => {
                    let (o, k) = (rme(me).owner, kind_of_heap(v));
                    let c = &vm().c;
                    if (o == c.string && k == Kind::String as u8) || (o == c.array && k == Kind::Array as u8) || (o == c.kernel && (k == Kind::Object as u8 || k == Kind::String as u8 || k == Kind::Array as u8)) {
                        return Ok(n);
                    }
                    Some(me)
                }
                x => x,
            };
            match fast_me {
                Some(me) => {
                    let _g = root_scope();
                    root(n);
                    invoke(th, n, me, &[v], Value::NIL, false)?;
                }
                None => {
                    call(th, n, idup, &[v])?;
                }
            }
        }
    }
    Ok(n)
}
fn k_dup(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    obj_dup(th, s)
}
pub(crate) fn k_clone(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let (_, kw) = kwargs(th, a);
    let fr = kw_get(th, kw, "freeze")?;
    if let Some(v) = fr {
        if !(v.is_nil() || v == Value::TRUE || v == Value::FALSE) {
            return Err(th.arg_error(format!("unexpected value for freeze: {}", class_name(obj_class(v)))));
        }
    }
    if !s.is_heap() || is_bignum(s) || is_float(s) {
        if fr == Some(Value::FALSE) {
            return Err(th.arg_error(format!("can't unfreeze {}", class_name(obj_class(s)))));
        }
        return Ok(s);
    }
    // a chilled String: copy it unchilled (initialize_copy must not warn), then chill the
    // copy again below
    let chill = if is_string(s) { hdr(s).flags & (jdruby_runtime::entry::FL_CHILLED | jdruby_runtime::entry::FL_CHILLED_SYM) } else { 0 };
    if chill != 0 {
        jdruby_gc::fl_clear(s, chill);
    }
    let n = obj_copy(th, s, Some(fr), false);
    if chill != 0 {
        jdruby_gc::fl_set(s, chill);
    }
    let n = n?;
    let keep = match fr {
        Some(Value::FALSE) => false,
        Some(Value::TRUE) => true,
        _ => is_frozen(s),
    };
    if keep {
        freeze(n);
    } else if fr.is_none() && chill != 0 && is_string(n) {
        // clone keeps a chilled String chilled (CRuby rb_obj_clone2 copies the flag)
        jdruby_gc::fl_set(n, chill);
    }
    Ok(n)
}
fn k_freeze(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(freeze(s))
}
fn k_frozen(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    // a singleton class is frozen together with its (non-module) object
    if is_class(s) && cdata(s).singleton {
        let o = cdata(s).attached;
        if !o.is_nil() && !is_class_or_module(o) && is_frozen(o) {
            return Ok(Value::TRUE);
        }
    }
    Ok(bool_v(is_frozen(s)))
}
fn k_equal(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(bool_v(s == a[0]))
}
fn k_not(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(bool_v(!s.truthy()))
}
fn k_neq(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(bool_v(!rb_eq(th, s, a[0])?))
}
fn k_eqq(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(bool_v(s == a[0] || rb_eq(th, s, a[0])?))
}
fn k_match(_th: &mut Thread, _s: Value, _a: &[Value], _b: Value) -> R {
    Ok(Value::NIL)
}
fn k_nmatch(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(bool_v(!call(th, s, sym::MATCH, &[a[0]])?.truthy()))
}
fn k_class(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(obj_class(s))
}
// ---- trace_var ------------------------------------------------------------------------
// The commands per global live in a Hash (name Symbol -> Array, newest first) kept in
// a hidden ivar of Kernel; vm.rs gvar_set calls gvar_trace_fire while any is traced.
fn gvar_traces(create: bool) -> Value {
    let k = intern("__gvar_traces");
    let t = ivar_get(vm().c.kernel, k);
    if is_hash(t) || !create {
        return t;
    }
    let h = hash_new();
    ivar_set_raw(vm().c.kernel, k, h);
    h
}
fn gvar_trace_fire(th: &mut Thread, name: Value, val: Value) -> R<()> {
    let t = gvar_traces(false);
    if !is_hash(t) {
        return Ok(());
    }
    let Some(list) = hash_get(th, t, name)? else { return Ok(()) };
    for cmd in ary_ref(list).to_vec() {
        if is_proc(cmd) {
            call_proc(th, cmd, &[val], Value::NIL)?;
        } else {
            call_str(th, vm().main_obj, "eval", &[cmd])?;
        }
    }
    Ok(())
}
fn gvar_name(th: &mut Thread, v: Value) -> R<Value> {
    let n = expect_sym(th, v)?;
    if !sym_str(n).starts_with('$') {
        return Err(raise_name_error(th, format!("'{}' is not allowed as a global variable name", sym_str(n)), n, Value::NIL));
    }
    Ok(n)
}
fn k_trace_var(th: &mut Thread, _s: Value, a: &[Value], b: Value) -> R {
    check_args(th, a, 1, 2)?;
    let n = gvar_name(th, a[0])?;
    let cmd = if a.len() > 1 { a[1] } else if b.truthy() { b } else { return Err(th.arg_error("tried to create Proc object without a block")) };
    if cmd.is_nil() {
        return k_untrace_var(th, _s, &[a[0]], Value::NIL);
    }
    let t = gvar_traces(true);
    let list = match hash_get(th, t, n)? {
        Some(l) => l,
        None => {
            let l = ary_new(vec![]);
            hash_set(th, t, n, l)?;
            l
        }
    };
    let mut v = vec![cmd];
    v.extend_from_slice(ary_ref(list));
    ary_replace(list, v);
    jdruby_runtime::vm::GVAR_TRACED.store(true, std::sync::atomic::Ordering::Relaxed);
    Ok(Value::NIL)
}
fn k_untrace_var(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 2)?;
    let n = gvar_name(th, a[0])?;
    let t = gvar_traces(false);
    let list = if is_hash(t) { hash_get(th, t, n)? } else { None };
    let Some(list) = list else {
        if !gvar_defined(n) {
            return Err(raise_name_error(th, format!("undefined global variable {}", sym_str(n)), n, Value::NIL));
        }
        return Ok(Value::NIL);
    };
    if a.len() > 1 {
        let cmd = a[1];
        let before = ary_ref(list).len();
        let v: Vec<Value> = ary_ref(list).iter().copied().filter(|&c| c != cmd).collect();
        let after = v.len();
        ary_replace(list, v);
        return Ok(if after < before { ary_new(vec![cmd]) } else { Value::NIL });
    }
    let removed = ary_new(ary_ref(list).to_vec());
    hash_delete(th, t, n)?;
    if hash_len(t) == 0 {
        jdruby_runtime::vm::GVAR_TRACED.store(false, std::sync::atomic::Ordering::Relaxed);
    }
    Ok(removed)
}
fn k_singleton_class(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    // compat11: a deduplicated (fstring) String has no singleton class
    if is_string(s) && is_frozen(s) && jdruby_runtime::entry::is_fstring(s) {
        return Err(th.type_error("can't define singleton"));
    }
    // a singleton class of a chilled String unchills it (CRuby chilled_string_warn)
    crate::string::unchill(th, s)?;
    exposed_singleton_class(th, s)
}
fn k_is_a(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if !is_class_or_module(a[0]) {
        return Err(th.type_error("class or module required"));
    }
    Ok(bool_v(is_a(s, a[0])))
}
/// Live user-visible heap objects (CRuby internal_object_p: no hidden, iclass, env or
/// runtime-internal objects).
fn os_visible(v: Value) -> bool {
    let c = hdr(v).class;
    c.is_heap() && !(is_class(v) && cdata(v).singleton && is_class(cdata(v).attached) && hdr(v).flags & FL_SINGLETON == 0)
}
/// ObjectSpace.each_object([mod]) { |obj| } -> count; no block: an enumerator.
pub fn os_each_object(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    if a.len() > 1 {
        return Err(raise_argc(th, a.len(), 0, 1));
    }
    let m = a.first().copied();
    if let Some(m) = m {
        if !is_class_or_module(m) {
            return Err(th.type_error(format!("class or module required")));
        }
    }
    if b.is_nil() {
        return crate::enumerator::make_enum(th, s, intern("each_object"), a.to_vec(), Value::NIL);
    }
    let _g = root_scope();
    let objs = heap_objects(|v| os_visible(v) && m.is_none_or(|m| is_a(v, m)));
    let mut n = 0i64;
    for v in objs {
        if ractor_seen() && !crate::conc::ractor_shareable(v) {
            continue;
        }
        yield1(th, b, v)?;
        n += 1;
    }
    Ok(Value::fixnum(n))
}
/// ObjectSpace.count_objects([hash]) -> {TOTAL:, FREE:, T_OBJECT:, ...}
pub fn os_count_objects(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let _g = root_scope();
    let h = root(crate::objspace::count_result(th, a)?);
    let counts = heap_kind_counts();
    let total: i64 = counts.iter().sum();
    let name = |k: usize| -> Option<&'static str> {
        Some(match k {
            1 | 22 | 25 | 26 | 27 | 28 | 29 => if k == 1 { "T_OBJECT" } else { "T_DATA" },
            2 => "T_CLASS",
            3 => "T_MODULE",
            5 => "T_STRING",
            6 => "T_SYMBOL",
            7 => "T_ARRAY",
            8 => "T_HASH",
            9 => "T_FLOAT",
            10 => "T_BIGNUM",
            11 | 18 => "T_STRUCT",
            12 | 17 | 24 | 21 => if k == 21 { "T_FILE" } else { "T_DATA" },
            14 => "T_REGEXP",
            15 => "T_MATCH",
            16 => "T_OBJECT",
            19 => "T_RATIONAL",
            20 => "T_COMPLEX",
            _ => return None,
        })
    };
    let mut named: Vec<(&'static str, i64)> = Vec::new();
    for (k, &c) in counts.iter().enumerate() {
        if c == 0 {
            continue;
        }
        if let Some(n) = name(k) {
            match named.iter_mut().find(|x| x.0 == n) {
                Some(x) => x.1 += c,
                None => named.push((n, c)),
            }
        }
    }
    hash_set(th, h, intern("TOTAL"), Value::fixnum(total))?;
    hash_set(th, h, intern("FREE"), Value::fixnum(0))?;
    for (n, c) in named {
        hash_set(th, h, intern(n), Value::fixnum(c))?;
    }
    Ok(h)
}
fn k_instance_of(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if !is_class_or_module(a[0]) {
        return Err(th.type_error("class or module required"));
    }
    Ok(bool_v(obj_class(s) == a[0]))
}
fn k_nil_p(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(bool_v(s.is_nil()))
}
fn k_itself(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(s)
}
fn k_object_id(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(object_id(s))
}
fn k_tap(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    yield1(th, b, s)?;
    Ok(s)
}
fn k_then(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    // blockless: a sized Enumerator (size 1, rb_obj_size)
    if b.is_nil() {
        let me = rme(frame_me(th.frame()));
        let name = if me.orig_name.is_nil() { me.name } else { me.orig_name };
        return crate::enumerator::make_enum(th, s, name, vec![], Value::fixnum(1));
    }
    yield1(th, b, s)
}
pub fn default_inspect(th: &mut Thread, s: Value) -> R {
    let mut iv = ivar_list(s);
    // Ruby 4.0: a (private) #instance_variables_to_inspect picks the ivars shown
    let sel = intern("instance_variables_to_inspect");
    if !iv.is_empty() && find_method(class_of(s), sel).is_some() {
        let r = call(th, s, sel, &[])?;
        if !r.is_nil() {
            if !is_array(r) {
                return Err(th.type_error(format!("Expected #instance_variables_to_inspect to return an Array or nil, but it returned {}", class_name(obj_class(r)))));
            }
            let want: Vec<Value> = ary_ref(r).iter().copied().collect();
            iv.retain(|(k, _)| want.iter().any(|w| w.is_static_sym() && *w == *k));
        }
    }
    let cname = class_name(obj_class(s));
    if iv.is_empty() {
        return Ok(str_from(any_to_s(s)));
    }
    with_recursion_guard(th, s, &format!("#<{} ...>", cname), |th| {
        let mut out = format!("#<{}:{}", cname, addr_str(s));
        for (i, (k, v)) in iv.iter().enumerate() {
            out.push_str(if i == 0 { " " } else { ", " });
            out.push_str(sym_str(*k));
            out.push('=');
            out.push_str(&inspect_str(th, *v)?);
        }
        out.push('>');
        Ok(str_from(out))
    })
}
fn k_inspect(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    default_inspect(th, s)
}
fn k_to_s(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(str_from(any_to_s(s)))
}
fn k_display(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let st = to_s(th, s)?;
    write_out(th, &rstr(st).s.clone())?;
    Ok(Value::NIL)
}
/// The dispatch done by the running builtin sees the refinements of its caller's scope.
pub fn refine_from_caller(th: &mut Thread) {
    let f = th.frame();
    if !f.is_null() && unsafe { (*f).meta.is_null() } {
        unsafe { (*f).flags |= FRAME_REFINE_CALLER };
    }
}
/// al2: flat keywords (runtime args.rs) with no positional left for the
/// method name: the Hash form (send(k: 1) names the Hash, as in CRuby).
fn send_kwflat_fix(th: &mut Thread, s: Value, a: &[Value], b: Value, kw: bool, f: RFn) -> Option<R> {
    if !kw || !jdruby_runtime::args::is_kwflat(a) || jdruby_runtime::args::kwflat_npos(a) > 0 {
        return None;
    }
    let _g = root_scope();
    Some(jdruby_runtime::args::kwflat_to_args(th, a).and_then(|(v, k)| {
        th.kw = k;
        f(th, s, &v, b)
    }))
}
fn k_send(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    refine_from_caller(th);
    let kw = th.take_kw();
    if let Some(r) = send_kwflat_fix(th, s, a, b, kw, k_send) {
        return r;
    }
    if a.is_empty() {
        return Err(th.arg_error("no method name given"));
    }
    let name = expect_sym(th, a[0])?;
    call_kw(th, s, name, &a[1..], b, kw)
}
fn k_public_send(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    refine_from_caller(th);
    let kw = th.take_kw();
    if let Some(r) = send_kwflat_fix(th, s, a, b, kw, k_public_send) {
        return r;
    }
    if a.is_empty() {
        return Err(th.arg_error("no method name given"));
    }
    let name = expect_sym(th, a[0])?;
    call_public(th, s, name, &a[1..], b, kw)
}
fn k_respond_to(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 2)?;
    let name = expect_sym(th, a[0])?;
    let priv_ = arg(a, 1).truthy();
    let found = match crate::proc_::find_method_at_caller(th, class_of(s), name) {
        Some(m) if !method_implemented(m) => return Ok(Value::FALSE),
        Some(m) => priv_ || rme(m).visi == Visi::Public,
        None => false,
    };
    if found {
        return Ok(Value::TRUE);
    }
    // vm_respond_to: an undefined #respond_to_missing? counts as false
    match find_method(class_of(s), sym::RESPOND_TO_MISSING) {
        None => return Ok(Value::FALSE),
        // cpx4: the builtin answers false: no call (unless c_call is traced)
        Some(m) if rme(m).rfn.map(|f| f as usize) == Some(k_respond_to_missing as usize)
            && !jdruby_runtime::entry::trace_on(jdruby_runtime::entry::trace_ev::C_CALL | jdruby_runtime::entry::trace_ev::C_RETURN) =>
        {
            return Ok(Value::FALSE)
        }
        _ => {}
    }
    Ok(bool_v(call(th, s, sym::RESPOND_TO_MISSING, &[name, bool_v(priv_)])?.truthy()))
}
fn k_respond_to_missing(_th: &mut Thread, _s: Value, _a: &[Value], _b: Value) -> R {
    Ok(Value::FALSE)
}
fn method_names(cls: Value, want: &dyn Fn(Visi) -> bool, recur: bool) -> Value {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for &m in ancestors(cls) {
        let mut names: Vec<(u64, Value)> = cdata(m).mtable.iter().map(|(k, v)| (*k, *v)).collect();
        names.sort_by_key(|x| x.0);
        for (k, me) in names {
            if seen.insert(k) && rme(me).kind != MeKind::Undef && want(rme(me).visi) {
                out.push(Value(k));
            } else {
                seen.insert(k);
            }
        }
        if !recur && is_class(m) && !cdata(m).singleton {
            break;
        }
    }
    ary_new(out)
}
fn recur_arg(a: &[Value]) -> bool {
    a.is_empty() || a[0].truthy()
}
fn k_methods(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    if !recur_arg(a) {
        return k_singleton_methods(th, s, &[Value::FALSE], b);
    }
    Ok(method_names(class_of(s), &|v| v != Visi::Private, true))
}
fn k_public_methods(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(method_names(class_of(s), &|v| v == Visi::Public, recur_arg(a)))
}
fn k_protected_methods(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(method_names(class_of(s), &|v| v == Visi::Protected, recur_arg(a)))
}
fn k_private_methods(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(method_names(class_of(s), &|v| v == Visi::Private, recur_arg(a)))
}
fn k_singleton_methods(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if !s.is_heap() || hdr(s).flags & FL_SINGLETON == 0 {
        return Ok(ary_new(vec![]));
    }
    let sc = class_of(s);
    let mut out = Vec::new();
    let mut names: Vec<(u64, Value)> = cdata(sc).mtable.iter().map(|(k, v)| (*k, *v)).collect();
    names.sort_by_key(|x| x.0);
    for (k, me) in names {
        if rme(me).visi != Visi::Private && rme(me).kind != MeKind::Undef {
            out.push(Value(k));
        }
    }
    if !recur_arg(a) {
        return Ok(ary_new(out));
    }
    // CRuby rb_obj_singleton_methods: the singleton class's ancestors while they are
    // singleton classes (a class's superclass singletons) or modules (extend)
    let mut seen: Vec<u64> = out.iter().map(|v| v.0).collect();
    let anc = ancestors(sc);
    // modules prepended/included into the first ordinary class (Module.prepend(M) shows
    // M before Module in a module's singleton ancestors) are not singleton methods
    let base: Vec<Value> = anc.iter().find(|&&m| !(cdata(m).singleton || cdata(m).is_module)).map(|&c| ancestors(c).to_vec()).unwrap_or_default();
    for &m in anc.iter().skip(1) {
        if !(cdata(m).singleton || cdata(m).is_module) || base.contains(&m) {
            break;
        }
        let mut names: Vec<(u64, Value)> = cdata(m).mtable.iter().map(|(k, v)| (*k, *v)).collect();
        names.sort_by_key(|x| x.0);
        for (k, me) in names {
            if seen.contains(&k) {
                continue;
            }
            seen.push(k);
            if rme(me).visi != Visi::Private && rme(me).kind != MeKind::Undef {
                out.push(Value(k));
            }
        }
    }
    Ok(ary_new(out))
}
fn check_ivar_name(th: &mut Thread, recv: Value, v: Value) -> R {
    let n = expect_sym(th, v)?;
    let b = sym_bytes(n);
    if b.len() < 2 || b[0] != b'@' || b[1] == b'@' || b[1].is_ascii_digit() {
        // NameError#name is the argument as given (a String stays that String), #receiver self
        return Err(raise_name_error(th, format!("'{}' is not allowed as an instance variable name", sym_str(n)), v, recv));
    }
    Ok(n)
}
fn k_ivar_get(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = check_ivar_name(th, s, a[0])?;
    ractor_ivar_check(th, s, n)?;
    let v = ivar_get(s, n);
    if is_class_or_module(s) && jdruby_runtime::vm::ractor_seen() {
        jdruby_runtime::vm::ractor_iso_check(th, 3, s, n, v)?;
    }
    Ok(v)
}
fn k_ivar_set(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = check_ivar_name(th, s, a[0])?;
    ractor_ivar_check(th, s, n)?;
    if !is_frozen(s) {
        crate::string::unchill(th, s)?;
    }
    ivar_set(th, s, n, a[1])?;
    Ok(a[1])
}
fn k_ivar_defined(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = check_ivar_name(th, s, a[0])?;
    Ok(bool_v(ivar_defined(s, n)))
}
fn k_ivars(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(ary_new(ivar_list(s).into_iter().map(|x| x.0).collect()))
}
fn k_remove_ivar(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = check_ivar_name(th, s, a[0])?;
    ractor_ivar_check(th, s, n)?;
    check_frozen(th, s)?;
    match ivar_remove(s, n) {
        Some(v) => Ok(v),
        None => Err(raise_name_error(th, format!("instance variable {} not defined", sym_str(n)), n, s)),
    }
}
/// Compiles and runs `src` through the CLI's eval hook with `self_` and, when
/// `klass` is given, a lexical scope (def target / constant scope) of `klass`.
pub fn eval_string(th: &mut Thread, src: Value, self_: Value, klass: Option<Value>, binding: Value, file: Option<Value>, line: Option<Value>) -> R {
    let src = expect_str(th, src)?;
    let mut code: Vec<u8> = rstr(src).s.to_vec();
    let mut line_adj: i64 = 0;
    // CRuby: the source encoding of eval'ed code is the String's encoding (literals take
    // it, multibyte characters are checked by it) unless the code has its own magic
    // comment: given to the parser as a magic comment line placed before line 1 (compat4)
    let enc = str_enc(src);
    if enc != ENC_UTF8 {
        let name = if enc == ENC_BINARY { "binary" } else { crate::string::enc_info(enc).name };
        let first = code.split(|&c| c == b'\n').next().unwrap_or(&[]).trim_ascii_start();
        let has_magic = first.starts_with(b"#") && (first.windows(6).any(|w| w.eq_ignore_ascii_case(b"coding")) || first.starts_with(b"#!"));
        if !has_magic && !name.starts_with("UTF-16") && !name.starts_with("UTF-32") {
            let mut v = format!("# encoding: {name}\n").into_bytes();
            v.extend_from_slice(&code);
            code = v;
            line_adj = 1;
        }
    }
    let anonymous = !file.is_some_and(|f| !f.is_nil());
    let file = match file {
        Some(f) if !f.is_nil() => expect_string(th, f)?,
        _ => {
            // CRuby 3.3+: "(eval at FILE:LINE)" of the calling code
            let (f, l) = current_location(th);
            if f == "-" { "(eval)".to_string() } else { format!("(eval at {}:{})", f, l) }
        }
    };
    let line = match line {
        Some(l) if !l.is_nil() => expect_int(th, l)?,
        _ => 1,
    } - line_adj;
    let Some(hook) = vm().hooks.eval else {
        return Err(th.raise(vm().c.not_implemented_error, "eval is not available (no compiler hook)"));
    };
    let hook = if anonymous && COVERAGE_ON.load(std::sync::atomic::Ordering::Relaxed) {
        COVERAGE_ANON_EVAL.get().copied().unwrap_or(hook)
    } else {
        hook
    };
    eval_string_in(th, hook, &code, &file, line, self_, klass, binding)
}
#[allow(clippy::too_many_arguments)]
fn eval_string_in(th: &mut Thread, hook: EvalFn, code: &[u8], file: &str, line: i64, self_: Value, klass: Option<Value>, binding: Value) -> R {
    let (code, file) = (code.to_vec(), file.to_string());
    match klass {
        None => hook(th, &code, &file, line, self_, binding),
        Some(k) => {
            let parent = cref_of(caller_frame(th));
            let c = cref_new(k, parent);
            rcref(c).dynamic = true;
            rcref(c).eval_receiver = cdata(k).singleton && !is_class_or_module(self_);
            let prev = th.head.frame;
            let mut fr = Frame { prev, self_, data: c, blk: Value::NIL, env: Value::NIL, meta: std::ptr::null(), line: 0, flags: 0, specials: Value::NIL };
            th.head.frame = &mut fr;
            let r = hook(th, &code, &file, line, self_, binding);
            th.head.frame = prev;
            let _ = &fr;
            r
        }
    }
}
fn k_eval(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 4)?;
    let self_ = unsafe { caller_frame(th).as_ref() }.map_or(vm().main_obj, |f| f.self_);
    let binding = arg(a, 1);
    if !binding.is_nil() && !is_kind(binding, Kind::Binding) {
        return Err(th.type_error(format!("wrong argument type {} (expected binding)", class_name(obj_class(binding)))));
    }
    // no binding given: the caller's scope (its locals are readable/writable by the code)
    // with the RECEIVER as self (CRuby eval_string_with_cref(self, ...): Kernel.eval("self")
    // is Kernel; compat7 core/kernel/eval_spec)
    let given = !binding.is_nil();
    let binding = if binding.is_nil() { binding_of_frame(caller_frame(th)) } else { binding };
    let self_ = if given { match binding_payload(binding) { Some(b) => b.self_, None => self_ } } else if s == vm().c.kernel { s } else { match binding_payload(binding) { Some(b) => b.self_, None => self_ } };
    eval_string(th, a[0], self_, None, binding, argo(a, 2), argo(a, 3))
}
/// `-n`/`-p` Kernel#chomp/chop/sub/gsub: `$_ = $_.op(*a)` on the caller's `$_`
/// (TypeError when `$_` is not a String, as rb_lastline_get + StringValue).
fn loop_line_op(th: &mut Thread, op: &str, a: &[Value], b: Value) -> R {
    let l = last_line(th);
    if !is_string(l) {
        return Err(th.type_error(format!("$_ value need to be String ({} given)", if l.is_nil() { "nil".to_string() } else { class_name(obj_class(l)) })));
    }
    let r = call_blk(th, l, intern(op), a, b)?;
    set_last_line(th, r);
    Ok(r)
}
fn def_mf_private(k: Value, name: &str, arity: i32, f: RFn) {
    def_private(k, name, arity, f);
    def_s(k, name, arity, f);
}
/// The caller's binding with `self` replaced and no cref of its own: string
/// class_eval/module_eval/instance_eval see the caller's local variables (CRuby
/// eval_under uses the caller's scope; faraday's Options.memoized reads `key`).
pub fn caller_binding_as(th: &mut Thread, self_: Value) -> R {
    let bnd = binding_of_frame(caller_frame(th));
    if let Some(p) = binding_payload(bnd) {
        p.self_ = self_;
        p.cref = Value::NIL;
    }
    Ok(bnd)
}
fn k_instance_eval(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    if b.is_nil() {
        if !a.is_empty() {
            check_args(th, a, 1, 3)?;
            let target = singleton_class_of(s).unwrap_or_else(|| class_of(s));
            let bnd = caller_binding_as(th, s)?;
            let _g = root_scope();
            root(bnd);
            return eval_string(th, a[0], s, Some(target), bnd, argo(a, 1), argo(a, 2));
        }
        return Err(raise_argc(th, 0, 1, 3));
    }
    if !a.is_empty() {
        return Err(raise_argc(th, a.len(), 0, 0));
    }
    let target = singleton_class_of(s).unwrap_or_else(|| class_of(s));
    let p = proc_with_cref(b, target, s);
    call_proc_full(th, p, s, &[s], Value::NIL, false, Value::NIL)
}
fn k_instance_exec(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let kw = th.take_kw();
    if b.is_nil() {
        return Err(th.raise(vm().c.local_jump_error, "no block given (yield)"));
    }
    let target = singleton_class_of(s).unwrap_or_else(|| class_of(s));
    let p = proc_with_cref(b, target, s);
    call_proc_full(th, p, s, a, Value::NIL, kw, Value::NIL)
}
/// Copy of block `b` whose lexical scope (def/constants) is `klass`.
pub fn proc_with_cref(b: Value, klass: Value, self_: Value) -> Value {
    if rproc(b).native.is_some() {
        return b;
    }
    let p = proc_dup(b);
    let c = cref_new(klass, rproc(b).cref);
    rcref(c).dynamic = true;
    rcref(c).eval_block = true;
    rproc(p).cref = c;
    rproc(p).self_ = self_;
    wb(p, c);
    wb(p, self_);
    p
}
fn k_extend(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if a.is_empty() {
        return Err(raise_argc(th, 0, 1, -1));
    }
    for &m in a.iter() {
        if !is_module(m) {
            return Err(th.type_error(format!("wrong argument type {} (expected Module)", class_name(obj_class(m)))));
        }
        if refinement_target(m).is_some() {
            return Err(th.type_error("Cannot extend object with refinement"));
        }
    }
    for &m in a.iter().rev() {
        // rb_obj_extend: Module#extend_object (overridable) then #extended
        call(th, m, intern("extend_object"), &[s])?;
        call(th, m, sym::EXTENDED, &[s])?;
    }
    Ok(s)
}
fn k_define_singleton_method(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    // a frozen object's singleton class is frozen too: FrozenError (rb_frozen_class_p)
    check_frozen(th, s)?;
    let sc = singleton_class(th, s)?;
    crate::module::define_method_impl(th, sc, a, b)
}
fn k_method(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = expect_sym(th, a[0])?;
    crate::proc_::method_object(th, s, n, false)
}
fn k_public_method(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = expect_sym(th, a[0])?;
    crate::proc_::method_object(th, s, n, true)
}
fn k_singleton_method(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = expect_sym(th, a[0])?;
    if s.is_heap() && hdr(s).flags & FL_SINGLETON != 0 {
        // the singleton class and the modules included / prepended into it
        let sc = class_of(s);
        let real = obj_class(s);
        for &m in ancestors(sc) {
            if m == real || (!cdata(m).is_module && m != sc) {
                break;
            }
            if cdata(m).mtable.get(&n.0).is_some_and(|me| rme(*me).kind != MeKind::Undef) {
                return crate::proc_::method_object(th, s, n, false);
            }
        }
    }
    let ins = inspect_str(th, s)?;
    Err(raise_name_error(th, format!("undefined singleton method '{}' for {}", sym_str(n), ins), n, s))
}
fn k_enum_for(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let kw = th.take_kw() && a.last().is_some_and(|&h| is_hash(h));
    let (meth, rest) = if a.is_empty() { (sym::EACH, &[][..]) } else { (expect_sym(th, a[0])?, &a[1..]) };
    let e = crate::enumerator::make_enum(th, s, meth, rest.to_vec(), b)?;
    if kw {
        // the last arg is a keyword hash: pass it as keywords again on each
        ivar_set_raw(e, intern("__kw"), Value::TRUE);
    }
    Ok(e)
}
fn k_obj_hash(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    identity_hash(th, s, a, b)
}
// Warning categories (bit i = WARN_CATS[i] enabled); CRuby default: only experimental.
const WARN_CATS: [&str; 4] = ["deprecated", "experimental", "performance", "strict_unused_block"];
static WARN_ON: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0b10);
fn warn_cat(th: &mut Thread, v: Value) -> R<usize> {
    if !is_symbol(v) {
        let kind = match v {
            Value::NIL => "nil".to_string(),
            Value::TRUE => "true".to_string(),
            Value::FALSE => "false".to_string(),
            _ => class_name(obj_class(v)),
        };
        return Err(th.type_error(format!("wrong argument type {kind} (expected Symbol)")));
    }
    WARN_CATS.iter().position(|c| *c == sym_str(v)).ok_or_else(|| th.arg_error(format!("unknown category: {}", sym_str(v))))
}
pub fn warning_enabled(cat: &str) -> bool {
    WARN_CATS.iter().position(|c| *c == cat).is_some_and(|i| WARN_ON.load(std::sync::atomic::Ordering::Relaxed) & (1 << i) != 0)
}
pub fn warning_category(cat: &str) -> bool {
    WARN_CATS.contains(&cat)
}
pub(crate) fn update_unused_block_warnings() {
    let verbose = gvar_raw("$VERBOSE");
    enable_unused_block_warnings(!verbose.is_nil() && (verbose.truthy() || warning_enabled("strict_unused_block")));
}
/// CRuby rb_warn_deprecated: "<file>:<line>: warning: <msg>" through Warning.warn when
/// $VERBOSE is not nil and Warning[:deprecated] is on.
/// rb_warn (`verbose_only`: rb_warning) with the caller's "file:line: warning: " prefix.
pub fn warn_at_caller(th: &mut Thread, msg: &str, verbose_only: bool) -> R<()> {
    let v = gvar_raw("$VERBOSE");
    if v.is_nil() || (verbose_only && !v.truthy()) {
        return Ok(());
    }
    let bt = backtrace(th, 0);
    let pre = match bt.first() {
        Some(l) => format!("{}: warning: ", l.split(":in ").next().unwrap_or(l)),
        None => "warning: ".to_string(),
    };
    let m = str_from(format!("{}{}\n", pre, msg));
    let w = vm().c.warning;
    call(th, w, intern("warn"), &[m])?;
    Ok(())
}
pub fn warn_deprecated(th: &mut Thread, msg: &str) -> R<()> {
    warn_with_category(th, msg, "deprecated")
}
fn warn_with_category(th: &mut Thread, msg: &str, category: &str) -> R<()> {
    if gvar_raw("$VERBOSE").is_nil() || !warning_enabled(category) {
        return Ok(());
    }
    let bt = backtrace(th, 0);
    let pre = match bt.first() {
        Some(l) => format!("{}: warning: ", l.split(":in ").next().unwrap_or(l)),
        None => "warning: ".to_string(),
    };
    let m = str_from(format!("{}{}\n", pre, msg));
    let w = vm().c.warning;
    // rb_warn_category supplies the keyword unless warn takes just one argument.
    let wm = call(th, w, intern("method"), &[intern("warn")])?;
    if call(th, wm, intern("arity"), &[])? == Value::fixnum(1) {
        call(th, w, intern("warn"), &[m])?;
    } else {
        let h = hash_new();
        hash_set(th, h, intern("category"), intern(category))?;
        call_kw(th, w, intern("warn"), &[m, h], Value::NIL, true)?;
    }
    Ok(())
}
fn warning_warn(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    if a.len() != 1 {
        return Err(raise_argc(th, a.len(), 1, 1));
    }
    if let Some(c) = kw_get(th, kw, "category")? {
        if !c.is_nil() {
            let i = warn_cat(th, c)?;
            if WARN_ON.load(std::sync::atomic::Ordering::Relaxed) & (1 << i) == 0 {
                return Ok(Value::NIL);
            }
        }
    }
    let m = expect_str(th, a[0])?;
    write_err(th, &rstr(m).s.clone())?;
    Ok(Value::NIL)
}
fn init_warning() {
    let w = vm().c.warning;
    let sc = singleton_class_of(w).unwrap();
    def(sc, "[]", 1, |th, _, a, _| { let i = warn_cat(th, a[0])?; Ok(bool_v(WARN_ON.load(std::sync::atomic::Ordering::Relaxed) & (1 << i) != 0)) });
    def(sc, "[]=", 2, |th, _, a, _| {
        let i = warn_cat(th, a[0])?;
        if a[1].truthy() { WARN_ON.fetch_or(1 << i, std::sync::atomic::Ordering::Relaxed); } else { WARN_ON.fetch_and(!(1 << i), std::sync::atomic::Ordering::Relaxed); }
        if WARN_CATS[i] == "performance" && a[1].truthy() {
            let _ = WARN_REDEFINED.set(|th, cls, name| {
                let msg = format!("Redefining '{}#{}' disables interpreter and JIT optimizations", class_name(cls), sym_str(name));
                warn_with_category(th, &msg, "performance")
            });
        } else if WARN_CATS[i] == "strict_unused_block" {
            update_unused_block_warnings();
        }
        Ok(a[1])
    });
    def(sc, "categories", 0, |_, _, _, _| Ok(ary_collect(WARN_CATS.iter().map(|c| intern(c)))));
    def(w, "warn", -1, warning_warn);
    let _ = include_module(main_thread(), sc, w);
}
fn k_warn(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    let uplevel = kw_get(th, kw, "uplevel")?.filter(|v| !v.is_nil());
    let mut category = kw_get(th, kw, "category")?.filter(|v| !v.is_nil());
    if let Some(c) = category {
        // rb_to_symbol_type
        if is_string(c) {
            category = Some(expect_sym(th, c)?);
        } else if !is_symbol(c) && respond_to(c, intern("to_sym"), true) {
            category = Some(call_str(th, c, "to_sym", &[])?);
        }
    }
    if gvar_raw("$VERBOSE").is_nil() || a.is_empty() {
        return Ok(Value::NIL);
    }
    if let Some(c) = category {
        let i = warn_cat(th, c)?;
        if WARN_ON.load(std::sync::atomic::Ordering::Relaxed) & (1 << i) == 0 {
            return Ok(Value::NIL);
        }
    }
    let mut out = puts_bytes(th, &a)?;
    if let Some(u) = uplevel {
        let n = expect_int(th, u)?;
        if n < 0 {
            return Err(th.arg_error(format!("negative level ({})", n)));
        }
        // Internal Ruby frames (including RubyGems' require wrapper) do
        // not count toward the requested user-visible level.
        let bt = backtrace(th, 1);
        let mut pre = match bt.iter().filter(|l| !l.starts_with("<internal:")).nth(n as usize) {
            Some(l) => format!("{}: warning: ", l.split(":in ").next().unwrap_or(l)),
            None => "warning: ".to_string(),
        }
        .into_bytes();
        pre.extend_from_slice(&out);
        out = pre;
    }
    let w = vm().c.warning;
    if s == w {
        // A Warning#warn override may call super, reaching Kernel#warn.
        write_err(th, &out)?;
        return Ok(Value::NIL);
    }
    let msg = str_from_vec(out, ENC_UTF8);
    // CRuby rb_warn_category: a Warning.warn whose arity is not 1 also gets category:
    let m = call(th, w, intern("method"), &[intern("warn")])?;
    let ar = call(th, m, intern("arity"), &[])?;
    if ar == Value::fixnum(1) {
        call(th, w, intern("warn"), &[msg])?;
    } else {
        let cat = match category {
            Some(c) if is_string(c) => intern(&str_lossy(c)),
            Some(c) => expect_sym(th, c)?,
            None => Value::NIL,
        };
        let h = hash_new();
        hash_set(th, h, intern("category"), cat)?;
        call_kw(th, w, intern("warn"), &[msg, h], Value::NIL, true)?;
    }
    Ok(Value::NIL)
}
/// Kernel#gets = ARGF.gets(*args) (files named in ARGV, then stdin); the plain no-argument
/// read of stdin with an empty ARGV keeps its fast path. Sets the caller's `$_`.
fn k_gets(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let kw = th.take_kw();
    let argv = const_get_own(vm().c.object, intern("ARGV")).unwrap_or(Value::NIL);
    let argv_empty = !is_array(argv) || ary_ref(argv).is_empty();
    let argf_used = const_get_own(vm().c.object, intern("ARGF")).is_some();
    let line = if a.is_empty() && argv_empty && !argf_used {
        crate::io::stdin_gets(th)?
    } else {
        let argf = jdruby_runtime::entry::const_get_in(th, vm().c.object, intern("ARGF"), false)?;
        call_kw(th, argf, intern("gets"), a, Value::NIL, kw)?
    };
    set_last_line(th, line);
    Ok(line)
}
fn k_format(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    if a.is_empty() {
        return Err(raise_argc(th, 0, 1, -1));
    }
    let f = expect_str(th, a[0])?;
    let fb = rstr(f).s.clone();
    let (r, e) = crate::format::sprintf_enc(th, &fb, str_enc(f), &a[1..])?;
    Ok(str_from_vec(r, e))
}
fn k_printf(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    if a.is_empty() {
        return Ok(Value::NIL);
    }
    // printf(io, fmt, ...) writes to io when the first argument is not a String
    if !is_string(a[0]) {
        let r = k_format(th, s, &a[1..], b)?;
        call_str(th, a[0], "write", &[r])?;
        return Ok(Value::NIL);
    }
    let r = k_format(th, s, a, b)?;
    call_str(th, gvar_raw("$stdout"), "write", &[r])?;
    Ok(Value::NIL)
}
fn k_binding(th: &mut Thread, _s: Value, _a: &[Value], _b: Value) -> R {
    // compat12: obj.send(:binding) is the binding of send's caller (CRuby: send has no frame)
    let mut fr = caller_frame(th);
    for _ in 0..4 {
        let me = if fr.is_null() { Value::NIL } else { frame_me(fr) };
        if !(is_internal(me, INT_ME) && rme(me).kind == MeKind::Builtin && matches!(sym_str(rme(me).name), "send" | "__send__" | "public_send")) {
            break;
        }
        fr = unsafe { (*fr).prev };
    }
    let b = binding_of_frame(fr);
    if let Some(l) = backtrace(th, 1).into_iter().next() {
        let (path, lno, _) = loc_parts(&l);
        let sl = ary_new(vec![str_from(path), fix(lno)]);
        ivar_set_raw(b, intern("__srcloc"), sl);
    }
    Ok(b)
}
fn k_local_variables(th: &mut Thread, _s: Value, _a: &[Value], _b: Value) -> R {
    let b = binding_of_frame(caller_frame(th));
    call_str(th, b, "local_variables", &[])
}
fn autoload_scope(th: &Thread) -> Value {
    // CRuby rb_f_autoload: registered on the caller's cref class (a method body in
    // Class.new / an included module registers there), Object at top level
    let cref = cref_of(caller_frame(th));
    let k = if cref.is_nil() { vm().c.object } else { rcref(cref).klass };
    if is_class_or_module(k) && !cdata(k).singleton { k } else { vm().c.object }
}
fn k_autoload(th: &mut Thread, _s: Value, a: &[Value], b: Value) -> R {
    check_args(th, a, 2, 2)?;
    let k = autoload_scope(th);
    crate::module::m_autoload(th, k, a, b)
}
fn k_trap(_th: &mut Thread, _s: Value, _a: &[Value], _b: Value) -> R {
    Ok(s("DEFAULT"))
}
fn k_frozen_literal(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(s)
}
fn k_system(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let mut parts = Vec::new();
    for &x in a {
        if is_hash(x) {
            continue;
        }
        parts.push(expect_string(th, x)?);
    }
    if parts.is_empty() {
        return Err(raise_argc(th, 0, 1, -1));
    }
    crate::io::flush_stdout(th);
    let st = if parts.len() == 1 {
        std::process::Command::new("/bin/sh").arg("-c").arg(&parts[0]).status()
    } else {
        std::process::Command::new(&parts[0]).args(&parts[1..]).status()
    };
    match st {
        Ok(s) => {
            crate::misc::set_last_status(s.code().unwrap_or(1) as i64);
            Ok(bool_v(s.success()))
        }
        Err(_) => Ok(Value::NIL),
    }
}
fn k_backtick(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let cmd = expect_string(th, a[0])?;
    crate::io::flush_stdout(th);
    match std::process::Command::new("/bin/sh").arg("-c").arg(&cmd).output() {
        Ok(o) => {
            crate::misc::set_last_status(o.status.code().unwrap_or(1) as i64);
            Ok(str_from_vec(o.stdout, ENC_UTF8))
        }
        Err(_) => Err(th.raise(vm().c.system_call_error, format!("No such file or directory - {}", cmd))),
    }
}

// ---- nil / true / false -------------------------------------------------------------------
/// al3: `nil.to_s` / `true.to_s` / `false.to_s` return one shared frozen
/// US-ASCII String each, like CRuby (rb_nil_to_s: no allocation; Rails
/// to_query.rb:88 made 71 Strings per request). JDRUBY_SHARED_TO_S=0: a new
/// frozen UTF-8 String per call (old).
fn shared_to_s(i: usize, b: &'static [u8]) -> Option<Value> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| std::env::var("JDRUBY_SHARED_TO_S").as_deref() != Ok("0")) {
        return None;
    }
    static C: [AtomicU64; 3] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
    let v = C[i].load(Ordering::Relaxed);
    if v != 0 {
        return Some(Value(v));
    }
    // fstring: frozen, pinned and rooted for the life of the process
    let s = jdruby_runtime::entry::fstring(b, ENC_ASCII);
    C[i].store(s.0, Ordering::Relaxed);
    Some(s)
}
fn nil_to_s(_th: &mut Thread, _s: Value, _a: &[Value], _b: Value) -> R {
    if let Some(s) = shared_to_s(0, b"") {
        return Ok(s);
    }
    Ok(freeze(str_from("")))
}
fn nil_inspect(_th: &mut Thread, _s: Value, _a: &[Value], _b: Value) -> R {
    Ok(str_from("nil"))
}
fn bool_to_s(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    if let Some(v) = if s.truthy() { shared_to_s(1, b"true") } else { shared_to_s(2, b"false") } {
        return Ok(v);
    }
    Ok(freeze(str_from(if s.truthy() { "true" } else { "false" })))
}
fn and_op(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(bool_v(s.truthy() && a[0].truthy()))
}
fn or_op(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(bool_v(s.truthy() || a[0].truthy()))
}
fn xor_op(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(bool_v(s.truthy() != a[0].truthy()))
}
fn main_to_s(_th: &mut Thread, _s: Value, _a: &[Value], _b: Value) -> R {
    Ok(str_from("main"))
}
fn main_def_target(s: Value) -> Value {
    let wrapper = ivar_get(s, intern("__jd_main_wrap"));
    if is_module(wrapper) { wrapper } else { vm().c.object }
}
fn main_include(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let o = main_def_target(s);
    call_blk(th, o, intern("include"), a, b)
}
fn main_visibility(th: &mut Thread, s: Value, a: &[Value], _b: Value, v: Visi) -> R {
    let o = main_def_target(s);
    if a.is_empty() {
        let c = crate::module::visibility_cref(caller_frame(th));
        rcref(c).visi = v;
        return Ok(Value::NIL);
    }
    for &n in a {
        let names = if is_array(n) { ary(n).clone() } else { vec![n] };
        for n in names {
            let n = expect_sym(th, n)?;
            set_visibility(th, o, n, v)?;
        }
    }
    Ok(if a.len() == 1 { a[0] } else { ary_new(a.to_vec()) })
}

pub fn init() {
    let c = &vm().c;
    let (bo, k, o) = (c.basic_object, c.kernel, c.object);
    def_private(bo, "initialize", -1, |th, _, a, _| { let kw = th.take_kw(); if !a.is_empty() && !(kw && a.len() == 1 && is_hash(a[0]) && hash_len(a[0]) == 0) { return Err(raise_argc(th, a.len(), 0, 0)); } Ok(Value::NIL) });
    def(bo, "==", 1, k_equal);
    def(bo, "equal?", 1, k_equal);
    def(bo, "!", 0, k_not);
    def(bo, "!=", 1, k_neq);
    def(bo, "__send__", -1, k_send);
    def(bo, "__id__", 0, k_object_id);
    def(bo, "instance_eval", -1, k_instance_eval);
    def(bo, "instance_exec", -1, k_instance_exec);
    def_private(bo, "method_missing", -1, |th, s, a, _| {
        let n = if a.is_empty() { intern("?") } else { a[0] };
        // reached via `super` from a user method_missing (ActiveModel attribute methods):
        // a private/protected method of that name means the call failed on visibility
        let visi = if is_symbol(n) {
            find_method(class_of(s), n).filter(|&m| !matches!(rme(m).kind, MeKind::Undef)).map(|m| rme(m).visi).filter(|v| matches!(v, Visi::Private | Visi::Protected))
        } else {
            None
        };
        let vcall = visi.is_none() && a.len() == 1 && jdruby_runtime::call::mm_reason_vcall(s, n);
        Err(raise_no_method(th, s, n, vcall, visi))
    });
    for h in ["singleton_method_added", "singleton_method_removed", "singleton_method_undefined"] {
        def_private(bo, h, 1, |_, _, _, _| Ok(Value::NIL));
    }
    // Kernel instance methods (public)
    def(k, "nil?", 0, k_nil_p);
    def(k, "===", 1, k_eqq);
    // (Kernel#=~ was removed in Ruby 3.2: Object does not respond to =~; NilClass has its own)
    let _ = k_match;
    def(k, "!~", 1, k_nmatch);
    def(k, "eql?", 1, k_equal);
    def(k, "hash", 0, k_obj_hash);
    def(k, "<=>", 1, |th, s, a, _| Ok(if s == a[0] || rb_eq(th, s, a[0])? { Value::fixnum(0) } else { Value::NIL }));
    def(k, "class", 0, k_class);
    def(k, "singleton_class", 0, k_singleton_class);
    def(vm().c.module, "singleton_class?", 0, |_, s, _, _| Ok(bool_v(cdata(s).singleton)));
    def(k, "frozen?", 0, k_frozen);
    def(k, "freeze", 0, k_freeze);
    def(k, "then", 0, k_then);
    def(k, "yield_self", 0, k_then);
    def(k, "tap", 0, k_tap);
    def(k, "itself", 0, k_itself);
    def(k, "dup", 0, k_dup);
    def(k, "clone", -1, k_clone);
    def(k, "to_s", 0, k_to_s);
    def(k, "inspect", 0, k_inspect);
    def(k, "display", -1, k_display);
    def(k, "methods", -1, k_methods);
    def(k, "public_methods", -1, k_public_methods);
    def(k, "private_methods", -1, k_private_methods);
    def(k, "protected_methods", -1, k_protected_methods);
    def(k, "singleton_methods", -1, k_singleton_methods);
    def(k, "instance_variable_get", 1, k_ivar_get);
    def(k, "instance_variable_set", 2, k_ivar_set);
    def(k, "instance_variable_defined?", 1, k_ivar_defined);
    def(k, "instance_variables", 0, k_ivars);
    def(k, "remove_instance_variable", 1, k_remove_ivar);
    def(k, "instance_of?", 1, k_instance_of);
    def(k, "kind_of?", 1, k_is_a);
    def(k, "is_a?", 1, k_is_a);
    def(k, "send", -1, k_send);
    jdruby_runtime::call::kwflat_builtin(k_send);
    jdruby_runtime::call::kwflat_builtin(k_public_send);
    def(k, "public_send", -1, k_public_send);
    def(k, "respond_to?", -1, k_respond_to);
    def_private(k, "respond_to_missing?", 2, k_respond_to_missing);
    def(k, "object_id", 0, k_object_id);
    def(k, "extend", -1, k_extend);
    def(k, "define_singleton_method", -1, k_define_singleton_method);
    def(k, "method", 1, k_method);
    def(k, "public_method", 1, k_public_method);
    def(k, "singleton_method", 1, k_singleton_method);
    def(k, "enum_for", -1, k_enum_for);
    def(k, "to_enum", -1, k_enum_for);
    def_private(k, "initialize_copy", 1, |th, s, a, _| {
        if s != a[0] {
            check_frozen(th, s)?;
            if obj_class(s) != obj_class(a[0]) {
                return Err(th.type_error("initialize_copy should take same class object"));
            }
        }
        Ok(s)
    });
    def_private(k, "initialize_dup", 1, |th, s, a, _| call(th, s, sym::INITIALIZE_COPY, a));
    // yj6: a closure reading its method's lazy `&blk` parameter before the
    // env slot is filled (jdruby-lower read_local_x, FUNC_BLK_LAZY_ENV): the
    // home method's block; arg: may be kept (escape a frame block first)
    def_private(k, "__jd_outer_blk", 1, |th, _, a, _| {
        let fr = caller_frame(th);
        let v = if fr.is_null() || unsafe { (*fr).meta.is_null() } {
            Value::NIL
        } else {
            let f = unsafe { &*fr };
            match unsafe { (*f.meta).kind } {
                FuncKind::Method => f.blk,
                FuncKind::Block | FuncKind::Lambda if is_proc(f.data) => rproc(f.data).outer_blk,
                _ => Value::NIL,
            }
        };
        Ok(if a[0].truthy() { block_escape(v) } else { v })
    });
    // `ruby -n` / `-p` define private Kernel#chomp/chop/sub/gsub working on the caller's
    // `$_` (ruby.c rb_define_global_function when -n/-p); the driver's loop wrapper calls
    // this first (compat3: core/kernel/chomp_spec, chop_spec, sub_spec, gsub_spec)
    def_private(k, "__jd_loop_methods", 0, |_, _, _, _| {
        let k = vm().c.kernel;
        def_mf_private(k, "chomp", -1, |th, _, a, _| loop_line_op(th, "chomp", a, Value::NIL));
        def_mf_private(k, "chop", 0, |th, _, a, _| loop_line_op(th, "chop", a, Value::NIL));
        def_mf_private(k, "sub", -1, |th, _, a, b| loop_line_op(th, "sub", a, b));
        def_mf_private(k, "gsub", -1, |th, _, a, b| loop_line_op(th, "gsub", a, b));
        Ok(Value::NIL)
    });
    def_private(k, "initialize_clone", -1, |th, s, a, _| {
        let kw = th.take_kw();
        let n = if kw { a.len().saturating_sub(1) } else { a.len() };
        if n != 1 {
            return Err(raise_argc(th, n, 1, 1isize));
        }
        call(th, s, sym::INITIALIZE_COPY, &a[..1])
    });
    // Kernel module functions
    let _ = jdruby_runtime::vm::GVAR_TRACE_HOOK.set(gvar_trace_fire);
    for (n, ar, f) in [
        ("trace_var", -1, k_trace_var as RFn),
        ("untrace_var", -1, k_untrace_var),
        ("puts", -1, k_puts),
        ("print", -1, k_print),
        ("p", -1, k_p),
        ("pp", -1, k_p),
        ("Integer", -1, k_integer),
        ("Float", -1, k_float),
        ("String", 1, k_string),
        ("Array", 1, k_array),
        ("Hash", 1, k_hash),
        ("raise", -1, k_raise),
        ("fail", -1, k_raise),
        ("loop", 0, k_loop),
        ("lambda", 0, k_lambda),
        ("proc", 0, k_proc),
        ("block_given?", 0, k_block_given),
        ("catch", -1, k_catch),
        ("throw", -1, k_throw),
        ("exit", -1, k_exit),
        ("exit!", -1, k_exit_bang),
        ("abort", -1, k_abort),
        ("at_exit", 0, k_at_exit),
        ("require", 1, k_require),
        ("require_relative", 1, k_require_relative),
        ("load", -1, k_load),
        ("caller", -1, k_caller),
        ("__method__", 0, k_method_name),
        ("__callee__", 0, |th, _, _, _| {
            let me = method_name_me(th);
            Ok(if is_internal(me, INT_ME) { rme(me).name } else { Value::NIL })
        }),
        ("sleep", -1, k_sleep),
        ("rand", -1, k_rand),
        ("srand", -1, k_srand),
        ("warn", -1, k_warn),
        ("gets", -1, k_gets),
        // Kernel#readline / #readlines = ARGF.readline / ARGF.readlines (rb_f_readline)
        ("readline", -1, |th, _, a, _| {
            let kw = th.take_kw();
            let argf = jdruby_runtime::entry::const_get_in(th, vm().c.object, intern("ARGF"), false)?;
            let l = call_kw(th, argf, intern("readline"), a, Value::NIL, kw)?;
            set_last_line(th, l);
            Ok(l)
        }),
        ("readlines", -1, |th, _, a, _| {
            let kw = th.take_kw();
            let argf = jdruby_runtime::entry::const_get_in(th, vm().c.object, intern("ARGF"), false)?;
            call_kw(th, argf, intern("readlines"), a, Value::NIL, kw)
        }),
        ("format", -1, k_format),
        ("sprintf", -1, k_format),
        ("printf", -1, k_printf),
        ("binding", 0, k_binding),
        ("local_variables", 0, k_local_variables),
        ("eval", -1, k_eval),
        ("putc", 1, |th, _, a, _| { let out = gvar_raw("$stdout"); call_str(th, out, "putc", a)?; Ok(a[0]) }),
        ("global_variables", 0, |_, _, _, _| { let out = ary_new(vec![]); let mut ks: Vec<u64> = vm().globals.keys().copied().collect(); ks.sort(); for k in ks { let v = Value(k); if !sym_str(v).contains('%') { ary_push(out, v); } } Ok(out) }),
        ("autoload", 2, k_autoload),
        ("autoload?", -1, |th, _, a, b| { let k = autoload_scope(th); crate::module::m_autoload_p(th, k, a, b) }),
        ("trap", -1, k_trap),
        ("system", -1, k_system),
        ("`", 1, k_backtick),
        ("caller_locations", -1, k_caller_locations),
    ] {
        def_mf(k, n, ar, f);
    }
    def_private(k, "frozen_string_literal_dummy", 0, k_frozen_literal);
    init_warning();
    // nil / true / false
    let (n, t, f) = (c.nil, c.true_, c.false_);
    def(n, "to_s", 0, nil_to_s);
    def(n, "to_a", 0, |_, _, _, _| Ok(ary_new(vec![])));
    def(n, "to_h", 0, |_, _, _, _| Ok(hash_new()));
    def(n, "to_i", 0, |_, _, _, _| Ok(Value::fixnum(0)));
    def(n, "to_f", 0, |_, _, _, _| Ok(float_new(0.0)));
    def(n, "to_r", 0, |th, _, _, _| crate::numeric::rational_new(th, Value::fixnum(0), Value::fixnum(1)));
    def(n, "rationalize", -1, |th, _, a, _| { check_args(th, a, 0, 1)?; crate::numeric::rational_new(th, Value::fixnum(0), Value::fixnum(1)) });
    def(n, "inspect", 0, nil_inspect);
    def(n, "nil?", 0, |_, _, _, _| Ok(Value::TRUE));
    def(n, "&", 1, and_op);
    def(n, "|", 1, or_op);
    def(n, "^", 1, xor_op);
    def(n, "=~", 1, |_, _, _, _| Ok(Value::NIL));
    for cl in [t, f] {
        def(cl, "to_s", 0, bool_to_s);
        def(cl, "inspect", 0, bool_to_s);
        def(cl, "&", 1, and_op);
        def(cl, "|", 1, or_op);
        def(cl, "^", 1, xor_op);
        def(cl, "===", 1, k_equal);
    }
    // compat11: NilClass#^ and FalseClass#^ are aliases of #| (same result for nil/false)
    def_alias(n, "^", "|");
    def_alias(f, "^", "|");
    for cl in [n, t, f] {
        undef_method(singleton_class_of(cl).unwrap(), sym::NEW);
    }
    let _ = o;
    // main
    let m = vm().main_obj;
    let sc = singleton_class_of(m).unwrap();
    def(sc, "to_s", 0, main_to_s);
    def(sc, "inspect", 0, main_to_s);
    def_private(sc, "include", -1, main_include);
    def_private(sc, "public", -1, |th, s, a, b| main_visibility(th, s, a, b, Visi::Public));
    def_private(sc, "private", -1, |th, s, a, b| main_visibility(th, s, a, b, Visi::Private));
    def_private(sc, "define_method", -1, |th, _s, a, b| {
        let o = vm().c.object;
        crate::module::define_method_impl(th, o, a, b)
    });
    def_private(sc, "using", 1, |th, s, a, _| { let fr = caller_frame(th); crate::module::using_in(th, fr, a[0], true)?; Ok(s) });
    init_trace();
}

/// TracePoint primitives; the class itself is lib/jdruby/tracepoint.rb
/// (autoloaded), the fire sites are in the runtime (`trace_fire`).
fn init_trace() {
    let (k, o) = (vm().c.kernel, vm().c.object);
    def_private(k, "__jd_trace_set", 2, |_, _, a, _| {
        let m = if a[0].is_fixnum() { a[0].as_fixnum() as u32 } else { 0 };
        trace_set(m, a[1]);
        Ok(Value::NIL)
    });
    def_private(k, "__jd_trace_points", 0, |_, _, _, _| Ok(trace_state(false)));
    def_private(k, "__jd_trace_funcs", 0, |_, _, _, _| Ok(trace_state(true)));
    def_private(k, "__jd_trace_active?", 0, |_, _, _, _| Ok(Value::from_bool(trace_arg(0).is_some())));
    def_private(k, "__jd_trace_arg", 1, |th, _, a, _| {
        let i = if a[0].is_fixnum() { a[0].as_fixnum() as usize } else { usize::MAX };
        trace_arg(i).ok_or_else(|| th.runtime_error("access from outside"))
    });
    def_private(k, "__jd_trace_binding", 0, |_, _, _, _| Ok(trace_binding()));
    def_private(k, "__jd_trace_proc", 0, |_, _, _, _| {
        let fr = trace_frame();
        Ok(if !fr.is_null() && is_proc(unsafe { (*fr).data }) { block_escape(unsafe { (*fr).data }) } else { Value::NIL })
    });
    def_private(k, "__jd_trace_in", 1, |_, _, a, _| Ok(Value::from_bool(trace_set_in(a[0].truthy()))));
    fn stf(th: &mut Thread, _: Value, a: &[Value], _: Value) -> R {
        let tp = call(th, vm().c.object, intern("const_get"), &[intern("TracePoint")])?;
        call(th, tp, intern("__set_trace_func"), &[a[0], Value::NIL])
    }
    def_private(k, "set_trace_func", 1, stf);
    def(singleton_class_of(k).unwrap(), "set_trace_func", 1, stf);
    let _ = o;
}
