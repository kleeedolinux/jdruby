//! JDRuby IR: the contract between the front end (`jdruby-lower`, which turns
//! the Prism AST into this), the optimiser (`jdruby-opt`) and the LLVM back
//! end (`jdruby-codegen`).
//!
//! Shape
//! * A `Program` is a list of `Function`s (top-level script, methods, blocks,
//!   class bodies). Functions never nest; a block refers to its lexical parent
//!   by `FuncId`.
//! * A function is a CFG of `Block`s over mutable virtual registers (`Reg`).
//!   It is deliberately not SSA: the back end maps registers to allocas and
//!   lets LLVM `mem2reg` build SSA.
//! * Locals captured by a closure (or all locals when `full_env`) live in a
//!   heap environment and are accessed with `EnvGet`/`EnvSet`; everything else
//!   stays in registers and never touches the heap.
//! * Exceptions are values, not unwinding: any instruction that can raise
//!   yields the `UNDEF` sentinel, and control then moves to the `handler` of
//!   the current block, or out of the function if there is none.

pub mod print;
pub mod verify;

pub type Reg = u32;

macro_rules! id {
    ($n:ident) => {
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
        pub struct $n(pub u32);
    };
}
id!(FuncId);
id!(BlockId);
// Index into `Program::symbols`.
id!(SymId);
// Index into `Program::strings` (raw bytes).
id!(StrId);

#[derive(Default, Debug, Clone)]
pub struct Program {
    pub file: String,
    pub funcs: Vec<Function>,
    pub entry: Option<FuncId>,
    pub symbols: Vec<String>,
    pub strings: Vec<Vec<u8>>,
}

impl Program {
    pub fn sym(&mut self, s: &str) -> SymId {
        if let Some(i) = self.symbols.iter().position(|x| x == s) {
            return SymId(i as u32);
        }
        self.symbols.push(s.to_string());
        SymId(self.symbols.len() as u32 - 1)
    }
    pub fn str(&mut self, b: &[u8]) -> StrId {
        self.strings.push(b.to_vec());
        StrId(self.strings.len() as u32 - 1)
    }
    pub fn func(&self, id: FuncId) -> &Function {
        &self.funcs[id.0 as usize]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FuncKind {
    Top,
    Method,
    Block,
    Lambda,
    ClassBody,
    Eval,
}

#[derive(Debug, Clone)]
pub struct Function {
    pub name: String,
    pub kind: FuncKind,
    pub line: u32,
    pub parent: Option<FuncId>,
    pub params: Params,
    /// Number of virtual registers. Parameters arrive in registers
    /// `0..params.slot_count()` in `Params` order.
    pub nregs: u32,
    /// Names of the heap-environment slots this function owns (captured
    /// locals). Empty means the function allocates no environment.
    pub env_slots: Vec<String>,
    /// Uses `binding`/`eval`/`local_variables`...: every local is in the env.
    pub full_env: bool,
    /// A block lexically inside this method uses `return`: on the way out the
    /// function must check for a pending `THROW_RETURN` aimed at its frame.
    pub catches_return: bool,
    pub blocks: Vec<Block>,
}

/// Parameter registers are assigned consecutively in this order: `req`,
/// `opt`, `rest`, `post`, `kw`, `kwrest`, `block`.
#[derive(Default, Debug, Clone)]
pub struct Params {
    pub req: u32,
    pub opt: u32,
    pub rest: bool,
    pub post: u32,
    /// (name, required)
    pub kw: Vec<(SymId, bool)>,
    pub kwrest: bool,
    pub block: bool,
    /// `**nil`
    pub no_kwargs: bool,
    /// `...`
    pub forward_all: bool,
    /// Block with several declared params: one Array argument is spread.
    pub autosplat: bool,
    /// One name per parameter slot in slot order ("" when anonymous or
    /// destructuring; `*`, `**`, `&` for anonymous rest/kwrest/block).
    pub names: Vec<String>,
}

impl Params {
    pub fn slot_count(&self) -> u32 {
        self.req
            + self.opt
            + self.rest as u32
            + self.post
            + self.kw.len() as u32
            + self.kwrest as u32
            + self.block as u32
    }
    /// Only required positionals: no binding helper needed.
    pub fn is_simple(&self) -> bool {
        self.slot_count() == self.req && !self.no_kwargs && !self.forward_all && !self.autosplat
    }
}

#[derive(Debug, Default, Clone)]
pub struct Block {
    pub insts: Vec<Inst>,
    pub term: Term,
    /// Where control goes when an instruction of this block yields `UNDEF`.
    pub handler: Option<BlockId>,
}

#[derive(Debug, Clone)]
pub enum BlockArg {
    /// Literal `{ }` / `do end` block compiled as function `FuncId`.
    Literal(FuncId),
    /// `&expr`
    Pass(Reg),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstBase {
    /// Bare `Name`: lexical scope then ancestors.
    Lexical,
    /// `::Name`
    Top,
    /// `expr::Name`
    Scoped(Reg),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Special {
    /// `$~`
    LastMatch,
    /// `$1`...
    NthMatch(u32),
    /// `$&`
    MatchAll,
    /// `` $` ``
    PreMatch,
    /// `$'`
    PostMatch,
    /// `$+`
    LastParen,
    /// `$_`
    LastLine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThrowKind {
    Break,
    Return,
    Next,
}

#[derive(Debug, Clone)]
pub enum DefinedKind {
    Ivar(SymId),
    Gvar(SymId),
    Cvar(SymId),
    Const(ConstBase, SymId),
    /// `defined?(recv.name)`; `recv == None` is a function-style call.
    Method(Option<Reg>, SymId),
    Yield,
    Super,
}

/// Call-site flags; same meaning as `jdruby_abi::CALL_*`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CallFlags {
    pub fcall: bool,
    pub vcall: bool,
    /// `args` is a single register holding the already-built argument Array.
    pub splat: bool,
    /// Last element of `args` is the keyword Hash.
    pub kwargs: bool,
    pub assign: bool,
}

#[derive(Debug, Clone)]
pub enum Inst {
    // ---- constants and moves ----------------------------------------------
    Nil(Reg),
    True(Reg),
    False(Reg),
    SelfVal(Reg),
    Int(Reg, i64),
    /// Integer literal outside fixnum range: decimal digits (with sign).
    BigInt(Reg, StrId),
    Float(Reg, f64),
    Sym(Reg, SymId),
    /// New String from a literal. `frozen` for `# frozen_string_literal: true`.
    Str { dst: Reg, s: StrId, binary: bool, frozen: bool },
    Move { dst: Reg, src: Reg },

    // ---- variables --------------------------------------------------------
    /// Captured local: `depth` 0 is the environment of this function, 1 the
    /// lexical parent, and so on.
    EnvGet { dst: Reg, depth: u32, slot: u32 },
    EnvSet { depth: u32, slot: u32, src: Reg },
    IvarGet { dst: Reg, name: SymId },
    IvarSet { name: SymId, src: Reg },
    GvarGet { dst: Reg, name: SymId },
    GvarSet { name: SymId, src: Reg },
    CvarGet { dst: Reg, name: SymId },
    CvarSet { name: SymId, src: Reg },
    ConstGet { dst: Reg, base: ConstBase, name: SymId },
    /// `base` may not be `Top` here: `::X = v` is `Scoped(Object)`.
    ConstSet { base: ConstBase, name: SymId, src: Reg },
    SpecialGet { dst: Reg, which: Special },
    SpecialSet { which: Special, src: Reg },

    // ---- calls ------------------------------------------------------------
    Send {
        dst: Reg,
        recv: Reg,
        name: SymId,
        args: Vec<Reg>,
        blk: Option<BlockArg>,
        flags: CallFlags,
    },
    /// `super(...)`; `zsuper` = bare `super` (implicit current arguments).
    Super { dst: Reg, args: Vec<Reg>, blk: Option<BlockArg>, flags: CallFlags, zsuper: bool },
    Yield { dst: Reg, args: Vec<Reg>, flags: CallFlags },
    /// `-> { }` / the block of a `lambda`/`proc` literal as a first-class Proc.
    MakeProc { dst: Reg, func: FuncId, lambda: bool },
    /// The block of the current method as a Proc or nil (`&blk` param).
    BlockProc(Reg),

    // ---- literals / aggregates --------------------------------------------
    Array { dst: Reg, elems: Vec<Reg> },
    /// `*src` coerced to a fresh Array.
    Splat { dst: Reg, src: Reg },
    ArrayPush { ary: Reg, src: Reg },
    /// Append all elements of Array `src` to `ary`.
    ArrayConcat { ary: Reg, src: Reg },
    /// Alternating key, value registers.
    Hash { dst: Reg, pairs: Vec<Reg> },
    /// `**src` merged into `hash`.
    HashMerge { hash: Reg, src: Reg },
    Range { dst: Reg, lo: Reg, hi: Reg, exclusive: bool },
    /// Interpolation: concatenates `to_s` of each part into a new String.
    StrConcat { dst: Reg, parts: Vec<Reg> },
    StrToSym { dst: Reg, src: Reg },
    /// Regexp from a (possibly interpolated) source String; Onigmo option bits.
    Regexp { dst: Reg, src: Reg, opts: u32 },

    // ---- definitions ------------------------------------------------------
    DefMethod { dst: Reg, name: SymId, func: FuncId },
    DefSingletonMethod { dst: Reg, recv: Reg, name: SymId, func: FuncId },
    /// Opens/creates the class, then runs `body` with self = the class.
    DefClass { dst: Reg, base: ConstBase, name: SymId, superclass: Option<Reg>, body: FuncId },
    DefModule { dst: Reg, base: ConstBase, name: SymId, body: FuncId },
    /// `class << obj; body; end`
    SingletonClass { dst: Reg, obj: Reg, body: FuncId },
    Alias { new: SymId, old: SymId },
    /// Alias with dynamic symbols (`alias :"a#{x}" b`).
    AliasDyn { new: Reg, old: Reg },
    GvarAlias { new: SymId, old: SymId },
    Undef { name: Reg },

    // ---- exceptions -------------------------------------------------------
    /// First instruction of a rescue handler: takes the pending exception
    /// (yields UNDEF, i.e. keeps propagating, for non-local exits).
    ExcTake(Reg),
    /// `dst = matcher === exc` (matcher may be a splatted Array of classes).
    ExcMatch { dst: Reg, exc: Reg, matcher: Reg },
    /// Restore `$!` after a rescue body (src = previous value, usually nil).
    ErrinfoSet { src: Reg },
    /// Entry of an `ensure` handler: stash whatever is pending.
    PendingSave(Reg),
    /// End of an `ensure` handler: re-raise what was stashed (yields UNDEF if
    /// something was pending).
    PendingRestore { saved: Reg },
    /// After a `Send`/`Yield` with a literal block returned UNDEF in block
    /// `handler`: `dst` = break value if the pending exit is a `break` aimed
    /// at this frame, else yields UNDEF again.
    CatchBreak(Reg),

    // ---- misc -------------------------------------------------------------
    Defined { dst: Reg, what: DefinedKind },
    /// `!src` with the fast path for the unredefined `BasicObject#!`.
    Not { dst: Reg, src: Reg },
    /// `dst = (src is nil)` as true/false, no dispatch (safe navigation `&.`).
    IsNil { dst: Reg, src: Reg },
    /// Source line marker for backtraces and `__LINE__`-sensitive tooling.
    Line(u32),
    /// Loop back-edge / method-entry safepoint (GC, signals, Thread#raise).
    Poll,

    // ---- inlining / scalar replacement (jdruby-opt `inline`, `escape`) ----
    /// Inlining guard: `dst` = the method entry `recv.name` resolves to when
    /// it is `callee` (and callable from this site: `fcall` allows private),
    /// else `false`. Never raises; branch on `dst` to the inlined body.
    /// `of_class`: `recv` holds the class of a scalar-replaced receiver.
    InlineCheck { dst: Reg, recv: Reg, name: SymId, callee: Callee, fcall: bool, of_class: bool },
    /// Guard for an inlined `cls.new`: `dst` = the `initialize` method entry
    /// when `cls` is a non-singleton class of plain objects, `new` resolves
    /// to the builtin `Class#new` and `initialize` to function `init`; else
    /// `false`. Never raises.
    NewCheck { dst: Reg, cls: Reg, init: FuncId },
    /// Fresh plain object of class `cls` (no `initialize`). Never raises.
    NewObj { dst: Reg, cls: Reg },
    /// Instance variable of an explicit receiver (inlined callee's self).
    IvarGetOf { dst: Reg, obj: Reg, name: SymId },
    IvarSetOf { obj: Reg, name: SymId, src: Reg },
    /// Links a virtual frame for an inlined callee (`func`'s meta, self =
    /// `recv`, data = `data`, the method entry from the guard) as the
    /// thread's current frame; frame `slot` is unique per inlined call site
    /// in the function.
    FramePush { slot: u32, func: FuncId, recv: Reg, data: Reg },
    /// Makes frame `slot` (`None` = the function's own frame) current again.
    FrameSet { slot: Option<u32> },
}

/// What an `InlineCheck` compares the resolved method entry with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Callee {
    /// Compiled method with this function's meta.
    Func(FuncId),
    /// `attr_reader` / `attr_writer` of this ivar name (`@x`).
    AttrReader(SymId),
    AttrWriter(SymId),
}

#[derive(Debug, Clone, Default)]
pub enum Term {
    #[default]
    Unset,
    Jump(BlockId),
    /// Ruby truthiness test.
    Branch { cond: Reg, then: BlockId, els: BlockId },
    /// Used by parameter prologues: optional parameter not supplied.
    BranchUndef { reg: Reg, then: BlockId, els: BlockId },
    Return(Reg),
    /// `raise`-style: make `exc` pending and go to the handler / leave.
    Raise(Reg),
    /// Non-local exit out of a block function (break / return from a proc).
    /// `next` inside a block is a plain `Return`.
    Throw { kind: ThrowKind, val: Reg },
    /// Re-propagate: something is already pending (end of a handler that
    /// does not handle it).
    Propagate,
}

impl Term {
    /// Rewrites every register and block id of the terminator.
    pub fn map(&mut self, r: &mut dyn FnMut(Reg) -> Reg, b: &mut dyn FnMut(BlockId) -> BlockId) {
        match self {
            Term::Unset | Term::Propagate => {}
            Term::Jump(t) => *t = b(*t),
            Term::Branch { cond, then, els } | Term::BranchUndef { reg: cond, then, els } => {
                *cond = r(*cond);
                *then = b(*then);
                *els = b(*els);
            }
            Term::Return(x) | Term::Raise(x) | Term::Throw { val: x, .. } => *x = r(*x),
        }
    }
}

impl Inst {
    /// Rewrites every register the instruction reads or writes.
    pub fn map_regs(&mut self, m: &mut dyn FnMut(Reg) -> Reg) {
        use Inst::*;
        fn cb(b: &mut ConstBase, m: &mut dyn FnMut(Reg) -> Reg) {
            if let ConstBase::Scoped(r) = b {
                *r = m(*r)
            }
        }
        fn bk(b: &mut Option<BlockArg>, m: &mut dyn FnMut(Reg) -> Reg) {
            if let Some(BlockArg::Pass(r)) = b {
                *r = m(*r)
            }
        }
        fn vs(v: &mut [Reg], m: &mut dyn FnMut(Reg) -> Reg) {
            for r in v {
                *r = m(*r)
            }
        }
        match self {
            Nil(d) | True(d) | False(d) | SelfVal(d) | Int(d, _) | BigInt(d, _) | Float(d, _) | Sym(d, _) => *d = m(*d),
            MakeProc { dst: d, .. } | BlockProc(d) | ExcTake(d) | PendingSave(d) | CatchBreak(d) => *d = m(*d),
            Str { dst, .. } | EnvGet { dst, .. } | IvarGet { dst, .. } | GvarGet { dst, .. } | CvarGet { dst, .. } => {
                *dst = m(*dst)
            }
            SpecialGet { dst, .. } | DefMethod { dst, .. } | DefModule { dst, .. } => *dst = m(*dst),
            Move { dst, src } | Splat { dst, src } | StrToSym { dst, src } | Not { dst, src } | IsNil { dst, src } => {
                *dst = m(*dst);
                *src = m(*src)
            }
            Regexp { dst, src, .. } => {
                *dst = m(*dst);
                *src = m(*src)
            }
            EnvSet { src, .. } | IvarSet { src, .. } | GvarSet { src, .. } | CvarSet { src, .. } | SpecialSet { src, .. } => {
                *src = m(*src)
            }
            ErrinfoSet { src } => *src = m(*src),
            PendingRestore { saved } => *saved = m(*saved),
            Undef { name } => *name = m(*name),
            ConstGet { dst, base, .. } => {
                *dst = m(*dst);
                cb(base, m)
            }
            ConstSet { base, src, .. } => {
                *src = m(*src);
                cb(base, m)
            }
            Send { dst, recv, args, blk, .. } => {
                *dst = m(*dst);
                *recv = m(*recv);
                vs(args, m);
                bk(blk, m)
            }
            Super { dst, args, blk, .. } => {
                *dst = m(*dst);
                vs(args, m);
                bk(blk, m)
            }
            Yield { dst, args, .. } => {
                *dst = m(*dst);
                vs(args, m)
            }
            Array { dst, elems: v } | Hash { dst, pairs: v } | StrConcat { dst, parts: v } => {
                *dst = m(*dst);
                vs(v, m)
            }
            ArrayPush { ary: a, src } | ArrayConcat { ary: a, src } | HashMerge { hash: a, src } => {
                *a = m(*a);
                *src = m(*src)
            }
            Range { dst, lo, hi, .. } => {
                *dst = m(*dst);
                *lo = m(*lo);
                *hi = m(*hi)
            }
            DefSingletonMethod { dst, recv, .. } => {
                *dst = m(*dst);
                *recv = m(*recv)
            }
            DefClass { dst, base, superclass, .. } => {
                *dst = m(*dst);
                cb(base, m);
                if let Some(s) = superclass {
                    *s = m(*s)
                }
            }
            SingletonClass { dst, obj, .. } => {
                *dst = m(*dst);
                *obj = m(*obj)
            }
            Alias { .. } | GvarAlias { .. } | Line(_) | Poll | FrameSet { .. } => {}
            AliasDyn { new, old } => {
                *new = m(*new);
                *old = m(*old)
            }
            ExcMatch { dst, exc, matcher } => {
                *dst = m(*dst);
                *exc = m(*exc);
                *matcher = m(*matcher)
            }
            Defined { dst, what } => {
                *dst = m(*dst);
                match what {
                    DefinedKind::Const(b, _) => cb(b, m),
                    DefinedKind::Method(Some(r), _) => *r = m(*r),
                    _ => {}
                }
            }
            InlineCheck { dst, recv, .. } => {
                *dst = m(*dst);
                *recv = m(*recv)
            }
            NewCheck { dst, cls, .. } | NewObj { dst, cls } => {
                *dst = m(*dst);
                *cls = m(*cls)
            }
            IvarGetOf { dst, obj, .. } => {
                *dst = m(*dst);
                *obj = m(*obj)
            }
            IvarSetOf { obj, src, .. } => {
                *obj = m(*obj);
                *src = m(*src)
            }
            FramePush { recv, data, .. } => {
                *recv = m(*recv);
                *data = m(*data)
            }
        }
    }

    /// Can this instruction yield `UNDEF` (raise)? The back end emits the
    /// sentinel check only for these.
    pub fn can_raise(&self) -> bool {
        !matches!(
            self,
            Inst::Nil(_)
                | Inst::True(_)
                | Inst::False(_)
                | Inst::SelfVal(_)
                | Inst::Int(..)
                | Inst::Float(..)
                | Inst::Sym(..)
                | Inst::Str { .. }
                | Inst::Move { .. }
                | Inst::EnvGet { .. }
                | Inst::EnvSet { .. }
                | Inst::Array { .. }
                | Inst::ArrayPush { .. }
                | Inst::ArrayConcat { .. }
                | Inst::MakeProc { .. }
                | Inst::BlockProc(_)
                | Inst::ErrinfoSet { .. }
                | Inst::PendingSave(_)
                | Inst::Line(_)
                | Inst::GvarAlias { .. }
                | Inst::IsNil { .. }
                | Inst::InlineCheck { .. }
                | Inst::NewCheck { .. }
                | Inst::NewObj { .. }
                | Inst::FramePush { .. }
                | Inst::FrameSet { .. }
        )
    }
}
