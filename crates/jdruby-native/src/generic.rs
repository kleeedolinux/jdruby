//! Forward calls without LLVM (obj2): one `JdFn` for every function whose
//! signature fits in registers.
//!
//! A per-signature LLVM thunk (thunk.rs `forward`) makes the first
//! `attach_function` load libLLVM into the process (~48 MB resident for a
//! Rails app using ruby-vips; 12 -> 66 MB RSS for one `getpid`). Most C
//! signatures do not need generated code: on x86-64 SysV and AArch64 AAPCS a
//! non-variadic function whose arguments are all integer-class (ints, bool,
//! enum, pointers, strings, buffers, callbacks: at most 6) or floating
//! (f32/f64: at most 8), without structs by value, receives them in the
//! integer and vector argument registers in order. Calling it through
//! `extern "C" fn(u64 x6, f64 x8)` fills exactly those registers; unused ones
//! are ignored by the callee. Results come back in rax/x0 or xmm0/d0.
//!
//! The method entry's `extra` holds the Native::Function (data = the ME by the
//! `JdFn` convention); `self` is used when called with `data = nil`
//! (`f_call_va` on a non-variadic function).
use crate::ty::{Int, Sig, Ty};
use crate::*;
use jdruby_abi::ThreadHead;

const MAX_INT: usize = 6;
const MAX_FP: usize = 8;

/// Whether `sig` can be called through [`gen_call`]. Off with
/// `JDRUBY_NATIVE_GENERIC=0` (every function then gets an LLVM thunk).
pub fn eligible(sig: &Sig) -> bool {
    if !cfg!(all(any(target_arch = "x86_64", target_arch = "aarch64"), not(windows))) {
        return false;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| std::env::var("JDRUBY_NATIVE_GENERIC").map_or(true, |v| v != "0")) {
        return false;
    }
    if sig.nfixed.is_some() || matches!(sig.ret, Ty::Struct(_)) {
        return false;
    }
    let (mut ni, mut nf) = (0, 0);
    for t in &sig.args {
        match t {
            Ty::F32 | Ty::F64 => nf += 1,
            Ty::Struct(_) | Ty::Void => return false,
            _ => ni += 1,
        }
    }
    ni <= MAX_INT && nf <= MAX_FP
}

type IntFn = unsafe extern "C" fn(u64, u64, u64, u64, u64, u64, f64, f64, f64, f64, f64, f64, f64, f64) -> u64;
type FpFn = unsafe extern "C" fn(u64, u64, u64, u64, u64, u64, f64, f64, f64, f64, f64, f64, f64, f64) -> f64;

/// Low 32 bits of a vector register carry an f32 argument/result.
fn f32_in_f64(x: f32) -> f64 {
    f64::from_bits(x.to_bits() as u64)
}

fn ext_int(x: u64, i: Int) -> u64 {
    let b = i.bits();
    if b >= 64 {
        return x;
    }
    let sh = 64 - b;
    if i.signed() {
        (((x << sh) as i64) >> sh) as u64
    } else {
        (x << sh) >> sh
    }
}

/// The `JdFn` installed for eligible functions.
pub unsafe extern "C" fn gen_call(th: *mut ThreadHead, self_: Value, argc: usize, argv: *const Value, _blk: Value, data: Value) -> Value {
    let holder = if data.is_nil() { self_ } else { rme(data).extra };
    let d = match typed::<FnData>(holder) {
        Some(d) => d,
        None => return Value::NIL,
    };
    let sig: &Sig = &d.sig;
    let n = sig.args.len();
    if argc != n {
        return h_arity(th, argc as i64, n as i64);
    }
    let args = std::slice::from_raw_parts(argv, argc);
    let mut err: i32 = 0;
    let e = &mut err as *mut i32;
    let mut ir = [0u64; MAX_INT];
    let mut fr = [0f64; MAX_FP];
    let (mut ni, mut nf) = (0usize, 0usize);
    for (t, &v) in sig.args.iter().zip(args) {
        match t {
            Ty::Int(i) => {
                let (lo, hi) = i.range();
                let x = if v.is_fixnum() && (v.as_fixnum() as i128) >= lo && (v.as_fixnum() as i128) <= hi {
                    v.as_fixnum()
                } else {
                    h_arg_int(th, v, i.code(), e)
                };
                ir[ni] = ext_int(x as u64, *i);
                ni += 1;
            }
            Ty::Enum(en) => {
                let x = if v.is_fixnum() && v.as_fixnum() >= i32::MIN as i64 && v.as_fixnum() <= u32::MAX as i64 {
                    v.as_fixnum()
                } else {
                    h_arg_enum(th, v, *en, e)
                };
                ir[ni] = x as i32 as i64 as u64;
                ni += 1;
            }
            Ty::Bool => {
                ir[ni] = v.truthy() as u64;
                ni += 1;
            }
            Ty::F64 | Ty::F32 => {
                let x = h_arg_f64(th, v, e);
                fr[nf] = if matches!(t, Ty::F32) { f32_in_f64(x as f32) } else { x };
                nf += 1;
            }
            Ty::Ptr(_) => {
                ir[ni] = h_arg_ptr(th, v, e) as u64;
                ni += 1;
            }
            Ty::Str => {
                ir[ni] = h_arg_str(th, v, e) as u64;
                ni += 1;
            }
            Ty::Buf => {
                ir[ni] = h_arg_buf(th, v, e) as u64;
                ni += 1;
            }
            Ty::Cb(i) => {
                ir[ni] = h_arg_cb(th, v, *i as i64, e) as u64;
                ni += 1;
            }
            Ty::Struct(_) | Ty::Void => return Value::NIL,
        }
    }
    if err != 0 {
        return Value::UNDEF;
    }
    if sig.blocking {
        h_block_enter(th);
    }
    let fp_ret = matches!(sig.ret, Ty::F32 | Ty::F64);
    let (ri, rf) = if fp_ret {
        let f: FpFn = std::mem::transmute::<usize, FpFn>(d.addr);
        (0, f(ir[0], ir[1], ir[2], ir[3], ir[4], ir[5], fr[0], fr[1], fr[2], fr[3], fr[4], fr[5], fr[6], fr[7]))
    } else {
        let f: IntFn = std::mem::transmute::<usize, IntFn>(d.addr);
        (f(ir[0], ir[1], ir[2], ir[3], ir[4], ir[5], fr[0], fr[1], fr[2], fr[3], fr[4], fr[5], fr[6], fr[7]), 0.0)
    };
    if sig.blocking {
        h_block_leave(th);
    }
    ERRNO = *__errno_location();
    if CB_FLAG != 0 {
        return h_cb_reraise(th);
    }
    match &sig.ret {
        Ty::Void => Value::NIL,
        Ty::Bool => {
            if ri as u8 != 0 {
                Value::TRUE
            } else {
                Value::FALSE
            }
        }
        Ty::Int(i) => {
            let x = ext_int(ri, *i);
            h_box_int(x as i64, i.signed() as i64)
        }
        Ty::Enum(en) => h_box_enum(th, ri as u32 as i32 as i64, *en),
        Ty::F64 => h_box_f64(rf),
        Ty::F32 => h_box_f64(f32::from_bits(rf.to_bits() as u32) as f64),
        Ty::Ptr(cls) => h_box_ptr(th, ri as usize, *cls),
        Ty::Cb(_) | Ty::Buf => h_box_ptr(th, ri as usize, Value::NIL),
        Ty::Str => h_box_str(th, ri as usize as *const u8),
        Ty::Struct(_) => Value::NIL,
    }
}

// ---- callbacks (C calling a Proc) without LLVM ---------------------------------------------
//
// A C function pointer must identify its Proc by address alone, so callbacks
// use a fixed pool of prebuilt trampolines: slot k's trampoline reads
// (proc, signature) from SLOTS[k]. Declared as taking 6 integer + 8 floating
// registers, it sees every register argument of an eligible signature.
// Slots are never reused (callback_for caches per (proc, sig) and roots the
// Proc for good, like the LLVM reverse thunks).

const N_INT: usize = 64;
const N_FP: usize = 16;
static mut SLOTS: [(Value, usize); N_INT + N_FP] = [(Value::NIL, 0); N_INT + N_FP];
static mut USED_INT: usize = 0;
static mut USED_FP: usize = 0;

unsafe fn rev(k: usize, ir: [u64; MAX_INT], fr: [f64; MAX_FP]) -> (u64, f64) {
    // called back from a thread JDRuby does not know: borrow the VM (lib.rs `foreign`)
    if crate::foreign::is_foreign() {
        return crate::foreign::with_vm(|| unsafe { rev_vm(k, ir, fr) });
    }
    rev_vm(k, ir, fr)
}
#[inline(never)]
unsafe fn rev_vm(k: usize, ir: [u64; MAX_INT], fr: [f64; MAX_FP]) -> (u64, f64) {
    let (p, si) = SLOTS[k];
    let sig = st().cb_sigs[si].clone();
    let th = h_cur_thread();
    let mut av = [Value::NIL; MAX_INT + MAX_FP];
    let (mut ni, mut nf) = (0usize, 0usize);
    for (i, t) in sig.args.iter().enumerate() {
        av[i] = match t {
            Ty::F64 | Ty::F32 => {
                let x = fr[nf];
                nf += 1;
                h_box_f64(if matches!(t, Ty::F32) { f32::from_bits(x.to_bits() as u32) as f64 } else { x })
            }
            _ => {
                let x = ir[ni];
                ni += 1;
                match t {
                    Ty::Bool => {
                        if x as u8 != 0 {
                            Value::TRUE
                        } else {
                            Value::FALSE
                        }
                    }
                    Ty::Int(i) => h_box_int(ext_int(x, *i) as i64, i.signed() as i64),
                    Ty::Enum(en) => h_box_enum(th, x as u32 as i32 as i64, *en),
                    Ty::Ptr(cls) => h_box_ptr(th, x as usize, *cls),
                    Ty::Str => h_box_str(th, x as usize as *const u8),
                    _ => h_box_ptr(th, x as usize, Value::NIL),
                }
            }
        };
    }
    let r = h_cb_call(th, p, sig.args.len() as i64, av.as_ptr());
    let mut err: i32 = 0;
    let e = &mut err as *mut i32;
    let out = match &sig.ret {
        Ty::Void => (0, 0.0),
        Ty::Bool => ((r.truthy()) as u64, 0.0),
        Ty::Int(i) => {
            let (lo, hi) = i.range();
            let x = if r.is_fixnum() && (r.as_fixnum() as i128) >= lo && (r.as_fixnum() as i128) <= hi { r.as_fixnum() } else { h_arg_int(th, r, i.code(), e) };
            (ext_int(x as u64, *i), 0.0)
        }
        Ty::Enum(en) => (h_arg_enum(th, r, *en, e) as i32 as i64 as u64, 0.0),
        Ty::F64 => (0, h_arg_f64(th, r, e)),
        Ty::F32 => (0, f32_in_f64(h_arg_f64(th, r, e) as f32)),
        Ty::Ptr(_) => (h_arg_ptr(th, r, e) as u64, 0.0),
        Ty::Str => (h_arg_str(th, r, e) as u64, 0.0),
        Ty::Buf => (h_arg_buf(th, r, e) as u64, 0.0),
        Ty::Cb(i) => (h_arg_cb(th, r, *i as i64, e) as u64, 0.0),
        Ty::Struct(_) => (0, 0.0),
    };
    if err != 0 {
        h_cb_error(th);
    }
    out
}

unsafe fn rev_i(k: usize, ir: [u64; MAX_INT], fr: [f64; MAX_FP]) -> u64 {
    rev(k, ir, fr).0
}
unsafe fn rev_f(k: usize, ir: [u64; MAX_INT], fr: [f64; MAX_FP]) -> f64 {
    rev(k, ir, fr).1
}

macro_rules! tramps {
    ($name:ident, $ty:ty, $ret:ty, $off:expr, $pick:ident, [$($k:literal)*]) => {
        static $name: [$ty; [$($k),*].len()] = [$({
            unsafe extern "C" fn t(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, f0: f64, f1: f64, f2: f64, f3: f64, f4: f64, f5: f64, f6: f64, f7: f64) -> $ret {
                $pick($off + $k, [a0, a1, a2, a3, a4, a5], [f0, f1, f2, f3, f4, f5, f6, f7])
            }
            t as $ty
        }),*];
    };
}
tramps!(INT_TRAMPS, IntFn, u64, 0, rev_i, [0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63]);
tramps!(FP_TRAMPS, FpFn, f64, N_INT, rev_f, [0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15]);

/// A C function pointer calling Proc `p` with callback signature `si`
/// (index into `St::cb_sigs`), or None (signature not register-only, pool
/// exhausted, or `JDRUBY_NATIVE_GENERIC=0`): the caller then compiles an LLVM
/// reverse thunk. The caller caches the result and roots `p`.
pub fn callback(p: Value, si: usize) -> Option<usize> {
    let sig = st().cb_sigs[si].clone();
    if !eligible(&sig) {
        return None;
    }
    unsafe {
        if matches!(sig.ret, Ty::F32 | Ty::F64) {
            if USED_FP == N_FP {
                return None;
            }
            let k = USED_FP;
            USED_FP += 1;
            SLOTS[N_INT + k] = (p, si);
            Some(FP_TRAMPS[k] as *const () as usize)
        } else {
            if USED_INT == N_INT {
                return None;
            }
            let k = USED_INT;
            USED_INT += 1;
            SLOTS[k] = (p, si);
            Some(INT_TRAMPS[k] as *const () as usize)
        }
    }
}
