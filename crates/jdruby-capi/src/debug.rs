//! ruby/debug.h: debug inspector + the iseq/objspace entry points the `debug` gem's C
//! extension links against. jdruby has no iseqs: locations come from Kernel#caller_locations,
//! frame self/class/binding come from the live frame chain (binding nil for builtin frames),
//! frame iseq is nil, and rb_objspace_each_objects visits nothing.
use crate::jmp::{catch, ok, throw};
use crate::*;
use jdruby_runtime::*;
use std::ffi::{c_long, c_void};

#[repr(C)]
pub struct DebugInspector {
    locs: Value,
    /// frames[i] belongs to locs[i] (aligned at the outermost end; null = no frame)
    frames: Vec<*mut Frame>,
}
impl DebugInspector {
    unsafe fn frame(&self, i: c_long) -> *mut Frame {
        if i < 0 {
            return std::ptr::null_mut();
        }
        self.frames.get(i as usize).copied().unwrap_or(std::ptr::null_mut())
    }
}

#[no_mangle]
pub unsafe extern "C" fn rb_debug_inspector_open(func: *const c_void, data: *mut c_void) -> Value {
    let t = th();
    // the live frame chain, innermost first, one entry per backtrace line
    let mut chain = vec![];
    let mut f = t.head.frame;
    while !f.is_null() && chain.len() < 100_000 {
        chain.push(f);
        f = (*f).prev;
    }
    let locs = ok(call(t, vm().c.kernel, intern("caller_locations"), &[Value::fixnum(0)]));
    let g = root_scope();
    root(locs);
    let n = ary(locs).len();
    let frames: Vec<*mut Frame> = if chain.len() >= n { chain[chain.len() - n..].to_vec() } else { std::iter::repeat_n(std::ptr::null_mut(), n - chain.len()).chain(chain).collect() };
    let dc = DebugInspector { locs, frames };
    let r = catch(|| {
        let f: unsafe extern "C" fn(*const DebugInspector, *mut c_void) -> Value = std::mem::transmute(func);
        f(&dc, data)
    });
    drop(g);
    match r {
        Ok(v) => v,
        Err(_) => throw(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_debug_inspector_backtrace_locations(dc: *const DebugInspector) -> Value {
    (*dc).locs
}
#[no_mangle]
pub unsafe extern "C" fn rb_debug_inspector_frame_self_get(dc: *const DebugInspector, i: c_long) -> Value {
    let f = (*dc).frame(i);
    if f.is_null() { Value::NIL } else { (*f).self_ }
}
#[no_mangle]
pub unsafe extern "C" fn rb_debug_inspector_frame_class_get(dc: *const DebugInspector, i: c_long) -> Value {
    let f = (*dc).frame(i);
    if f.is_null() { Value::NIL } else { obj_class((*f).self_) }
}
/// Binding of a Ruby-level frame (nil for builtin frames, like CRuby's C frames)
#[no_mangle]
pub unsafe extern "C" fn rb_debug_inspector_frame_binding_get(dc: *const DebugInspector, i: c_long) -> Value {
    let f = (*dc).frame(i);
    if f.is_null() || (*f).meta.is_null() {
        return Value::NIL;
    }
    binding_of_frame(f)
}
#[no_mangle]
pub unsafe extern "C" fn rb_debug_inspector_frame_iseq_get(_dc: *const DebugInspector, _i: c_long) -> Value {
    Value::NIL
}
#[no_mangle]
pub unsafe extern "C" fn rb_debug_inspector_frame_depth(dc: *const DebugInspector, i: c_long) -> Value {
    let n = ary((*dc).locs).len() as i64;
    Value::fixnum(n - i as i64)
}
#[no_mangle]
pub unsafe extern "C" fn rb_debug_inspector_current_depth() -> Value {
    Value::fixnum(backtrace(th(), 0).len() as i64)
}
// ---- TracePoint C API over Ruby TracePoint; rb_trace_arg_t* == the TracePoint Value.
const EVENTS: &[(u32, &str)] = &[
    (0x0001, "line"), (0x0002, "class"), (0x0004, "end"), (0x0008, "call"), (0x0010, "return"),
    (0x0020, "c_call"), (0x0040, "c_return"), (0x0080, "raise"), (0x0100, "b_call"),
    (0x0200, "b_return"), (0x0400, "thread_begin"), (0x0800, "thread_end"),
    (0x1000, "fiber_switch"), (0x2000, "script_compiled"), (0x4000, "rescue"),
];
/// Native proc body: extra = [fn, data]; calls fn(tp, data).
fn tp_cb(th: &mut Thread, p: Value, args: &[Value], _blk: Value) -> R {
    let e = rproc(p).extra;
    let f = ary_ref(e)[0].as_fixnum() as usize;
    let d = ary_ref(e)[1].as_fixnum() as usize;
    let tp = args.first().copied().unwrap_or(Value::NIL);
    let _ = th;
    catch(|| unsafe {
        let g: unsafe extern "C" fn(Value, *mut c_void) = std::mem::transmute(f);
        g(tp, d as *mut c_void);
        Value::NIL
    })
}
#[no_mangle]
pub unsafe extern "C" fn rb_tracepoint_new(_thr: Value, events: u32, func: *const c_void, data: *mut c_void) -> Value {
    let t = th();
    let _g = root_scope();
    let mut evs = Vec::new();
    for (bit, name) in EVENTS {
        if events & bit != 0 {
            evs.push(intern(name));
        }
    }
    let e = ary_from_slice(&[Value::fixnum(func as i64), Value::fixnum(data as i64)]);
    root(e);
    let blk = native_proc(tp_cb, e, 1, false);
    root(blk);
    let cls = ok(call(t, vm().c.object, intern("const_get"), &[intern("TracePoint")]));
    ok(call_blk(t, cls, intern("new"), &evs, blk))
}
#[no_mangle]
pub unsafe extern "C" fn rb_tracepoint_enable(tp: Value) -> Value {
    ok(call(th(), tp, intern("enable"), &[]));
    Value::NIL
}
#[no_mangle]
pub unsafe extern "C" fn rb_tracepoint_disable(tp: Value) -> Value {
    ok(call(th(), tp, intern("disable"), &[]));
    Value::NIL
}
#[no_mangle]
pub unsafe extern "C" fn rb_tracepoint_enabled_p(tp: Value) -> Value {
    ok(call(th(), tp, intern("enabled?"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_tracearg_from_tracepoint(tp: Value) -> *mut c_void {
    tp.0 as *mut c_void
}
unsafe fn ta(t: *mut c_void, m: &str) -> Value {
    ok(call(th(), Value(t as _), intern(m), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_tracearg_event(t: *mut c_void) -> Value { ta(t, "event") }
#[no_mangle]
pub unsafe extern "C" fn rb_tracearg_event_flag(t: *mut c_void) -> u32 {
    let ev = ta(t, "event");
    for (bit, name) in EVENTS {
        if ev == intern(name) {
            return *bit;
        }
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn rb_tracearg_lineno(t: *mut c_void) -> Value { ta(t, "lineno") }
#[no_mangle]
pub unsafe extern "C" fn rb_tracearg_path(t: *mut c_void) -> Value { ta(t, "path") }
#[no_mangle]
pub unsafe extern "C" fn rb_tracearg_method_id(t: *mut c_void) -> Value { ta(t, "method_id") }
#[no_mangle]
pub unsafe extern "C" fn rb_tracearg_callee_id(t: *mut c_void) -> Value { ta(t, "callee_id") }
#[no_mangle]
pub unsafe extern "C" fn rb_tracearg_defined_class(t: *mut c_void) -> Value { ta(t, "defined_class") }
#[no_mangle]
pub unsafe extern "C" fn rb_tracearg_binding(t: *mut c_void) -> Value { ta(t, "binding") }
#[no_mangle]
pub unsafe extern "C" fn rb_tracearg_self(t: *mut c_void) -> Value { ta(t, "self") }
#[no_mangle]
pub unsafe extern "C" fn rb_tracearg_return_value(t: *mut c_void) -> Value { ta(t, "return_value") }
#[no_mangle]
pub unsafe extern "C" fn rb_tracearg_raised_exception(t: *mut c_void) -> Value { ta(t, "raised_exception") }
// ---- iseq stand-ins (no iseqs exist; the debug gem only reaches these with an iseq object)
#[no_mangle]
pub unsafe extern "C" fn rb_iseqw_to_iseq(v: Value) -> *const c_void {
    v.0 as *const c_void
}
#[no_mangle]
pub unsafe extern "C" fn rb_iseqw_new(v: Value) -> Value {
    v
}
#[no_mangle]
pub unsafe extern "C" fn rb_iseq_realpath(_i: *const c_void) -> Value {
    Value::NIL
}
// rb_iseq_type / rb_iseq_parameters / rb_iseq_code_location are deliberately absent:
// the debug gem probes them with have_func and would then need rb_cISeq.
#[no_mangle]
pub unsafe extern "C" fn rb_objspace_each_objects(_cb: *const c_void, _data: *mut c_void) {}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_memsize_of(_v: Value) -> usize {
    0
}
