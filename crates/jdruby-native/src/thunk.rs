//! Specialised thunks generated as LLVM IR per signature.
//!
//! Forward thunk: a `JdFn` (the compiled-method convention, installed
//! directly in a method entry) that checks arity, unboxes each Ruby argument
//! inline (Fixnum/Flonum fast paths, a helper call for everything else),
//! calls the C function through the platform ABI, saves errno and boxes the
//! result. Reverse thunk (callback): a C ABI function with its Proc baked in
//! that boxes the C arguments, calls the Proc and unboxes the result.
use crate::ty::*;
use crate::ty::Ty;
use jdruby_runtime::*;
use std::fmt::Write;

const UNDEF: i64 = 0x24;
const NIL: i64 = 0x04;
const TRUE: i64 = 0x14;
const FLONUM_ZERO: i64 = 0x8000_0000_0000_0002u64 as i64;

pub struct G {
    pub s: String,
    n: usize,
    pub allocas: String,
}
impl G {
    pub fn new() -> G {
        G { s: String::new(), n: 0, allocas: String::new() }
    }
    fn t(&mut self) -> String {
        self.n += 1;
        format!("%t{}", self.n)
    }
    fn l(&mut self) -> String {
        self.n += 1;
        format!("L{}", self.n)
    }
    fn o(&mut self, line: impl AsRef<str>) {
        self.s.push_str("  ");
        self.s.push_str(line.as_ref());
        self.s.push('\n');
    }
    fn label(&mut self, l: &str) {
        let _ = writeln!(self.s, "{}:", l);
    }
}
fn f(addr: usize) -> String {
    format!("inttoptr (i64 {} to ptr)", addr)
}

/// Unboxes Ruby value `v` (an i64 SSA name) into C argument(s):
/// (type with ABI attributes, plain type, SSA value).
pub fn unbox(g: &mut G, ty: &Ty, v: &str) -> Vec<(String, String, String)> {
    let h = crate::helpers();
    match ty {
        Ty::Int(_) | Ty::Enum(_) => {
            let (lo, hi, bits) = match ty {
                Ty::Int(i) => {
                    let (lo, hi) = i.range();
                    (lo, hi, i.bits())
                }
                _ => (i32::MIN as i128, u32::MAX as i128, 32),
            };
            let (b, isf, x, y, z) = (g.t(), g.t(), g.t(), g.t(), g.t());
            let (lf, ls, ld) = (g.l(), g.l(), g.l());
            g.o(format!("{b} = and i64 {v}, 1"));
            g.o(format!("{isf} = icmp ne i64 {b}, 0"));
            g.o(format!("br i1 {isf}, label %{lf}, label %{ls}"));
            g.label(&lf);
            g.o(format!("{x} = ashr i64 {v}, 1"));
            if bits < 64 {
                let (c1, c2, c) = (g.t(), g.t(), g.t());
                g.o(format!("{c1} = icmp sge i64 {x}, {lo}"));
                g.o(format!("{c2} = icmp sle i64 {x}, {hi}"));
                g.o(format!("{c} = and i1 {c1}, {c2}"));
                g.o(format!("br i1 {c}, label %{ld}, label %{ls}"));
            } else {
                g.o(format!("br label %{ld}"));
            }
            g.label(&ls);
            match ty {
                Ty::Int(i) => g.o(format!("{y} = call i64 {}(ptr %th, i64 {v}, i64 {}, ptr %err)", f(h.arg_int), i.code())),
                Ty::Enum(e) => g.o(format!("{y} = call i64 {}(ptr %th, i64 {v}, i64 {}, ptr %err)", f(h.arg_enum), e.0 as i64)),
                _ => unreachable!(),
            }
            g.o(format!("br label %{ld}"));
            g.label(&ld);
            g.o(format!("{z} = phi i64 [{x}, %{lf}], [{y}, %{ls}]"));
            if bits < 64 {
                let a = g.t();
                g.o(format!("{a} = trunc i64 {z} to i{bits}"));
                vec![(format!("i{bits}{}", ty.ext()), format!("i{bits}"), a)]
            } else {
                vec![("i64".into(), "i64".into(), z)]
            }
        }
        Ty::Bool => {
            let (a, b, c) = (g.t(), g.t(), g.t());
            g.o(format!("{a} = and i64 {v}, -5"));
            g.o(format!("{b} = icmp ne i64 {a}, 0"));
            g.o(format!("{c} = zext i1 {b} to i8"));
            vec![("i8 zeroext".into(), "i8".into(), c)]
        }
        Ty::F64 | Ty::F32 => {
            let (m, isfl, b63, two, hi, t, r, d, isz, dd, d2, ph) = (g.t(), g.t(), g.t(), g.t(), g.t(), g.t(), g.t(), g.t(), g.t(), g.t(), g.t(), g.t());
            let (lf, ls, ld) = (g.l(), g.l(), g.l());
            g.o(format!("{m} = and i64 {v}, 3"));
            g.o(format!("{isfl} = icmp eq i64 {m}, 2"));
            g.o(format!("br i1 {isfl}, label %{lf}, label %{ls}"));
            g.label(&lf);
            g.o(format!("{b63} = lshr i64 {v}, 63"));
            g.o(format!("{two} = sub i64 2, {b63}"));
            g.o(format!("{hi} = and i64 {v}, -4"));
            g.o(format!("{t} = or i64 {two}, {hi}"));
            g.o(format!("{r} = call i64 @llvm.fshr.i64(i64 {t}, i64 {t}, i64 3)"));
            g.o(format!("{d} = bitcast i64 {r} to double"));
            g.o(format!("{isz} = icmp eq i64 {v}, {FLONUM_ZERO}"));
            g.o(format!("{dd} = select i1 {isz}, double 0.0, double {d}"));
            g.o(format!("br label %{ld}"));
            g.label(&ls);
            g.o(format!("{d2} = call double {}(ptr %th, i64 {v}, ptr %err)", f(h.arg_f64)));
            g.o(format!("br label %{ld}"));
            g.label(&ld);
            g.o(format!("{ph} = phi double [{dd}, %{lf}], [{d2}, %{ls}]"));
            if matches!(ty, Ty::F32) {
                let x = g.t();
                g.o(format!("{x} = fptrunc double {ph} to float"));
                vec![("float".into(), "float".into(), x)]
            } else {
                vec![("double".into(), "double".into(), ph)]
            }
        }
        Ty::Ptr(_) | Ty::Str | Ty::Buf => {
            let p = g.t();
            let (fun, k) = match ty {
                Ty::Str => (h.arg_str, 0),
                Ty::Buf => (h.arg_buf, 0),
                _ => (h.arg_ptr, 0),
            };
            let _ = k;
            g.o(format!("{p} = call ptr {}(ptr %th, i64 {v}, ptr %err)", f(fun)));
            vec![("ptr".into(), "ptr".into(), p)]
        }
        Ty::Cb(i) => {
            let p = g.t();
            g.o(format!("{p} = call ptr {}(ptr %th, i64 {v}, i64 {i}, ptr %err)", f(h.arg_cb)));
            vec![("ptr".into(), "ptr".into(), p)]
        }
        Ty::Struct(l) => {
            let p = g.t();
            g.o(format!("{p} = call ptr {}(ptr %th, i64 {v}, i64 {}, i64 {}, ptr %err)", f(h.arg_struct), l.cls.0 as i64, l.size));
            match &l.abi {
                Abi::Memory => vec![(format!("ptr byval([{} x i8]) align {}", l.size, l.align.max(8)), "ptr".into(), p)],
                Abi::Regs(chunks) => {
                    let tmp = g.t();
                    let _ = writeln!(g.allocas, "  {tmp} = alloca [16 x i8], align 16");
                    g.o(format!("call void @llvm.memcpy.p0.p0.i64(ptr {tmp}, ptr {p}, i64 {}, i1 false)", l.size));
                    let mut out = vec![];
                    for (i, c) in chunks.iter().enumerate() {
                        let (gp, x) = (g.t(), g.t());
                        g.o(format!("{gp} = getelementptr i8, ptr {tmp}, i64 {}", i * 8));
                        g.o(format!("{x} = load {}, ptr {gp}", c.ll()));
                        out.push((c.ll(), c.ll(), x));
                    }
                    out
                }
            }
        }
        Ty::Void => vec![],
    }
}

/// Boxes C value `x` of type `ty` into a Ruby value; returns its i64 SSA name.
pub fn boxv(g: &mut G, ty: &Ty, x: &str) -> String {
    let h = crate::helpers();
    match ty {
        Ty::Void => format!("{NIL}"),
        Ty::Bool => {
            let (c, r) = (g.t(), g.t());
            g.o(format!("{c} = icmp ne i8 {x}, 0"));
            g.o(format!("{r} = select i1 {c}, i64 {TRUE}, i64 0"));
            r
        }
        Ty::Int(i) if i.bits() < 64 => {
            let (e, s, r) = (g.t(), g.t(), g.t());
            let op = if i.signed() { "sext" } else { "zext" };
            g.o(format!("{e} = {op} i{} {x} to i64", i.bits()));
            g.o(format!("{s} = shl i64 {e}, 1"));
            g.o(format!("{r} = or i64 {s}, 1"));
            r
        }
        Ty::Int(i) => {
            let (s, b, ok, fx, sl, r) = (g.t(), g.t(), g.t(), g.t(), g.t(), g.t());
            let (lf, ls, ld) = (g.l(), g.l(), g.l());
            if i.signed() {
                g.o(format!("{s} = shl i64 {x}, 1"));
                g.o(format!("{b} = ashr i64 {s}, 1"));
                g.o(format!("{ok} = icmp eq i64 {b}, {x}"));
            } else {
                g.o(format!("{s} = shl i64 {x}, 1"));
                g.o(format!("{b} = add i64 0, 0"));
                g.o(format!("{ok} = icmp ult i64 {x}, {}", 1i64 << 62));
            }
            g.o(format!("br i1 {ok}, label %{lf}, label %{ls}"));
            g.label(&lf);
            g.o(format!("{fx} = or i64 {s}, 1"));
            g.o(format!("br label %{ld}"));
            g.label(&ls);
            g.o(format!("{sl} = call i64 {}(i64 {x}, i64 {})", f(h.box_int), i.signed() as i64));
            g.o(format!("br label %{ld}"));
            g.label(&ld);
            g.o(format!("{r} = phi i64 [{fx}, %{lf}], [{sl}, %{ls}]"));
            r
        }
        Ty::Enum(e) => {
            let (s, r) = (g.t(), g.t());
            g.o(format!("{s} = sext i32 {x} to i64"));
            g.o(format!("{r} = call i64 {}(ptr %th, i64 {s}, i64 {})", f(h.box_enum), e.0 as i64));
            r
        }
        Ty::F32 | Ty::F64 => {
            let d = if matches!(ty, Ty::F32) {
                let d = g.t();
                g.o(format!("{d} = fpext float {x} to double"));
                d
            } else {
                x.to_string()
            };
            let (bits, top, top7, tm, tm2, c1, c2, c, rot, v1, v2, sl, r) = (g.t(), g.t(), g.t(), g.t(), g.t(), g.t(), g.t(), g.t(), g.t(), g.t(), g.t(), g.t(), g.t());
            let (lf, ls, ld) = (g.l(), g.l(), g.l());
            g.o(format!("{bits} = bitcast double {d} to i64"));
            g.o(format!("{top} = lshr i64 {bits}, 60"));
            g.o(format!("{top7} = and i64 {top}, 7"));
            g.o(format!("{tm} = sub i64 {top7}, 3"));
            g.o(format!("{tm2} = and i64 {tm}, -2"));
            g.o(format!("{c1} = icmp eq i64 {tm2}, 0"));
            g.o(format!("{c2} = icmp ne i64 {bits}, {}", 0x3000_0000_0000_0000i64));
            g.o(format!("{c} = and i1 {c1}, {c2}"));
            g.o(format!("br i1 {c}, label %{lf}, label %{ls}"));
            g.label(&lf);
            g.o(format!("{rot} = call i64 @llvm.fshl.i64(i64 {bits}, i64 {bits}, i64 3)"));
            g.o(format!("{v1} = and i64 {rot}, -2"));
            g.o(format!("{v2} = or i64 {v1}, 2"));
            g.o(format!("br label %{ld}"));
            g.label(&ls);
            g.o(format!("{sl} = call i64 {}(double {d})", f(h.box_f64)));
            g.o(format!("br label %{ld}"));
            g.label(&ld);
            g.o(format!("{r} = phi i64 [{v2}, %{lf}], [{sl}, %{ls}]"));
            r
        }
        Ty::Ptr(cls) => {
            let r = g.t();
            g.o(format!("{r} = call i64 {}(ptr %th, ptr {x}, i64 {})", f(h.box_ptr), cls.0 as i64));
            r
        }
        Ty::Cb(_) | Ty::Buf => {
            let r = g.t();
            g.o(format!("{r} = call i64 {}(ptr %th, ptr {x}, i64 {NIL})", f(h.box_ptr)));
            r
        }
        Ty::Str => {
            let r = g.t();
            g.o(format!("{r} = call i64 {}(ptr %th, ptr {x})", f(h.box_str)));
            r
        }
        Ty::Struct(l) => {
            let r = g.t();
            g.o(format!("{r} = call i64 {}(ptr %th, i64 {}, ptr {x}, i64 {})", f(h.box_struct), l.cls.0 as i64, l.size));
            r
        }
    }
}

const DECLS: &str = "declare i64 @llvm.fshr.i64(i64, i64, i64)\ndeclare i64 @llvm.fshl.i64(i64, i64, i64)\ndeclare void @llvm.memcpy.p0.p0.i64(ptr, ptr, i64, i1)\n";

/// Forward thunk for C function at `addr`.
pub fn forward(name: &str, sig: &Sig, addr: usize) -> String {
    let h = crate::helpers();
    let mut g = G::new();
    let n = sig.args.len();
    g.label("go");
    let mut cargs: Vec<(String, String, String)> = vec![];
    // struct return in memory: hidden sret pointer first
    let sret = matches!(&sig.ret, Ty::Struct(l) if matches!(l.abi, Abi::Memory));
    let mut rbuf = String::new();
    if let Ty::Struct(l) = &sig.ret {
        rbuf = g.t();
        let _ = writeln!(g.allocas, "  {rbuf} = alloca [{} x i8], align 16", l.size.max(16));
        if sret {
            cargs.push((format!("ptr sret([{} x i8]) align {}", l.size, l.align.max(8)), "ptr".into(), rbuf.clone()));
        }
    }
    for (i, t) in sig.args.iter().enumerate() {
        let (pa, v) = (g.t(), g.t());
        g.o(format!("{pa} = getelementptr i64, ptr %argv, i64 {i}"));
        g.o(format!("{v} = load i64, ptr {pa}"));
        let mut xs = unbox(&mut g, t, &v);
        // default argument promotions for the variadic part
        if let Some(nf) = sig.nfixed {
            if i >= nf {
                for x in xs.iter_mut() {
                    if x.1 == "float" {
                        let d = g.t();
                        g.o(format!("{d} = fpext float {} to double", x.2));
                        *x = ("double".into(), "double".into(), d);
                    } else if x.1 == "i8" || x.1 == "i16" {
                        let d = g.t();
                        let op = if x.0.contains("zeroext") { "zext" } else { "sext" };
                        g.o(format!("{d} = {op} {} {} to i32", x.1, x.2));
                        *x = ("i32".into(), "i32".into(), d);
                    }
                }
            }
        }
        cargs.extend(xs);
    }
    let (e, ok) = (g.t(), g.t());
    g.o(format!("{e} = load i32, ptr %err"));
    g.o(format!("{ok} = icmp eq i32 {e}, 0"));
    g.o("br i1 OK, label %call, label %fail".replace("OK", &ok));
    g.label("fail");
    g.o(format!("ret i64 {UNDEF}"));
    g.label("call");
    if sig.blocking {
        g.o(format!("call void {}(ptr %th)", f(h.block_enter)));
    }
    let rty = match &sig.ret {
        Ty::Struct(l) => match &l.abi {
            Abi::Memory => "void".to_string(),
            Abi::Regs(c) if c.len() == 1 => c[0].ll(),
            Abi::Regs(c) => format!("{{ {}, {} }}", c[0].ll(), c[1].ll()),
        },
        t => t.ll(),
    };
    let fnty = match sig.nfixed {
        Some(nf) => {
            let fixed: Vec<String> = cargs.iter().take(nf + sret as usize).map(|c| c.1.clone()).collect();
            let mut s = fixed.join(", ");
            s.push_str(if fixed.is_empty() { "..." } else { ", ..." });
            format!("{rty} ({s})")
        }
        None => rty.clone(),
    };
    let alist: Vec<String> = cargs.iter().map(|c| format!("{} {}", c.0, c.2)).collect();
    let res = g.t();
    if rty == "void" {
        g.o(format!("call {fnty} {}({})", f(addr), alist.join(", ")));
    } else {
        g.o(format!("{res} = call {fnty} {}({})", f(addr), alist.join(", ")));
    }
    if sig.blocking {
        g.o(format!("call void {}(ptr %th)", f(h.block_leave)));
    }
    let (ep, ev) = (g.t(), g.t());
    g.o(format!("{ep} = call ptr {}()", f(h.errno_loc)));
    g.o(format!("{ev} = load i32, ptr {ep}"));
    g.o(format!("store i32 {ev}, ptr {}", f(h.errno_save)));
    let (cf, cz) = (g.t(), g.t());
    g.o(format!("{cf} = load i32, ptr {}", f(h.cb_flag)));
    g.o(format!("{cz} = icmp eq i32 {cf}, 0"));
    g.o(format!("br i1 {cz}, label %box, label %cbx"));
    g.label("cbx");
    let u = g.t();
    g.o(format!("{u} = call i64 {}(ptr %th)", f(h.cb_reraise)));
    g.o(format!("ret i64 {u}"));
    g.label("box");
    let rv = match &sig.ret {
        Ty::Struct(_) => {
            if !sret {
                g.o(format!("store {rty} {res}, ptr {rbuf}"));
            }
            boxv(&mut g, &sig.ret, &rbuf)
        }
        Ty::Void => format!("{NIL}"),
        t => boxv(&mut g, t, &res),
    };
    g.o(format!("ret i64 {rv}"));
    let body = std::mem::take(&mut g.s);
    format!(
        "{DECLS}define i64 @{name}(ptr %th, i64 %self, i64 %argc, ptr %argv, i64 %blk, i64 %data) {{\nentry:\n  %err = alloca i32\n  store i32 0, ptr %err\n{}  %ac = icmp eq i64 %argc, {n}\n  br i1 %ac, label %go, label %bad\nbad:\n  %r0 = call i64 {}(ptr %th, i64 %argc, i64 {n})\n  ret i64 %r0\n{body}}}\n",
        g.allocas,
        f(h.arity)
    )
}

/// Reverse thunk: C function calling Proc `proc_v` with signature `sig`.
pub fn reverse(name: &str, sig: &Sig, proc_v: Value) -> String {
    let h = crate::helpers();
    let mut g = G::new();
    let n = sig.args.len();
    let params: Vec<String> = sig.args.iter().enumerate().map(|(i, t)| format!("{}{} %p{i}", t.ll(), t.ext())).collect();
    // compat7: a callback from a foreign OS thread (libvips, curl, pthreads) borrows the VM
    // before it boxes anything (lib.rs foreign::enter, as the generic path's with_vm), and
    // gives it back after unboxing the result
    g.o(format!("%avend = getelementptr i64, ptr %av, i64 {}", n.max(1)));
    g.o(format!("%fg = call i32 {}(ptr %avend)", f(h.cb_enter)));
    g.o(format!("%th = call ptr {}()", f(h.cur_thread)));
    for (i, t) in sig.args.iter().enumerate() {
        let v = boxv(&mut g, t, &format!("%p{i}"));
        let gp = g.t();
        g.o(format!("{gp} = getelementptr i64, ptr %av, i64 {i}"));
        g.o(format!("store i64 {v}, ptr {gp}"));
    }
    let r = g.t();
    g.o(format!("{r} = call i64 {}(ptr %th, i64 {}, i64 {n}, ptr %av)", f(h.cb_call), proc_v.0 as i64));
    let ret = match &sig.ret {
        Ty::Void => {
            g.o(format!("call void {}(i32 %fg)", f(h.cb_leave)));
            g.o("ret void");
            "void".to_string()
        }
        t => {
            let xs = unbox(&mut g, t, &r);
            let (e, l1, l2) = (g.t(), g.l(), g.l());
            g.o(format!("{e} = load i32, ptr %err"));
            let c = g.t();
            g.o(format!("{c} = icmp ne i32 {e}, 0"));
            g.o(format!("br i1 {c}, label %{l1}, label %{l2}"));
            g.label(&l1);
            g.o(format!("call void {}(ptr %th)", f(h.cb_error)));
            g.o(format!("br label %{l2}"));
            g.label(&l2);
            g.o(format!("call void {}(i32 %fg)", f(h.cb_leave)));
            g.o(format!("ret {} {}", xs[0].1, xs[0].2));
            format!("{}{}", t.ext(), "").trim().to_string() + " " + &xs[0].1
        }
    };
    let body = std::mem::take(&mut g.s);
    format!(
        "{DECLS}define {ret} @{name}({}) {{\nentry:\n  %err = alloca i32\n  store i32 0, ptr %err\n  %av = alloca [{} x i64]\n{}{body}}}\n",
        params.join(", "),
        n.max(1),
        g.allocas
    )
}
