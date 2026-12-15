//! C types of native signatures, their parsing from Ruby values and the
//! System V x86-64 classification of structs passed by value.
use jdruby_runtime::*;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Int {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
}
impl Int {
    pub fn bits(self) -> u32 {
        match self {
            Int::I8 | Int::U8 => 8,
            Int::I16 | Int::U16 => 16,
            Int::I32 | Int::U32 => 32,
            Int::I64 | Int::U64 => 64,
        }
    }
    pub fn signed(self) -> bool {
        matches!(self, Int::I8 | Int::I16 | Int::I32 | Int::I64)
    }
    pub fn code(self) -> i64 {
        self as i64
    }
    pub fn from_code(c: i64) -> Int {
        [Int::I8, Int::U8, Int::I16, Int::U16, Int::I32, Int::U32, Int::I64, Int::U64][c as usize & 7]
    }
    /// Accepted Ruby range: signed types are strict, unsigned types also
    /// accept the negative half (two's complement, as C callers expect).
    pub fn range(self) -> (i128, i128) {
        let b = self.bits();
        if self.signed() {
            (-(1i128 << (b - 1)), (1i128 << (b - 1)) - 1)
        } else {
            (-(1i128 << (b - 1)), (1i128 << b) - 1)
        }
    }
    pub fn c_name(self) -> &'static str {
        match self {
            Int::I8 => "int8_t",
            Int::U8 => "uint8_t",
            Int::I16 => "short",
            Int::U16 => "unsigned short",
            Int::I32 => "int",
            Int::U32 => "unsigned int",
            Int::I64 => "long",
            Int::U64 => "unsigned long",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Chunk {
    /// INTEGER eightbyte of `n` bytes.
    Int(u32),
    F32,
    F2x32,
    F64,
}
impl Chunk {
    pub fn ll(self) -> String {
        match self {
            Chunk::Int(n) => format!("i{}", n * 8),
            Chunk::F32 => "float".into(),
            Chunk::F2x32 => "<2 x float>".into(),
            Chunk::F64 => "double".into(),
        }
    }
}
#[derive(Debug)]
pub enum Abi {
    /// Passed in memory (`byval` argument, `sret` return).
    Memory,
    /// Passed in one or two registers.
    Regs(Vec<Chunk>),
}
#[derive(Debug)]
pub struct Layout {
    pub cls: Value,
    pub size: usize,
    pub align: usize,
    pub abi: Abi,
}

#[derive(Clone, Debug)]
pub enum Ty {
    Void,
    Bool,
    Int(Int),
    F32,
    F64,
    /// Returned pointers are boxed as instances of the class (Native::Pointer
    /// when nil).
    Ptr(Value),
    Str,
    Buf,
    Enum(Value),
    /// Index into the callback signature table.
    Cb(usize),
    Struct(Rc<Layout>),
}
impl Ty {
    pub fn size(&self) -> usize {
        match self {
            Ty::Void => 0,
            Ty::Bool => 1,
            Ty::Int(i) => i.bits() as usize / 8,
            Ty::F32 | Ty::Enum(_) => 4,
            Ty::F64 | Ty::Ptr(_) | Ty::Str | Ty::Buf | Ty::Cb(_) => 8,
            Ty::Struct(l) => l.size,
        }
    }
    /// LLVM value type.
    pub fn ll(&self) -> String {
        match self {
            Ty::Void => "void".into(),
            Ty::Bool => "i8".into(),
            Ty::Int(i) => format!("i{}", i.bits()),
            Ty::Enum(_) => "i32".into(),
            Ty::F32 => "float".into(),
            Ty::F64 => "double".into(),
            Ty::Ptr(_) | Ty::Str | Ty::Buf | Ty::Cb(_) => "ptr".into(),
            Ty::Struct(_) => "ptr".into(),
        }
    }
    /// Parameter attribute required by the C ABI for small integers.
    pub fn ext(&self) -> &'static str {
        match self {
            Ty::Bool => " zeroext",
            Ty::Int(i) if i.bits() < 32 => {
                if i.signed() {
                    " signext"
                } else {
                    " zeroext"
                }
            }
            _ => "",
        }
    }
    pub fn name(&self) -> String {
        match self {
            Ty::Void => "void".into(),
            Ty::Bool => "bool".into(),
            Ty::Int(i) => i.c_name().into(),
            Ty::F32 => "float".into(),
            Ty::F64 => "double".into(),
            Ty::Ptr(_) => "pointer".into(),
            Ty::Str => "string".into(),
            Ty::Buf => "buffer".into(),
            Ty::Enum(_) => "enum".into(),
            Ty::Cb(_) => "callback".into(),
            Ty::Struct(l) => class_name(l.cls),
        }
    }
}

pub struct Sig {
    pub args: Vec<Ty>,
    pub ret: Ty,
    /// Number of fixed arguments when the function is variadic.
    pub nfixed: Option<usize>,
    pub blocking: bool,
}

/// Primitive type from a type name (aliases resolved to the LP64 widths).
pub fn prim(name: &str) -> Option<Ty> {
    use Int::*;
    Some(match name {
        "void" => Ty::Void,
        "bool" | "_Bool" => Ty::Bool,
        "int8" | "char" | "schar" | "int8_t" | "sint8" => Ty::Int(I8),
        "uint8" | "uchar" | "uint8_t" | "byte" => Ty::Int(U8),
        "int16" | "short" | "int16_t" | "sshort" => Ty::Int(I16),
        "uint16" | "ushort" | "uint16_t" => Ty::Int(U16),
        "int32" | "int" | "int32_t" | "sint" | "sint32" => Ty::Int(I32),
        "uint32" | "uint" | "uint32_t" | "unsigned" => Ty::Int(U32),
        "int64" | "long" | "long_long" | "ssize_t" | "intptr_t" | "ptrdiff_t" | "int64_t" | "off_t" | "time_t" | "slong" | "sint64" => Ty::Int(I64),
        "uint64" | "ulong" | "ulong_long" | "size_t" | "uintptr_t" | "uint64_t" => Ty::Int(U64),
        "float" | "float32" => Ty::F32,
        "double" | "float64" => Ty::F64,
        "pointer" | "ptr" | "voidp" => Ty::Ptr(Value::NIL),
        "string" | "cstring" => Ty::Str,
        "buffer" | "buffer_out" | "buffer_in" | "buffer_inout" => Ty::Buf,
        _ => return None,
    })
}

pub fn is_symbol_v(v: Value) -> bool {
    obj_class(v) == vm().c.symbol
}
pub fn varargs_marker(v: Value) -> bool {
    is_symbol_v(v) && matches!(sym_str(v), "varargs" | "..." | "variadic")
}

/// Parses a type: a Symbol, `[:callback, args, ret]`, `[:pointer, Class]`,
/// a `Native::Struct` subclass (by value) or a `Native::Enum`.
pub fn parse(th: &mut Thread, v: Value) -> R<Ty> {
    if is_symbol_v(v) {
        let n = sym_str(v);
        return prim(n).ok_or_else(|| th.type_error(format!("unknown native type :{}", n)));
    }
    if is_string(v) {
        let n = String::from_utf8_lossy(&rstr(v).s).into_owned();
        return prim(&n).ok_or_else(|| th.type_error(format!("unknown native type {:?}", n)));
    }
    if is_array(v) {
        let a = ary(v).clone();
        if a.len() == 3 && is_symbol_v(a[0]) && sym_str(a[0]) == "callback" {
            let mut args = vec![];
            for &t in ary(a[1]).clone().iter() {
                args.push(parse(th, t)?);
            }
            let ret = parse(th, a[2])?;
            for t in args.iter().chain(std::iter::once(&ret)) {
                if matches!(t, Ty::Struct(_) | Ty::Buf) {
                    return Err(th.type_error("callbacks cannot take or return structs by value"));
                }
            }
            return Ok(Ty::Cb(crate::cb_sig(Sig { args, ret, nfixed: None, blocking: false })));
        }
        if a.len() == 2 && is_symbol_v(a[0]) && sym_str(a[0]) == "pointer" {
            add_root(a[1]);
            return Ok(Ty::Ptr(a[1]));
        }
        return Err(th.type_error("malformed native type"));
    }
    let st = crate::st();
    if is_class(v) && call(th, v, intern("<="), &[st.struct_cls])?.truthy() {
        if let Some(l) = st.layouts.get(&v.0) {
            return Ok(Ty::Struct(l.clone()));
        }
        // [size, align, [[offset, :prim], ...]]
        let info = call(th, v, intern("__abi"), &[])?;
        let i = ary(info).clone();
        let size = expect_int(th, i[0])? as usize;
        let align = expect_int(th, i[1])? as usize;
        let mut flat = vec![];
        for &f in ary(i[2]).clone().iter() {
            let f = ary(f).clone();
            flat.push((expect_int(th, f[0])? as usize, parse(th, f[1])?));
        }
        add_root(v);
        let l = Rc::new(Layout { cls: v, size, align, abi: classify(&flat, size) });
        st.layouts.insert(v.0, l.clone());
        return Ok(Ty::Struct(l));
    }
    if call(th, v, intern("is_a?"), &[st.enum_cls])?.truthy() {
        add_root(v);
        return Ok(Ty::Enum(v));
    }
    let d = inspect_str(th, v)?;
    Err(th.type_error(format!("unknown native type {}", d)))
}

/// System V x86-64 classification of an aggregate (flattened scalar fields).
pub fn classify(flat: &[(usize, Ty)], size: usize) -> Abi {
    if size == 0 || size > 16 {
        return Abi::Memory;
    }
    for (off, t) in flat {
        let s = t.size().max(1);
        if off % s != 0 {
            return Abi::Memory;
        }
    }
    let n = size.div_ceil(8);
    let mut chunks = vec![];
    for i in 0..n {
        let lo = i * 8;
        let bytes = (size - lo).min(8) as u32;
        let fs: Vec<&Ty> = flat.iter().filter(|(o, _)| *o >= lo && *o < lo + 8).map(|(_, t)| t).collect();
        let sse = !fs.is_empty() && fs.iter().all(|t| matches!(t, Ty::F32 | Ty::F64));
        chunks.push(if sse {
            if fs.iter().any(|t| matches!(t, Ty::F64)) {
                Chunk::F64
            } else if bytes <= 4 {
                Chunk::F32
            } else {
                Chunk::F2x32
            }
        } else {
            Chunk::Int(bytes)
        });
    }
    Abi::Regs(chunks)
}
