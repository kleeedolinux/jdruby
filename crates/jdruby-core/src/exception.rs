//! Exception and its subclasses.
use crate::util::*;
use jdruby_runtime::*;

fn e_init(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 0, 1)?;
    ivar_set_raw(s, sym::IV_MESG, arg(a, 0));
    Ok(Value::NIL)
}
fn e_exception_s(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let kw = th.take_kw();
    new_instance(th, s, a, b, kw)
}
fn e_exception(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if a.is_empty() || a[0] == s {
        return Ok(s);
    }
    let n = crate::kernel::obj_dup(th, s)?;
    ivar_set_raw(n, sym::IV_MESG, a[0]);
    ivar_remove(n, sym::IV_BT);
    ivar_remove(n, sym::IV_BTLOC);
    Ok(n)
}
fn e_to_s(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let m = ivar_get(s, sym::IV_MESG);
    if m.is_nil() {
        return Ok(str_from(class_name(obj_class(s))));
    }
    to_s(th, m)
}
fn e_message(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    to_s(th, s)
}
fn e_detailed_message(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let (_, kw) = kwargs(th, a);
    let hlv = kw_get(th, kw, "highlight")?.unwrap_or(Value::NIL);
    if !(hlv.is_nil() || hlv == Value::TRUE || hlv == Value::FALSE) {
        let i = inspect_str(th, hlv)?;
        return Err(th.arg_error(format!("expected true or false as highlight: {}", i)));
    }
    let hl = hlv.truthy();
    let m = call(th, s, sym::MESSAGE, &[])?;
    let ms = if is_string(m) { str_lossy(m) } else { String::new() };
    let cls = class_name(obj_class(s));
    if ms.is_empty() {
        let t = if obj_class(s) == vm().c.runtime_error { "unhandled exception".to_string() } else { cls };
        return Ok(str_from(if hl { format!("\x1b[1;4m{}\x1b[m", t) } else { t }));
    }
    if class_name_opt(obj_class(s)).is_none() {
        return Ok(str_from(if hl { format!("\x1b[1m{}\x1b[m", ms) } else { ms }));
    }
    let mut it = ms.splitn(2, '\n');
    let first = it.next().unwrap_or("");
    if hl {
        let mut out = format!("\x1b[1m{} (\x1b[1;4m{}\x1b[m\x1b[1m)\x1b[m", first, cls);
        if let Some(rest) = it.next() {
            for l in rest.split('\n') {
                out.push_str(&format!("\n\x1b[1m{}\x1b[m", l));
            }
        }
        return Ok(str_from(out));
    }
    Ok(str_from(match it.next() {
        Some(rest) => format!("{} ({})\n{}", first, cls, rest),
        None => format!("{} ({})", first, cls),
    }))
}
fn e_inspect(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let cls = class_name(obj_class(s));
    let m = to_s(th, s)?;
    let ms = str_lossy(m);
    if ms.is_empty() {
        return Ok(str_from(cls));
    }
    if ms.contains('\n') {
        return Ok(str_from(format!("#<{}:{}>", cls, str_inspect(m))));
    }
    Ok(str_from(format!("#<{}: {}>", cls, ms)))
}
fn e_backtrace(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(ivar_get(s, sym::IV_BT))
}
fn e_backtrace_locations(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let key = sym::IV_BTLOC;
    let c = ivar_get(s, key);
    if c == Value::FALSE {
        return Ok(Value::NIL);
    }
    if !c.is_nil() {
        return Ok(c);
    }
    let bt = ivar_get(s, sym::IV_BT);
    if !is_array(bt) {
        return Ok(Value::NIL);
    }
    if !ary_ref(bt).is_empty() && ary_ref(bt).iter().all(|&x| !is_string(x)) {
        return Ok(bt);
    }
    let lines: Vec<_> = ary_ref(bt).iter().filter(|&&x| is_string(x)).map(|&x| TraceLine {
        line: str_lossy(x),
        evaluated: ivar_get(x, evaluated_line_key()).truthy(),
    }).collect();
    let locs = ary_collect(lines.iter().map(crate::kernel::location_from_record));
    ivar_set_raw(s, key, locs);
    Ok(locs)
}
fn e_set_backtrace(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let v = a[0];
    if v.is_nil() {
        // The location records survive clearing a previously captured trace.
        // Resolve them before discarding their lazily materialized source.
        e_backtrace_locations(th, s, &[], Value::NIL)?;
        ivar_remove(s, sym::IV_BT);
        return Ok(v);
    }
    let is_loc = |x: Value| x.is_heap() && class_name(obj_class(x)) == "Thread::Backtrace::Location";
    let ok = is_string(v) || (is_array(v) && (ary_ref(v).iter().all(|&x| is_string(x)) || ary_ref(v).iter().all(|&x| is_loc(x))));
    if !ok {
        return Err(th.type_error("backtrace must be an Array of String or an Array of Thread::Backtrace::Location"));
    }
    let locs = is_array(v) && !ary_ref(v).is_empty() && ary_ref(v).iter().all(|&x| is_loc(x));
    let bt = if is_string(v) { ary_new(vec![v]) } else if locs { ary_collect(ary_ref(v).to_vec().into_iter().map(|l| crate::kernel::location_line(l).map_or(Value::NIL, |t| str_from(&t)))) } else { v };
    let previous = if locs { v } else { e_backtrace_locations(th, s, &[], Value::NIL)? };
    ivar_set_raw(s, sym::IV_BT, bt);
    ivar_set_raw(s, sym::IV_BTLOC, if previous.is_nil() { Value::FALSE } else { previous });
    Ok(bt)
}
fn e_cause(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(ivar_get(s, sym::IV_CAUSE))
}
fn e_eq(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let o = a[0];
    if s == o {
        return Ok(Value::TRUE);
    }
    if obj_class(s) != obj_class(o) {
        return Ok(Value::FALSE);
    }
    let (m1, m2) = (call(th, s, sym::MESSAGE, &[])?, call(th, o, sym::MESSAGE, &[])?);
    Ok(bool_v(rb_eq(th, m1, m2)? && rb_eq(th, ivar_get(s, sym::IV_BT), ivar_get(o, sym::IV_BT))?))
}
/// Exception#full_message(highlight:, order:) (CRuby rb_error_write): message from
/// #detailed_message, backtrace, then the causes.
fn e_full_message(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let (_, kw) = kwargs(th, a);
    let hl = match kw_get(th, kw, "highlight")? {
        Some(v) => v,
        None => call_str(th, vm().c.exception, "to_tty?", &[])?,
    };
    if !(hl.is_nil() || hl == Value::TRUE || hl == Value::FALSE) {
        let i = inspect_str(th, hl)?;
        return Err(th.arg_error(format!("expected true or false as highlight: {}", i)));
    }
    let hl = hl.truthy();
    let order = kw_get(th, kw, "order")?.unwrap_or(Value::NIL);
    let bottom = if order.is_nil() || order == intern("top") {
        false
    } else if order == intern("bottom") {
        true
    } else {
        let i = inspect_str(th, order)?;
        return Err(th.arg_error(format!("expected :top or :bottom as order: {}", i)));
    };
    let caller = if is_array(ivar_get(s, sym::IV_BT)) {
        None
    } else {
        backtrace(th, 1).into_iter().next().map(|loc| match loc.find(":in ") {
            Some(i) => format!("{}:in 'full_message'", &loc[..i]),
            None => loc,
        })
    };
    let mut out = String::new();
    let mut seen = vec![];
    let mut e = s;
    let mut first = true;
    while e.is_heap() && is_exception(e) && !seen.contains(&e.0) && seen.len() < 16 {
        seen.push(e.0);
        let opts = hash_new();
        if let Some(kw) = kw.filter(|k| is_hash(*k)) {
            for (k, v) in hash_pairs(kw) {
                hash_set(th, opts, k, v)?;
            }
        }
        hash_set(th, opts, intern("highlight"), bool_v(hl))?;
        let m = if respond_to(e, intern("detailed_message"), true) { call_kw(th, e, intern("detailed_message"), &[opts], Value::NIL, true)? } else { Value::NIL };
        let ms = if is_string(m) {
            str_lossy(m)
        } else if !m.is_nil() {
            let s2 = if respond_to(m, intern("to_str"), true) { call_str(th, m, "to_str", &[])? } else { to_s(th, m)? };
            str_lossy(s2)
        } else {
            let c = class_name(obj_class(e));
            if hl { format!("\x1b[1;4m{}\x1b[m", c) } else { c }
        };
        let bt: Vec<String> = {
            let b = ivar_get(e, sym::IV_BT);
            if is_array(b) {
                let mut v = vec![];
                for x in ary_ref(b).clone() {
                    v.push(if is_string(x) { str_lossy(x) } else { str_lossy(to_s(th, x)?) });
                }
                v
            } else {
                vec![]
            }
        };
        let head = match bt.first() {
            Some(h) => format!("{}: ", h),
            None => match (&caller, first) {
                (Some(c), true) => format!("{}: ", c),
                _ => String::new(),
            },
        };
        let mut msg = format!("{}{}", head, ms);
        if !msg.ends_with('\n') {
            msg.push('\n');
        }
        if bottom {
            let mut part = String::new();
            if first {
                part.push_str(if hl { "\x1b[1mTraceback\x1b[m (most recent call last):\n" } else { "Traceback (most recent call last):\n" });
            }
            append_backtrace(&mut part, &bt, true);
            part.push_str(&msg);
            out = format!("{}{}", part, out);
        } else {
            out.push_str(&msg);
            append_backtrace(&mut out, &bt, false);
        }
        first = false;
        e = ivar_get(e, sym::IV_CAUSE);
    }
    Ok(str_from(out))
}
fn ne_init(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    ivar_set_raw(s, sym::IV_MESG, arg(&a, 0));
    ivar_set_raw(s, sym::IV_NAME, arg(&a, 1));
    if let Some(r) = kw_get(th, kw, "receiver")? {
        ivar_set_raw(s, sym::IV_RECV, r);
    }
    if obj_class(s) == vm().c.no_method_error || is_a(s, vm().c.no_method_error) {
        ivar_set_raw(s, sym::IV_ARGS, if a.len() > 2 { a[2] } else { ary_new(vec![]) });
    }
    Ok(Value::NIL)
}
fn ne_receiver(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    if !ivar_defined(s, sym::IV_RECV) {
        return Err(th.arg_error("no receiver is available"));
    }
    Ok(ivar_get(s, sym::IV_RECV))
}
fn ke_init(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    ivar_set_raw(s, sym::IV_MESG, arg(&a, 0));
    if let Some(r) = kw_get(th, kw, "receiver")? {
        ivar_set_raw(s, sym::IV_RECV, r);
    }
    if let Some(k) = kw_get(th, kw, "key")? {
        ivar_set_raw(s, sym::IV_KEY, k);
    }
    Ok(Value::NIL)
}
fn ke_key(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    if !ivar_defined(s, sym::IV_KEY) {
        return Err(th.arg_error("no key is available"));
    }
    Ok(ivar_get(s, sym::IV_KEY))
}
fn se_init(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let mut st = 0i64;
    let mut rest = a;
    if let Some(&f) = a.first() {
        if f == Value::TRUE || f == Value::FALSE || is_integer(f) {
            st = if f == Value::TRUE { 0 } else if f == Value::FALSE { 1 } else { expect_int(th, f)? };
            rest = &a[1..];
        }
    }
    ivar_set_raw(s, sym::IV_STATUS, fix(st));
    // (no message: the class name, as any Exception.new; Kernel#exit passes "exit" itself)
    ivar_set_raw(s, sym::IV_MESG, if rest.is_empty() { str_from(class_name(obj_class(s))) } else { rest[0] });
    Ok(Value::NIL)
}
fn fe_init(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    ivar_set_raw(s, sym::IV_MESG, arg(&a, 0));
    if let Some(r) = kw_get(th, kw, "receiver")? {
        ivar_set_raw(s, sym::IV_RECV, r);
    }
    Ok(Value::NIL)
}
const SIGNAMES: [(&str, i64); 35] = [("EXIT", 0), ("HUP", 1), ("INT", 2), ("QUIT", 3), ("ILL", 4), ("TRAP", 5), ("ABRT", 6), ("IOT", 6), ("BUS", 7), ("FPE", 8), ("KILL", 9), ("USR1", 10), ("SEGV", 11), ("USR2", 12), ("PIPE", 13), ("ALRM", 14), ("TERM", 15), ("STKFLT", 16), ("CHLD", 17), ("CLD", 17), ("CONT", 18), ("STOP", 19), ("TSTP", 20), ("TTIN", 21), ("TTOU", 22), ("URG", 23), ("XCPU", 24), ("XFSZ", 25), ("VTALRM", 26), ("PROF", 27), ("WINCH", 28), ("IO", 29), ("POLL", 29), ("PWR", 30), ("SYS", 31)];
/// SignalException.new(sig [, message]): sig is a number (then an optional
/// message), or a name with or without "SIG" (String or Symbol).
fn sigexc_init(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 2)?;
    let (signo, msg) = if a[0].is_fixnum() || is_integer(a[0]) {
        let n = expect_int(th, a[0])?;
        if !(0..65).contains(&n) {
            return Err(th.arg_error(format!("invalid signal number ({})", n)));
        }
        let m = if a.len() > 1 {
            to_s_string(th, a[1])?
        } else {
            match SIGNAMES.iter().find(|x| x.1 == n && x.0 != "IOT" && x.0 != "CLD" && x.0 != "POLL") {
                Some(x) => format!("SIG{}", x.0),
                None => format!("SIG{}", n),
            }
        };
        (n, m)
    } else {
        if a.len() > 1 {
            return Err(th.arg_error(format!("wrong number of arguments (given {}, expected 1)", a.len())));
        }
        let name = if a[0].is_static_sym() || is_symbol(a[0]) {
            sym_str(a[0]).to_string()
        } else if is_string(a[0]) {
            String::from_utf8_lossy(&rstr(a[0]).s).into_owned()
        } else {
            return Err(th.arg_error(format!("bad signal type {}", class_name(obj_class(a[0])))));
        };
        let short = name.strip_prefix("SIG").unwrap_or(&name);
        match SIGNAMES.iter().find(|x| x.0 == short) {
            Some(x) => (x.1, format!("SIG{}", short)),
            None => return Err(th.arg_error(format!("unsupported signal 'SIG{}'", short))),
        }
    };
    ivar_set_raw(s, sym::IV_MESG, str_from(&msg));
    ivar_set_raw(s, intern("__signo"), fix(signo));
    Ok(Value::NIL)
}
fn interrupt_init(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 0, 1)?;
    let m = if a.is_empty() { str_from("Interrupt") } else { a[0] };
    ivar_set_raw(s, sym::IV_MESG, m);
    ivar_set_raw(s, intern("__signo"), fix(2));
    Ok(Value::NIL)
}
/// SystemCallError's (msg, errno, loc) split of `a` (CRuby syserr_initialize).
fn sce_args(th: &mut Thread, cls: Value, a: &[Value]) -> R<(Value, Value, Value)> {
    if cls == vm().c.system_call_error {
        check_args(th, a, 1, 3)?;
        let (m, e, l) = if a.len() == 1 && !is_string(a[0]) && !a[0].is_nil() { (Value::NIL, a[0], Value::NIL) } else { (a[0], arg(a, 1), arg(a, 2)) };
        let e = if e.is_nil() || is_integer(e) {
            e
        } else if respond_to(e, intern("to_int"), true) {
            call_str(th, e, "to_int", &[])?
        } else if is_a(e, vm().c.numeric) {
            call_str(th, e, "to_i", &[])?
        } else {
            return Err(th.type_error(format!("no implicit conversion of {} into Integer", class_name(obj_class(e)))));
        };
        Ok((m, e, l))
    } else {
        check_args(th, a, 0, 2)?;
        Ok((arg(a, 0), Value::NIL, arg(a, 1)))
    }
}
fn sce_new(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let mut cls = s;
    if s == vm().c.system_call_error {
        let (_, e, _) = sce_args(th, s, a)?;
        if e.is_fixnum() {
            let n = e.as_fixnum();
            if (1..4096).contains(&n) {
                cls = errno_class(n as i32);
            }
        }
    }
    if cls != s {
        // Errno::X.new takes (msg, loc); keep the original errno
        let (m, _, l) = sce_args(th, s, a)?;
        let o = new_instance(th, cls, &[m, l], b, false)?;
        return Ok(o);
    }
    new_instance(th, cls, a, b, false)
}
fn sce_init(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let cls = obj_class(s);
    let generic = cls == vm().c.system_call_error;
    let (msg, mut errno, loc) = sce_args(th, if generic { cls } else { Value::NIL }, a)?;
    if !generic {
        errno = match const_lookup(cls, intern("Errno")) {
            Some(v) if v.is_fixnum() => v,
            _ => Value::NIL,
        };
    }
    let msg = if msg.is_nil() { None } else { Some(String::from_utf8_lossy(&rstr(expect_str(th, msg)?).s).into_owned()) };
    let base = if errno.is_fixnum() {
        let n = errno.as_fixnum();
        match i32::try_from(n) {
            Ok(n) if (1..4096).contains(&n) && crate::sys::errno_name(n).is_some() || n == 0 => errno_message(n),
            _ => format!("Unknown error {}", n),
        }
    } else if errno.is_nil() {
        "unknown error".into()
    } else {
        format!("Unknown error {}", inspect_str(th, errno)?)
    };
    let base = if loc.is_nil() { base } else { format!("{} @ {}", base, to_s_string(th, loc)?) };
    let m = match msg {
        Some(m) => format!("{} - {}", base, m),
        None => base,
    };
    ivar_set_raw(s, sym::IV_MESG, str_from(m));
    ivar_set_raw(s, sym::IV_ERRNO, errno);
    Ok(Value::NIL)
}
fn errno_text(th: &mut Thread, s: Value, errno: Value) -> R<Option<String>> {
    let c = obj_class(s);
    let n = if errno.is_fixnum() { Some(errno.as_fixnum()) } else {
        match const_lookup(c, intern("Errno")) {
            Some(v) if v.is_fixnum() => Some(v.as_fixnum()),
            _ => None,
        }
    };
    let _ = th;
    Ok(n.map(|n| errno_message(n as i32)))
}
pub fn errno_message(n: i32) -> String {
    if n == 0 {
        return "Success".into();
    }
    crate::sys::strerror_s(n)
}
/// `Errno::ENOENT` etc. with a path detail.
pub fn raise_errno_code(th: &mut Thread, code: i32, detail: &str) -> Exc {
    raise_errno(th, &std::io::Error::from_raw_os_error(code), detail)
}
pub fn errno_class(code: i32) -> Value {
    match crate::sys::errno_name(code) {
        Some(n) => const_get_own(vm().c.errno, intern(n)).unwrap_or(vm().c.system_call_error),
        None => vm().c.system_call_error,
    }
}
/// Raises `Errno::X` with CRuby's "<strerror> @ <func> - <detail>" message
/// (`func` empty: "<strerror> - <detail>"; `detail` empty: just "<strerror>").
pub fn raise_errno_at(th: &mut Thread, code: i32, func: &str, detail: &str) -> Exc {
    let mut msg = errno_message(code);
    if !func.is_empty() && !detail.is_empty() {
        msg = format!("{} @ {} - {}", msg, func, detail);
    } else if !detail.is_empty() {
        msg = format!("{} - {}", msg, detail);
    }
    let e = exc_new(errno_class(code), &msg);
    ivar_set_raw(e, sym::IV_ERRNO, fix(code as i64));
    raise_value(th, e)
}
pub fn raise_errno(th: &mut Thread, err: &std::io::Error, detail: &str) -> Exc {
    let code = err.raw_os_error().unwrap_or(0);
    raise_errno_at(th, code, "rb_sysopen", detail)
}

pub fn init() {
    let c = &vm().c;
    let e = c.exception;
    def_s(e, "exception", -1, e_exception_s);
    def_private(e, "initialize", -1, e_init);
    def(e, "exception", -1, e_exception);
    def(e, "to_s", 0, e_to_s);
    def(e, "message", 0, e_message);
    def(e, "detailed_message", -1, e_detailed_message);
    def(e, "inspect", 0, e_inspect);
    def(e, "backtrace", 0, e_backtrace);
    def(e, "backtrace_locations", 0, e_backtrace_locations);
    def(e, "set_backtrace", 1, e_set_backtrace);
    def(e, "cause", 0, e_cause);
    def(e, "==", 1, e_eq);
    def(e, "full_message", -1, e_full_message);
    def_private(c.name_error, "initialize", -1, ne_init);
    def(c.name_error, "name", 0, |_, s, _, _| Ok(ivar_get(s, sym::IV_NAME)));
    def(c.name_error, "receiver", 0, ne_receiver);
    // SyntaxError#path: the file of a parse error ("<file>:<line>: ..." messages from
    // require/load/eval), nil for one built directly
    def(c.syntax_error, "path", 0, |th, s, _, _| {
        let p = ivar_get(s, intern("path"));
        if !p.is_nil() {
            return Ok(p);
        }
        let m = call_str(th, s, "message", &[])?;
        if !is_string(m) {
            return Ok(Value::NIL);
        }
        let t = String::from_utf8_lossy(&rstr(m).s).into_owned();
        let first = t.lines().next().unwrap_or("");
        let mut parts = first.splitn(3, ':');
        if let (Some(f), Some(l), Some(_)) = (parts.next(), parts.next(), parts.next()) {
            if !f.is_empty() && !l.is_empty() && l.trim_start_matches('-').chars().all(|c| c.is_ascii_digit()) {
                return Ok(str_from(f));
            }
        }
        Ok(Value::NIL)
    });
    def(c.no_method_error, "args", 0,|_, s, _, _| { let v = ivar_get(s, sym::IV_ARGS); Ok(if v.is_nil() { ary_new(vec![]) } else { v }) });
    def_private(c.key_error, "initialize", -1, ke_init);
    def(c.key_error, "key", 0, ke_key);
    def(c.key_error, "receiver", 0, ne_receiver);
    let nmpke = c.no_matching_pattern_key_error;
    def_private(nmpke, "initialize", -1, |th, s, a, _| {
        let (a, kw) = kwargs(th, a);
        check_args(th, &a, 0, 1)?;
        ivar_set_raw(s, sym::IV_MESG, arg(&a, 0));
        if let Some(m) = kw_get(th, kw, "matchee")? {
            ivar_set_raw(s, intern("__matchee"), m);
        }
        if let Some(k) = kw_get(th, kw, "key")? {
            ivar_set_raw(s, sym::IV_KEY, k);
        }
        Ok(Value::NIL)
    });
    def(nmpke, "matchee", 0, |th, s, _, _| { if !ivar_defined(s, intern("__matchee")) { return Err(th.arg_error("no matchee is available")); } Ok(ivar_get(s, intern("__matchee"))) });
    def(nmpke, "key", 0, |th, s, _, _| { if !ivar_defined(s, sym::IV_KEY) { return Err(th.arg_error("no key is available")); } Ok(ivar_get(s, sym::IV_KEY)) });
    def(c.stop_iteration, "result", 0, |_, s, _, _| Ok(ivar_get(s, sym::IV_RESULT)));
    def(c.load_error, "path", 0, |_, s, _, _| Ok(ivar_get(s, intern("@path"))));
    def_private(c.system_exit, "initialize", -1, se_init);
    def(c.system_exit, "status", 0, |_, s, _, _| Ok(ivar_get(s, sym::IV_STATUS)));
    def(c.system_exit, "success?", 0, |_, s, _, _| Ok(bool_v(ivar_get(s, sym::IV_STATUS) == Value::fixnum(0))));
    def_private(c.frozen_error, "initialize", -1, fe_init);
    def(c.frozen_error, "receiver", 0, ne_receiver);
    def(c.uncaught_throw_error, "tag", 0, |_, s, _, _| Ok(ivar_get(s, sym::IV_TAG)));
    def(c.uncaught_throw_error, "value", 0, |_, s, _, _| Ok(ivar_get(s, sym::IV_VALUE)));
    def(c.local_jump_error, "reason", 0, |_, s, _, _| Ok(ivar_get(s, sym::IV_REASON)));
    def(c.local_jump_error, "exit_value", 0, |_, s, _, _| Ok(ivar_get(s, sym::IV_VALUE)));
    def_private(c.system_call_error, "initialize", -1, sce_init);
    def_s(c.system_call_error, "new", -1, sce_new);
    def_s(c.exception, "to_tty?", 0, |th, _, _, _| {
        let e = gvar_get(th, intern("$stderr"))?;
        Ok(bool_v(respond_to(e, intern("tty?"), false) && call_str(th, e, "tty?", &[])?.truthy()))
    });
    def_private(c.signal_exception, "initialize", -1, sigexc_init);
    def_private(c.interrupt, "initialize", -1, interrupt_init);
    def(c.signal_exception, "signo", 0, |_, s, _, _| Ok(ivar_get(s, intern("__signo"))));
    def(c.signal_exception, "signm", 0, |th, s, _, _| call_str(th, s, "message", &[]));
    def(c.system_call_error, "errno", 0, |_, s, _, _| Ok(ivar_get(s, sym::IV_ERRNO)));
    let errno = c.errno;
    let noerr = define_class_under(errno, "NOERROR", c.system_call_error);
    const_set(noerr, intern("Errno"), fix(0));
    for &(n, code) in crate::sys::ERRNO_NAMES {
        let k = define_class_under(errno, n, c.system_call_error);
        const_set(k, intern("Errno"), fix(code as i64));
    }
    for &n in crate::sys::ERRNO_ZERO_NAMES {
        let k = define_class_under(errno, n, c.system_call_error);
        const_set(k, intern("Errno"), fix(0));
    }
    for (alias, orig) in [("EWOULDBLOCK", "EAGAIN"), ("EDEADLOCK", "EDEADLK"), ("EOPNOTSUPP", "ENOTSUP")] {
        if let Some(k) = const_get_own(errno, intern(orig)) {
            const_set(errno, intern(alias), k);
        }
    }
}
