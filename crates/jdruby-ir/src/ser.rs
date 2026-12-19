//! Compact binary encoding of a `Program` (cg24: the on-disk cache of what a
//! loaded file needs at load, `JDRUBY_HIR_CACHE`). Integers are LEB128
//! varints (signed ones zigzag), strings and vectors are length-prefixed,
//! enums a tag byte then their fields in declaration order. `decode` checks
//! the magic + version and returns None on any malformed input.

use crate::*;

/// Bump whenever any IR type changes shape (old cache entries are then
/// ignored; the cache key also holds the jdruby binary's identity).
pub const VERSION: u32 = 14;
const MAGIC: &[u8; 4] = b"JDH1";

pub struct W(pub Vec<u8>);
pub struct Rd<'a> {
    b: &'a [u8],
    p: usize,
}

impl W {
    fn u64(&mut self, mut x: u64) {
        loop {
            let b = (x & 0x7f) as u8;
            x >>= 7;
            if x == 0 {
                self.0.push(b);
                return;
            }
            self.0.push(b | 0x80);
        }
    }
}

impl<'a> Rd<'a> {
    fn u64(&mut self) -> Option<u64> {
        let mut x = 0u64;
        let mut sh = 0;
        loop {
            let b = *self.b.get(self.p)?;
            self.p += 1;
            if sh >= 64 {
                return None;
            }
            x |= ((b & 0x7f) as u64) << sh;
            if b & 0x80 == 0 {
                return Some(x);
            }
            sh += 7;
        }
    }
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let e = self.p.checked_add(n)?;
        let s = self.b.get(self.p..e)?;
        self.p = e;
        Some(s)
    }
}

pub trait Ser: Sized {
    fn enc(&self, w: &mut W);
    fn dec(r: &mut Rd) -> Option<Self>;
}

impl Ser for u64 {
    fn enc(&self, w: &mut W) {
        w.u64(*self)
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        r.u64()
    }
}
impl Ser for u32 {
    fn enc(&self, w: &mut W) {
        w.u64(*self as u64)
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        u32::try_from(r.u64()?).ok()
    }
}
impl Ser for u8 {
    fn enc(&self, w: &mut W) {
        w.0.push(*self)
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        Some(r.bytes(1)?[0])
    }
}
impl Ser for bool {
    fn enc(&self, w: &mut W) {
        w.0.push(*self as u8)
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        match r.bytes(1)?[0] {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}
impl Ser for i64 {
    fn enc(&self, w: &mut W) {
        w.u64(((*self << 1) ^ (*self >> 63)) as u64)
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        let z = r.u64()?;
        Some(((z >> 1) as i64) ^ -((z & 1) as i64))
    }
}
impl Ser for i32 {
    fn enc(&self, w: &mut W) {
        (*self as i64).enc(w)
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        i32::try_from(i64::dec(r)?).ok()
    }
}
impl Ser for f64 {
    fn enc(&self, w: &mut W) {
        w.0.extend_from_slice(&self.to_bits().to_le_bytes())
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        Some(f64::from_bits(u64::from_le_bytes(r.bytes(8)?.try_into().ok()?)))
    }
}
impl Ser for String {
    fn enc(&self, w: &mut W) {
        w.u64(self.len() as u64);
        w.0.extend_from_slice(self.as_bytes())
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        let n = r.u64()? as usize;
        String::from_utf8(r.bytes(n)?.to_vec()).ok()
    }
}
impl<T: Ser> Ser for Vec<T> {
    fn enc(&self, w: &mut W) {
        w.u64(self.len() as u64);
        for x in self {
            x.enc(w)
        }
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        let n = r.u64()? as usize;
        // every element takes at least one byte
        if n > r.b.len() - r.p {
            return None;
        }
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            v.push(T::dec(r)?);
        }
        Some(v)
    }
}
// cg32: same bytes as T
impl<T: Ser> Ser for Box<T> {
    fn enc(&self, w: &mut W) {
        (**self).enc(w)
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        T::dec(r).map(Box::new)
    }
}
impl<T: Ser> Ser for Option<T> {
    fn enc(&self, w: &mut W) {
        match self {
            None => w.0.push(0),
            Some(x) => {
                w.0.push(1);
                x.enc(w)
            }
        }
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        match u8::dec(r)? {
            0 => Some(None),
            1 => Some(Some(T::dec(r)?)),
            _ => None,
        }
    }
}
impl<A: Ser, B: Ser> Ser for (A, B) {
    fn enc(&self, w: &mut W) {
        self.0.enc(w);
        self.1.enc(w)
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        Some((A::dec(r)?, B::dec(r)?))
    }
}
impl<A: Ser, B: Ser, C: Ser> Ser for (A, B, C) {
    fn enc(&self, w: &mut W) {
        self.0.enc(w);
        self.1.enc(w);
        self.2.enc(w)
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        Some((A::dec(r)?, B::dec(r)?, C::dec(r)?))
    }
}

macro_rules! ser_id {
    ($($t:ident),*) => {$(
        impl Ser for $t {
            fn enc(&self, w: &mut W) { self.0.enc(w) }
            fn dec(r: &mut Rd) -> Option<Self> { Some($t(u32::dec(r)?)) }
        }
    )*};
}
ser_id!(FuncId, BlockId, SymId, StrId);

/// Enum codec: `tag => Variant`, `Variant(a, b)` (tuple) or `Variant { a, b }`.
macro_rules! ser_enum {
    ($ty:ident { $( $tag:literal => $v:ident $( ( $($tn:ident),* ) )? $( { $($fname:ident),* } )? ),* $(,)? }) => {
        impl Ser for $ty {
            #[allow(unused_variables)]
            fn enc(&self, w: &mut W) {
                match self {
                    $( $ty::$v $( ( $($tn),* ) )? $( { $($fname),* } )? => {
                        w.0.push($tag);
                        $( $( $tn.enc(w); )* )?
                        $( $( $fname.enc(w); )* )?
                    } )*
                }
            }
            fn dec(r: &mut Rd) -> Option<Self> {
                Some(match u8::dec(r)? {
                    $( $tag => $ty::$v $( ( $( { let _ = stringify!($tn); Ser::dec(r)? } ),* ) )? $( { $( $fname: Ser::dec(r)? ),* } )?, )*
                    _ => return None,
                })
            }
        }
    };
}

ser_enum!(FuncKind { 0 => Top, 1 => Method, 2 => Block, 3 => Lambda, 4 => ClassBody, 5 => Eval });
ser_enum!(DeclTy { 0 => Untyped, 1 => Integer, 2 => Float, 3 => String, 4 => Array, 5 => Nil });
ser_enum!(BlockArg { 0 => Literal(a), 1 => Pass(a) });
ser_enum!(ConstBase { 0 => Lexical, 1 => Top, 2 => Scoped(a) });
ser_enum!(Special { 0 => LastMatch, 1 => NthMatch(a), 2 => MatchAll, 3 => PreMatch, 4 => PostMatch, 5 => LastParen, 6 => LastLine });
ser_enum!(ThrowKind { 0 => Break, 1 => Return, 2 => Next });
ser_enum!(DefinedKind { 0 => Ivar(a), 1 => Gvar(a), 2 => Cvar(a), 3 => Const(a, b), 4 => Method(a, b), 5 => Yield, 6 => Super });
ser_enum!(Callee { 0 => Func(a), 1 => AttrReader(a), 2 => AttrWriter(a) });
ser_enum!(Term {
    0 => Unset,
    1 => Jump(a),
    2 => Branch { cond, then, els },
    3 => BranchUndef { reg, then, els },
    4 => Return(a),
    5 => Raise(a),
    6 => Throw { kind, val },
    7 => Propagate,
});
ser_enum!(Inst {
    0 => Nil(a),
    1 => True(a),
    2 => False(a),
    3 => SelfVal(a),
    4 => Int(a, b),
    5 => BigInt(a, b),
    6 => Float(a, b),
    7 => Sym(a, b),
    8 => Str { dst, s, binary, frozen, mutable },
    9 => Move { dst, src },
    10 => EnvGet { dst, depth, slot },
    11 => EnvSet { depth, slot, src },
    12 => IvarGet { dst, name },
    13 => IvarSet { name, src },
    14 => GvarGet { dst, name },
    15 => GvarSet { name, src },
    16 => CvarGet { dst, name },
    17 => CvarSet { name, src },
    18 => ConstGet { dst, base, name },
    19 => ConstSet { base, name, src },
    20 => SpecialGet { dst, which },
    21 => SpecialSet { which, src },
    22 => Send { dst, recv, name, args, blk, flags },
    23 => Super { dst, args, blk, flags, zsuper },
    24 => Yield { dst, args, flags },
    25 => MakeProc { dst, func, lambda },
    26 => BlockProc(a),
    27 => Array { dst, elems },
    28 => Splat { dst, src },
    29 => ArrayPush { ary, src },
    30 => ArrayConcat { ary, src },
    31 => Hash { dst, pairs },
    32 => HashMerge { hash, src },
    33 => Range { dst, lo, hi, exclusive },
    34 => StrConcat { dst, parts },
    35 => StrToSym { dst, src },
    36 => Regexp { dst, src, opts, site },
    37 => DefMethod { dst, name, func },
    38 => DefSingletonMethod { dst, recv, name, func },
    39 => DefClass { dst, base, name, superclass, body },
    40 => DefModule { dst, base, name, body },
    41 => SingletonClass { dst, obj, body },
    42 => Alias { new, old },
    43 => AliasDyn { new, old },
    44 => GvarAlias { new, old },
    45 => Undef { name },
    46 => ExcTake(a),
    47 => ExcMatch { dst, exc, matcher },
    48 => ErrinfoSet { src },
    49 => PendingSave(a),
    50 => PendingRestore { saved },
    51 => CatchBreak(a),
    52 => Defined { dst, what },
    53 => Not { dst, src },
    54 => IsNil { dst, src },
    55 => IsType { dst, src, ty },
    56 => Line(a),
    57 => Poll,
    58 => InlineCheck { dst, recv, name, callee, fcall, of_class },
    59 => NewCheck { dst, cls, init },
    60 => NewObj { dst, cls },
    61 => IvarGetOf { dst, obj, name },
    62 => IvarSetOf { obj, name, src },
    63 => FramePush { slot, func, recv, data },
    64 => FrameSet { slot },
    65 => RegexpOnceEnter { dst, site },
    66 => RegexpOnceFinish { state, site, src },
    67 => Position(a),
});

impl Ser for CallFlags {
    fn enc(&self, w: &mut W) {
        let b = self.fcall as u8 | (self.vcall as u8) << 1 | (self.splat as u8) << 2 | (self.kwargs as u8) << 3 | (self.assign as u8) << 4 | ((self.lead != 0) as u8) << 5;
        w.0.push(b);
        // al3: the lead count follows only when bit 5 is set
        if self.lead != 0 {
            w.0.push(self.lead);
        }
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        let b = u8::dec(r)?;
        let lead = if b & 32 != 0 { u8::dec(r)? } else { 0 };
        Some(CallFlags { fcall: b & 1 != 0, vcall: b & 2 != 0, splat: b & 4 != 0, kwargs: b & 8 != 0, assign: b & 16 != 0, lead })
    }
}

impl Ser for Block {
    fn enc(&self, w: &mut W) {
        self.insts.enc(w);
        self.term.enc(w);
        self.handler.enc(w)
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        Some(Block { insts: Ser::dec(r)?, term: Ser::dec(r)?, handler: Ser::dec(r)? })
    }
}

impl Ser for Params {
    fn enc(&self, w: &mut W) {
        self.req.enc(w);
        self.opt.enc(w);
        self.rest.enc(w);
        self.post.enc(w);
        self.kw.enc(w);
        self.kwrest.enc(w);
        self.block.enc(w);
        self.no_kwargs.enc(w);
        self.forward_all.enc(w);
        self.autosplat.enc(w);
        self.dynamic_lambda.enc(w);
        self.uses_block.enc(w);
        self.names.enc(w)
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        Some(Params {
            req: Ser::dec(r)?,
            opt: Ser::dec(r)?,
            rest: Ser::dec(r)?,
            post: Ser::dec(r)?,
            kw: Ser::dec(r)?,
            kwrest: Ser::dec(r)?,
            block: Ser::dec(r)?,
            no_kwargs: Ser::dec(r)?,
            forward_all: Ser::dec(r)?,
            autosplat: Ser::dec(r)?,
            dynamic_lambda: Ser::dec(r)?,
            uses_block: Ser::dec(r)?,
            names: Ser::dec(r)?,
        })
    }
}

impl Ser for Function {
    fn enc(&self, w: &mut W) {
        self.name.enc(w);
        self.kind.enc(w);
        self.line.enc(w);
        self.parent.enc(w);
        self.params.enc(w);
        self.nregs.enc(w);
        self.env_slots.enc(w);
        self.full_env.enc(w);
        self.catches_return.enc(w);
        self.blocks.enc(w)
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        Some(Function {
            name: Ser::dec(r)?,
            kind: Ser::dec(r)?,
            line: Ser::dec(r)?,
            parent: Ser::dec(r)?,
            params: std::sync::Arc::new(Ser::dec(r)?),
            nregs: Ser::dec(r)?,
            env_slots: Ser::dec(r)?,
            full_env: Ser::dec(r)?,
            catches_return: Ser::dec(r)?,
            blocks: Ser::dec(r)?,
        })
    }
}

impl Ser for Annot {
    fn enc(&self, w: &mut W) {
        self.func.enc(w);
        self.hints.enc(w);
        self.params.enc(w)
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        Some(Annot { func: Ser::dec(r)?, hints: Ser::dec(r)?, params: Ser::dec(r)? })
    }
}

impl Ser for LazyDef {
    fn enc(&self, w: &mut W) {
        self.func.enc(w);
        self.start.enc(w);
        self.end.enc(w);
        self.line.enc(w);
        self.col.enc(w);
        self.hints.enc(w);
        self.sig.enc(w)
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        Some(LazyDef { func: Ser::dec(r)?, start: Ser::dec(r)?, end: Ser::dec(r)?, line: Ser::dec(r)?, col: Ser::dec(r)?, hints: Ser::dec(r)?, sig: Ser::dec(r)? })
    }
}

struct Bytes(Vec<u8>);
impl Ser for Bytes {
    fn enc(&self, w: &mut W) {
        w.u64(self.0.len() as u64);
        w.0.extend_from_slice(&self.0)
    }
    fn dec(r: &mut Rd) -> Option<Self> {
        let n = r.u64()? as usize;
        Some(Bytes(r.bytes(n)?.to_vec()))
    }
}

/// Encodes `p` (every field).
pub fn encode(p: &Program) -> Vec<u8> {
    let mut w = W(Vec::with_capacity(4096));
    w.0.extend_from_slice(MAGIC);
    VERSION.enc(&mut w);
    p.file.enc(&mut w);
    p.funcs.enc(&mut w);
    p.entry.enc(&mut w);
    p.symbols.enc(&mut w);
    p.encoded_symbols.enc(&mut w);
    w.u64(p.strings.len() as u64);
    for s in &p.strings {
        w.u64(s.len() as u64);
        w.0.extend_from_slice(s);
    }
    p.annots.enc(&mut w);
    p.def_spans.enc(&mut w);
    p.lazy.enc(&mut w);
    p.def_starts.enc(&mut w);
    p.outer_names.enc(&mut w);
    p.env_writes.enc(&mut w);
    p.register_locals.enc(&mut w);
    w.0
}

/// Decodes what `encode` wrote (None: not an entry of this version, or
/// malformed). Function ids are checked against the function count.
pub fn decode(b: &[u8]) -> Option<Program> {
    let mut r = Rd { b, p: 0 };
    if r.bytes(4)? != MAGIC || u32::dec(&mut r)? != VERSION {
        return None;
    }
    let file = String::dec(&mut r)?;
    let funcs: Vec<Function> = Ser::dec(&mut r)?;
    let entry: Option<FuncId> = Ser::dec(&mut r)?;
    let symbols: Vec<String> = Ser::dec(&mut r)?;
    let encoded_symbols = Ser::dec(&mut r)?;
    let strings: Vec<Bytes> = Ser::dec(&mut r)?;
    let mut p = Program {
        file,
        funcs,
        entry,
        symbols,
        encoded_symbols,
        strings: strings.into_iter().map(|s| s.0).collect(),
        annots: Ser::dec(&mut r)?,
        def_spans: Ser::dec(&mut r)?,
        lazy: Ser::dec(&mut r)?,
        def_starts: Ser::dec(&mut r)?,
        outer_names: Ser::dec(&mut r)?,
        env_writes: Ser::dec(&mut r)?,
        register_locals: Ser::dec(&mut r)?,
    };
    if r.p != b.len() || !ids_ok(&mut p) {
        return None;
    }
    Some(p)
}

/// Every id in `p` is in range (a corrupt entry must not index out of bounds later).
fn ids_ok(p: &mut Program) -> bool {
    let (nf, ns, nt) = (p.funcs.len() as u32, p.symbols.len() as u32, p.strings.len() as u32);
    let mut ok = p.entry.is_none_or(|e| e.0 < nf) && p.lazy.iter().all(|d| d.func.0 < nf) && p.annots.iter().all(|a| a.func.0 < nf) && p.outer_names.iter().all(|o| o.0 < nf);
    ok &= p.encoded_symbols.iter().all(|(id, _, _)| id.0 < ns);
    ok &= p.env_writes.windows(2).all(|pair| pair[0].0 < pair[1].0);
    ok &= p.env_writes.iter().all(|(id, counts)| p.funcs.get(*id as usize)
        .is_some_and(|f| counts.len() == f.env_slots.len() && counts.iter().all(|&n| n <= 2)));
    ok &= p.register_locals.iter().all(|(id, slots)| p.funcs.get(*id as usize).is_some_and(|f| slots.iter().all(|(reg, _)| *reg < f.nregs)));
    for f in p.funcs.iter_mut() {
        ok &= f.parent.is_none_or(|x| x.0 < nf) && f.params.kw.iter().all(|k| k.0 .0 < ns);
        let nb = f.blocks.len() as u32;
        for b in f.blocks.iter_mut() {
            ok &= b.handler.is_none_or(|h| h.0 < nb);
            match &b.term {
                Term::Jump(t) => ok &= t.0 < nb,
                Term::Branch { then, els, .. } | Term::BranchUndef { then, els, .. } => ok &= then.0 < nb && els.0 < nb,
                _ => {}
            }
            for i in b.insts.iter_mut() {
                // identity mapping in place (was a clone of every instruction)
                let (mut a, mut b, mut c) = (true, true, true);
                i.map_ids(
                    &mut |x| {
                        a &= x.0 < nf;
                        x
                    },
                    &mut |x| {
                        b &= x.0 < ns;
                        x
                    },
                    &mut |x| {
                        c &= x.0 < nt;
                        x
                    },
                );
                ok &= a && b && c;
            }
        }
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let f = Function {
            name: "m".into(),
            kind: FuncKind::Method,
            line: 3,
            parent: None,
            params: Params { req: 1, kw: vec![(SymId(0), true)], names: vec!["a".into(), "k".into()], ..Default::default() }.into(),
            nregs: 4,
            env_slots: vec!["x".into()],
            full_env: false,
            catches_return: true,
            blocks: vec![Block {
                insts: vec![
                    Inst::Int(0, -5),
                    Inst::Position(4),
                    Inst::Float(1, 2.5),
                    Inst::Str { dst: 2, s: StrId(0), binary: false, frozen: true, mutable: false },
                    Inst::Send { dst: 3, recv: 0, name: SymId(0), args: vec![1, 2], blk: Some(BlockArg::Pass(2)), flags: CallFlags { fcall: true, kwargs: true, ..Default::default() } },
                    Inst::Poll,
                    Inst::Defined { dst: 3, what: DefinedKind::Const(ConstBase::Scoped(1), SymId(0)) },
                ],
                term: Term::Return(3),
                handler: None,
            }],
        };
        let p = Program {
            file: "a.rb".into(),
            funcs: vec![f],
            entry: Some(FuncId(0)),
            outer_names: vec![(0, vec![("a".into(), true, 1), ("x".into(), false, 2), ("yield".into(), false, 0)])],
            env_writes: vec![(0, vec![2])],
            register_locals: vec![(0, vec![(0, "arg".into()), (1, "value".into())])],
            symbols: vec!["k".into()],
            strings: vec![b"xy".to_vec()],
            lazy: vec![LazyDef { func: FuncId(0), start: 1, end: 9, line: 2, col: 0, hints: 4, sig: Some(Box::new("(Integer) -> Integer".into())) }],
            ..Default::default()
        };
        let b = encode(&p);
        let q = decode(&b).expect("decodes");
        assert_eq!(format!("{p:?}"), format!("{q:?}"));
        assert!(decode(&b[..b.len() - 1]).is_none());
        let mut c = b.clone();
        c[4] = 99;
        assert!(decode(&c).is_none());

        // TracePoint uses this table to read slots of the interpreter's
        // register file. Reject stale function or register indices at load.
        let mut invalid = q;
        invalid.env_writes[0].1 = vec![];
        assert!(decode(&encode(&invalid)).is_none());
        invalid.env_writes[0].1 = vec![3];
        assert!(decode(&encode(&invalid)).is_none());
        invalid.env_writes.clear();
        invalid.register_locals[0].1[0].0 = invalid.funcs[0].nregs;
        assert!(decode(&encode(&invalid)).is_none());
        invalid.register_locals[0] = (invalid.funcs.len() as u32, vec![(0, "arg".into())]);
        assert!(decode(&encode(&invalid)).is_none());
    }
    #[test]
    fn regexp_once_operands() {
        let mut insts = vec![
            Inst::RegexpOnceEnter { dst: 2, site: 1000 },
            Inst::RegexpOnceFinish { state: 2, site: 1000, src: Some(4) },
            Inst::RegexpOnceFinish { state: 2, site: 1000, src: None },
        ];
        for inst in &mut insts {
            inst.map_regs(&mut |r| r + 10);
        }
        let mut w = W(Vec::new());
        insts.enc(&mut w);
        let mut r = Rd { b: &w.0, p: 0 };
        let decoded = Vec::<Inst>::dec(&mut r).unwrap();
        assert!(matches!(decoded[0], Inst::RegexpOnceEnter { dst: 12, site: 1000 }));
        assert!(matches!(decoded[1], Inst::RegexpOnceFinish { state: 12, site: 1000, src: Some(14) }));
        assert!(matches!(decoded[2], Inst::RegexpOnceFinish { state: 12, site: 1000, src: None }));
        let mut regs = Vec::new();
        for inst in &decoded {
            crate::verify::inst_regs(inst, &mut regs);
        }
        assert_eq!(regs, [12, 12, 14, 12]);
        assert!(decoded[0].can_raise());
        assert!(!decoded[1].can_raise() && !decoded[2].can_raise());
    }
    #[test]
    fn encoded_identifiers() {
        let mut p = Program::default();
        let a = p.encoded_sym(b"A\xfe", "ASCII-8BIT");
        let b = p.encoded_sym(b"A\xff", "ASCII-8BIT");
        assert_ne!(a, b);
        assert_eq!(p.encoded_sym(b"A\xfe", "ASCII-8BIT"), a);
        let q = decode(&encode(&p)).unwrap();
        assert_eq!(q.encoded_symbol(a.0 as usize), Some((&b"A\xfe"[..], "ASCII-8BIT")));
        assert_eq!(q.encoded_symbol(b.0 as usize), Some((&b"A\xff"[..], "ASCII-8BIT")));
    }
}
