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

/// Bit of `Inst::Regexp` opts: the source is a constant (no interpolation), so
/// the Regexp is built once and shared (jdruby-runtime assume.rs `RE_STATIC`,
/// same value). Tiers that do not cache mask it off.
pub const RE_STATIC: u32 = 1 << 30;

pub mod blkesc;
pub mod coverage;
pub mod print;
pub mod ser;
pub mod verify;

pub type Reg = u32;

macro_rules! id {
    ($n:ident) => {
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
        pub struct $n(pub u32);
    };
}
id!(FuncId);
impl Default for FuncId {
    fn default() -> Self {
        FuncId(0)
    }
}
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
    /// Non-ASCII identifiers in a non-UTF-8 source. Keep the original bytes
    /// with the encoding for interning. `symbols` still holds display names.
    pub encoded_symbols: Vec<(SymId, Vec<u8>, String)>,
    pub strings: Vec<Vec<u8>>,
    /// Source annotations of methods (docs/annotations.md, cg19): hints
    /// and declared parameter types. Small; looked up by function.
    pub annots: Vec<Annot>,
    /// Per method (`def`): (function, functions in its subtree including
    /// itself, strings pushed while lowering it). Lazy lowering (cg22)
    /// relowers one method of a file and skips the others, keeping every
    /// function and string index the same.
    pub def_spans: Vec<(u32, u32, u32)>,
    /// Methods lowered on their first call (cg24 `JDRUBY_LAZY_DEF`): the
    /// function is a stub (parameters only, body `nil`), sorted by `func`.
    pub lazy: Vec<LazyDef>,
    /// `(def node start offset, function)` of every eagerly lowered `def`
    /// (only with `LowerOptions::record_defs`: the `JDRUBY_LAZY_CHECK` oracle).
    pub def_starts: Vec<(u32, u32)>,
    /// Captures for Ractor isolation, by function in lexical slot order.
    /// Entries are (name, written by this closure, assignments in owner).
    /// Count the initial value of a parameter and saturate at two.
    /// The reserved name "yield" stands for the implicit block.
    pub outer_names: Vec<(u32, Vec<(String, bool, u8)>)>,
    /// Static assignments per environment slot (0, 1, or 2+). A later
    /// eval can capture any of them. The common all-ones case is omitted.
    /// Sorted by function id, independent of the order of nested bodies.
    pub env_writes: Vec<(u32, Vec<u8>)>,
    /// Function id, register index and name of locals that do not live in
    /// an environment. Used only to expose an interpreted TracePoint frame.
    pub register_locals: Vec<(u32, Vec<(Reg, String)>)>,
}

/// A `def` whose body is lowered on the first call (`Program::lazy`): its
/// source is bytes `start..end` of the file, starting at `line`/`col`.
#[derive(Debug, Clone, Default)]
pub struct LazyDef {
    pub func: FuncId,
    pub start: u32,
    pub end: u32,
    /// Raw start line of the def (may be 0 or negative in evals).
    pub line: i32,
    pub col: u32,
    /// Annotation hints (`hot def`...) of the def.
    pub hints: u8,
    /// Its `#:` signature comment, if any (cg32: boxed, 8 B; almost always
    /// None: 32 B per LazyDef instead of 48).
    pub sig: Option<Box<String>>,
}
const _: () = assert!(std::mem::size_of::<LazyDef>() <= 32, "LazyDef grew (cg32)");

impl Program {
    /// Assignment table for the owner of a local captured from eval.
    pub fn slot_writes(&self, fi: usize) -> &[u8] {
        self.env_writes.binary_search_by_key(&(fi as u32), |(id, _)| *id)
            .map_or(&[], |i| self.env_writes[i].1.as_slice())
    }

    /// Parent used by Binding and Proc metadata. An eval root links to
    /// the caller's scope at load time, even if it declares no locals.
    /// The syntactic parent of a method or class is outside its scope.
    pub fn binding_parent(&self, f: &Function) -> Option<FuncId> {
        if !matches!(f.kind, FuncKind::Block | FuncKind::Lambda) {
            return None;
        }
        let mut cur = f.parent;
        while let Some(id) = cur {
            let parent = &self.funcs[id.0 as usize];
            if !parent.env_slots.is_empty() || parent.kind == FuncKind::Eval {
                return Some(id);
            }
            if !matches!(parent.kind, FuncKind::Block | FuncKind::Lambda) {
                break;
            }
            cur = parent.parent;
        }
        None
    }

    /// Function `fi` is a lazy-def stub (`Program::lazy`).
    pub fn is_lazy_stub(&self, fi: u32) -> bool {
        self.lazy.binary_search_by_key(&fi, |d| d.func.0).is_ok()
    }
    pub fn lazy_def(&self, fi: u32) -> Option<&LazyDef> {
        self.lazy.binary_search_by_key(&fi, |d| d.func.0).ok().map(|i| &self.lazy[i])
    }
}

/// Annotation hint bits (`Annot::hints`).
pub const HINT_INLINE: u8 = 1;
pub const HINT_NEVER_INLINE: u8 = 2;
pub const HINT_HOT: u8 = 4;
pub const HINT_COLD: u8 = 8;
pub const HINT_AOT: u8 = 16;
/// `final def` (checked at run time by lib/jdruby/annotations.rb).
pub const HINT_FINAL: u8 = 32;

/// Declared type of a parameter (`#:` RBS-inline signature subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclTy {
    Untyped,
    Integer,
    Float,
    String,
    Array,
    Nil,
}

/// Annotations of one method.
#[derive(Debug, Clone)]
pub struct Annot {
    pub func: FuncId,
    pub hints: u8,
    /// Positional parameters in order: (type, nilable). The entry check
    /// (emitted by the lowering) has run before the body.
    pub params: Vec<(DeclTy, bool)>,
}

impl Program {
    /// Annotations of function `fi`, if any.
    pub fn annot(&self, fi: usize) -> Option<&Annot> {
        self.annots.iter().find(|a| a.func.0 as usize == fi)
    }
    /// Annotations of `f` (a function of this program, by address).
    pub fn annot_of(&self, f: &Function) -> Option<&Annot> {
        if self.annots.is_empty() {
            return None;
        }
        let fi = self.funcs.iter().position(|g| std::ptr::eq(g, f))?;
        self.annot(fi)
    }
}

/// A `Program` shared read-only by many threads whose function bodies may be
/// replaced in place by their owner (the interpreter's run-once body release,
/// cg18). Interior mutability goes through the `UnsafeCell`, never through a
/// cast of a shared reference.
pub struct ProgCell(std::cell::UnsafeCell<Program>);

// SAFETY: shared access is read-only except `replace_body`, whose contract
// makes the caller serialise it with every reader of that body.
unsafe impl Sync for ProgCell {}
unsafe impl Send for ProgCell {}

impl ProgCell {
    pub fn new(p: Program) -> Self {
        ProgCell(std::cell::UnsafeCell::new(p))
    }
    pub fn get_mut(&mut self) -> &mut Program {
        self.0.get_mut()
    }
    /// Replaces the blocks (and register count) of function `fi`, returning
    /// the old blocks.
    ///
    /// # Safety
    /// No reference into `funcs[fi].blocks` may be live or created during
    /// the call (readers of that body hold the same lock as the caller), and
    /// no `&mut Program` may exist.
    pub unsafe fn replace_body(&self, fi: usize, blocks: Vec<Block>, nregs: u32) -> Vec<Block> {
        let p = self.0.get();
        // the Vec header stays untouched: only the element is written
        let fp = ((*p).funcs.as_ptr() as *mut Function).add(fi);
        let r = std::ptr::replace(std::ptr::addr_of_mut!((*fp).blocks), blocks);
        let nr = std::ptr::addr_of_mut!((*fp).nregs);
        if *nr < nregs {
            *nr = nregs;
        }
        r
    }
    /// Replaces the symbol names, returning the old ones.
    ///
    /// # Safety
    /// No reference into `symbols` may be live or created during the call,
    /// and no `&mut Program` may exist.
    pub unsafe fn replace_symbols(&self, symbols: Vec<String>) -> Vec<String> {
        let p = self.0.get();
        std::ptr::replace(std::ptr::addr_of_mut!((*p).symbols), symbols)
    }
}

impl std::ops::Deref for ProgCell {
    type Target = Program;
    fn deref(&self) -> &Program {
        unsafe { &*self.0.get() }
    }
}

impl Program {
    pub fn encoded_sym(&mut self, bytes: &[u8], enc: &str) -> SymId {
        if let Some((id, _, _)) = self.encoded_symbols.iter().find(|(_, b, e)| b == bytes && e == enc) {
            return *id;
        }
        let display = String::from_utf8_lossy(bytes);
        let mut id = self.sym(&display);
        // Invalid UTF-8 byte sequences may have the same display name.
        if self.encoded_symbol(id.0 as usize).is_some() {
            id = SymId(self.symbols.len() as u32);
            self.symbols.push(display.into_owned());
        }
        self.encoded_symbols.push((id, bytes.to_vec(), enc.to_string()));
        id
    }
    pub fn encoded_symbol(&self, i: usize) -> Option<(&[u8], &str)> {
        self.encoded_symbols.iter().find(|(id, _, _)| id.0 as usize == i).map(|(_, b, e)| (b.as_slice(), e.as_str()))
    }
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

/// Id-independent rendering of function `fi` and every function it refers
/// to (blocks, nested defs, class bodies): symbols and strings by content,
/// functions by first-use order. Two lowerings of the same source give the
/// same text whatever ids their programs used (`JDRUBY_LAZY_CHECK`).
pub fn canon(p: &Program, fi: FuncId) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let mut order: Vec<FuncId> = vec![fi];
    let mut k = 0;
    while k < order.len() {
        let f = &p.funcs[order[k].0 as usize];
        let mut syms: Vec<SymId> = vec![];
        let mut strs: Vec<StrId> = vec![];
        let mut pr = (*f.params).clone();
        for kw in pr.kw.iter_mut() {
            let n = syms.iter().position(|x| *x == kw.0).unwrap_or_else(|| {
                syms.push(kw.0);
                syms.len() - 1
            });
            kw.0 = SymId(n as u32);
        }
        let _ = writeln!(out, "fn#{k} {} {:?} line {} nregs {} env {:?} full {} cr {} params {:?}", f.name, f.kind, f.line, f.nregs, f.env_slots, f.full_env, f.catches_return, pr);
        for (bi, b) in f.blocks.iter().enumerate() {
            let _ = writeln!(out, " bb{bi} h={:?} t={:?}", b.handler, b.term);
            for i in &b.insts {
                let mut i = i.clone();
                i.map_ids(
                    &mut |c| {
                        let n = order.iter().position(|x| *x == c).unwrap_or_else(|| {
                            order.push(c);
                            order.len() - 1
                        });
                        FuncId(n as u32)
                    },
                    &mut |s| {
                        let n = syms.iter().position(|x| *x == s).unwrap_or_else(|| {
                            syms.push(s);
                            syms.len() - 1
                        });
                        SymId(n as u32)
                    },
                    &mut |t| {
                        let n = strs.iter().position(|x| *x == t).unwrap_or_else(|| {
                            strs.push(t);
                            strs.len() - 1
                        });
                        StrId(n as u32)
                    },
                );
                let _ = writeln!(out, "  {i:?}");
            }
        }
        let sn: Vec<&str> = syms.iter().map(|s| p.symbols[s.0 as usize].as_str()).collect();
        let st: Vec<&[u8]> = strs.iter().map(|s| p.strings[s.0 as usize].as_slice()).collect();
        let an = p.annot(order[k].0 as usize).map(|a| (a.hints, a.params.clone()));
        let _ = writeln!(out, " syms {sn:?} strs {st:?} annot {an:?}");
        k += 1;
    }
    out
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
    /// cg30: shared (interned at interp load once names are dropped): 8 B per Function instead of 72
    pub params: std::sync::Arc<Params>,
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

impl Function {
    // Class and module bodies are named <class:X> and <module:X>.
    // The singleton body shares their calling convention, but a
    // return inside it targets the surrounding method or lambda.
    pub const SINGLETON_CLASS_NAME: &'static str = "singleton class";

    pub fn is_singleton_class_body(&self) -> bool {
        self.kind == FuncKind::ClassBody && self.name == Self::SINGLETON_CLASS_NAME
    }
}

/// Parameter registers are assigned consecutively in this order: `req`,
/// `opt`, `rest`, `post`, `kw`, `kwrest`, `block`.
#[derive(Default, Debug, Clone, PartialEq, Eq, Hash)]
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
    /// A literal block passed to `lambda` has strict arity only if the
    /// runtime resolves the call to Kernel#lambda.
    pub dynamic_lambda: bool,
    /// Method contains yield or super, possibly inside a nested closure.
    pub uses_block: bool,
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
        self.slot_count() == self.req && !self.no_kwargs && !self.forward_all && !self.autosplat && !self.dynamic_lambda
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
    /// al3 (`Send` only, with `splat`): `args` = [`lead` positional regs,
    /// the splat operand (any value, converted like `Splat` by the runtime),
    /// keywords as for `kwargs`]; 0 = `args[0]` is the argument Array.
    pub lead: u8,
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
    /// A mutable literal explicitly opts out of Ruby 3.4+ chilled strings.
    Str { dst: Reg, s: StrId, binary: bool, frozen: bool, mutable: bool },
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
    /// (`opts & RE_STATIC`: constant source, built once and shared: assume.rs `jd_rt_regexp_lit`)
    /// `site`: byte offset of the literal in its file (cg25: per-site identity of
    /// constant literals, `jd_rt_regexp_lit`).
    Regexp { dst: Reg, src: Reg, opts: u32, site: u32 },
    /// Enter an interpolated /o before evaluating any part. A cached Regexp
    /// skips the interpolation. nil owns the site, false is a recursive call.
    RegexpOnceEnter { dst: Reg, site: u32 },
    /// Only the owner publishes the Regexp or releases the site on unwind
    /// (src = None). Cannot raise, even with a pending exception.
    RegexpOnceFinish { state: Reg, site: u32, src: Option<Reg> },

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
    /// `dst = (T === src)` as true/false for a builtin `#:` signature type,
    /// no dispatch (class/tag test; subclasses count). Entry check of typed
    /// parameters (docs/annotations.md).
    IsType { dst: Reg, src: Reg, ty: DeclTy },
    /// Source line marker for backtraces and `__LINE__`-sensitive tooling.
    Line(u32),
    /// Update the source location within a statement, without a new
    /// TracePoint line event (a continued method call).
    Position(u32),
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
    /// Non-local exit from a block, eval or singleton class body.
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
            SpecialGet { dst, .. } | DefMethod { dst, .. } | RegexpOnceEnter { dst, .. } => *dst = m(*dst),
            // cg26: the scoped base is read too (`module A::B`; yj5 25054)
            DefModule { dst, base, .. } => {
                *dst = m(*dst);
                cb(base, m);
            }
            Move { dst, src } | Splat { dst, src } | StrToSym { dst, src } | Not { dst, src } | IsNil { dst, src } | IsType { dst, src, .. } => {
                *dst = m(*dst);
                *src = m(*src)
            }
            Regexp { dst, src, .. } => {
                *dst = m(*dst);
                *src = m(*src)
            }
            RegexpOnceFinish { state, src, .. } => {
                *state = m(*state);
                if let Some(r) = src {
                    *r = m(*r);
                }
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
            Alias { .. } | GvarAlias { .. } | Line(_) | Position(_) | Poll | FrameSet { .. } => {}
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

    /// Rewrites every function, symbol and string id the instruction holds.
    pub fn map_ids(&mut self, f: &mut dyn FnMut(FuncId) -> FuncId, s: &mut dyn FnMut(SymId) -> SymId, t: &mut dyn FnMut(StrId) -> StrId) {
        use Inst::*;
        fn bk(b: &mut Option<BlockArg>, f: &mut dyn FnMut(FuncId) -> FuncId) {
            if let Some(BlockArg::Literal(c)) = b {
                *c = f(*c)
            }
        }
        match self {
            BigInt(_, x) | Str { s: x, .. } => *x = t(*x),
            Sym(_, x)
            | IvarGet { name: x, .. }
            | IvarSet { name: x, .. }
            | GvarGet { name: x, .. }
            | GvarSet { name: x, .. }
            | CvarGet { name: x, .. }
            | CvarSet { name: x, .. }
            | ConstGet { name: x, .. }
            | ConstSet { name: x, .. }
            | IvarGetOf { name: x, .. }
            | IvarSetOf { name: x, .. } => *x = s(*x),
            Send { name, blk, .. } => {
                *name = s(*name);
                bk(blk, f)
            }
            Super { blk, .. } => bk(blk, f),
            MakeProc { func, .. } | FramePush { func, .. } | NewCheck { init: func, .. } | SingletonClass { body: func, .. } => *func = f(*func),
            DefMethod { name, func, .. } | DefSingletonMethod { name, func, .. } | DefClass { name, body: func, .. } | DefModule { name, body: func, .. } => {
                *name = s(*name);
                *func = f(*func)
            }
            Alias { new, old } | GvarAlias { new, old } => {
                *new = s(*new);
                *old = s(*old)
            }
            Defined { what, .. } => match what {
                DefinedKind::Ivar(x) | DefinedKind::Gvar(x) | DefinedKind::Cvar(x) | DefinedKind::Const(_, x) | DefinedKind::Method(_, x) => *x = s(*x),
                DefinedKind::Yield | DefinedKind::Super => {}
            },
            InlineCheck { name, callee, .. } => {
                *name = s(*name);
                match callee {
                    Callee::Func(c) => *c = f(*c),
                    Callee::AttrReader(x) | Callee::AttrWriter(x) => *x = s(*x),
                }
            }
            _ => {}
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
                | Inst::RegexpOnceFinish { .. }
                | Inst::Line(_)
                | Inst::Position(_)
                | Inst::GvarAlias { .. }
                | Inst::IsNil { .. }
                | Inst::IsType { .. }
                | Inst::InlineCheck { .. }
                | Inst::NewCheck { .. }
                | Inst::NewObj { .. }
                | Inst::FramePush { .. }
                | Inst::FrameSet { .. }
        )
    }
}
