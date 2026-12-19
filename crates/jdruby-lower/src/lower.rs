//! Prism AST -> JDRuby IR.

use crate::node_name::node_name;
use crate::scope::{self, Captures, Key};
use jdruby_ir::*;
use jdruby_syntax::prism::{self, Node};
use jdruby_syntax::Diagnostic;
use std::collections::HashMap;

#[path = "coverage.rs"]
mod coverage;
pub(crate) use coverage::truth;

/// Local name of the `k`-th (1-based) parameter called `nm` in one parameter list: the
/// first keeps the name, repeats (only legal for `_`-names) get a hidden name.
fn dup_param_name(nm: &[u8], k: u32) -> Vec<u8> {
    if k <= 1 {
        return nm.to_vec();
    }
    let mut v = nm.to_vec();
    v.extend_from_slice(format!("\0dup{}", k).as_bytes());
    v
}

/// yj6: lazy `&blk` env slots (bind_slots); JDRUBY_LAZY_BLK_ENV=0 turns them off.
fn lazy_blk_env_on() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("JDRUBY_LAZY_BLK_ENV").map_or(true, |v| v != "0"))
}

/// Onigmo option bits of a regexp literal node, plus the literal's encoding in bits 24..27
/// (1 = /u or UTF-8 content, 2 = /e EUC-JP, 3 = /s Windows-31J, 4 = binary source); the
/// runtime's Regexp.new strips these and records the encoding (core/regexp.rs LIT_ENC_SHIFT).
macro_rules! re_opts_of {
    ($self:ident, $s:ident) => {{
        let kind: u32 = if $s.is_euc_jp() {
            2
        } else if $s.is_windows_31j() {
            3
        } else if $s.is_utf_8() || $s.is_forced_utf8_encoding() {
            1
        } else if $self.src_binary() && !$s.is_ascii_8bit() {
            4
        } else {
            0
        };
        re_opts($s.is_ignore_case(), $s.is_extended(), $s.is_multi_line(), $s.is_forced_binary_encoding() || $s.is_ascii_8bit()) | (kind << 24)
    }};
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Var {
    Reg(Reg),
    Env(u32),
    /// yj6: a method's never-assigned `&blk` parameter that closures capture
    /// (or Proc#binding may see): the method reads the register; the env slot
    /// (same name) is filled lazily by the runtime (FUNC_BLK_LAZY_ENV);
    /// closures read it through `read_local_x`.
    LazyBlk(Reg, u32),
}

struct Loop {
    next: BlockId,
    brk: BlockId,
    redo: BlockId,
    res: Reg,
    ens: usize,
}

enum Ens<'pr> {
    Ruby { body: Option<Node<'pr>>, handler: Option<BlockId> },
    /// Local jumps bypass the rescue or ensure handler that restores $!.
    Errinfo(Reg),
    /// Release an unfinished /o on an inlined control-flow exit.
    RegexpOnce { state: Reg, site: u32, handler: Option<BlockId> },
}

struct Fs<'pr> {
    id: FuncId,
    f: Function,
    cur: usize,
    handler: Option<BlockId>,
    vars: HashMap<Vec<u8>, Var>,
    key: Key,
    transparent: bool,
    loops: Vec<Loop>,
    ens: Vec<Ens<'pr>>,
    /// Entry of the rescued body and ensure depth before entering its rescue.
    retry: Vec<(BlockId, usize)>,
    has_break: bool,
    redo: Option<BlockId>,
    /// Current location for backtraces and last statement that generated
    /// a TracePoint event. A continued call changes only the location.
    line: u32,
    trace_line: Option<u32>,
    /// Parameters of a `def` (for implicit-argument `super`).
    def_params: Option<Option<prism::ParametersNode<'pr>>>,
    /// Lexical slot order and access information for Program::outer_names.
    outer: Vec<(u64, (String, bool, u8))>,
}

#[derive(Clone, Copy)]
enum OpK {
    Bin(SymId),
    Or,
    And,
}

struct Args {
    regs: Vec<Reg>,
    flags: CallFlags,
    blk: Option<BlockArg>,
    catch_break: bool,
    /// Register of the last argument (value of an attribute assignment).
    last: Option<Reg>,
}

pub(crate) struct Lower<'pr> {
    pub prog: Program,
    coverage: Option<Box<coverage::Builder>>,
    pub file: String,
    caps: Captures,
    fs: Vec<Fs<'pr>>,
    pub errs: Vec<Diagnostic>,
    /// Locals of the binding an `eval` runs in (innermost scope last).
    outer: Vec<Vec<String>>,
    pub isolated_scopes: usize,
    pub eval_yield: crate::EvalYield,
    /// Scope counted from the innermost binding, slot, read or write.
    /// None inside the list is the implicit yield target.
    pub eval_accesses: Option<Vec<Option<(usize, usize, bool)>>>,
    discarded: bool,
    /// The expression being lowered next has its value discarded.
    void_ctx: bool,
    /// Active pattern matches (innermost last).
    pm: Vec<Pm>,
    /// Compile-time warnings printed when the top level starts.
    /// (text, verbose only: printed when $VERBOSE is true; cg26)
    pub warnings: Vec<(String, bool)>,
    /// Source encoding from the magic comment (None = UTF-8).
    pub src_enc: Option<String>,
    /// `#:` signatures (RBS inline, docs/annotations.md) by the line of the
    /// `def` they precede.
    pub sigs: HashMap<u32, String>,
    /// `--enable-frozen-string-literal` and no `frozen_string_literal: false` comment: plain literals are frozen.
    pub fsl_force: bool,
    /// `# frozen_string_literal: false` disables chilling even in default mode.
    pub fsl_mutable: bool,
    /// Lazy relowering (cg22): lower only these methods' bodies (sorted
    /// function ids, with their ancestors), skip the other `def` bodies
    /// keeping indices (`Program::def_spans` of the first lowering).
    pub partial: Option<(Vec<u32>, HashMap<u32, (u32, u32)>)>,
    /// Hint bits of the annotation calls around the `def` lowered next
    /// (`never_inline def ...`).
    pending_hints: u8,
    /// cg24 lazy defs: `def` bodies become stubs (`Program::lazy`).
    pub lazy: bool,
    /// Record `Program::def_starts` (the `JDRUBY_LAZY_CHECK` oracle).
    pub record_defs: bool,
    /// The source being lowered (heredoc checks of lazy defs).
    pub src: &'pr [u8],
    /// Added to node offsets that name things (`END` flags): a lazy def's
    /// slice gets the offsets of the whole file.
    pub off_base: i64,
    /// yj8: the call whose arguments are lowered next is an attribute write
    /// (its value is the last argument: no direct `*rest` append).
    attr_args: bool,
    /// al1: the next `args()` may pass literal keywords flat (call(): plain sends only)
    kwflat_next: bool,
    /// al2: `yield(*x)`: no raw splat operand (yield_frame does not convert non-Arrays)
    kwflat_nosplat: bool,
    /// al3: the next `args()` belongs to a plain `Send` (call()): it may use
    /// the lead + splat operand form (CallFlags::lead)
    lead_next: bool,
}

struct Pm {
    top: Reg,
    single: bool,
    msg: Reg,
    key: Reg,
    matchee: Reg,
    cache: Reg,
}

/// An assignment target whose receiver/arguments are already evaluated.
enum Tgt<'pr> {
    Simple(Node<'pr>),
    Const { base: ConstBase, name: SymId },
    Call { recv: Reg, name: SymId, fcall: bool, safe: bool },
    Index { recv: Reg, regs: Vec<Reg>, flags: CallFlags, blk: Option<BlockArg> },
    Multi(Vec<Tgt<'pr>>, Option<Box<Tgt<'pr>>>, Vec<Tgt<'pr>>),
    Splat(Option<Box<Tgt<'pr>>>),
}

/// Bitwise copy of a Prism node handle (it is two raw pointers, no Drop).
fn dup<'pr>(n: &Node<'pr>) -> Node<'pr> {
    unsafe { std::ptr::read(n) }
}

/// al1: key names of a keyword list that can be passed flat: 1..=16 `k: v`
/// pairs with static ASCII identifier Symbol keys, no duplicates.
fn kwflat_keys(h: &prism::KeywordHashNode<'_>) -> Option<Vec<Vec<u8>>> {
    let mut keys: Vec<Vec<u8>> = Vec::new();
    for e in h.elements().iter() {
        let a = e.as_assoc_node()?;
        let k = a.key();
        let s = k.as_symbol_node()?;
        let b = s.unescaped();
        if b.is_empty() || !b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'?' | b'!')) || keys.iter().any(|x| x.as_slice() == b) {
            return None;
        }
        keys.push(b.to_vec());
    }
    (!keys.is_empty() && keys.len() <= 16).then_some(keys)
}
/// al3: `**local` alone (the keyword part args() passes as is, al1's lone form).
fn lone_kw_local(n: &Node<'_>) -> bool {
    n.as_keyword_hash_node().is_some_and(|h| {
        h.elements().len() == 1 && h.elements().iter().next().and_then(|e| e.as_assoc_splat_node()).and_then(|a| a.value()).is_some_and(|v| v.as_local_variable_read_node().is_some())
    })
}
fn lossy(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

const FIX_MIN: i128 = -(1i128 << 62);
const FIX_MAX: i128 = (1i128 << 62) - 1;

fn big_decimal(neg: bool, digits: &[u32]) -> String {
    let mut d: Vec<u32> = digits.to_vec();
    let mut out = vec![];
    while d.iter().any(|&x| x != 0) {
        let mut rem: u64 = 0;
        for x in d.iter_mut().rev() {
            let cur = (rem << 32) | *x as u64;
            *x = (cur / 10) as u32;
            rem = cur % 10;
        }
        out.push(b'0' + rem as u8);
    }
    if out.is_empty() {
        out.push(b'0');
    }
    if neg {
        out.push(b'-');
    }
    out.reverse();
    String::from_utf8(out).unwrap()
}

impl<'pr> Lower<'pr> {
    pub fn new(file: &str, caps: Captures, outer: Vec<Vec<String>>) -> Self {
        Lower { prog: Program { file: file.to_string(), ..Default::default() }, coverage: None, file: file.to_string(), caps, fs: vec![], errs: vec![], outer, isolated_scopes: 0, eval_yield: crate::EvalYield::default(), eval_accesses: None, discarded: false, void_ctx: false, pm: vec![], warnings: vec![], src_enc: None, sigs: HashMap::new(), pending_hints: 0, fsl_force: false, fsl_mutable: false, partial: None, lazy: false, record_defs: false, src: &[], off_base: 0, attr_args: false, kwflat_next: false, kwflat_nosplat: false, lead_next: false }
    }

    /// Sets the annotation hints of the next `def` (a lazily lowered def slice).
    pub fn set_pending_hints(&mut self, h: u8) {
        self.pending_hints = h;
    }

    /// A `def` that can be lowered later from its own source slice: it has
    /// an `end` (endless defs may end in a heredoc opener), and no heredoc
    /// opener shares a line with its first or its last line outside the
    /// slice's own lines (a heredoc body after `end`, or one opened before
    /// the `def` on its first line, would not be part of the slice).
    fn lazy_ok(&self, d: &prism::DefNode<'pr>) -> bool {
        let src = self.src;
        let s = d.location().start() as usize;
        let t = d.end_keyword_loc().map_or(d.location().end() as usize, |e| e.end() as usize);
        if t > src.len() || s >= t || t - s < crate::lazy_min() {
            return false;
        }
        let line_of = |at: usize| {
            let a = src[..at].iter().rposition(|&c| c == b'\n').map_or(0, |p| p + 1);
            let b = src[at..].iter().position(|&c| c == b'\n').map_or(src.len(), |p| at + p);
            &src[a..b]
        };
        let heredoc = |l: &[u8]| l.windows(3).any(|w| w[0] == b'<' && w[1] == b'<' && (matches!(w[2], b'~' | b'-' | b'"' | b'\'' | b'`') || w[2].is_ascii_alphabetic() || w[2] == b'_'));
        !heredoc(line_of(s)) && !heredoc(line_of(t - 1))
    }

    // ------------------------------------------------------------------
    // builder plumbing

    fn t(&mut self) -> &mut Fs<'pr> {
        self.fs.last_mut().unwrap()
    }
    fn reg(&mut self) -> Reg {
        let f = &mut self.t().f;
        f.nregs += 1;
        f.nregs - 1
    }
    fn nb(&mut self) -> BlockId {
        let h = self.t().handler;
        self.nb_h(h)
    }
    fn nb_h(&mut self, h: Option<BlockId>) -> BlockId {
        let f = &mut self.t().f;
        f.blocks.push(Block { insts: vec![], term: Term::Unset, handler: h });
        BlockId(f.blocks.len() as u32 - 1)
    }
    fn goto(&mut self, b: BlockId) {
        self.t().cur = b.0 as usize;
    }
    fn terminated(&mut self) -> bool {
        let t = self.t();
        !matches!(t.f.blocks[t.cur].term, Term::Unset)
    }
    fn emit(&mut self, i: Inst) {
        if self.terminated() {
            let b = self.nb();
            self.goto(b);
        }
        let t = self.t();
        t.f.blocks[t.cur].insts.push(i);
    }
    fn term(&mut self, tm: Term) {
        if self.terminated() {
            return;
        }
        let t = self.t();
        t.f.blocks[t.cur].term = tm;
    }
    fn jump(&mut self, b: BlockId) {
        self.term(Term::Jump(b));
    }
    fn branch(&mut self, cond: Reg, then: BlockId, els: BlockId) {
        self.term(Term::Branch { cond, then, els });
    }
    /// An unwind cleanup must save the pending exception or non-local exit
    /// as its first instruction. Propagate it again if the cleanup completes.
    fn cleanup_handler(&mut self, handler: BlockId, cleanup: impl FnOnce(&mut Self)) {
        self.goto(handler);
        let saved = self.reg();
        self.emit(Inst::PendingSave(saved));
        cleanup(self);
        self.emit(Inst::PendingRestore { saved });
        self.term(Term::Propagate);
    }
    /// Route every non-local exit from an exceptional rescue or ensure body
    /// through a handler that restores the error visible before the begin.
    /// Calls (including calls to other Ruby methods) can unwind the body too.
    fn errinfo_region(&mut self, entry: BlockId, prev: Reg, body: impl FnOnce(&mut Self)) {
        let outer = self.t().handler;
        let leave = self.nb_h(outer);
        self.t().handler = Some(leave);
        self.t().f.blocks[entry.0 as usize].handler = Some(leave);
        self.t().ens.push(Ens::Errinfo(prev));
        body(self);
        self.t().ens.pop();
        self.t().handler = outer;
        self.cleanup_handler(leave, |s| s.emit(Inst::ErrinfoSet { src: prev }));
    }
    /// Protect both interpolation and Regexp construction. The entry can
    /// itself raise while waiting, so only install the handler on a miss.
    fn regexp_once(&mut self, once: bool, site: u32, build: impl FnOnce(&mut Self) -> Reg) -> Reg {
        if !once {
            return build(self);
        }
        let state = self.reg();
        self.emit(Inst::RegexpOnceEnter { dst: state, site });
        let outer = self.t().handler;
        let abort = self.nb();
        let make = self.nb_h(Some(abort));
        let done = self.nb();
        self.branch(state, done, make);
        self.goto(make);
        self.t().handler = Some(abort);
        self.t().ens.push(Ens::RegexpOnce { state, site, handler: outer });
        // CRuby compiles /o in its own iseq. A retry can target a
        // rescue inside the interpolation but cannot cross its boundary.
        let retry = std::mem::take(&mut self.t().retry);
        let re = build(self);
        self.t().retry = retry;
        self.t().ens.pop();
        self.t().handler = outer;
        self.emit(Inst::RegexpOnceFinish { state, site, src: Some(re) });
        self.mv(state, re);
        self.jump(done);
        self.cleanup_handler(abort, |s| s.emit(Inst::RegexpOnceFinish { state, site, src: None }));
        self.goto(done);
        state
    }
    /// Frozen ranges with constant bounds need no Ruby interpolation.
    fn range_literal(&mut self, once: bool, site: u32, build: impl FnOnce(&mut Self) -> Reg) -> Reg {
        if !once {
            return build(self);
        }
        let g = self.sym(format!("$%RANGE:{}:{}", self.file, site).as_bytes());
        let r = self.reg();
        self.emit(Inst::GvarGet { dst: r, name: g });
        let (mk, done) = (self.nb(), self.nb());
        self.branch(r, done, mk);
        self.goto(mk);
        let v = build(self);
        self.emit(Inst::GvarSet { name: g, src: v });
        self.emit(Inst::Move { dst: r, src: v });
        self.jump(done);
        self.goto(done);
        r
    }
    /// Continue in a fresh block whose exception handler is `h`.
    fn enter_region(&mut self, h: Option<BlockId>) {
        self.t().handler = h;
        let b = self.nb();
        self.jump(b);
        self.goto(b);
    }
    fn sym(&mut self, s: &[u8]) -> SymId {
        if !s.is_ascii() {
            if self.src_binary() {
                return self.prog.encoded_sym(s, "ASCII-8BIT");
            }
            if let Some(enc) = self.src_enc_other() {
                return self.prog.encoded_sym(s, &enc);
            }
        }
        self.prog.sym(&lossy(s))
    }
    fn nil(&mut self) -> Reg {
        let r = self.reg();
        self.emit(Inst::Nil(r));
        r
    }
    fn int(&mut self, v: i64) -> Reg {
        let r = self.reg();
        self.emit(Inst::Int(r, v));
        r
    }
    fn self_reg(&mut self) -> Reg {
        let r = self.reg();
        self.emit(Inst::SelfVal(r));
        r
    }
    fn symv(&mut self, s: &[u8]) -> Reg {
        let id = self.sym(s);
        let r = self.reg();
        self.emit(Inst::Sym(r, id));
        r
    }
    fn mv(&mut self, dst: Reg, src: Reg) {
        self.emit(Inst::Move { dst, src });
    }
    fn send(&mut self, recv: Reg, name: &[u8], args: Vec<Reg>) -> Reg {
        let name = self.sym(name);
        let dst = self.reg();
        self.emit(Inst::Send { dst, recv, name, args, blk: None, flags: CallFlags::default() });
        dst
    }
    fn fsend(&mut self, name: &[u8], args: Vec<Reg>) -> Reg {
        let recv = self.self_reg();
        self.send_internal(recv, name, args)
    }
    fn send_internal(&mut self, recv: Reg, name: &[u8], args: Vec<Reg>) -> Reg {
        let name = self.sym(name);
        let dst = self.reg();
        self.emit(Inst::Send { dst, recv, name, args, blk: None, flags: CallFlags { fcall: true, ..Default::default() } });
        dst
    }
    fn const_top(&mut self, name: &[u8]) -> Reg {
        let name = self.sym(name);
        let dst = self.reg();
        self.emit(Inst::ConstGet { dst, base: ConstBase::Top, name });
        dst
    }
    /// `# encoding: binary` / `ascii-8bit`: literals are ASCII-8BIT.
    fn src_binary(&self) -> bool {
        self.src_enc.as_deref().is_some_and(|e| e.eq_ignore_ascii_case("binary") || e.eq_ignore_ascii_case("ascii-8bit"))
    }
    /// Magic-comment encoding that is neither UTF-8 nor binary (literals need re-tagging).
    fn src_enc_other(&self) -> Option<String> {
        let e = self.src_enc.as_deref()?;
        let l = e.to_ascii_lowercase();
        if matches!(l.as_str(), "utf-8" | "utf8" | "binary" | "ascii-8bit") || l.starts_with("utf-8-") {
            return None;
        }
        Some(e.to_string())
    }
    /// "" tagged with the source encoding.
    fn empty_src_str(&mut self) -> Reg {
        let id = self.prog.str(b"");
        let dst = self.reg();
        if let Some(enc) = self.src_enc_other() {
            self.emit(Inst::Str { dst, s: id, binary: false, frozen: false, mutable: true });
            let e = self.strv(enc.as_bytes(), true);
            return self.send(dst, b"force_encoding", vec![e]);
        }
        let binary = self.src_binary();
        self.emit(Inst::Str { dst, s: id, binary, frozen: false, mutable: self.fsl_mutable });
        dst
    }
    fn strv(&mut self, b: &[u8], frozen: bool) -> Reg {
        let s = self.prog.str(b);
        let dst = self.reg();
        self.emit(Inst::Str { dst, s, binary: false, frozen, mutable: !frozen && self.fsl_mutable });
        dst
    }
    fn line_of(&mut self, n: &Node<'pr>) {
        // The frame ABI stores the signed line offset of eval in a u32.
        let l = n.location().start_line() as u32;
        if self.t().trace_line != Some(l) {
            self.t().line = l;
            self.t().trace_line = Some(l);
            self.emit(Inst::Line(l));
        } else if self.t().line != l {
            self.t().line = l;
            self.emit(Inst::Position(l));
        }
    }
    pub fn unsupported(&mut self, n: &Node<'pr>, what: &str) -> Reg {
        let loc = n.location();
        let line = loc.start_line().max(1) as u32;
        let msg = format!("jdruby: unsupported syntax: {} at {}:{}", what, self.file, line);
        self.errs.push(Diagnostic::new(&self.file, line, loc.start_column(), msg));
        self.nil()
    }
    fn unsup(&mut self, n: &Node<'pr>) -> Reg {
        self.unsupported(n, node_name(n))
    }

    // ------------------------------------------------------------------
    // functions and scopes

    pub fn begin_fn(&mut self, name: String, kind: FuncKind, line: u32, key: Key, transparent: bool) -> FuncId {
        let parent = self.fs.last().map(|f| f.id);
        let id = FuncId(self.prog.funcs.len() as u32);
        let mk = |blocks| Function {
            name: name.clone(),
            kind,
            line,
            parent,
            params: Default::default(),
            nregs: 0,
            env_slots: vec![],
            full_env: false,
            catches_return: false,
            blocks,
        };
        self.prog.funcs.push(mk(vec![]));
        let mut f = mk(vec![Block::default()]);
        f.full_env = self.caps.full_env.contains(&key);
        // yj8: binding/eval in a method: code evaluated on its binding may
        // `return` (directly or from a proc made there) to this frame
        f.catches_return = f.full_env && matches!(kind, FuncKind::Method | FuncKind::Top);
        self.fs.push(Fs {
            id,
            f,
            cur: 0,
            handler: None,
            vars: HashMap::new(),
            key,
            transparent,
            loops: vec![],
            ens: vec![],
            retry: vec![],
            has_break: false,
            redo: None,
            line: 0,
            trace_line: None,
            def_params: None,
            outer: vec![],
        });
        id
    }

    /// Finish the current function; returns (id, uses break).
    pub fn end_fn(&mut self) -> (FuncId, bool) {
        let mut fs = self.fs.pop().unwrap();
        if fs.f.kind == FuncKind::Method && self.caps.uses_block.contains(&fs.key) {
            std::sync::Arc::make_mut(&mut fs.f.params).uses_block = true;
        }
        for b in fs.f.blocks.iter_mut() {
            if matches!(b.term, Term::Unset) {
                let r = fs.f.nregs;
                fs.f.nregs += 1;
                b.insts.push(Inst::Nil(r));
                b.term = Term::Return(r);
            }
        }
        let id = fs.id;
        // A later eval may refer to an env slot that no block here
        // mentions. Keep its initial assignment state with the owner.
        // Allocate a table only if a slot differs from the common case.
        let mut counts = Vec::new();
        let mut locals = Vec::new();
        for (name, var) in std::mem::take(&mut fs.vars) {
            match var {
                Var::Env(slot) | Var::LazyBlk(_, slot) => {
                    // Scope analysis uses the original bytes, even for
                    // names that are not valid UTF-8.
                    let slot = slot as usize;
                    let count = self.assignment_count(&fs, &name, &fs.f.env_slots[slot]);
                    if count != 1 {
                        if counts.is_empty() {
                            counts.resize(fs.f.env_slots.len(), 1);
                        }
                        counts[slot] = count;
                    }
                }
                Var::Reg(reg) if !name.is_empty() && !matches!(name[0], b'%' | b'*' | b'&') => locals.push((reg, lossy(&name))),
                _ => {}
            }
        }
        if !counts.is_empty() {
            self.prog.env_writes.push((id.0, counts));
        }
        if !locals.is_empty() {
            locals.sort_unstable_by_key(|(reg, _)| *reg);
            self.prog.register_locals.push((id.0, locals));
        }
        if !fs.outer.is_empty() {
            fs.outer.sort_by_key(|x| x.0);
            self.prog.outer_names.push((id.0, fs.outer.drain(..).map(|x| x.1).collect()));
        }
        self.prog.funcs[id.0 as usize] = fs.f;
        (id, fs.has_break)
    }

    fn declare(&mut self, name: &[u8], reg: Option<Reg>) -> Var {
        if let Some(v) = self.t().vars.get(name) {
            return *v;
        }
        let key = self.t().key;
        let v = if self.caps.is_captured(key, name) || self.t().f.full_env {
            let f = &mut self.t().f;
            f.env_slots.push(lossy(name));
            Var::Env(f.env_slots.len() as u32 - 1)
        } else {
            match reg {
                Some(r) => Var::Reg(r),
                None => {
                    let r = self.reg();
                    // Locals start out nil (entry block, before any prologue branch).
                    self.t().f.blocks[0].insts.insert(0, Inst::Nil(r));
                    Var::Reg(r)
                }
            }
        };
        self.t().vars.insert(name.to_vec(), v);
        v
    }

    fn declare_locals(&mut self, locals: &prism::ConstantList<'pr>) {
        for c in locals.iter() {
            self.declare(c.as_slice(), None);
        }
    }

    /// Resolve `name` at Prism scope depth `depth` to (function hops, var).
    /// yj8: is local `name` (scope `depth`) the `*rest` parameter of its
    /// `def`, never assigned and not reachable by binding/eval? Then it
    /// always holds the Array bind_args made, and `f(x, *rest)` can append
    /// its elements without the Splat copy.
    fn rest_param_array(&self, name: &[u8], depth: u32) -> bool {
        let mut i = self.fs.len() - 1;
        while self.fs[i].transparent && i > 0 {
            i -= 1;
        }
        let mut d = depth;
        while d > 0 {
            if i == 0 {
                return false;
            }
            i -= 1;
            d -= 1;
            while self.fs[i].transparent && i > 0 {
                i -= 1;
            }
        }
        let fs = &self.fs[i];
        if fs.f.kind != FuncKind::Method || fs.f.full_env || self.caps.full_env.contains(&fs.key) || self.caps.all_locals.contains(&fs.key) || self.caps.written.get(&fs.key).is_some_and(|w| w.contains_key(name)) {
            return false;
        }
        let Some(Some(ps)) = &fs.def_params else { return false };
        ps.rest().and_then(|r| r.as_rest_parameter_node()).and_then(|r| r.name()).is_some_and(|n| n.as_slice() == name)
    }
    fn assignment_count(&self, owner: &Fs<'_>, name: &[u8], display: &str) -> u8 {
        let writes = self.caps.written.get(&owner.key).and_then(|vars| vars.get(name)).copied().unwrap_or(0);
        (writes + u8::from(owner.f.params.names.iter().any(|s| s == display))).min(2)
    }

    /// Every closure between a use and its owning scope captures this
    /// local. A later write upgrades an earlier read of the same slot.
    fn note_outer(&mut self, name: &[u8], depth: u32, write: bool) {
        let mut i = self.fs.len() - 1;
        while self.fs[i].transparent && i > 0 {
            i -= 1;
        }
        let s = lossy(name);
        let mut crossed = vec![];
        let mut owner = None;
        for k in 0..depth {
            crossed.push(i);
            if i == 0 {
                break;
            }
            i -= 1;
            while self.fs[i].transparent && i > 0 {
                i -= 1;
            }
            if k + 1 == depth {
                owner = Some(i);
            }
        }
        // listed by the owning scope's local table order (CRuby): (scope, slot)
        let ord = match owner {
            Some(o) => {
                let slot = match self.fs[o].vars.get(name) {
                    Some(Var::Env(x) | Var::LazyBlk(_, x)) => *x as u64,
                    _ => u32::MAX as u64,
                };
                ((u32::MAX as u64 - o as u64) << 32) | slot
            }
            None => u64::MAX,
        };
        let assignments = owner.map_or(1, |o| self.assignment_count(&self.fs[o], name, &s));
        for c in crossed {
            let f = &mut self.fs[c];
            if matches!(f.f.kind, FuncKind::Block | FuncKind::Lambda) && !f.transparent {
                if let Some((_, (_, written, _))) = f.outer.iter_mut().find(|(_, (n, _, _))| *n == s) {
                    *written |= write;
                } else {
                    f.outer.push((ord, (s.clone(), write, assignments)));
                }
            }
        }
    }
    fn resolve(&mut self, n: &Node<'pr>, name: &[u8], depth: u32, write: bool) -> Option<(u32, Var)> {
        if !self.discarded && depth > 0 && name.first().is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_' || *c >= 0x80) {
            self.note_outer(name, depth, write);
        }
        let mut i = self.fs.len() - 1;
        let mut hops = 0u32;
        while self.fs[i].transparent && i > 0 {
            i -= 1;
            hops += 1;
        }
        let mut d = depth;
        while d > 0 {
            if i == 0 {
                // Beyond the outermost function: the binding of an eval.
                let k = self.outer.len().checked_sub(d as usize)?;
                let slot = self.outer[k].iter().position(|x| x.as_bytes() == name)?;
                if let Some(slots) = &mut self.eval_accesses {
                    slots.push(Some((d as usize - 1, slot, write)));
                }
                if k < self.isolated_scopes {
                    let loc = n.location();
                    let msg = format!("can not access variable '{}' from isolated Proc", lossy(name));
                    let line = self.t().line;
                    self.errs.push(Diagnostic::new(&self.file, line, loc.start_column(), msg));
                }
                return Some((hops + d, Var::Env(slot as u32)));
            }
            i -= 1;
            hops += 1;
            d -= 1;
            while self.fs[i].transparent && i > 0 {
                i -= 1;
                hops += 1;
            }
        }
        if let Some(v) = self.fs[i].vars.get(name) {
            return Some((hops, *v));
        }
        if hops == 0 {
            return Some((0, self.declare(name, None)));
        }
        None
    }

    fn read_local(&mut self, n: &Node<'pr>, name: &[u8], depth: u32) -> Reg {
        self.read_local_x(n, name, depth, true)
    }

    /// `esc`: the value may be kept (false: only passed on as `&x`).
    fn read_local_x(&mut self, n: &Node<'pr>, name: &[u8], depth: u32, esc: bool) -> Reg {
        match self.resolve(n, name, depth, false) {
            Some((0, Var::Reg(r) | Var::LazyBlk(r, _))) => {
                let d = self.reg();
                self.mv(d, r);
                d
            }
            // yj6: an enclosing method's lazy `&blk` from a closure: the env slot
            // once a heap Proc of the activation exists (call.rs blk_env_fill),
            // else (this closure runs as a frame block) the home block itself
            Some((h, Var::LazyBlk(_, slot))) => {
                let d = self.reg();
                self.emit(Inst::EnvGet { dst: d, depth: h, slot });
                let c = self.reg();
                self.emit(Inst::IsNil { dst: c, src: d });
                let then = self.nb();
                let done = self.nb();
                self.term(Term::Branch { cond: c, then, els: done });
                self.goto(then);
                let e = self.reg();
                self.emit(if esc { Inst::True(e) } else { Inst::False(e) });
                // receiver nil (fcall: the private Kernel helper), never self: a
                // BasicObject / method_missing proxy / instance_exec self has no
                // Kernel (yj8, chat 25356); the helper reads only the caller frame
                let recv = self.reg();
                self.emit(Inst::Nil(recv));
                let name = self.sym(b"__jd_outer_blk");
                let v = self.reg();
                self.emit(Inst::Send { dst: v, recv, name, args: vec![e], blk: None, flags: CallFlags { fcall: true, ..Default::default() } });
                self.mv(d, v);
                self.jump(done);
                self.goto(done);
                d
            }
            Some((h, Var::Env(slot))) => {
                let d = self.reg();
                self.emit(Inst::EnvGet { dst: d, depth: h, slot });
                d
            }
            _ => self.unsupported(n, &format!("local variable `{}` (scope resolution)", lossy(name))),
        }
    }

    fn write_local(&mut self, n: &Node<'pr>, name: &[u8], depth: u32, v: Reg) {
        match self.resolve(n, name, depth, true) {
            Some((0, Var::Reg(r))) => self.mv(r, v),
            // (never assigned by construction: scope.rs `written`)
            Some((_, Var::LazyBlk(..))) => {
                self.unsupported(n, &format!("assignment to lazy block parameter `{}`", lossy(name)));
            }
            Some((h, Var::Env(slot))) => self.emit(Inst::EnvSet { depth: h, slot, src: v }),
            _ => {
                self.unsupported(n, &format!("local variable `{}` (scope resolution)", lossy(name)));
            }
        }
    }

    fn hidden(&mut self, n: &Node<'pr>, name: &[u8]) -> Reg {
        // Anonymous params live in the nearest method scope.
        let mut depth = 0;
        let mut home = FuncKind::Block;
        for f in self.fs.iter().rev() {
            if !matches!(f.f.kind, FuncKind::Block | FuncKind::Lambda) {
                home = f.f.kind;
                break;
            }
            if !f.transparent {
                depth += 1;
            }
        }
        // inside eval: the anonymous parameter is a hidden local of the binding's
        // innermost scope that has it
        if home == FuncKind::Eval && !self.fs[..].iter().any(|f| f.vars.contains_key(name)) {
            let n_out = self.outer.len();
            if let Some(k) = (0..n_out).rev().find(|&k| self.outer[k].iter().any(|x| x.as_bytes() == name)) {
                depth += (n_out - k) as u32;
            }
        }
        self.read_local(n, name, depth)
    }

    /// Bind parameters (registers 0..n), run optional-default prologues and
    /// copy captured parameters into the environment.
    fn params(&mut self, p: Option<prism::ParametersNode<'pr>>, block_fn: bool) {
        enum PK<'pr> {
            Plain,
            Opt(Node<'pr>),
            Multi(Node<'pr>),
        }
        let mut slots: Vec<(Option<Vec<u8>>, PK)> = vec![];
        let mut pr = Params::default();
        let mut implicit_rest = false;
        if let Some(p) = p {
            let reqs = |list: prism::NodeList<'pr>, slots: &mut Vec<(Option<Vec<u8>>, PK<'pr>)>| -> u32 {
                let mut c = 0;
                for n in list.iter() {
                    c += 1;
                    if let Some(r) = n.as_required_parameter_node() {
                        slots.push((Some(r.name().as_slice().to_vec()), PK::Plain));
                    } else {
                        slots.push((None, PK::Multi(n)));
                    }
                }
                c
            };
            pr.req = reqs(p.requireds(), &mut slots);
            for n in p.optionals().iter() {
                if let Some(o) = n.as_optional_parameter_node() {
                    slots.push((Some(o.name().as_slice().to_vec()), PK::Opt(o.value())));
                    pr.opt += 1;
                }
            }
            let mut forward = false;
            if let Some(k) = p.keyword_rest() {
                if k.as_forwarding_parameter_node().is_some() {
                    forward = true;
                }
            }
            if let Some(r) = p.rest() {
                if let Some(r) = r.as_rest_parameter_node() {
                    let nm = r.name().map(|c| c.as_slice().to_vec()).unwrap_or(b"*".to_vec());
                    slots.push((Some(nm), PK::Plain));
                    pr.rest = true;
                } else {
                    implicit_rest = true;
                }
            } else if forward {
                slots.push((Some(b"*".to_vec()), PK::Plain));
                pr.rest = true;
            }
            pr.post = reqs(p.posts(), &mut slots);
            for n in p.keywords().iter() {
                if let Some(k) = n.as_required_keyword_parameter_node() {
                    let nm = k.name().as_slice();
                    let nm = nm.strip_suffix(b":").unwrap_or(nm);
                    let s = self.sym(nm);
                    pr.kw.push((s, true));
                    slots.push((Some(nm.to_vec()), PK::Plain));
                } else if let Some(k) = n.as_optional_keyword_parameter_node() {
                    let nm = k.name().as_slice();
                    let nm = nm.strip_suffix(b":").unwrap_or(nm);
                    let s = self.sym(nm);
                    pr.kw.push((s, false));
                    slots.push((Some(nm.to_vec()), PK::Opt(k.value())));
                }
            }
            if let Some(k) = p.keyword_rest() {
                if let Some(k) = k.as_keyword_rest_parameter_node() {
                    let nm = k.name().map(|c| c.as_slice().to_vec()).unwrap_or(b"**".to_vec());
                    slots.push((Some(nm), PK::Plain));
                    pr.kwrest = true;
                } else if k.as_no_keywords_parameter_node().is_some() {
                    pr.no_kwargs = true;
                } else if forward {
                    slots.push((Some(b"**".to_vec()), PK::Plain));
                    pr.kwrest = true;
                    pr.forward_all = true;
                }
            }
            if let Some(b) = p.block() {
                if let Some(b) = b.as_block_parameter_node() {
                    let nm = b.name().map(|c| c.as_slice().to_vec()).unwrap_or(b"&".to_vec());
                    slots.push((Some(nm), PK::Plain));
                    pr.block = true;
                }
            } else if forward {
                slots.push((Some(b"&".to_vec()), PK::Plain));
                pr.block = true;
            }
        }
        if block_fn {
            let n = pr.req + pr.opt + pr.post;
            pr.autosplat = n >= 2 || (n >= 1 && (pr.rest || implicit_rest)); // Ruby 3.2: |a, k:| no longer autosplats
        }
        self.bind_slots(pr, slots.into_iter().map(|(n, k)| (n, matches!(k, PK::Plain), match k {
            PK::Opt(d) => Some((d, false)),
            PK::Multi(m) => Some((m, true)),
            PK::Plain => None,
        })).collect());
    }

    /// slots: (name, plain, Some((node, is_multi)) for default / destructure).
    /// (yj6: JDRUBY_LAZY_BLK_ENV=0 disables the lazy `&blk` env slot)
    fn bind_slots(&mut self, mut pr: Params, slots: Vec<(Option<Vec<u8>>, bool, Option<(Node<'pr>, bool)>)>) {
        let n = slots.len() as u32;
        pr.names = slots.iter().map(|(nm, _, _)| nm.as_ref().map(|x| lossy(x)).unwrap_or_default()).collect();
        self.t().f.nregs = self.t().f.nregs.max(n);
        self.t().f.params = pr.into();
        let mut vars = vec![];
        // repeated `_`-names (`def m(_, _)`): the first is the local, later ones live in
        // hidden locals that a bare `super` passes on (dup_param_name)
        let mut seen: HashMap<Vec<u8>, u32> = HashMap::new();
        for (i, (name, _, _)) in slots.iter().enumerate() {
            vars.push(name.as_ref().map(|nm| {
                let k = seen.entry(nm.clone()).or_insert(0);
                *k += 1;
                let key = dup_param_name(nm, *k);
                // yj6 (FUNC_BLK_LAZY_ENV): a method's never-assigned `&blk`
                // that is in the env only for Proc#binding stays in its
                // register; the env slot keeps the name and is filled from
                // Frame.blk by the runtime (call.rs blk_env_fill) when a heap
                // Proc of this activation is made
                let sk = self.t().key;
                if i + 1 == n as usize
                    && self.t().f.params.block
                    && matches!(self.t().f.kind, FuncKind::Method)
                    && !self.t().f.full_env
                    && !self.t().vars.contains_key(&key)
                    && self.caps.lazy_blk_ok(sk, &key)
                    && lazy_blk_env_on()
                {
                    let f = &mut self.t().f;
                    f.env_slots.push(lossy(&key));
                    let v = Var::LazyBlk(i as Reg, f.env_slots.len() as u32 - 1);
                    self.t().vars.insert(key.clone(), v);
                    return v;
                }
                self.declare(&key, Some(i as Reg))
            }));
        }
        for (i, (_, _, extra)) in slots.into_iter().enumerate() {
            let r = i as Reg;
            if let Some((d, false)) = &extra {
                let then = self.nb();
                let els = self.nb();
                self.term(Term::BranchUndef { reg: r, then, els });
                self.goto(then);
                // `|a = a|` / `def m(a = a)`: the parameter is already in scope and nil
                // while its own default runs (3.4+)
                self.emit(Inst::Nil(r));
                if let Some(Var::Env(slot)) = vars[i] {
                    self.emit(Inst::EnvSet { depth: 0, slot, src: r });
                }
                let v = self.expr(d);
                self.mv(r, v);
                self.jump(els);
                self.goto(els);
            }
            if let Some(Var::Env(slot)) = vars[i] {
                self.emit(Inst::EnvSet { depth: 0, slot, src: r });
            }
            if let Some((m, true)) = &extra {
                self.assign(m, r);
            }
        }
    }

    // ------------------------------------------------------------------
    // entry points for scope bodies

    pub fn program(&mut self, n: &Node<'pr>, kind: FuncKind, data: Option<usize>) -> FuncId {
        let p = n.as_program_node().unwrap();
        let name = if kind == FuncKind::Eval { "<eval>" } else { "<main>" };
        let id = self.begin_fn(name.into(), kind, 1, scope::key(n, scope::K_PROGRAM), false);
        self.t().f.nregs = 0;
        if kind == FuncKind::Eval {
            // every local of an eval lives in its env, so the binding can
            // adopt that env and later evals on it see the new locals
            self.t().f.full_env = true;
        }
        self.declare_locals(&p.locals());
        if let Some(off) = data {
            // DATA = File.open(__FILE__); DATA.seek(offset)
            let file = self.const_top(b"File");
            let fname = self.file.clone();
            let path = self.strv(fname.as_bytes(), false);
            let fobj = self.send(file, b"open", vec![path]);
            let off = self.int(off as i64);
            self.send(fobj, b"seek", vec![off]);
            let obj = self.const_top(b"Object");
            let name = self.sym(b"DATA");
            self.emit(Inst::ConstSet { base: ConstBase::Scoped(obj), name, src: fobj });
        }
        for (w, verbose) in std::mem::take(&mut self.warnings) {
            if !verbose {
                let s = self.strv(w.as_bytes(), false);
                self.fsend(b"warn", vec![s]);
                continue;
            }
            // `warn(w) if $VERBOSE`
            let g = self.sym(b"$VERBOSE");
            let v = self.reg();
            self.emit(Inst::GvarGet { dst: v, name: g });
            let (yes, done) = (self.nb(), self.nb());
            self.branch(v, yes, done);
            self.goto(yes);
            let s = self.strv(w.as_bytes(), false);
            self.fsend(b"warn", vec![s]);
            self.jump(done);
            self.goto(done);
        }
        // BEGIN { } blocks run first, in source order
        for n in p.statements().body().iter() {
            if let Some(b) = n.as_pre_execution_node() {
                self.void_ctx = true;
                self.stmts(b.statements());
            }
        }
        let v = self.stmts(Some(p.statements()));
        self.term(Term::Return(v));
        self.end_fn();
        self.prog.env_writes.sort_unstable_by_key(|(fi, _)| *fi);
        id
    }

    fn body_fn(&mut self, body: Option<Node<'pr>>) -> Reg {
        match body {
            None => self.nil(),
            Some(b) => self.expr(&b),
        }
    }

    fn block_fn(&mut self, node: &Node<'pr>, lambda: bool) -> (FuncId, bool) {
        let (key, params, body, locals) = if let Some(b) = node.as_block_node() {
            (scope::key(node, scope::K_BLOCK), b.parameters(), b.body(), b.locals())
        } else {
            let l = node.as_lambda_node().unwrap();
            (scope::key(node, scope::K_LAMBDA), l.parameters(), l.body(), l.locals())
        };
        let home = self.fs.iter().rev().find(|f| !matches!(f.f.kind, FuncKind::Block | FuncKind::Lambda)).map(|f| f.f.name.clone()).unwrap_or_default();
        let line = node.location().start_line().max(1) as u32;
        let kind = if lambda { FuncKind::Lambda } else { FuncKind::Block };
        self.begin_fn(format!("block in {}", home), kind, line, key, false);
        match params {
            Some(p) if p.as_block_parameters_node().is_some() => {
                let bp = p.as_block_parameters_node().unwrap();
                self.params(bp.parameters(), !lambda);
            }
            Some(p) if p.as_numbered_parameters_node().is_some() => {
                let max = p.as_numbered_parameters_node().unwrap().maximum() as u32;
                let slots = (1..=max).map(|i| (Some(format!("_{}", i).into_bytes()), true, None)).collect();
                let pr = Params { req: max, autosplat: max > 1 && !lambda, ..Default::default() };
                self.bind_slots(pr, slots);
            }
            Some(p) if p.as_it_parameters_node().is_some() => {
                let pr = Params { req: 1, ..Default::default() };
                self.bind_slots(pr, vec![(Some(b"%it".to_vec()), true, None)]);
                // `it` is an anonymous parameter: proc { it }.parameters == [[:opt]]
                std::sync::Arc::make_mut(&mut self.t().f.params).names[0] = String::new();
            }
            _ => {}
        }
        self.declare_locals(&locals);
        let start = self.nb();
        self.jump(start);
        self.goto(start);
        self.t().redo = Some(start);
        let v = self.body_fn(body);
        self.term(Term::Return(v));
        self.end_fn()
    }

    // ------------------------------------------------------------------
    // statements

    fn stmts(&mut self, s: Option<prism::StatementsNode<'pr>>) -> Reg {
        self.stmts_inner(s, true)
    }

    fn stmts_inner(&mut self, s: Option<prism::StatementsNode<'pr>>, mark_lines: bool) -> Reg {
        let void = std::mem::take(&mut self.void_ctx);
        let mut last = None;
        if let Some(s) = s {
            let body = s.body();
            let n_ = body.len();
            for (i, n) in body.iter().enumerate() {
                self.line_of(&n);
                self.void_ctx = void || i + 1 < n_;
                if mark_lines && self.coverage.is_some() {
                    self.coverage_statement(&n, self.void_ctx);
                }
                last = Some(self.expr(&n));
            }
        }
        match last {
            Some(r) => r,
            None => self.nil(),
        }
    }

    fn opt_expr(&mut self, n: Option<Node<'pr>>) -> Reg {
        match n {
            Some(n) => self.expr(&n),
            None => self.nil(),
        }
    }

    pub fn expr(&mut self, n: &Node<'pr>) -> Reg {
        use Node as N;
        let void = std::mem::take(&mut self.void_ctx);
        match n {
            N::StatementsNode { .. } => {
                self.void_ctx = void;
                self.stmts(n.as_statements_node())
            }
            N::ParenthesesNode { .. } => {
                let p = n.as_parentheses_node().unwrap();
                match p.body() {
                    Some(b) => {
                        self.void_ctx = void;
                        self.expr(&b)
                    }
                    None => self.nil(),
                }
            }
            N::NilNode { .. } => self.nil(),
            N::TrueNode { .. } => {
                let r = self.reg();
                self.emit(Inst::True(r));
                r
            }
            N::FalseNode { .. } => {
                let r = self.reg();
                self.emit(Inst::False(r));
                r
            }
            N::SelfNode { .. } => self.self_reg(),
            N::IntegerNode { .. } => {
                let i = n.as_integer_node().unwrap();
                self.int_lit(i.value())
            }
            N::FloatNode { .. } => {
                let r = self.reg();
                self.emit(Inst::Float(r, n.as_float_node().unwrap().value()));
                r
            }
            N::RationalNode { .. } => {
                let q = n.as_rational_node().unwrap();
                let a = self.int_lit(q.numerator());
                let b = self.int_lit(q.denominator());
                self.fsend(b"Rational", vec![a, b])
            }
            N::ImaginaryNode { .. } => {
                let z = self.int(0);
                let v = self.expr(&n.as_imaginary_node().unwrap().numeric());
                self.fsend(b"Complex", vec![z, v])
            }
            N::StringNode { .. } => {
                let s = n.as_string_node().unwrap();
                let id = self.prog.str(s.unescaped());
                let dst = self.reg();
                if let Some(enc) = self.src_enc_other().filter(|_| !s.is_forced_binary_encoding() && !s.is_forced_utf8_encoding()) {
                    // literal in a non-UTF-8, non-binary source encoding (us-ascii, euc-jp, ...):
                    // a fresh string re-tagged with the source encoding; built from a dup of
                    // the (unchilled) fstring so force_encoding does not emit the chilled
                    // literal deprecation warning
                    self.emit(Inst::Str { dst, s: id, binary: false, frozen: true, mutable: false });
                    let d = self.send(dst, b"dup", vec![]);
                    let e = self.strv(enc.as_bytes(), true);
                    let r = self.send(d, b"force_encoding", vec![e]);
                    return if s.is_frozen() || self.fsl_force { self.send(r, b"-@", vec![]) } else { r };
                }
                let binary = s.is_forced_binary_encoding() || (self.src_binary() && !s.is_forced_utf8_encoding());
                let frozen = s.is_frozen() || self.fsl_force;
                self.emit(Inst::Str { dst, s: id, binary, frozen, mutable: !frozen && self.fsl_mutable });
                dst
            }
            N::XStringNode { .. } => {
                let s = n.as_x_string_node().unwrap();
                // compat12: the command literal is a frozen String (CRuby 3.4+ putobject)
                let v = self.strv(s.unescaped(), true);
                self.fsend(b"`", vec![v])
            }
            N::InterpolatedStringNode { .. } => {
                let s = n.as_interpolated_string_node().unwrap();
                self.interp(s.parts(), s.is_frozen())
            }
            N::InterpolatedXStringNode { .. } => {
                let s = n.as_interpolated_x_string_node().unwrap();
                let v = self.interp(s.parts(), false);
                self.fsend(b"`", vec![v])
            }
            N::SymbolNode { .. } => {
                let s = n.as_symbol_node().unwrap();
                let b = s.unescaped();
                // The ordinary IR symbol table is UTF-8. Preserve the exact
                // bytes of source-encoded symbols instead of a lossy String.
                if b.is_ascii() || (!self.src_binary() && self.src_enc_other().is_none() && std::str::from_utf8(b).is_ok()) {
                    return self.symv(b);
                }
                let id = self.prog.str(b);
                let dst = self.reg();
                let binary = self.src_binary();
                self.emit(Inst::Str { dst, s: id, binary, frozen: false, mutable: true });
                let src = if let Some(enc) = self.src_enc_other() {
                    let e = self.strv(enc.as_bytes(), true);
                    self.send(dst, b"force_encoding", vec![e])
                } else {
                    dst
                };
                let sym = self.reg();
                self.emit(Inst::StrToSym { dst: sym, src });
                sym
            }
            N::InterpolatedSymbolNode { .. } => {
                let s = n.as_interpolated_symbol_node().unwrap();
                let v = self.interp(s.parts(), false);
                let r = self.reg();
                self.emit(Inst::StrToSym { dst: r, src: v });
                r
            }
            N::RegularExpressionNode { .. } => {
                let s = n.as_regular_expression_node().unwrap();
                let opts = re_opts_of!(self, s) | jdruby_ir::RE_STATIC;
                let src = self.strv(s.unescaped(), true);
                let r = self.reg();
                let site = (n.location().start() as i64 + self.off_base) as u32;
                self.emit(Inst::Regexp { dst: r, src, opts, site });
                r
            }
            N::InterpolatedRegularExpressionNode { .. } => {
                let s = n.as_interpolated_regular_expression_node().unwrap();
                let opts = re_opts_of!(self, s);
                let site = (n.location().start() as i64 + self.off_base) as u32;
                let once = s.is_once();
                self.regexp_once(once, site, |l| {
                    let src = l.interp(s.parts(), false);
                    let r = l.reg();
                    l.emit(Inst::Regexp { dst: r, src, opts, site });
                    r
                })
            }
            N::MatchLastLineNode { .. } => {
                let s = n.as_match_last_line_node().unwrap();
                let opts = re_opts_of!(self, s) | jdruby_ir::RE_STATIC;
                let src = self.strv(s.unescaped(), true);
                let re = self.reg();
                let site = (n.location().start() as i64 + self.off_base) as u32;
                self.emit(Inst::Regexp { dst: re, src, opts, site });
                self.match_last_line(re)
            }
            N::InterpolatedMatchLastLineNode { .. } => {
                let s = n.as_interpolated_match_last_line_node().unwrap();
                let opts = re_opts_of!(self, s);
                let site = (n.location().start() as i64 + self.off_base) as u32;
                // CRuby 4.0.9 rebuilds `if /#{x}/o` (match against $_) every time
                let src = self.interp(s.parts(), false);
                let re = self.reg();
                self.emit(Inst::Regexp { dst: re, src, opts, site });
                self.match_last_line(re)
            }
            N::ArrayNode { .. } => {
                let a = n.as_array_node().unwrap();
                self.array_of(a.elements())
            }
            N::HashNode { .. } => {
                let h = n.as_hash_node().unwrap();
                self.hash_elems(h.elements())
            }
            N::KeywordHashNode { .. } => {
                let h = n.as_keyword_hash_node().unwrap();
                self.hash_elems(h.elements())
            }
            N::RangeNode { .. } => {
                let r = n.as_range_node().unwrap();
                let literal = |n: Option<Node<'pr>>| n.map_or(true, |v| matches!(v, N::IntegerNode { .. } | N::NilNode { .. }));
                // CRuby compiles a constant integer range into a frozen
                // literal at the site. Dynamic bounds must be reevaluated.
                let once = literal(r.left()) && literal(r.right()) && self.fs.first().is_some_and(|f| f.f.kind != FuncKind::Eval);
                let site = (n.location().start() as i64 + self.off_base) as u32;
                self.range_literal(once, site, |l| {
                    let lo = l.opt_expr(r.left());
                    let hi = l.opt_expr(r.right());
                    let d = l.reg();
                    l.emit(Inst::Range { dst: d, lo, hi, exclusive: r.is_exclude_end() });
                    d
                })
            }
            N::SourceFileNode { .. } => {
                let f = n.as_source_file_node().unwrap();
                self.strv(f.filepath(), f.is_frozen() || self.fsl_force)
            }
            N::SourceLineNode { .. } => {
                let l = n.location().start_line() as i64;
                self.int(l)
            }
            N::SourceEncodingNode { .. } => {
                let e = self.const_top(b"Encoding");
                match self.src_enc.clone() {
                    Some(enc) => {
                        let s = self.strv(enc.as_bytes(), true);
                        self.send(e, b"find", vec![s])
                    }
                    None => {
                        let name = self.sym(b"UTF_8");
                        let d = self.reg();
                        self.emit(Inst::ConstGet { dst: d, base: ConstBase::Scoped(e), name });
                        d
                    }
                }
            }

            // ---- variables
            N::LocalVariableReadNode { .. } => {
                let v = n.as_local_variable_read_node().unwrap();
                self.read_local(n, v.name().as_slice(), v.depth())
            }
            N::ItLocalVariableReadNode { .. } => self.read_local(n, b"%it", 0),
            N::LocalVariableWriteNode { .. } => {
                let w = n.as_local_variable_write_node().unwrap();
                let v = self.expr(&w.value());
                self.write_local(n, w.name().as_slice(), w.depth(), v);
                v
            }
            N::InstanceVariableReadNode { .. } => {
                let name = self.sym(n.as_instance_variable_read_node().unwrap().name().as_slice());
                let d = self.reg();
                self.emit(Inst::IvarGet { dst: d, name });
                d
            }
            N::InstanceVariableWriteNode { .. } => {
                let w = n.as_instance_variable_write_node().unwrap();
                let v = self.expr(&w.value());
                let name = self.sym(w.name().as_slice());
                self.emit(Inst::IvarSet { name, src: v });
                v
            }
            N::ClassVariableReadNode { .. } => {
                let name = self.sym(n.as_class_variable_read_node().unwrap().name().as_slice());
                let d = self.reg();
                self.emit(Inst::CvarGet { dst: d, name });
                d
            }
            N::ClassVariableWriteNode { .. } => {
                let w = n.as_class_variable_write_node().unwrap();
                let v = self.expr(&w.value());
                let name = self.sym(w.name().as_slice());
                self.emit(Inst::CvarSet { name, src: v });
                v
            }
            N::GlobalVariableReadNode { .. } => {
                let nm = n.as_global_variable_read_node().unwrap().name().as_slice();
                self.gvar_get(nm)
            }
            N::GlobalVariableWriteNode { .. } => {
                let w = n.as_global_variable_write_node().unwrap();
                let v = self.expr(&w.value());
                self.gvar_set(w.name().as_slice(), v);
                v
            }
            N::BackReferenceReadNode { .. } => {
                let nm = n.as_back_reference_read_node().unwrap().name().as_slice();
                let which = match nm {
                    b"$&" => Special::MatchAll,
                    b"$`" => Special::PreMatch,
                    b"$'" => Special::PostMatch,
                    _ => Special::LastParen,
                };
                let d = self.reg();
                self.emit(Inst::SpecialGet { dst: d, which });
                d
            }
            N::NumberedReferenceReadNode { .. } => {
                let k = n.as_numbered_reference_read_node().unwrap().number();
                // Prism reports index 0 for a numeric back-reference that
                // overflowed. $0 itself is a global, never a numbered match.
                if k == 0 {
                    return self.nil();
                }
                let d = self.reg();
                self.emit(Inst::SpecialGet { dst: d, which: Special::NthMatch(k) });
                d
            }
            N::ConstantReadNode { .. } => {
                let name = self.sym(n.as_constant_read_node().unwrap().name().as_slice());
                let d = self.reg();
                self.emit(Inst::ConstGet { dst: d, base: ConstBase::Lexical, name });
                d
            }
            N::ConstantPathNode { .. } => {
                let c = n.as_constant_path_node().unwrap();
                let base = self.cbase(c.parent(), false);
                let name = self.sym(c.name().map(|x| x.as_slice()).unwrap_or(b"?"));
                let d = self.reg();
                self.emit(Inst::ConstGet { dst: d, base, name });
                d
            }
            N::ConstantWriteNode { .. } => {
                let w = n.as_constant_write_node().unwrap();
                let v = self.expr(&w.value());
                let name = self.sym(w.name().as_slice());
                self.emit(Inst::ConstSet { base: ConstBase::Lexical, name, src: v });
                v
            }
            N::ConstantPathWriteNode { .. } => {
                let w = n.as_constant_path_write_node().unwrap();
                let t = w.target();
                let base = self.cbase(t.parent(), true);
                let v = self.expr(&w.value());
                let name = self.sym(t.name().map(|x| x.as_slice()).unwrap_or(b"?"));
                self.emit(Inst::ConstSet { base, name, src: v });
                v
            }
            N::ShareableConstantNode { .. } => self.expr(&n.as_shareable_constant_node().unwrap().write()),

            // ---- op-assign
            N::LocalVariableOperatorWriteNode { .. } => {
                let w = n.as_local_variable_operator_write_node().unwrap();
                let (name, depth) = (w.name().as_slice(), w.depth());
                let op = OpK::Bin(self.sym(w.binary_operator().as_slice()));
                let nn = dup(n);
                self.op_assign(op, &w.value(), |s| s.read_local(&nn, name, depth), |s, v| s.write_local(&nn, name, depth, v))
            }
            N::LocalVariableOrWriteNode { .. } => {
                let w = n.as_local_variable_or_write_node().unwrap();
                let (name, depth) = (w.name().as_slice(), w.depth());
                let nn = dup(n);
                self.op_assign(OpK::Or, &w.value(), |s| s.read_local(&nn, name, depth), |s, v| s.write_local(&nn, name, depth, v))
            }
            N::LocalVariableAndWriteNode { .. } => {
                let w = n.as_local_variable_and_write_node().unwrap();
                let (name, depth) = (w.name().as_slice(), w.depth());
                let nn = dup(n);
                self.op_assign(OpK::And, &w.value(), |s| s.read_local(&nn, name, depth), |s, v| s.write_local(&nn, name, depth, v))
            }
            N::InstanceVariableOperatorWriteNode { .. } => {
                let w = n.as_instance_variable_operator_write_node().unwrap();
                let op = OpK::Bin(self.sym(w.binary_operator().as_slice()));
                self.ivar_op(w.name().as_slice(), op, &w.value())
            }
            N::InstanceVariableOrWriteNode { .. } => {
                let w = n.as_instance_variable_or_write_node().unwrap();
                self.ivar_op(w.name().as_slice(), OpK::Or, &w.value())
            }
            N::InstanceVariableAndWriteNode { .. } => {
                let w = n.as_instance_variable_and_write_node().unwrap();
                self.ivar_op(w.name().as_slice(), OpK::And, &w.value())
            }
            N::GlobalVariableOperatorWriteNode { .. } => {
                let w = n.as_global_variable_operator_write_node().unwrap();
                let op = OpK::Bin(self.sym(w.binary_operator().as_slice()));
                let nm = w.name().as_slice();
                self.op_assign(op, &w.value(), |s| s.gvar_get(nm), |s, v| s.gvar_set(nm, v))
            }
            N::GlobalVariableOrWriteNode { .. } => {
                let w = n.as_global_variable_or_write_node().unwrap();
                let nm = w.name().as_slice();
                let s = self.sym(nm);
                self.op_assign(OpK::Or, &w.value(), |l| l.guarded(DefinedKind::Gvar(s), |l| l.gvar_get(nm)), |l, v| l.gvar_set(nm, v))
            }
            N::GlobalVariableAndWriteNode { .. } => {
                let w = n.as_global_variable_and_write_node().unwrap();
                let nm = w.name().as_slice();
                self.op_assign(OpK::And, &w.value(), |s| s.gvar_get(nm), |s, v| s.gvar_set(nm, v))
            }
            N::ClassVariableOperatorWriteNode { .. } => {
                let w = n.as_class_variable_operator_write_node().unwrap();
                let op = OpK::Bin(self.sym(w.binary_operator().as_slice()));
                self.cvar_op(w.name().as_slice(), op, &w.value())
            }
            N::ClassVariableOrWriteNode { .. } => {
                let w = n.as_class_variable_or_write_node().unwrap();
                self.cvar_op(w.name().as_slice(), OpK::Or, &w.value())
            }
            N::ClassVariableAndWriteNode { .. } => {
                let w = n.as_class_variable_and_write_node().unwrap();
                self.cvar_op(w.name().as_slice(), OpK::And, &w.value())
            }
            N::ConstantOperatorWriteNode { .. } => {
                let w = n.as_constant_operator_write_node().unwrap();
                let op = OpK::Bin(self.sym(w.binary_operator().as_slice()));
                self.const_op(ConstBase::Lexical, w.name().as_slice(), op, &w.value())
            }
            N::ConstantOrWriteNode { .. } => {
                let w = n.as_constant_or_write_node().unwrap();
                self.const_op(ConstBase::Lexical, w.name().as_slice(), OpK::Or, &w.value())
            }
            N::ConstantAndWriteNode { .. } => {
                let w = n.as_constant_and_write_node().unwrap();
                self.const_op(ConstBase::Lexical, w.name().as_slice(), OpK::And, &w.value())
            }
            N::ConstantPathOperatorWriteNode { .. } => {
                let w = n.as_constant_path_operator_write_node().unwrap();
                let op = OpK::Bin(self.sym(w.binary_operator().as_slice()));
                let t = w.target();
                let base = self.cbase(t.parent(), true);
                self.const_op(base, t.name().map(|x| x.as_slice()).unwrap_or(b"?"), op, &w.value())
            }
            N::ConstantPathOrWriteNode { .. } => {
                let w = n.as_constant_path_or_write_node().unwrap();
                let t = w.target();
                let base = self.cbase(t.parent(), true);
                self.const_op(base, t.name().map(|x| x.as_slice()).unwrap_or(b"?"), OpK::Or, &w.value())
            }
            N::ConstantPathAndWriteNode { .. } => {
                let w = n.as_constant_path_and_write_node().unwrap();
                let t = w.target();
                let base = self.cbase(t.parent(), true);
                self.const_op(base, t.name().map(|x| x.as_slice()).unwrap_or(b"?"), OpK::And, &w.value())
            }
            N::CallOperatorWriteNode { .. } => {
                let w = n.as_call_operator_write_node().unwrap();
                let op = OpK::Bin(self.sym(w.binary_operator().as_slice()));
                self.call_op(w.receiver(), w.read_name().as_slice(), w.write_name().as_slice(), w.is_safe_navigation(), op, &w.value())
            }
            N::CallOrWriteNode { .. } => {
                let w = n.as_call_or_write_node().unwrap();
                self.call_op(w.receiver(), w.read_name().as_slice(), w.write_name().as_slice(), w.is_safe_navigation(), OpK::Or, &w.value())
            }
            N::CallAndWriteNode { .. } => {
                let w = n.as_call_and_write_node().unwrap();
                self.call_op(w.receiver(), w.read_name().as_slice(), w.write_name().as_slice(), w.is_safe_navigation(), OpK::And, &w.value())
            }
            N::IndexOperatorWriteNode { .. } => {
                let w = n.as_index_operator_write_node().unwrap();
                let op = OpK::Bin(self.sym(w.binary_operator().as_slice()));
                self.index_op(n, w.receiver(), w.arguments(), w.block(), op, &w.value())
            }
            N::IndexOrWriteNode { .. } => {
                let w = n.as_index_or_write_node().unwrap();
                self.index_op(n, w.receiver(), w.arguments(), w.block(), OpK::Or, &w.value())
            }
            N::IndexAndWriteNode { .. } => {
                let w = n.as_index_and_write_node().unwrap();
                self.index_op(n, w.receiver(), w.arguments(), w.block(), OpK::And, &w.value())
            }
            N::MultiWriteNode { .. } => {
                let m = n.as_multi_write_node().unwrap();
                self.masgn(&m, void)
            }

            // ---- control flow
            N::AndNode { .. } => {
                let a = n.as_and_node().unwrap();
                self.short_circuit(&a.left(), &a.right(), true)
            }
            N::OrNode { .. } => {
                let a = n.as_or_node().unwrap();
                self.short_circuit(&a.left(), &a.right(), false)
            }
            N::IfNode { .. } => {
                let i = n.as_if_node().unwrap();
                let sub = i.subsequent();
                self.cond(n, &i.predicate(), |s, modifier| { s.void_ctx = void; s.stmts_inner(i.statements(), !modifier) }, |s, _| match &sub {
                    Some(e) => { s.void_ctx = void; s.expr(e) }
                    None => s.nil(),
                })
            }
            N::UnlessNode { .. } => {
                let i = n.as_unless_node().unwrap();
                let els = i.else_clause();
                self.cond(n, &i.predicate(), |s, _| { s.void_ctx = void; s.stmts(els.as_ref().and_then(|e| e.statements())) }, |s, modifier| { s.void_ctx = void; s.stmts_inner(i.statements(), !modifier) })
            }
            N::ElseNode { .. } => {
                self.void_ctx = void;
                self.stmts(n.as_else_node().unwrap().statements())
            }
            N::WhileNode { .. } => {
                let w = n.as_while_node().unwrap();
                self.while_loop(n, &w.predicate(), w.statements(), w.is_begin_modifier(), false)
            }
            N::UntilNode { .. } => {
                let w = n.as_until_node().unwrap();
                self.while_loop(n, &w.predicate(), w.statements(), w.is_begin_modifier(), true)
            }
            N::ForNode { .. } => self.for_loop(n),
            N::CaseNode { .. } => self.case_when(n),
            N::CaseMatchNode { .. } => self.case_in(n),
            N::MatchPredicateNode { .. } => {
                let m = n.as_match_predicate_node().unwrap();
                let v = self.expr(&m.value());
                let res = self.reg();
                let fail = self.nb();
                let join = self.nb();
                self.pm_begin(v, false);
                self.pat(&m.pattern(), v, fail);
                self.pm.pop();
                self.emit(Inst::True(res));
                self.jump(join);
                self.goto(fail);
                self.emit(Inst::False(res));
                self.jump(join);
                self.goto(join);
                res
            }
            N::MatchRequiredNode { .. } => {
                let m = n.as_match_required_node().unwrap();
                let v = self.expr(&m.value());
                let fail = self.nb();
                let join = self.nb();
                self.pm_begin(v, true);
                self.pat(&m.pattern(), v, fail);
                self.jump(join);
                self.goto(fail);
                self.no_match(v);
                self.jump(join);
                self.goto(join);
                self.nil()
            }
            N::BeginNode { .. } => self.begin(n),
            N::RescueModifierNode { .. } => {
                let r = n.as_rescue_modifier_node().unwrap();
                let (e, rx) = (r.expression(), r.rescue_expression());
                let prev = self.gvar_get(b"$!");
                self.rescue_region(prev, |s| s.expr(&e), vec![(vec![], None, Box::new(move |s: &mut Self| s.expr(&rx)))], None)
            }
            N::ReturnNode { .. } => {
                let r = n.as_return_node().unwrap();
                if self.t().f.kind == FuncKind::Top && r.arguments().is_some() {
                    let msg = format!("{}:{}: warning: argument of top-level return is ignored", self.file, n.location().start_line());
                    let warning = self.strv(msg.as_bytes(), true);
                    self.fsend(b"warn", vec![warning]);
                }
                let v = self.args_value(r.arguments());
                self.do_return(v);
                self.nil()
            }
            N::BreakNode { .. } => {
                let b = n.as_break_node().unwrap();
                let v = self.args_value(b.arguments());
                self.do_break(v);
                self.nil()
            }
            N::NextNode { .. } => {
                let b = n.as_next_node().unwrap();
                let v = self.args_value(b.arguments());
                self.do_next(v);
                self.nil()
            }
            N::RedoNode { .. } => {
                if let Some(l) = self.t().loops.last() {
                    let (redo, ens) = (l.redo, l.ens);
                    self.inline_ensures(ens);
                    self.emit(Inst::Poll);
                    self.jump(redo);
                } else if let Some(r) = self.t().redo {
                    self.inline_ensures(0);
                    self.emit(Inst::Poll);
                    self.jump(r);
                } else {
                    return self.unsup(n);
                }
                self.nil()
            }
            N::RetryNode { .. } => {
                match self.t().retry.last().copied() {
                    Some((b, ens)) => {
                        // Run ensures nested inside the rescue, then restore
                        // the outer $! before re-entering the protected body.
                        self.inline_ensures(ens);
                        self.emit(Inst::Poll);
                        self.jump(b);
                    }
                    None => {
                        let loc = n.location();
                        let line = loc.start_line().max(1) as u32;
                        self.errs.push(Diagnostic::new(&self.file, line, loc.start_column(), "Invalid retry".to_string()));
                    }
                }
                self.nil()
            }
            N::YieldNode { .. } => {
                let y = n.as_yield_node().unwrap();
                for f in self.fs.iter_mut().rev() {
                    if !matches!(f.f.kind, FuncKind::Block | FuncKind::Lambda) {
                        break;
                    }
                    if !self.discarded && !f.transparent && !f.outer.iter().any(|(_, (name, _, _))| name == "yield") {
                        f.outer.push((u64::MAX, ("yield".to_string(), false, 0)));
                    }
                }
                // Resolve the local scope first. A top-level or class-body
                // eval has no method even if the Proc itself was isolated.
                let home = self.fs.iter().rev().map(|f| f.f.kind).find(|k| !matches!(k, FuncKind::Block | FuncKind::Lambda));
                if home == Some(FuncKind::ClassBody) || (home == Some(FuncKind::Eval) && self.eval_yield == crate::EvalYield::OutsideMethod) {
                    let loc = n.location();
                    let line = loc.start_line().max(1) as u32;
                    self.errs.push(Diagnostic::new(&self.file, line, loc.start_column(), "Invalid yield".to_string()));
                    return self.nil();
                }
                if home == Some(FuncKind::Eval) && !self.discarded {
                    if let Some(accesses) = &mut self.eval_accesses {
                        accesses.push(None);
                    }
                    if self.eval_yield == crate::EvalYield::Isolated {
                        let line = self.t().line;
                        self.errs.push(Diagnostic::new(&self.file, line, n.location().start_column(), "can not yield from isolated Proc"));
                    }
                }
                // al2: flat literal keywords for yield too (call.rs call_proc_full
                // converts for blocks without keyword params)
                self.kwflat_next = crate::kwflat_on() && crate::kwflat_yield_on();
                self.kwflat_nosplat = true;
                let a = self.args(y.arguments(), None);
                let d = self.reg();
                self.emit(Inst::Yield { dst: d, args: a.regs, flags: a.flags });
                d
            }
            N::FlipFlopNode { .. } => self.flip_flop(n),
            N::DefinedNode { .. } => if void { self.nil() } else { self.defined(&n.as_defined_node().unwrap().value()) },

            // ---- calls
            N::CallNode { .. } => self.call(&n.as_call_node().unwrap()),
            N::SuperNode { .. } => {
                let s = n.as_super_node().unwrap();
                let a = self.args(s.arguments(), s.block());
                self.emit_call(a.catch_break, |d| Inst::Super { dst: d, args: a.regs, blk: a.blk, flags: a.flags, zsuper: false })
            }
            N::ForwardingSuperNode { .. } => {
                let s = n.as_forwarding_super_node().unwrap();
                let (blk, cb) = match s.block() {
                    Some(b) => {
                        let (f, hb) = self.block_fn(&b.as_node(), false);
                        (Some(BlockArg::Literal(f)), hb)
                    }
                    None => (None, false),
                };
                if let Some((args, flags)) = self.zsuper_args(n) {
                    return self.emit_call(cb, |d| Inst::Super { dst: d, args, blk, flags, zsuper: false });
                }
                self.emit_call(cb, |d| Inst::Super { dst: d, args: vec![], blk, flags: CallFlags::default(), zsuper: true })
            }
            N::LambdaNode { .. } => {
                let (f, _) = self.block_fn(n, true);
                let d = self.reg();
                self.emit(Inst::MakeProc { dst: d, func: f, lambda: true });
                d
            }
            N::MatchWriteNode { .. } => {
                let m = n.as_match_write_node().unwrap();
                let r = self.call(&m.call());
                let md = self.reg();
                self.emit(Inst::SpecialGet { dst: md, which: Special::LastMatch });
                for t in m.targets().iter() {
                    if let Some(lt) = t.as_local_variable_target_node() {
                        let res = self.reg();
                        let (a, b, j) = (self.nb(), self.nb(), self.nb());
                        self.branch(md, a, b);
                        self.goto(a);
                        let k = self.symv(lt.name().as_slice());
                        let v = self.send(md, b"[]", vec![k]);
                        self.mv(res, v);
                        self.jump(j);
                        self.goto(b);
                        self.emit(Inst::Nil(res));
                        self.jump(j);
                        self.goto(j);
                        self.assign(&t, res);
                    }
                }
                r
            }

            // ---- definitions
            N::DefNode { .. } => self.def(n),
            N::ClassNode { .. } => {
                let c = n.as_class_node().unwrap();
                let (base, name) = self.cpath(&c.constant_path());
                let sup = c.superclass().map(|s| self.expr(&s));
                let line = n.location().start_line().max(1) as u32;
                self.begin_fn(format!("<class:{}>", lossy(c.name().as_slice())), FuncKind::ClassBody, line, scope::key(n, scope::K_CLASS), false);
                self.declare_locals(&c.locals());
                let v = self.body_fn(c.body());
                self.term(Term::Return(v));
                let (body, _) = self.end_fn();
                let d = self.reg();
                self.emit(Inst::DefClass { dst: d, base, name, superclass: sup, body });
                d
            }
            N::ModuleNode { .. } => {
                let c = n.as_module_node().unwrap();
                let (base, name) = self.cpath(&c.constant_path());
                let line = n.location().start_line().max(1) as u32;
                self.begin_fn(format!("<module:{}>", lossy(c.name().as_slice())), FuncKind::ClassBody, line, scope::key(n, scope::K_MODULE), false);
                self.declare_locals(&c.locals());
                let v = self.body_fn(c.body());
                self.term(Term::Return(v));
                let (body, _) = self.end_fn();
                let d = self.reg();
                self.emit(Inst::DefModule { dst: d, base, name, body });
                d
            }
            N::SingletonClassNode { .. } => {
                let c = n.as_singleton_class_node().unwrap();
                let obj = self.expr(&c.expression());
                let line = n.location().start_line().max(1) as u32;
                self.begin_fn(Function::SINGLETON_CLASS_NAME.into(), FuncKind::ClassBody, line, scope::key(n, scope::K_SCLASS), false);
                self.declare_locals(&c.locals());
                let v = self.body_fn(c.body());
                self.term(Term::Return(v));
                let (body, _) = self.end_fn();
                let d = self.reg();
                self.emit(Inst::SingletonClass { dst: d, obj, body });
                d
            }
            N::AliasMethodNode { .. } => {
                let a = n.as_alias_method_node().unwrap();
                let (nn, on) = (a.new_name(), a.old_name());
                match (nn.as_symbol_node(), on.as_symbol_node()) {
                    (Some(x), Some(y)) => {
                        let (new, old) = (self.sym(x.unescaped()), self.sym(y.unescaped()));
                        self.emit(Inst::Alias { new, old });
                    }
                    _ => {
                        let new = self.expr(&nn);
                        let old = self.expr(&on);
                        self.emit(Inst::AliasDyn { new, old });
                    }
                }
                self.nil()
            }
            N::AliasGlobalVariableNode { .. } => {
                let a = n.as_alias_global_variable_node().unwrap();
                let new = self.sym(a.new_name().location().as_slice());
                let old = self.sym(a.old_name().location().as_slice());
                self.emit(Inst::GvarAlias { new, old });
                self.nil()
            }
            N::UndefNode { .. } => {
                for x in n.as_undef_node().unwrap().names().iter() {
                    let r = self.expr(&x);
                    self.emit(Inst::Undef { name: r });
                }
                self.nil()
            }
            // hoisted by `program`
            N::PreExecutionNode { .. } => self.nil(),
            N::PostExecutionNode { .. } => {
                // END { } == at_exit { }, registered the first time it is
                // reached (once flag: a global with an unspellable name).
                let p = n.as_post_execution_node().unwrap();
                let flag = self.sym(format!("$%END:{}:{}", self.file, n.location().start() as i64 + self.off_base).as_bytes());
                let fv = self.reg();
                self.emit(Inst::GvarGet { dst: fv, name: flag });
                let (reg_b, done) = (self.nb(), self.nb());
                self.branch(fv, done, reg_b);
                self.goto(reg_b);
                let t = self.reg();
                self.emit(Inst::True(t));
                self.emit(Inst::GvarSet { name: flag, src: t });
                let line = n.location().start_line().max(1) as u32;
                let key = scope::key(n, scope::K_END);
                self.begin_fn("END".into(), FuncKind::Block, line, key, true);
                let v = self.stmts(p.statements());
                self.term(Term::Return(v));
                let (f, _) = self.end_fn();
                let recv = self.self_reg();
                let name = self.sym(b"at_exit");
                let d = self.reg();
                self.emit(Inst::Send { dst: d, recv, name, args: vec![], blk: Some(BlockArg::Literal(f)), flags: CallFlags { fcall: true, ..Default::default() } });
                self.jump(done);
                self.goto(done);
                self.nil()
            }
            N::ImplicitNode { .. } => self.expr(&n.as_implicit_node().unwrap().value()),
            _ => self.unsup(n),
        }
    }

    fn int_lit(&mut self, i: prism::Integer<'_>) -> Reg {
        let (neg, d) = i.to_u32_digits();
        if d.len() <= 2 {
            let mag = d[0] as i128 | ((d.get(1).copied().unwrap_or(0) as i128) << 32);
            let v = if neg { -mag } else { mag };
            if (FIX_MIN..=FIX_MAX).contains(&v) {
                return self.int(v as i64);
            }
        }
        let s = big_decimal(neg, d);
        let id = self.prog.str(s.as_bytes());
        let r = self.reg();
        self.emit(Inst::BigInt(r, id));
        r
    }

    fn interp(&mut self, parts: prism::NodeList<'pr>, frozen: bool) -> Reg {
        if parts.iter().all(|p| p.as_string_node().is_some()) {
            let mut b = vec![];
            for p in parts.iter() {
                b.extend_from_slice(p.as_string_node().unwrap().unescaped());
            }
            return self.strv(&b, frozen);
        }
        let mut regs = vec![];
        if parts.iter().count() == 1 {
            // CRuby/prism: a lone interpolation is appended to an empty literal in the
            // source encoding ("#{x}" has the source encoding when x is ASCII-only)
            // al3: StrConcat only reads it: an interned frozen "" (no String
            // per evaluation) unless the source has another encoding
            if crate::interp_frozen_on() && self.src_enc_other().is_none() {
                let id = self.prog.str(b"");
                let dst = self.reg();
                let binary = self.src_binary();
                self.emit(Inst::Str { dst, s: id, binary, frozen: true, mutable: false });
                regs.push(dst);
            } else {
                regs.push(self.empty_src_str());
            }
        }
        for p in parts.iter() {
            let r = if let Some(e) = p.as_embedded_statements_node() {
                let seq = e.statements();
                let mark = self.coverage.is_some() && seq.as_ref().is_some_and(|s| s.body().len() > 1);
                self.stmts_inner(seq, mark)
            } else if let Some(e) = p.as_embedded_variable_node() {
                self.expr(&e.variable())
            } else {
                self.expr(&p)
            };
            regs.push(r);
        }
        let d = self.reg();
        self.emit(Inst::StrConcat { dst: d, parts: regs });
        d
    }

    fn match_last_line(&mut self, re: Reg) -> Reg {
        let l = self.reg();
        self.emit(Inst::SpecialGet { dst: l, which: Special::LastLine });
        self.send(re, b"=~", vec![l])
    }

    fn gvar_get(&mut self, nm: &[u8]) -> Reg {
        let d = self.reg();
        match nm {
            b"$~" => self.emit(Inst::SpecialGet { dst: d, which: Special::LastMatch }),
            b"$_" => self.emit(Inst::SpecialGet { dst: d, which: Special::LastLine }),
            _ => {
                let name = self.sym(nm);
                self.emit(Inst::GvarGet { dst: d, name })
            }
        }
        d
    }
    fn gvar_set(&mut self, nm: &[u8], v: Reg) {
        match nm {
            b"$~" => self.emit(Inst::SpecialSet { which: Special::LastMatch, src: v }),
            b"$_" => self.emit(Inst::SpecialSet { which: Special::LastLine, src: v }),
            _ => {
                let name = self.sym(nm);
                self.emit(Inst::GvarSet { name, src: v })
            }
        }
    }

    /// Base of a constant path; `write` turns `::X` into `Object::X`.
    fn cbase(&mut self, parent: Option<Node<'pr>>, write: bool) -> ConstBase {
        match parent {
            Some(p) => ConstBase::Scoped(self.expr(&p)),
            None if write => ConstBase::Scoped(self.const_top(b"Object")),
            None => ConstBase::Top,
        }
    }

    fn cpath(&mut self, n: &Node<'pr>) -> (ConstBase, SymId) {
        if let Some(c) = n.as_constant_path_node() {
            let base = self.cbase(c.parent(), true);
            let name = self.sym(c.name().map(|x| x.as_slice()).unwrap_or(b"?"));
            (base, name)
        } else if let Some(c) = n.as_constant_read_node() {
            (ConstBase::Lexical, self.sym(c.name().as_slice()))
        } else {
            self.unsup(n);
            (ConstBase::Lexical, self.sym(b"?"))
        }
    }

    // ------------------------------------------------------------------
    // op-assign helpers

    fn op_assign<R, W>(&mut self, op: OpK, value: &Node<'pr>, mut read: R, mut write: W) -> Reg
    where
        R: FnMut(&mut Self) -> Reg,
        W: FnMut(&mut Self, Reg),
    {
        let res = self.reg();
        let a = read(self);
        match op {
            OpK::Bin(m) => {
                let b = self.expr(value);
                let r = self.reg();
                self.emit(Inst::Send { dst: r, recv: a, name: m, args: vec![b], blk: None, flags: CallFlags::default() });
                write(self, r);
                self.mv(res, r);
            }
            OpK::Or | OpK::And => {
                self.mv(res, a);
                let asg = self.nb();
                let join = self.nb();
                if let OpK::Or = op {
                    self.branch(a, join, asg);
                } else {
                    self.branch(a, asg, join);
                }
                self.goto(asg);
                let w = self.expr(value);
                write(self, w);
                self.mv(res, w);
                self.jump(join);
                self.goto(join);
            }
        }
        res
    }

    /// `defined?(x) ? read : nil` (for `||=` on cvars/consts/gvars).
    fn guarded(&mut self, what: DefinedKind, read: impl FnOnce(&mut Self) -> Reg) -> Reg {
        let d = self.reg();
        self.emit(Inst::Defined { dst: d, what });
        let res = self.reg();
        let (a, b, j) = (self.nb(), self.nb(), self.nb());
        self.branch(d, a, b);
        self.goto(a);
        let v = read(self);
        self.mv(res, v);
        self.jump(j);
        self.goto(b);
        self.emit(Inst::Nil(res));
        self.jump(j);
        self.goto(j);
        res
    }

    fn ivar_op(&mut self, nm: &[u8], op: OpK, value: &Node<'pr>) -> Reg {
        let name = self.sym(nm);
        self.op_assign(
            op,
            value,
            |s| {
                let d = s.reg();
                s.emit(Inst::IvarGet { dst: d, name });
                d
            },
            |s, v| s.emit(Inst::IvarSet { name, src: v }),
        )
    }

    fn cvar_op(&mut self, nm: &[u8], op: OpK, value: &Node<'pr>) -> Reg {
        let name = self.sym(nm);
        let rd = move |s: &mut Self| {
            let d = s.reg();
            s.emit(Inst::CvarGet { dst: d, name });
            d
        };
        self.op_assign(
            op,
            value,
            |s| if let OpK::Or = op { s.guarded(DefinedKind::Cvar(name), rd) } else { rd(s) },
            |s, v| s.emit(Inst::CvarSet { name, src: v }),
        )
    }

    fn const_op(&mut self, base: ConstBase, nm: &[u8], op: OpK, value: &Node<'pr>) -> Reg {
        let name = self.sym(nm);
        let rd = move |s: &mut Self| {
            let d = s.reg();
            s.emit(Inst::ConstGet { dst: d, base, name });
            d
        };
        self.op_assign(
            op,
            value,
            |s| if let OpK::Or = op { s.guarded(DefinedKind::Const(base, name), rd) } else { rd(s) },
            |s, v| s.emit(Inst::ConstSet { base, name, src: v }),
        )
    }

    /// Runs `f` only when `recv` is not nil (safe navigation); value nil otherwise.
    fn safe_nav(&mut self, recv: Reg, group: Option<u32>, f: impl FnOnce(&mut Self) -> Reg) -> Reg {
        let res = self.reg();
        let isnil = self.reg();
        self.emit(Inst::IsNil { dst: isnil, src: recv });
        let (a, b, j) = (self.nb(), self.nb(), self.nb());
        self.branch(isnil, a, b);
        self.goto(a);
        if let Some(g) = group {
            self.coverage_point(jdruby_ir::coverage::Counter::Arm(g, 1));
        }
        self.emit(Inst::Nil(res));
        self.jump(j);
        self.goto(b);
        let v = self.coverage_path(group, 0, false, f);
        self.mv(res, v);
        self.jump(j);
        self.goto(j);
        res
    }

    fn call_op(&mut self, recv: Option<Node<'pr>>, rname: &[u8], wname: &[u8], safe: bool, op: OpK, value: &Node<'pr>) -> Reg {
        let fcall = recv.as_ref().map(|r| r.as_self_node().is_some()).unwrap_or(true);
        let r = match &recv {
            Some(x) => self.expr(x),
            None => self.self_reg(),
        };
        let (rn, wn) = (self.sym(rname), self.sym(wname));
        let body = move |s: &mut Self| {
            s.op_assign(
                op,
                value,
                |s| {
                    let d = s.reg();
                    s.emit(Inst::Send { dst: d, recv: r, name: rn, args: vec![], blk: None, flags: CallFlags { fcall, ..Default::default() } });
                    d
                },
                |s, v| {
                    let d = s.reg();
                    s.emit(Inst::Send { dst: d, recv: r, name: wn, args: vec![v], blk: None, flags: CallFlags { fcall, assign: true, ..Default::default() } });
                },
            )
        };
        if safe {
            self.safe_nav(r, None, body)
        } else {
            body(self)
        }
    }

    fn index_op(&mut self, n: &Node<'pr>, recv: Option<Node<'pr>>, args: Option<prism::ArgumentsNode<'pr>>, blk: Option<prism::BlockArgumentNode<'pr>>, op: OpK, value: &Node<'pr>) -> Reg {
        let r = match &recv {
            Some(x) => self.expr(x),
            None => self.self_reg(),
        };
        let a = self.args(args, blk.map(|b| b.as_node()));
        if a.flags.kwargs {
            return self.unsupported(n, "keyword arguments in index op-assign");
        }
        let (rn, wn) = (self.sym(b"[]"), self.sym(b"[]="));
        let Args { regs, flags, blk, .. } = a;
        // compat11: `self[k] op= v` ignores visibility (receiver self: an fcall, as CRuby)
        let self_recv = recv.as_ref().map(|x| x.as_self_node().is_some()).unwrap_or(true);
        let flags = CallFlags { fcall: flags.fcall || self_recv, ..flags };
        self.op_assign(
            op,
            value,
            |s| {
                let d = s.reg();
                s.emit(Inst::Send { dst: d, recv: r, name: rn, args: regs.clone(), blk: blk.clone(), flags });
                d
            },
            |s, v| {
                let mut wa = regs.clone();
                if flags.splat {
                    let c = s.reg();
                    s.emit(Inst::Splat { dst: c, src: regs[0] });
                    s.emit(Inst::ArrayPush { ary: c, src: v });
                    wa = vec![c];
                } else {
                    wa.push(v);
                }
                let d = s.reg();
                s.emit(Inst::Send { dst: d, recv: r, name: wn, args: wa, blk: blk.clone(), flags: CallFlags { assign: true, ..flags } });
            },
        )
    }

    // ------------------------------------------------------------------
    // assignment targets

    fn assign(&mut self, t: &Node<'pr>, v: Reg) {
        let p = self.prep_target(t);
        self.store_target(p, v);
    }

    /// Ruby 3.1+ order: receivers / index arguments / constant-path parents of
    /// every target are evaluated left to right before the right-hand side.
    fn prep_target(&mut self, t: &Node<'pr>) -> Tgt<'pr> {
        use Node as N;
        match t {
            N::ConstantPathTargetNode { .. } => {
                let c = t.as_constant_path_target_node().unwrap();
                let base = self.cbase(c.parent(), true);
                let name = self.sym(c.name().map(|x| x.as_slice()).unwrap_or(b"?"));
                Tgt::Const { base, name }
            }
            N::CallTargetNode { .. } => {
                let c = t.as_call_target_node().unwrap();
                let rn = c.receiver();
                let fcall = rn.as_self_node().is_some();
                let recv = self.expr(&rn);
                let name = self.sym(c.name().as_slice());
                Tgt::Call { recv, name, fcall, safe: c.is_safe_navigation() }
            }
            N::IndexTargetNode { .. } => {
                let c = t.as_index_target_node().unwrap();
                let recv = self.expr(&c.receiver());
                let a = self.args(c.arguments(), c.block().map(|b| b.as_node()));
                Tgt::Index { recv, regs: a.regs, flags: a.flags, blk: a.blk }
            }
            N::MultiTargetNode { .. } => {
                let m = t.as_multi_target_node().unwrap();
                let (l, r, p) = self.prep_multi(m.lefts(), m.rest(), m.rights());
                Tgt::Multi(l, r, p)
            }
            N::SplatNode { .. } => {
                let inner = t.as_splat_node().unwrap().expression().map(|e| Box::new(self.prep_target(&e)));
                Tgt::Splat(inner)
            }
            _ => Tgt::Simple(dup(t)),
        }
    }

    #[allow(clippy::type_complexity)]
    fn prep_multi(&mut self, lefts: prism::NodeList<'pr>, rest: Option<Node<'pr>>, rights: prism::NodeList<'pr>) -> (Vec<Tgt<'pr>>, Option<Box<Tgt<'pr>>>, Vec<Tgt<'pr>>) {
        let l: Vec<_> = lefts.iter().map(|n| self.prep_target(&n)).collect();
        let r = rest.map(|n| Box::new(self.prep_target(&n)));
        let p: Vec<_> = rights.iter().map(|n| self.prep_target(&n)).collect();
        (l, r, p)
    }

    fn store_target(&mut self, t: Tgt<'pr>, v: Reg) {
        match t {
            Tgt::Simple(n) => self.assign_simple(&n, v),
            Tgt::Const { base, name } => self.emit(Inst::ConstSet { base, name, src: v }),
            Tgt::Call { recv, name, fcall, safe } => {
                let store = |l: &mut Self| {
                    let d = l.reg();
                    l.emit(Inst::Send { dst: d, recv, name, args: vec![v], blk: None, flags: CallFlags { fcall, assign: true, ..Default::default() } });
                    d
                };
                if safe { self.safe_nav(recv, None, store); } else { store(self); }
            }
            Tgt::Index { recv, mut regs, flags, blk } => {
                if flags.splat {
                    // copy: the prepared array must not be mutated if reused
                    let c = self.reg();
                    self.emit(Inst::Splat { dst: c, src: regs[0] });
                    self.emit(Inst::ArrayPush { ary: c, src: v });
                    regs = vec![c];
                } else {
                    regs.push(v);
                }
                let name = self.sym(b"[]=");
                let d = self.reg();
                self.emit(Inst::Send { dst: d, recv, name, args: regs, blk, flags: CallFlags { assign: true, ..flags } });
            }
            Tgt::Multi(l, r, p) => self.destructure_p(l, r, p, v),
            Tgt::Splat(inner) => {
                if let Some(e) = inner {
                    let a = self.reg();
                    self.emit(Inst::Splat { dst: a, src: v });
                    self.store_target(*e, a);
                }
            }
        }
    }

    /// `a, b = x, y` (no splats): evaluate targets, then values, then store
    /// in order. The result Array is built only when `want` is set.
    fn masgn(&mut self, m: &prism::MultiWriteNode<'pr>, void: bool) -> Reg {
        let (l, r, p) = self.prep_multi(m.lefts(), m.rest(), m.rights());
        let val = m.value();
        let plain = r.is_none()
            && p.is_empty()
            && val.as_array_node().map_or(false, |a| a.opening_loc().is_none() && a.elements().iter().all(|e| e.as_splat_node().is_none() && e.as_keyword_hash_node().is_none()));
        if plain {
            let a = val.as_array_node().unwrap();
            let vals: Vec<Reg> = a.elements().iter().map(|e| {
                let x = self.expr(&e);
                // copy into a temp so later stores cannot change it
                let t = self.reg();
                self.mv(t, x);
                t
            }).collect();
            for (i, t) in l.into_iter().enumerate() {
                let v = match vals.get(i) {
                    Some(&v) => v,
                    None => self.nil(),
                };
                self.store_target(t, v);
            }
            if void {
                return self.nil();
            }
            let d = self.reg();
            self.emit(Inst::Array { dst: d, elems: vals });
            return d;
        }
        let v = self.expr(&val);
        self.destructure_p(l, r, p, v);
        v
    }

    fn assign_simple(&mut self, t: &Node<'pr>, v: Reg) {
        use Node as N;
        match t {
            N::LocalVariableTargetNode { .. } => {
                let l = t.as_local_variable_target_node().unwrap();
                self.write_local(t, l.name().as_slice(), l.depth(), v);
            }
            N::InstanceVariableTargetNode { .. } => {
                let name = self.sym(t.as_instance_variable_target_node().unwrap().name().as_slice());
                self.emit(Inst::IvarSet { name, src: v });
            }
            N::ClassVariableTargetNode { .. } => {
                let name = self.sym(t.as_class_variable_target_node().unwrap().name().as_slice());
                self.emit(Inst::CvarSet { name, src: v });
            }
            N::GlobalVariableTargetNode { .. } => {
                let nm = t.as_global_variable_target_node().unwrap().name().as_slice();
                self.gvar_set(nm, v);
            }
            N::ConstantTargetNode { .. } => {
                let name = self.sym(t.as_constant_target_node().unwrap().name().as_slice());
                self.emit(Inst::ConstSet { base: ConstBase::Lexical, name, src: v });
            }
            N::ConstantPathTargetNode { .. } => {
                let c = t.as_constant_path_target_node().unwrap();
                let base = self.cbase(c.parent(), true);
                let name = self.sym(c.name().map(|x| x.as_slice()).unwrap_or(b"?"));
                self.emit(Inst::ConstSet { base, name, src: v });
            }
            N::CallTargetNode { .. } => {
                let target = self.prep_target(t);
                self.store_target(target, v);
            }
            N::IndexTargetNode { .. } => {
                let c = t.as_index_target_node().unwrap();
                let r = self.expr(&c.receiver());
                let a = self.args(c.arguments(), c.block().map(|b| b.as_node()));
                let mut regs = a.regs;
                if a.flags.splat {
                    self.emit(Inst::ArrayPush { ary: regs[0], src: v });
                } else {
                    regs.push(v);
                }
                let name = self.sym(b"[]=");
                let d = self.reg();
                self.emit(Inst::Send { dst: d, recv: r, name, args: regs, blk: a.blk, flags: CallFlags { assign: true, ..a.flags } });
            }
            N::MultiTargetNode { .. } => {
                let m = t.as_multi_target_node().unwrap();
                self.destructure(m.lefts(), m.rest(), m.rights(), v);
            }
            N::SplatNode { .. } => {
                if let Some(e) = t.as_splat_node().unwrap().expression() {
                    let a = self.reg();
                    self.emit(Inst::Splat { dst: a, src: v });
                    self.assign(&e, a);
                }
            }
            N::RequiredParameterNode { .. } => {
                let nm = t.as_required_parameter_node().unwrap().name().as_slice();
                self.write_local(t, nm, 0, v);
            }
            _ => {
                self.unsupported(t, &format!("assignment target {}", node_name(t)));
            }
        }
    }

    /// `Array.try_convert(v) || [v]`
    fn to_ary(&mut self, v: Reg) -> Reg {
        let arr = self.const_top(b"Array");
        let c = self.send(arr, b"try_convert", vec![v]);
        let res = self.reg();
        let (a, b, j) = (self.nb(), self.nb(), self.nb());
        self.branch(c, a, b);
        self.goto(a);
        self.mv(res, c);
        self.jump(j);
        self.goto(b);
        self.emit(Inst::Array { dst: res, elems: vec![v] });
        self.jump(j);
        self.goto(j);
        res
    }

    fn destructure(&mut self, lefts: prism::NodeList<'pr>, rest: Option<Node<'pr>>, rights: prism::NodeList<'pr>, v: Reg) {
        let (l, r, p) = self.prep_multi(lefts, rest, rights);
        self.destructure_p(l, r, p, v);
    }

    fn destructure_p(&mut self, lefts: Vec<Tgt<'pr>>, rest: Option<Box<Tgt<'pr>>>, rights: Vec<Tgt<'pr>>, v: Reg) {
        let ary = self.to_ary(v);
        let pre = lefts.len() as i64;
        for (i, l) in lefts.into_iter().enumerate() {
            let k = self.int(i as i64);
            let e = self.send(ary, b"[]", vec![k]);
            self.store_target(l, e);
        }
        // `rest` is a Splat target (possibly anonymous) or an implicit rest
        let splat_target: Option<Option<Box<Tgt<'pr>>>> = rest.and_then(|r| match *r {
            Tgt::Splat(inner) => Some(inner),
            _ => None,
        });
        let npost = rights.len() as i64;
        if splat_target.is_some() || npost > 0 {
            let lo = self.int(pre);
            let hi = self.int(-1);
            let rg = self.reg();
            self.emit(Inst::Range { dst: rg, lo, hi, exclusive: false });
            let tail = self.send(ary, b"[]", vec![rg]);
            let tr = self.reg();
            let (a, b, j) = (self.nb(), self.nb(), self.nb());
            self.branch(tail, a, b);
            self.goto(a);
            self.mv(tr, tail);
            self.jump(j);
            self.goto(b);
            self.emit(Inst::Array { dst: tr, elems: vec![] });
            self.jump(j);
            self.goto(j);
            if npost > 0 {
                let k = self.int(npost);
                let posts = self.send(tr, b"pop", vec![k]);
                for (i, r) in rights.into_iter().enumerate() {
                    let k = self.int(i as i64);
                    let e = self.send(posts, b"[]", vec![k]);
                    self.store_target(r, e);
                }
            }
            if let Some(Some(t)) = splat_target {
                self.store_target(*t, tr);
            }
        }
    }

    // ------------------------------------------------------------------
    // calls

    fn array_of(&mut self, elems: prism::NodeList<'pr>) -> Reg {
        let mut regs = vec![];
        let mut ary: Option<Reg> = None;
        for e in elems.iter() {
            if let Some(s) = e.as_splat_node() {
                let src = match s.expression() {
                    Some(x) => self.expr(&x),
                    None => self.hidden(&e, b"*"),
                };
                let sp = self.reg();
                self.emit(Inst::Splat { dst: sp, src });
                let a = match ary {
                    Some(a) => a,
                    None => {
                        let a = self.reg();
                        self.emit(Inst::Array { dst: a, elems: std::mem::take(&mut regs) });
                        ary = Some(a);
                        a
                    }
                };
                self.emit(Inst::ArrayConcat { ary: a, src: sp });
            } else {
                let r = self.expr(&e);
                match ary {
                    Some(a) => self.emit(Inst::ArrayPush { ary: a, src: r }),
                    None => regs.push(r),
                }
            }
        }
        match ary {
            Some(a) => a,
            None => {
                let d = self.reg();
                self.emit(Inst::Array { dst: d, elems: regs });
                d
            }
        }
    }

    fn hash_elems(&mut self, elems: prism::NodeList<'pr>) -> Reg {
        let mut h: Option<Reg> = None;
        let mut pairs = vec![];
        let flush = |s: &mut Self, h: &mut Option<Reg>, pairs: &mut Vec<Reg>| match *h {
            None => {
                let d = s.reg();
                s.emit(Inst::Hash { dst: d, pairs: std::mem::take(pairs) });
                *h = Some(d);
            }
            Some(d) => {
                if !pairs.is_empty() {
                    let t = s.reg();
                    s.emit(Inst::Hash { dst: t, pairs: std::mem::take(pairs) });
                    s.emit(Inst::HashMerge { hash: d, src: t });
                }
            }
        };
        for e in elems.iter() {
            if let Some(a) = e.as_assoc_node() {
                let k = self.expr(&a.key());
                let v = self.expr(&a.value());
                pairs.push(k);
                pairs.push(v);
            } else if let Some(a) = e.as_assoc_splat_node() {
                flush(self, &mut h, &mut pairs);
                let src = match a.value() {
                    Some(x) => self.expr(&x),
                    None => self.hidden(&e, b"**"),
                };
                self.emit(Inst::HashMerge { hash: h.unwrap(), src });
            } else {
                self.unsup(&e);
            }
        }
        flush(self, &mut h, &mut pairs);
        h.unwrap()
    }

    fn args(&mut self, a: Option<prism::ArgumentsNode<'pr>>, blk: Option<Node<'pr>>) -> Args {
        let attr_args = std::mem::take(&mut self.attr_args);
        let kwflat = std::mem::take(&mut self.kwflat_next);
        let kwflat_nosplat = std::mem::take(&mut self.kwflat_nosplat);
        let lead_next = std::mem::take(&mut self.lead_next);
        let mut lead_op: Option<Reg> = None;
        let blk_lit = blk.as_ref().map_or(true, |b| b.as_block_node().is_some());
        // al1: the block argument is evaluated without side effects (absent,
        // a literal block, `&local`, anonymous `&`)
        let blk_local = blk_lit || blk.as_ref().and_then(|b| b.as_block_argument_node()).is_some_and(|ba| ba.expression().map_or(true, |e| e.as_local_variable_read_node().is_some()));
        let mut kwf: Option<(Vec<Reg>, Reg)> = None;
        let mut regs = vec![];
        let mut flags = CallFlags::default();
        let mut kw = None;
        let mut ary: Option<Reg> = None;
        let mut last = None;
        let mut bk = None;
        let mut catch_break = false;
        if let Some(a) = a {
            let list: Vec<Node<'pr>> = a.arguments().iter().collect();
            // yj8: `f(...)` alone passes the hidden `*` itself as the splat
            // array (the runtime copies splat arrays into the callee's args;
            // bind_args builds the callee's own rest/kwrest)
            let fwd_direct = crate::fwd_direct();
            let fwd_only = fwd_direct && list.len() == 1 && list[0].as_forwarding_arguments_node().is_some();
            let splat = !fwd_only && list.iter().any(|x| x.as_splat_node().is_some() || x.as_forwarding_arguments_node().is_some());
            // yj8: `f(*a, ...)`: the Splat's fresh copy is the argument array
            // (was an empty Array + Splat copy + concat: two arrays)
            let splat_first = fwd_direct && list.first().is_some_and(|x| x.as_splat_node().is_some());
            // al3: `f(a, b, *x)`, `f(a, *x, **h)`, `f(a, ...)` of a plain send:
            // args [a, b, operand, kw..] + CallFlags::lead (no combined Array;
            // runtime call.rs send_splat_lead). The operand stays raw when
            // nothing is evaluated after it (no keyword values, `&local` or no
            // block), else it is copied by a Splat at its position.
            let is_sp = |x: &Node<'pr>| x.as_splat_node().is_some() || x.as_forwarding_arguments_node().is_some();
            let lead_ix = if lead_next && fwd_direct && !attr_args && splat {
                list.iter().position(|x| is_sp(x)).filter(|&i| {
                    i > 0 && i < 256
                        && list[..i].iter().all(|x| x.as_keyword_hash_node().is_none() && !is_sp(x))
                        && match list.len() - i {
                            1 => true,
                            2 => list[i].as_splat_node().is_some() && list[i + 1].as_keyword_hash_node().is_some(),
                            _ => false,
                        }
                })
            } else {
                None
            };
            if splat && !splat_first && lead_ix.is_none() {
                let d = self.reg();
                self.emit(Inst::Array { dst: d, elems: vec![] });
                ary = Some(d);
            }
            for (xi, x) in list.iter().enumerate() {
                if Some(xi) == lead_ix {
                    if let Some(s) = x.as_splat_node() {
                        let src = match s.expression() {
                            Some(e) => self.expr(&e),
                            None => self.hidden(x, b"*"),
                        };
                        // pure tail: nothing, or a lone `**local` passed as is (below)
                        let pure_tail = list.len() == xi + 1 || kwflat && lone_kw_local(&list[xi + 1]);
                        let op = if pure_tail && blk_local {
                            src
                        } else {
                            let sp = self.reg();
                            self.emit(Inst::Splat { dst: sp, src });
                            sp
                        };
                        lead_op = Some(op);
                        last = Some(op);
                    } else {
                        // `...`: the hidden `*` (always an Array) + `**` + `&`
                        let src = self.hidden(x, b"*");
                        lead_op = Some(src);
                        kw = Some(self.hidden(x, b"**"));
                        let b = self.hidden(x, b"&");
                        bk = Some(BlockArg::Pass(b));
                    }
                    continue;
                }
                if let Some(h) = x.as_keyword_hash_node() {
                    if let Some(keys) = kwflat.then(|| kwflat_keys(&h)).flatten().filter(|_| !splat) {
                        // al1: values in source order, then the marker Symbol
                        let vals: Vec<Reg> = h.elements().iter().map(|e| self.expr(&e.as_assoc_node().unwrap().value())).collect();
                        let mut mk = Vec::new();
                        for k in &keys {
                            mk.push(1u8);
                            mk.extend_from_slice(k);
                        }
                        let m = self.symv(&mk);
                        last = Some(m);
                        kwf = Some((vals, m));
                        continue;
                    }
                    // al1: `f(.., **opts)` of a local: opts passed as is +
                    // marker :"\x02" (runtime copies it for any reader that
                    // could keep it; empty/nil passes no keywords)
                    let lone = h.elements().iter().next().filter(|_| h.elements().len() == 1).and_then(|e| e.as_assoc_splat_node()).and_then(|a| a.value()).filter(|v| v.as_local_variable_read_node().is_some());
                    if let Some(v) = lone.filter(|_| kwflat && blk_local) {
                        let src = self.expr(&v);
                        let m = self.symv(&[2u8]);
                        last = Some(m);
                        kwf = Some((vec![src], m));
                        continue;
                    }
                    let r = self.hash_elems(h.elements());
                    kw = Some(r);
                    last = Some(r);
                } else if let Some(s) = x.as_splat_node() {
                    // yj8: `*rest` of the enclosing def appended directly
                    let known = fwd_direct && !attr_args && ary.is_some() && s.expression().and_then(|e| e.as_local_variable_read_node()).is_some_and(|lv| self.rest_param_array(lv.name().as_slice(), lv.depth()));
                    let src = match s.expression() {
                        Some(e) => self.expr(&e),
                        None => self.hidden(x, b"*"),
                    };
                    if known {
                        self.emit(Inst::ArrayConcat { ary: ary.unwrap(), src });
                        last = Some(src);
                        continue;
                    }
                    // al1: `f(*x)` / `f(*x) { }` (plain send, nothing evaluated
                    // after x): x itself is the splat operand; send_flags
                    // converts a non-Array and copies the elements (no Splat copy)
                    if kwflat && !kwflat_nosplat && list.len() == 1 && ary.is_none() && blk_lit && crate::kwflat_on() {
                        ary = Some(src);
                        last = Some(src);
                        continue;
                    }
                    // al3: `f(*x, **h)` with h a local (passed as is) and no
                    // evaluated block: x is the raw operand too (send_flags
                    // converts a non-Array args[0] followed by keywords)
                    if lead_next && kwflat && !kwflat_nosplat && xi == 0 && list.len() == 2 && ary.is_none() && blk_local && lone_kw_local(&list[1]) {
                        ary = Some(src);
                        last = Some(src);
                        continue;
                    }
                    let sp = self.reg();
                    self.emit(Inst::Splat { dst: sp, src });
                    match ary {
                        Some(a) => self.emit(Inst::ArrayConcat { ary: a, src: sp }),
                        None => ary = Some(sp),
                    }
                    last = Some(sp);
                } else if x.as_forwarding_arguments_node().is_some() {
                    let src = self.hidden(x, b"*");
                    if fwd_only {
                        ary = Some(src);
                    } else if fwd_direct {
                        // ArrayConcat copies the elements: no Splat copy first
                        self.emit(Inst::ArrayConcat { ary: ary.unwrap(), src });
                    } else {
                        let sp = self.reg();
                        self.emit(Inst::Splat { dst: sp, src });
                        self.emit(Inst::ArrayConcat { ary: ary.unwrap(), src: sp });
                    }
                    let kh = self.hidden(x, b"**");
                    if fwd_direct {
                        // the hidden `**` is never mutated (only forwarded):
                        // passed as is; an empty one passes no keywords
                        kw = Some(kh);
                    } else {
                        let h = self.reg();
                        self.emit(Inst::Hash { dst: h, pairs: vec![] });
                        self.emit(Inst::HashMerge { hash: h, src: kh });
                        kw = Some(h);
                    }
                    let b = self.hidden(x, b"&");
                    bk = Some(BlockArg::Pass(b));
                } else {
                    let r = self.expr(x);
                    last = Some(r);
                    match ary {
                        Some(a) => self.emit(Inst::ArrayPush { ary: a, src: r }),
                        None => regs.push(r),
                    }
                }
            }
        }
        if let Some(a) = ary {
            regs = vec![a];
            flags.splat = true;
        } else if let Some(op) = lead_op {
            flags.lead = regs.len() as u8;
            regs.push(op);
            flags.splat = true;
        }
        if let Some(k) = kw {
            regs.push(k);
            flags.kwargs = true;
        }
        if let Some((vals, m)) = kwf {
            regs.extend(vals);
            regs.push(m);
            flags.kwargs = true;
        }
        if let Some(b) = blk {
            if let Some(ba) = b.as_block_argument_node() {
                let r = match ba.expression() {
                    // yj6: `&blk` of an enclosing method's lazy block param: no escape
                    // needed (the callee re-checks at its boundary)
                    Some(e) if e.as_local_variable_read_node().is_some() => {
                        let lv = e.as_local_variable_read_node().unwrap();
                        self.read_local_x(&e, lv.name().as_slice(), lv.depth(), false)
                    }
                    Some(e) => self.expr(&e),
                    None => self.hidden(&b, b"&"),
                };
                bk = Some(BlockArg::Pass(r));
            } else if b.as_block_node().is_some() {
                let (f, hb) = self.block_fn(&b, false);
                catch_break = hb;
                bk = Some(BlockArg::Literal(f));
            }
        }
        Args { regs, flags, blk: bk, catch_break, last }
    }

    /// Emits a call; if the literal block can `break`, the call gets its own
    /// block whose handler does `CatchBreak`.
    fn emit_call(&mut self, catch_break: bool, mk: impl FnOnce(Reg) -> Inst) -> Reg {
        let dst = self.reg();
        if !catch_break {
            self.emit(mk(dst));
            return dst;
        }
        let hb = self.nb();
        let s = self.nb_h(Some(hb));
        self.jump(s);
        self.goto(s);
        self.emit(mk(dst));
        let c = self.nb();
        self.jump(c);
        self.goto(hb);
        self.emit(Inst::CatchBreak(dst));
        self.jump(c);
        self.goto(c);
        dst
    }

    fn call(&mut self, n: &prism::CallNode<'pr>) -> Reg {
        let name = n.name().as_slice();
        if n.receiver().is_none() {
            if let Some(h) = crate::annot::hint_bit(name) {
                // `never_inline def f ...` (possibly nested: `final hot def f`)
                let mut bits = h;
                let mut cur = n.arguments().and_then(|a| (a.arguments().len() == 1).then(|| a.arguments().first()).flatten());
                while let Some(a) = cur {
                    if a.as_def_node().is_some() {
                        self.pending_hints |= bits;
                        break;
                    }
                    let Some(c) = a.as_call_node().filter(|c| c.receiver().is_none()) else { break };
                    let Some(b) = crate::annot::hint_bit(c.name().as_slice()) else { break };
                    bits |= b;
                    cur = c.arguments().and_then(|a| (a.arguments().len() == 1).then(|| a.arguments().first()).flatten());
                }
            }
        }
        // al3: `'lit'.freeze` / `-'lit'` (ERB templates: every static chunk):
        // the interned frozen literal (CRuby opt_str_freeze/opt_str_uminus:
        // no allocation), then the send itself, so a redefined
        // String#freeze/-@ still runs (the builtins return the receiver)
        if (name == b"freeze" || name == b"-@") && n.arguments().is_none() && n.block().is_none() && !n.is_safe_navigation() && crate::lit_freeze_on() && self.src_enc_other().is_none() {
            if let Some(s) = n.receiver().and_then(|r| r.as_string_node()) {
                let id = self.prog.str(s.unescaped());
                let dst = self.reg();
                self.emit(Inst::Str { dst, s: id, binary: s.is_forced_binary_encoding() || (self.src_binary() && !s.is_forced_utf8_encoding()), frozen: true, mutable: false });
                return self.send(dst, name, vec![]);
            }
        }
        let recv_node = n.receiver();
        let recv = match &recv_node {
            Some(r) => self.expr(r),
            None => self.self_reg(),
        };
        // cg26: a receiver spanning several lines: the call runs at the
        // line of its message (`end.call`, `\n  .map`), as CRuby reports it
        if recv_node.is_some() {
            if let Some(ml) = n.message_loc() {
                let l = ml.start_line() as u32;
                if (l as i32) > self.t().line as i32 && self.t().line != 0 {
                    self.t().line = l;
                    self.emit(Inst::Position(l));
                }
            }
        }
        // `"literal".freeze` is the deduplicated (fstring) literal, like CRuby's
        // opt_str_freeze: lowered as `-"literal"`
        if name == b"freeze" && n.arguments().is_none() && n.block().is_none() && recv_node.as_ref().is_some_and(|r| r.as_string_node().is_some()) {
            return self.send(recv, b"-@", vec![]);
        }
        if name == b"__dir__" && recv_node.is_none() && n.arguments().is_none() && n.block().is_none() && self.fs[0].f.kind != FuncKind::Eval && std::path::Path::new(&self.file).exists() {
            // (compat11: not for -e / missing files: Kernel#__dir__ answers "." there)
            // Kernel#__dir__ == File.dirname(File.realpath(__FILE__))
            let file = self.const_top(b"File");
            let mut fname = self.file.clone();
            // a relative path is resolved now (load time), as CRuby keeps the script's
            // realpath: __dir__ still works after a later Dir.chdir
            if std::path::Path::new(&fname).is_relative() {
                if let Ok(p) = std::fs::canonicalize(&fname) {
                    fname = p.to_string_lossy().into_owned();
                }
            }
            let path = self.strv(fname.as_bytes(), false);
            let real = self.send(file, b"realpath", vec![path]);
            return self.send(file, b"dirname", vec![real]);
        }
        // `!x` is a real send of `!` (user-definable); the back end may
        // fast-path it while BasicObject#! is not redefined.
        let fcall = recv_node.as_ref().map(|r| r.as_self_node().is_some()).unwrap_or(true);
        let sym = self.sym(name);
        let vcall = n.is_variable_call();
        let attr = n.is_attribute_write();
        let body = |s: &mut Self| {
            s.attr_args = attr;
            // al1: flat literal keywords for plain sends (not `new`: Class#new
            // is a builtin, it would rebuild the Hash at once)
            s.kwflat_next = !attr && (name != b"new" || crate::kwflat_new_on()) && crate::kwflat_on();
            s.lead_next = !attr && crate::splat_lead_on();
            let a = s.args(n.arguments(), n.block());
            // `lambda { ... }` is a method call and may return an ordinary
            // Proc. Its block needs the runtime arity check in bind_args.
            if matches!(name, b"lambda" | b"send" | b"__send__" | b"public_send") {
                if let Some(BlockArg::Literal(id)) = &a.blk {
                    std::sync::Arc::make_mut(&mut s.prog.funcs[id.0 as usize].params).dynamic_lambda = true;
                }
            }
            let flags = CallFlags { fcall, vcall, assign: attr, ..a.flags };
            let last = a.last;
            let d = s.emit_call(a.catch_break, |d| Inst::Send { dst: d, recv, name: sym, args: a.regs, blk: a.blk, flags });
            if attr {
                if let Some(l) = last {
                    return l;
                }
            }
            d
        };
        if n.is_safe_navigation() {
            let group = if self.coverage.is_some() { self.coverage_safe_nav(n) } else { None };
            self.safe_nav(recv, group, body)
        } else {
            body(self)
        }
    }

    fn args_value(&mut self, a: Option<prism::ArgumentsNode<'pr>>) -> Reg {
        match a {
            None => self.nil(),
            Some(a) => {
                let l = a.arguments();
                if l.len() == 1 && l.iter().all(|x| x.as_splat_node().is_none()) {
                    self.expr(&l.first().unwrap())
                } else {
                    self.array_of(l)
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // non-local control flow

    fn inline_ensures(&mut self, down_to: usize) {
        let n = self.t().ens.len();
        for k in (down_to..n).rev() {
            if let Ens::Errinfo(prev) = self.t().ens[k] {
                self.emit(Inst::ErrinfoSet { src: prev });
                continue;
            }
            let saved = self.t().ens.split_off(k);
            let saved_h = self.t().handler;
            match &saved[0] {
                Ens::Ruby { body, handler } => {
                    self.enter_region(*handler);
                    if let Some(b) = body {
                        self.expr(b);
                    }
                }
                Ens::RegexpOnce { state, site, handler } => {
                    self.enter_region(*handler);
                    self.emit(Inst::RegexpOnceFinish { state: *state, site: *site, src: None });
                }
                Ens::Errinfo(_) => unreachable!(),
            }
            self.t().ens.extend(saved);
            self.t().handler = saved_h;
        }
    }

    fn do_return(&mut self, v: Reg) {
        let f = &self.t().f;
        if matches!(f.kind, FuncKind::Block | FuncKind::Eval) || f.is_singleton_class_body() {
            // Find the home (method / lambda / top) frame.
            for f in self.fs.iter_mut().rev().skip(1) {
                if f.f.kind != FuncKind::Block && !f.f.is_singleton_class_body() {
                    f.f.catches_return = true;
                    break;
                }
            }
            // A throw unwinds through handlers. Nested ensure bodies must
            // still see the current $! until their own cleanup has run.
            self.term(Term::Throw { kind: ThrowKind::Return, val: v });
        } else {
            self.inline_ensures(0);
            self.term(Term::Return(v));
        }
    }

    fn do_break(&mut self, v: Reg) {
        if let Some(l) = self.t().loops.last() {
            let (brk, res, ens) = (l.brk, l.res, l.ens);
            self.inline_ensures(ens);
            self.mv(res, v);
            self.jump(brk);
        } else if self.t().f.kind == FuncKind::Block {
            self.t().has_break = true;
            self.term(Term::Throw { kind: ThrowKind::Break, val: v });
        } else {
            self.inline_ensures(0);
            self.term(Term::Return(v));
        }
    }

    fn do_next(&mut self, v: Reg) {
        if let Some(l) = self.t().loops.last() {
            let (next, ens) = (l.next, l.ens);
            self.inline_ensures(ens);
            self.emit(Inst::Poll);
            self.jump(next);
        } else {
            self.inline_ensures(0);
            self.term(Term::Return(v));
        }
    }

    // ------------------------------------------------------------------
    // conditionals and loops

    fn cond(&mut self, n: &Node<'pr>, pred: &Node<'pr>, then: impl FnOnce(&mut Self, bool) -> Reg, els: impl FnOnce(&mut Self, bool) -> Reg) -> Reg {
        let (group, folded, modifier) = if self.coverage.is_some() {
            self.coverage_condition(n, pred)
        } else {
            let folded = coverage::truth(pred);
            (None, folded, false)
        };
        let c = self.expr(pred);
        let res = self.reg();
        let (a, b, j) = (self.nb(), self.nb(), self.nb());
        self.branch(c, a, b);
        self.goto(a);
        let v = self.coverage_path(group, 0, folded == Some(false), |s| then(s, modifier));
        self.mv(res, v);
        self.jump(j);
        self.goto(b);
        let v = self.coverage_path(group, 1, folded == Some(true), |s| els(s, modifier));
        self.mv(res, v);
        self.jump(j);
        self.goto(j);
        res
    }

    fn short_circuit(&mut self, l: &Node<'pr>, r: &Node<'pr>, and: bool) -> Reg {
        let res = self.reg();
        let a = self.expr(l);
        self.mv(res, a);
        let (rhs, j) = (self.nb(), self.nb());
        if and {
            self.branch(a, rhs, j);
        } else {
            self.branch(a, j, rhs);
        }
        self.goto(rhs);
        // Both sides of && / || are compiled, including assignment and
        // isolation checks. Coverage alone omits an unreachable right side.
        let skip = self.coverage.is_some() && coverage::truth(l) == Some(!and);
        let coverage = if skip { self.coverage.take() } else { None };
        let b = self.expr(r);
        if skip {
            self.coverage = coverage;
        }
        self.mv(res, b);
        self.jump(j);
        self.goto(j);
        res
    }

    fn while_loop(&mut self, n: &Node<'pr>, pred: &Node<'pr>, body: Option<prism::StatementsNode<'pr>>, begin_mod: bool, until: bool) -> Reg {
        let group = if self.coverage.is_some() {
            self.coverage_branch(if until { "until" } else { "while" }, n.location())
        } else { None };
        let res = self.nil();
        let (cb, bb, eb) = (self.nb(), self.nb(), self.nb());
        self.jump(if begin_mod { bb } else { cb });
        self.goto(cb);
        let c = self.expr(pred);
        if until {
            self.branch(c, eb, bb);
        } else {
            self.branch(c, bb, eb);
        }
        self.goto(bb);
        if group.is_some() {
            self.coverage_arm(group, 0, "body", body.as_ref());
        }
        let ens = self.t().ens.len();
        self.t().loops.push(Loop { next: cb, brk: eb, redo: bb, res, ens });
        self.void_ctx = true;
        self.stmts(body);
        self.t().loops.pop();
        self.emit(Inst::Poll);
        self.jump(cb);
        self.goto(eb);
        res
    }

    fn for_loop(&mut self, n: &Node<'pr>) -> Reg {
        let f = n.as_for_node().unwrap();
        let coll = self.expr(&f.collection());
        let line = n.location().start_line().max(1) as u32;
        let home = self.t().f.name.clone();
        self.begin_fn(format!("block in {}", home), FuncKind::Block, line, scope::key(n, scope::K_FOR), true);
        self.bind_slots(Params { req: 1, ..Default::default() }, vec![(None, true, None)]);
        self.assign(&f.index(), 0);
        let start = self.nb();
        self.jump(start);
        self.goto(start);
        self.t().redo = Some(start);
        let v = self.stmts(f.statements());
        self.term(Term::Return(v));
        let (fid, hb) = self.end_fn();
        let name = self.sym(b"each");
        self.emit_call(hb, |d| Inst::Send { dst: d, recv: coll, name, args: vec![], blk: Some(BlockArg::Literal(fid)), flags: CallFlags::default() })
    }

    /// Declare hidden local `name` in the nearest method scope; returns its
    /// Prism-style depth from the current scope.
    fn declare_hidden(&mut self, name: &[u8]) -> u32 {
        let mut depth = 0;
        let mut idx = self.fs.len() - 1;
        for (i, f) in self.fs.iter().enumerate().rev() {
            idx = i;
            if !matches!(f.f.kind, FuncKind::Block | FuncKind::Lambda) {
                break;
            }
            if !f.transparent {
                depth += 1;
            }
        }
        if !self.fs[idx].vars.contains_key(name) {
            // declare() works on the innermost function: swap it in
            let top = self.fs.len() - 1;
            self.fs.swap(idx, top);
            self.declare(name, None);
            self.fs.swap(idx, top);
        }
        depth
    }

    fn ff_set(&mut self, n: &Node<'pr>, name: &[u8], depth: u32, on: bool) {
        let r = self.reg();
        self.emit(if on { Inst::True(r) } else { Inst::False(r) });
        self.write_local(n, name, depth, r);
    }

    fn flip_test(&mut self, n: Option<Node<'pr>>) -> Reg {
        let line_test = n.as_ref().is_some_and(|x| x.as_integer_node().is_some());
        let val = self.opt_expr(n);
        if !line_test {
            return val;
        }
        // Integer endpoints in a flip-flop test the input line number.
        let name = self.sym(b"$.");
        let line = self.reg();
        self.emit(Inst::GvarGet { dst: line, name });
        self.send(val, b"==", vec![line])
    }

    fn flip_flop(&mut self, n: &Node<'pr>) -> Reg {
        let ff = n.as_flip_flop_node().unwrap();
        // Hidden local of the nearest method scope (persists across block calls).
        let name = scope::flip_flop_name(n);
        let depth = self.declare_hidden(&name);
        let st = self.read_local(n, &name, depth);
        let res = self.reg();
        let (off, on, j) = (self.nb(), self.nb(), self.nb());
        self.branch(st, on, off);
        // state off: test left
        self.goto(off);
        let l = self.flip_test(ff.left());
        let (became, stay_off) = (self.nb(), self.nb());
        self.branch(l, became, stay_off);
        self.goto(stay_off);
        self.emit(Inst::False(res));
        self.jump(j);
        self.goto(became);
        self.emit(Inst::True(res));
        self.ff_set(n, &name, depth, true);
        if ff.is_exclude_end() {
            self.jump(j);
        } else {
            let r = self.flip_test(ff.right());
            let reset = self.nb();
            self.branch(r, reset, j);
            self.goto(reset);
            self.ff_set(n, &name, depth, false);
            self.jump(j);
        }
        // state on: result true, test right
        self.goto(on);
        self.emit(Inst::True(res));
        let r = self.flip_test(ff.right());
        let reset = self.nb();
        self.branch(r, reset, j);
        self.goto(reset);
        self.ff_set(n, &name, depth, false);
        self.jump(j);
        self.goto(j);
        res
    }

    fn case_when(&mut self, n: &Node<'pr>) -> Reg {
        let c = n.as_case_node().unwrap();
        let v = c.predicate().map(|p| self.expr(&p));
        let group = if self.coverage.is_some() { self.coverage_branch("case", n.location()) } else { None };
        let res = self.reg();
        let join = self.nb();
        for (i, w) in c.conditions().iter().enumerate() {
            let Some(w) = w.as_when_node() else { continue };
            let body = self.nb();
            for cond in w.conditions().iter() {
                if let Some(s) = cond.as_splat_node() {
                    let a = self.opt_expr(s.expression());
                    self.splat_any(a, v, body);
                } else {
                    let x = self.expr(&cond);
                    let t = match v {
                        Some(v) => self.send_internal(x, b"===", vec![v]),
                        None => x,
                    };
                    let next = self.nb();
                    self.branch(t, body, next);
                    self.goto(next);
                }
            }
            let miss = self.nb();
            self.jump(miss);
            self.goto(body);
            if group.is_some() {
                self.coverage_arm(group, i as u32, "when", w.statements().as_ref());
            }
            let r = self.stmts(w.statements());
            self.mv(res, r);
            self.jump(join);
            self.goto(miss);
        }
        if group.is_some() {
            self.coverage_arm(group, c.conditions().len() as u32, "else", c.else_clause().and_then(|e| e.statements()).as_ref());
        }
        let r = self.stmts(c.else_clause().and_then(|e| e.statements()));
        self.mv(res, r);
        self.jump(join);
        self.goto(join);
        res
    }

    /// `when *list`: jump to `hit` if any element matches.
    fn splat_any(&mut self, list: Reg, v: Option<Reg>, hit: BlockId) {
        let a = self.reg();
        self.emit(Inst::Splat { dst: a, src: list });
        let i = self.int(0);
        let l = self.nb();
        self.jump(l);
        self.goto(l);
        let n = self.send(a, b"size", vec![]);
        let c = self.send(i, b"<", vec![n]);
        let (b, out) = (self.nb(), self.nb());
        self.branch(c, b, out);
        self.goto(b);
        let x = self.send(a, b"[]", vec![i]);
        let t = match v {
            Some(v) => self.send_internal(x, b"===", vec![v]),
            None => x,
        };
        let inc = self.nb();
        self.branch(t, hit, inc);
        self.goto(inc);
        let one = self.int(1);
        let i2 = self.send(i, b"+", vec![one]);
        self.mv(i, i2);
        self.emit(Inst::Poll);
        self.jump(l);
        self.goto(out);
    }

    // ------------------------------------------------------------------
    // exceptions

    fn begin(&mut self, n: &Node<'pr>) -> Reg {
        let b = n.as_begin_node().unwrap();
        let stm = b.statements();
        let resc = b.rescue_clause();
        let els = b.else_clause();
        let ens = b.ensure_clause();
        if resc.is_none() && ens.is_none() {
            let v = self.stmts(stm);
            if let Some(e) = els {
                return self.stmts(e.statements());
            }
            return v;
        }
        let outer = self.t().handler;
        let mut hens = None;
        let prev = self.gvar_get(b"$!");
        let mut branch_start = None;
        if let Some(e) = &ens {
            branch_start = self.coverage_handler_start();
            let h = self.nb_h(outer);
            hens = Some(h);
            self.t().ens.push(Ens::Ruby { body: e.statements().map(|s| s.as_node()), handler: outer });
            self.enter_region(Some(h));
        }
        let res = match resc {
            Some(rc) => {
                let mut clauses: Vec<(Vec<Node<'pr>>, Option<Node<'pr>>, Box<dyn FnOnce(&mut Self) -> Reg + 'pr>)> = vec![];
                let mut cur = Some(rc);
                while let Some(c) = cur {
                    let st = c.statements();
                    clauses.push((c.exceptions().iter().collect(), c.reference(), Box::new(move |s: &mut Self| s.stmts(st))));
                    cur = c.subsequent();
                }
                let els_st = els.map(|e| e.statements());
                let els_fn: Option<Box<dyn FnOnce(&mut Self) -> Reg + 'pr>> = els_st.map(|st| Box::new(move |s: &mut Self| s.stmts(st)) as Box<dyn FnOnce(&mut Self) -> Reg + 'pr>);
                self.rescue_region(prev, |s| s.stmts(stm), clauses, els_fn)
            }
            None => {
                let v = self.stmts(stm);
                if let Some(e) = els {
                    self.stmts(e.statements())
                } else {
                    v
                }
            }
        };
        if let (Some(e), Some(h)) = (ens, hens) {
            // normal path: run the ensure body inline
            self.t().ens.pop();
            self.enter_region(outer);
            if let Some(s) = e.statements() {
                self.stmts(Some(s));
            }
            let join = self.nb();
            self.jump(join);
            self.errinfo_region(h, prev, |s| {
                s.cleanup_handler(h, |s| {
                    // The exceptional edge did not run the inline copy, so
                    // emit the first source line again for caller and backtraces.
                    s.t().line = 0;
                    s.t().trace_line = None;
                    if let Some(body) = e.statements() {
                        if s.coverage.is_some() {
                            s.coverage_reset_line();
                        }
                        s.stmts(Some(body));
                    }
                });
            });
            self.goto(join);
            if let Some(start) = branch_start {
                self.coverage_handler(start, e.location());
            }
        }
        res
    }

    #[allow(clippy::type_complexity)]
    fn rescue_region(
        &mut self,
        prev: Reg,
        body: impl FnOnce(&mut Self) -> Reg,
        clauses: Vec<(Vec<Node<'pr>>, Option<Node<'pr>>, Box<dyn FnOnce(&mut Self) -> Reg + 'pr>)>,
        els: Option<Box<dyn FnOnce(&mut Self) -> Reg + 'pr>>,
    ) -> Reg {
        let outer = self.t().handler;
        let res = self.reg();
        let hr = self.nb_h(outer);
        let join = self.nb_h(outer);
        self.t().handler = Some(hr);
        let start = self.nb();
        self.jump(start);
        self.goto(start);
        let v = body(self);
        self.mv(res, v);
        self.enter_region(outer);
        if let Some(e) = els {
            let v = e(self);
            self.mv(res, v);
        }
        self.jump(join);
        let ens = self.t().ens.len();
        self.errinfo_region(hr, prev, |s| {
            s.goto(hr);
            let exc = s.reg();
            s.emit(Inst::ExcTake(exc));
            for (excs, reference, cbody) in clauses {
                let hit = s.nb();
                let mut ms = vec![];
                if excs.is_empty() {
                    ms.push(s.const_top(b"StandardError"));
                }
                for e in &excs {
                    if let Some(splat) = e.as_splat_node() {
                        let x = s.opt_expr(splat.expression());
                        let a = s.reg();
                        s.emit(Inst::Splat { dst: a, src: x });
                        ms.push(a);
                    } else {
                        ms.push(s.expr(e));
                    }
                    // Test each matcher as soon as it is evaluated (CRuby order).
                    let m = ms.pop().unwrap();
                    let t = s.reg();
                    s.emit(Inst::ExcMatch { dst: t, exc, matcher: m });
                    let next = s.nb();
                    s.branch(t, hit, next);
                    s.goto(next);
                }
                if let Some(m) = ms.pop() {
                    let t = s.reg();
                    s.emit(Inst::ExcMatch { dst: t, exc, matcher: m });
                    let next = s.nb();
                    s.branch(t, hit, next);
                    s.goto(next);
                }
                let miss = s.nb();
                s.jump(miss);
                s.goto(hit);
                if let Some(r) = reference {
                    s.assign(&r, exc);
                }
                s.t().retry.push((start, ens));
                let v = cbody(s);
                s.t().retry.pop();
                s.mv(res, v);
                s.emit(Inst::ErrinfoSet { src: prev });
                s.jump(join);
                s.goto(miss);
            }
            s.term(Term::Raise(exc));
        });
        self.goto(join);
        res
    }

    /// Arguments of a bare `super`: the current values of the enclosing
    /// method's parameters (also from inside blocks). None when there is no
    /// enclosing `def` (e.g. a `define_method` block).
    fn zsuper_args(&mut self, n: &Node<'pr>) -> Option<(Vec<Reg>, CallFlags)> {
        let mut depth = 0;
        let mut params = None;
        for f in self.fs.iter().rev() {
            if matches!(f.f.kind, FuncKind::Block | FuncKind::Lambda) {
                if !f.transparent {
                    depth += 1;
                }
                continue;
            }
            params = f.def_params.as_ref().map(|p| p.as_ref().map(|p| dup(&p.as_node())));
            break;
        }
        let params = params?;
        let mut flags = CallFlags::default();
        let Some(pn) = params else { return Some((vec![], flags)) };
        let p = pn.as_parameters_node().unwrap();
        let mut pos: Vec<Reg> = vec![];
        let mut ary: Option<Reg> = None;
        let mut seen: HashMap<Vec<u8>, u32> = HashMap::new();
        let read = |s: &mut Self, seen: &mut HashMap<Vec<u8>, u32>, nm: &[u8]| { let k = seen.entry(nm.to_vec()).or_insert(0); *k += 1; let key = if depth == 0 { dup_param_name(nm, *k) } else { nm.to_vec() }; s.read_local(n, &key, depth) };
        let push = |s: &mut Self, pos: &mut Vec<Reg>, ary: &Option<Reg>, r: Reg| match ary {
            Some(a) => s.emit(Inst::ArrayPush { ary: *a, src: r }),
            None => pos.push(r),
        };
        for r in p.requireds().iter() {
            if let Some(x) = r.as_required_parameter_node() {
                let v = read(self, &mut seen, x.name().as_slice());
                push(self, &mut pos, &ary, v);
            } else {
                return None; // destructuring param: let the back end handle it
            }
        }
        for o in p.optionals().iter() {
            let v = read(self, &mut seen, o.as_optional_parameter_node().unwrap().name().as_slice());
            push(self, &mut pos, &ary, v);
        }
        let fwd_all = p.keyword_rest().is_some_and(|k| k.as_forwarding_parameter_node().is_some());
        let rest_name: Option<Vec<u8>> = match p.rest() {
            Some(r) => match r.as_rest_parameter_node() {
                Some(rp) => Some(rp.name().map(|x| x.as_slice().to_vec()).unwrap_or(b"*".to_vec())),
                None => None, // implicit rest `|a,|` cannot appear in def
            },
            None if fwd_all => Some(b"*".to_vec()),
            None => None,
        };
        if let Some(rn) = rest_name {
            let rv = read(self, &mut seen, &rn);
            let a = self.reg();
            self.emit(Inst::Array { dst: a, elems: std::mem::take(&mut pos) });
            let sp = self.reg();
            self.emit(Inst::Splat { dst: sp, src: rv });
            self.emit(Inst::ArrayConcat { ary: a, src: sp });
            ary = Some(a);
        }
        for r in p.posts().iter() {
            let Some(x) = r.as_required_parameter_node() else { return None };
            let v = read(self, &mut seen, x.name().as_slice());
            push(self, &mut pos, &ary, v);
        }
        let mut pairs = vec![];
        for k in p.keywords().iter() {
            let nm = match &k {
                Node::RequiredKeywordParameterNode { .. } => k.as_required_keyword_parameter_node().unwrap().name(),
                _ => k.as_optional_keyword_parameter_node().unwrap().name(),
            };
            let ks = self.symv(nm.as_slice());
            let v = read(self, &mut seen, nm.as_slice());
            pairs.push(ks);
            pairs.push(v);
        }
        let kwrest: Option<Vec<u8>> = match p.keyword_rest() {
            Some(k) => match &k {
                Node::KeywordRestParameterNode { .. } => Some(k.as_keyword_rest_parameter_node().unwrap().name().map(|x| x.as_slice().to_vec()).unwrap_or(b"**".to_vec())),
                Node::ForwardingParameterNode { .. } => Some(b"**".to_vec()),
                _ => None,
            },
            None => None,
        };
        if !pairs.is_empty() || kwrest.is_some() {
            let h = self.reg();
            self.emit(Inst::Hash { dst: h, pairs });
            if let Some(kr) = kwrest {
                let v = read(self, &mut seen, &kr);
                self.emit(Inst::HashMerge { hash: h, src: v });
            }
            flags.kwargs = true;
            match ary {
                Some(a) => return Some((vec![a, h], CallFlags { splat: true, ..flags })),
                None => pos.push(h),
            }
        }
        if let Some(a) = ary {
            flags.splat = true;
            return Some((vec![a], flags));
        }
        Some((pos, flags))
    }

    // ------------------------------------------------------------------
    // definitions

    /// Entry checks of a `#:` signature (docs/annotations.md): positional
    /// parameter `i` (register `i`) must be `T === x` (or nil when `T?`),
    /// else `TypeError` before the body runs.
    fn sig_checks(&mut self, mname: &[u8], sig: &[(DeclTy, bool)]) {
        // measurement switch only (bench/annot): JDRUBY_SIG_CHECKS=0 omits
        // the checks (the declared types then are unchecked promises)
        static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *OFF.get_or_init(|| std::env::var("JDRUBY_SIG_CHECKS").as_deref() == Ok("0")) {
            return;
        }
        for (i, &(t, nilable)) in sig.iter().enumerate() {
            let cls: &[u8] = match t {
                DeclTy::Untyped => continue,
                DeclTy::Integer => b"Integer",
                DeclTy::Float => b"Float",
                DeclTy::String => b"String",
                DeclTy::Array => b"Array",
                DeclTy::Nil => b"NilClass",
            };
            let r = i as Reg;
            let ok_b = self.nb();
            let fail_b = self.nb();
            if nilable && t != DeclTy::Nil {
                let chk = self.nb();
                let isn = self.reg();
                self.emit(Inst::IsNil { dst: isn, src: r });
                self.branch(isn, ok_b, chk);
                self.goto(chk);
            }
            // dedicated tag/class test (no `T.===` send); the raise below is
            // the cold path
            let ok = self.reg();
            self.emit(Inst::IsType { dst: ok, src: r, ty: t });
            self.branch(ok, ok_b, fail_b);
            self.goto(fail_b);
            let pname = self.t().f.params.names.get(i).cloned().unwrap_or_default();
            let msg = format!(
                "{}: parameter {} must be {}{} (got ",
                lossy(mname),
                pname,
                lossy(cls),
                if nilable && t != DeclTy::Nil { " or nil" } else { "" }
            );
            let te = self.const_top(b"TypeError");
            // cold path kept small (2 sends) so typed methods stay inlinable
            // and cheap to compile: "#{msg}#{x.class})"
            let k = self.send(r, b"class", vec![]);
            let pre = self.strv(msg.as_bytes(), true);
            let close = self.strv(b")", true);
            let s2 = self.reg();
            self.emit(Inst::StrConcat { dst: s2, parts: vec![pre, k, close] });
            // the fail path never rejoins the body (its types would merge
            // into the typed versions); `raise` does not return, and if a
            // redefined one did, raising its value is what `raise x` does
            let rv = self.fsend(b"raise", vec![te, s2]);
            self.term(Term::Raise(rv));
            self.goto(ok_b);
        }
    }

    fn def(&mut self, n: &Node<'pr>) -> Reg {
        let d = n.as_def_node().unwrap();
        let recv = d.receiver().map(|r| self.expr(&r));
        let name = self.sym(d.name().as_slice());
        let line = n.location().start_line().max(1) as u32;
        let s0 = self.prog.strings.len() as u32;
        let id = self.begin_fn(lossy(d.name().as_slice()), FuncKind::Method, line, scope::key(n, scope::K_DEF), false);
        if let Some((want, spans)) = &self.partial {
            if want.binary_search(&id.0).is_err() {
                // not needed by this relower: an empty body, and the indices
                // its subtree used in the first lowering stay reserved
                let (nf, ns) = spans.get(&id.0).copied().unwrap_or((1, 0));
                self.pending_hints = 0;
                let (func, _) = self.end_fn();
                self.prog.funcs[func.0 as usize].blocks = vec![];
                for _ in 1..nf {
                    let e = Function { name: String::new(), kind: FuncKind::Block, line: 0, parent: None, params: Default::default(), nregs: 0, env_slots: vec![], full_env: false, catches_return: false, blocks: vec![] };
                    self.prog.funcs.push(e);
                }
                for _ in 0..ns {
                    self.prog.strings.push(vec![]);
                }
                let dst = self.reg();
                match recv {
                    Some(r) => self.emit(Inst::DefSingletonMethod { dst, recv: r, name, func }),
                    None => self.emit(Inst::DefMethod { dst, name, func }),
                }
                return dst;
            }
        }
        if self.lazy && self.partial.is_none() {
            if self.lazy_ok(&d) {
                return self.lazy_def(n, &d, id, recv, name, line, s0);
            }
            crate::LAZY_EAGER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        self.t().def_params = Some(d.parameters());
        self.params(d.parameters(), false);
        self.declare_locals(&d.locals());
        self.emit(Inst::Poll);
        let hints = std::mem::take(&mut self.pending_hints);
        let sig = self.sigs.get(&line).map(|s| crate::annot::parse_sig(s)).unwrap_or_default();
        let npos = (self.t().f.params.req + self.t().f.params.opt) as usize;
        let sig: Vec<(DeclTy, bool)> = sig.into_iter().take(npos).collect();
        self.sig_checks(d.name().as_slice(), &sig);
        if self.coverage.is_some() {
            self.coverage_method(n);
        }
        // An endless def's expression shares the header line. A regular
        // single-line def has separate definition and body events.
        let body = d.body();
        let v = if self.coverage.is_some() && d.end_keyword_loc().is_none()
            && body.as_ref().is_some_and(|b| b.location().start_line() == line as i32 && b.as_statements_node().is_some())
        {
            self.stmts_inner(body.as_ref().and_then(|b| b.as_statements_node()), false)
        } else {
            self.body_fn(body)
        };
        // An implicit :return is attributed to the end of the definition.
        // Explicit returns and exceptional exits keep their own position.
        // The closing keyword is not executable for TracePoint :line.
        let end = d.location().end_line() as u32;
        if !self.terminated() && self.t().line != end {
            self.emit(Inst::Position(end));
        }
        self.term(Term::Return(v));
        let (func, _) = self.end_fn();
        if self.partial.is_none() {
            let nf = self.prog.funcs.len() as u32 - func.0;
            let ns = self.prog.strings.len() as u32 - s0;
            self.prog.def_spans.push((func.0, nf, ns));
        }
        if self.record_defs {
            self.prog.def_starts.push((n.location().start() as u32, func.0));
        }
        if hints != 0 || sig.iter().any(|t| t.0 != DeclTy::Untyped) {
            self.prog.annots.push(Annot { func, hints, params: sig });
        }
        let dst = self.reg();
        match recv {
            Some(r) => self.emit(Inst::DefSingletonMethod { dst, recv: r, name, func }),
            None => self.emit(Inst::DefMethod { dst, name, func }),
        }
        dst
    }

    /// The stub of a lazily lowered `def` (cg24, `Program::lazy`): its
    /// parameters (arity, `Method#parameters`) and a `nil` body; the real
    /// body is lowered from the def's source slice on the first call.
    #[allow(clippy::too_many_arguments)]
    fn lazy_def(&mut self, n: &Node<'pr>, d: &prism::DefNode<'pr>, id: FuncId, recv: Option<Reg>, name: SymId, line: u32, s0: u32) -> Reg {
        let f0 = id.0 as usize + 1;
        let (a0, sp0) = (self.prog.annots.len(), self.prog.def_spans.len());
        self.t().def_params = Some(d.parameters());
        self.params(d.parameters(), false);
        let hints = std::mem::take(&mut self.pending_hints);
        let sigtxt = self.sigs.get(&line).cloned();
        let sig = sigtxt.as_deref().map(crate::annot::parse_sig).unwrap_or_default();
        let npos = (self.t().f.params.req + self.t().f.params.opt) as usize;
        let sig: Vec<(DeclTy, bool)> = sig.into_iter().take(npos).collect();
        let r = self.reg();
        {
            let t = self.t();
            t.f.blocks = vec![Block { insts: vec![Inst::Nil(r)], term: Term::Return(r), handler: None }];
            t.cur = 0;
        }
        let (func, _) = self.end_fn();
        // whatever the parameter defaults created belongs to the real body
        self.prog.funcs.truncate(f0);
        self.prog.strings.truncate(s0 as usize);
        self.prog.annots.truncate(a0);
        self.prog.def_spans.truncate(sp0);
        self.prog.lazy.retain(|x| (x.func.0 as usize) < f0);
        self.prog.def_starts.retain(|x| (x.1 as usize) < f0);
        if hints != 0 || sig.iter().any(|t| t.0 != DeclTy::Untyped) {
            self.prog.annots.push(Annot { func, hints, params: sig });
        }
        let loc = n.location();
        let end = d.end_keyword_loc().map_or(loc.end() as u32, |e| e.end() as u32);
        self.prog.lazy.push(jdruby_ir::LazyDef { func, start: loc.start() as u32, end, line: loc.start_line(), col: loc.start_column() as u32, hints, sig: sigtxt.map(Box::new) });
        let dst = self.reg();
        match recv {
            Some(r) => self.emit(Inst::DefSingletonMethod { dst, recv: r, name, func }),
            None => self.emit(Inst::DefMethod { dst, name, func }),
        }
        dst
    }

    // ------------------------------------------------------------------
    // defined?

    fn defined(&mut self, v: &Node<'pr>) -> Reg {
        use Node as N;
        let lit = |s: &mut Self, t: &str| s.strv(t.as_bytes(), true);
        match v {
            N::LocalVariableReadNode { .. } | N::ItLocalVariableReadNode { .. } => lit(self, "local-variable"),
            N::SelfNode { .. } => lit(self, "self"),
            N::NilNode { .. } => lit(self, "nil"),
            N::TrueNode { .. } => lit(self, "true"),
            N::FalseNode { .. } => lit(self, "false"),
            N::ParenthesesNode { .. } => match v.as_parentheses_node().unwrap().body() {
                Some(b) => {
                    if let Some(s) = b.as_statements_node() {
                        if s.body().len() == 1 {
                            return self.defined(&s.body().first().unwrap());
                        }
                    }
                    lit(self, "expression")
                }
                None => lit(self, "nil"),
            },
            N::LocalVariableWriteNode { .. }
            | N::InstanceVariableWriteNode { .. }
            | N::GlobalVariableWriteNode { .. }
            | N::ClassVariableWriteNode { .. }
            | N::ConstantWriteNode { .. }
            | N::ConstantPathWriteNode { .. }
            | N::MultiWriteNode { .. }
            | N::LocalVariableOperatorWriteNode { .. }
            | N::LocalVariableOrWriteNode { .. }
            | N::LocalVariableAndWriteNode { .. }
            | N::InstanceVariableOperatorWriteNode { .. }
            | N::InstanceVariableOrWriteNode { .. }
            | N::InstanceVariableAndWriteNode { .. }
            | N::IndexOperatorWriteNode { .. }
            | N::IndexOrWriteNode { .. }
            | N::IndexAndWriteNode { .. }
            | N::CallOperatorWriteNode { .. }
            | N::CallOrWriteNode { .. }
            | N::CallAndWriteNode { .. }
            | N::ConstantOrWriteNode { .. }
            | N::GlobalVariableOrWriteNode { .. }
            | N::GlobalVariableAndWriteNode { .. }
            | N::GlobalVariableOperatorWriteNode { .. }
            | N::ClassVariableOrWriteNode { .. }
            | N::ClassVariableAndWriteNode { .. }
            | N::ClassVariableOperatorWriteNode { .. }
            | N::ConstantAndWriteNode { .. }
            | N::ConstantOperatorWriteNode { .. }
            | N::ConstantPathOrWriteNode { .. }
            | N::ConstantPathAndWriteNode { .. }
            | N::ConstantPathOperatorWriteNode { .. } => lit(self, "assignment"),
            N::InstanceVariableReadNode { .. } => {
                let s = self.sym(v.as_instance_variable_read_node().unwrap().name().as_slice());
                self.defined_inst(DefinedKind::Ivar(s))
            }
            N::GlobalVariableReadNode { .. } => {
                let s = self.sym(v.as_global_variable_read_node().unwrap().name().as_slice());
                self.defined_inst(DefinedKind::Gvar(s))
            }
            N::BackReferenceReadNode { .. } | N::NumberedReferenceReadNode { .. } => {
                // "global-variable" when the match group exists.
                let x = self.expr(v);
                let res = self.reg();
                let (a, b, j) = (self.nb(), self.nb(), self.nb());
                self.branch(x, a, b);
                self.goto(a);
                let s = lit(self, "global-variable");
                self.mv(res, s);
                self.jump(j);
                self.goto(b);
                self.emit(Inst::Nil(res));
                self.jump(j);
                self.goto(j);
                res
            }
            N::ClassVariableReadNode { .. } => {
                let s = self.sym(v.as_class_variable_read_node().unwrap().name().as_slice());
                self.defined_inst(DefinedKind::Cvar(s))
            }
            N::ConstantReadNode { .. } => {
                let s = self.sym(v.as_constant_read_node().unwrap().name().as_slice());
                self.defined_inst(DefinedKind::Const(ConstBase::Lexical, s))
            }
            N::ConstantPathNode { .. } => {
                let c = v.as_constant_path_node().unwrap();
                let name = self.sym(c.name().map(|x| x.as_slice()).unwrap_or(b"?"));
                match c.parent() {
                    None => self.defined_inst(DefinedKind::Const(ConstBase::Top, name)),
                    Some(p) => self.defined_guarded(&p, move |s, r| s.defined_inst(DefinedKind::Const(ConstBase::Scoped(r), name))),
                }
            }
            N::CallNode { .. } => {
                let c = v.as_call_node().unwrap();
                let name = self.sym(c.name().as_slice());
                match c.receiver() {
                    None => self.defined_inst(DefinedKind::Method(None, name)),
                    Some(r) => self.defined_guarded(&r, move |s, r| s.defined_inst(DefinedKind::Method(Some(r), name))),
                }
            }
            N::ArrayNode { .. } => {
                // nil when any element is not defined
                let res = self.reg();
                let (nil_b, j) = (self.nb(), self.nb());
                for el in v.as_array_node().unwrap().elements().iter() {
                    let e = match el.as_splat_node().and_then(|s| s.expression()) {
                        Some(x) => x,
                        None => el,
                    };
                    let d = self.defined(&e);
                    let next = self.nb();
                    self.branch(d, next, nil_b);
                    self.goto(next);
                }
                let s = lit(self, "expression");
                self.mv(res, s);
                self.jump(j);
                self.goto(nil_b);
                self.emit(Inst::Nil(res));
                self.jump(j);
                self.goto(j);
                res
            }
            N::YieldNode { .. } => self.defined_inst(DefinedKind::Yield),
            N::SuperNode { .. } | N::ForwardingSuperNode { .. } => self.defined_inst(DefinedKind::Super),
            _ => lit(self, "expression"),
        }
    }

    fn defined_inst(&mut self, what: DefinedKind) -> Reg {
        let d = self.reg();
        self.emit(Inst::Defined { dst: d, what });
        d
    }

    /// Evaluate `sub` (the receiver/scope of a `defined?` operand) with
    /// exceptions turned into nil; a nil-safe check that it is itself defined
    /// is approximated by rescuing errors while evaluating it.
    fn defined_guarded(&mut self, sub: &Node<'pr>, k: impl FnOnce(&mut Self, Reg) -> Reg) -> Reg {
        let outer = self.t().handler;
        let res = self.reg();
        let h = self.nb_h(outer);
        let join = self.nb_h(outer);
        self.enter_region(Some(h));
        let inner_ok = self.defined(sub);
        let (go, no) = (self.nb(), self.nb());
        self.branch(inner_ok, go, no);
        self.goto(no);
        self.emit(Inst::Nil(res));
        self.jump(join);
        self.goto(go);
        let r = self.expr(sub);
        self.t().handler = outer;
        let v = k(self, r);
        self.mv(res, v);
        self.jump(join);
        self.goto(h);
        let e = self.reg();
        self.emit(Inst::ExcTake(e));
        let nil = self.nil();
        self.emit(Inst::ErrinfoSet { src: nil });
        self.emit(Inst::Nil(res));
        self.jump(join);
        self.goto(join);
        res
    }

    // ------------------------------------------------------------------
    // pattern matching

    /// Start a pattern match on `v`. `single`: one pattern (`=>`, or
    /// `case/in` with one clause and no else), so failures record CRuby's
    /// detailed message.
    fn pm_begin(&mut self, v: Reg, single: bool) {
        let msg = self.reg();
        let key = self.reg();
        let matchee = self.reg();
        let cache = self.reg();
        self.emit(Inst::Nil(msg));
        self.emit(Inst::Nil(key));
        self.emit(Inst::Nil(matchee));
        self.emit(Inst::Nil(cache));
        self.pm.push(Pm { top: v, single, msg, key, matchee, cache });
    }

    fn case_in(&mut self, n: &Node<'pr>) -> Reg {
        let c = n.as_case_match_node().unwrap();
        let v = self.opt_expr(c.predicate());
        let group = if self.coverage.is_some() { self.coverage_branch("case", n.location()) } else { None };
        let res = self.reg();
        let join = self.nb();
        let single = c.conditions().len() == 1 && c.else_clause().is_none();
        self.pm_begin(v, single);
        for (index, i) in c.conditions().iter().enumerate() {
            let Some(i) = i.as_in_node() else { continue };
            let next = self.nb();
            let mut p = i.pattern();
            let mut guard: Option<(Node<'pr>, bool)> = None;
            if let Some(g) = p.as_if_node() {
                guard = Some((g.predicate(), false));
                p = g.statements().and_then(|s| s.body().first()).unwrap_or(p);
            } else if let Some(g) = p.as_unless_node() {
                guard = Some((g.predicate(), true));
                p = g.statements().and_then(|s| s.body().first()).unwrap_or(p);
            }
            self.pat(&p, v, next);
            if let Some((g, neg)) = guard {
                let t = self.expr(&g);
                let t = if neg {
                    let r = self.reg();
                    self.emit(Inst::Not { dst: r, src: t });
                    r
                } else {
                    t
                };
                self.pcheck(t, next, |s| s.pmsg(b"guard clause does not return true", vec![]));
            }
            if group.is_some() {
                self.coverage_arm(group, index as u32, "in", i.statements().as_ref());
            }
            let r = self.stmts(i.statements());
            self.mv(res, r);
            self.jump(join);
            self.goto(next);
        }
        if group.is_some() {
            self.coverage_arm(group, c.conditions().len() as u32, "else", c.else_clause().and_then(|e| e.statements()).as_ref());
        }
        match c.else_clause() {
            Some(e) => {
                self.pm.pop();
                let r = self.stmts(e.statements());
                self.mv(res, r);
            }
            None => {
                self.no_match(v);
                self.emit(Inst::Nil(res));
            }
        }
        self.jump(join);
        self.goto(join);
        res
    }

    /// Raise NoMatchingPattern(Key)Error for the innermost match and pop it.
    fn no_match(&mut self, v: Reg) {
        let pm = self.pm.pop().unwrap();
        if !pm.single {
            let e = self.const_top(b"NoMatchingPatternError");
            let s = self.send(v, b"inspect", vec![]);
            self.fsend(b"raise", vec![e, s]);
            return;
        }
        let k = self.const_top(b"Kernel");
        let f = self.strv(b"%p: %s", false);
        let m = self.send(k, b"format", vec![f, v, pm.msg]);
        let (kb, pb, j) = (self.nb(), self.nb(), self.nb());
        let isnil = self.reg();
        self.emit(Inst::IsNil { dst: isnil, src: pm.key });
        self.branch(isnil, pb, kb);
        self.goto(kb);
        let e = self.const_top(b"NoMatchingPatternKeyError");
        let (ks, ms) = (self.symv(b"key"), self.symv(b"matchee"));
        let h = self.reg();
        self.emit(Inst::Hash { dst: h, pairs: vec![ms, pm.matchee, ks, pm.key] });
        let name = self.sym(b"new");
        let x = self.reg();
        self.emit(Inst::Send { dst: x, recv: e, name, args: vec![m, h], blk: None, flags: CallFlags { kwargs: true, ..Default::default() } });
        self.fsend(b"raise", vec![x]);
        self.jump(j);
        self.goto(pb);
        let e = self.const_top(b"NoMatchingPatternError");
        self.fsend(b"raise", vec![e, m]);
        self.jump(j);
        self.goto(j);
    }

    fn pmsg(&mut self, fmt: &[u8], mut args: Vec<Reg>) -> Reg {
        let k = self.const_top(b"Kernel");
        let f = self.strv(fmt, false);
        args.insert(0, f);
        self.send(k, b"format", args)
    }

    /// Continue if `t` is truthy, else record the failure message (single
    /// pattern mode only) and go to `fail`.
    fn pcheck(&mut self, t: Reg, fail: BlockId, msg: impl FnOnce(&mut Self) -> Reg) {
        let single = self.pm.last().is_some_and(|p| p.single);
        if !single {
            return self.check(t, fail);
        }
        let (ok, bad) = (self.nb(), self.nb());
        self.branch(t, ok, bad);
        self.goto(bad);
        let m = msg(self);
        let dst = self.pm.last().unwrap().msg;
        self.mv(dst, m);
        self.jump(fail);
        self.goto(ok);
    }

    fn check(&mut self, t: Reg, fail: BlockId) {
        let ok = self.nb();
        self.branch(t, ok, fail);
        self.goto(ok);
    }

    fn pat_eqq(&mut self, k: Reg, v: Reg, fail: BlockId) {
        let t = self.send_internal(k, b"===", vec![v]);
        self.pcheck(t, fail, |s| s.pmsg(b"%p === %p does not return true", vec![k, v]));
    }

    fn pat_const(&mut self, c: Option<Node<'pr>>, v: Reg, fail: BlockId) {
        if let Some(c) = c {
            let k = self.expr(&c);
            self.pat_eqq(k, v, fail);
        }
    }

    fn respond(&mut self, v: Reg, m: &[u8], fail: BlockId) {
        let s = self.symv(m);
        let t = self.send(v, b"respond_to?", vec![s]);
        let fmt = format!("%p does not respond to #{}", String::from_utf8_lossy(m));
        self.pcheck(t, fail, |s| s.pmsg(fmt.as_bytes(), vec![v]));
    }

    /// `v.deconstruct`, checked to be an Array; cached for the case value.
    fn deconstruct(&mut self, v: Reg, fail: BlockId) -> Reg {
        self.respond(v, b"deconstruct", fail);
        let cache = self.pm.last().filter(|p| p.top == v).map(|p| p.cache);
        let res = self.reg();
        let (calc, j) = (self.nb(), self.nb());
        if let Some(c) = cache {
            let hit = self.nb();
            let isnil = self.reg();
            self.emit(Inst::IsNil { dst: isnil, src: c });
            self.branch(isnil, calc, hit);
            self.goto(hit);
            self.mv(res, c);
            self.jump(j);
        } else {
            self.jump(calc);
        }
        self.goto(calc);
        let d = self.send(v, b"deconstruct", vec![]);
        self.type_check(d, b"Array", b"deconstruct must return Array");
        self.mv(res, d);
        if let Some(c) = cache {
            self.mv(c, d);
        }
        self.jump(j);
        self.goto(j);
        res
    }

    fn type_check(&mut self, d: Reg, cls: &[u8], msg: &[u8]) {
        let k = self.const_top(cls);
        let t = self.send(k, b"===", vec![d]);
        let (ok, bad) = (self.nb(), self.nb());
        self.branch(t, ok, bad);
        self.goto(bad);
        let e = self.const_top(b"TypeError");
        let m = self.strv(msg, false);
        self.fsend(b"raise", vec![e, m]);
        self.jump(ok);
        self.goto(ok);
    }

    fn pat(&mut self, p: &Node<'pr>, v: Reg, fail: BlockId) {
        use Node as N;
        match p {
            N::ArrayPatternNode { .. } => {
                let a = p.as_array_pattern_node().unwrap();
                self.pat_const(a.constant(), v, fail);
                let d = self.deconstruct(v, fail);
                let (pre, post) = (a.requireds().len() as i64, a.posts().len() as i64);
                let rest = a.rest();
                let len = self.send(d, b"length", vec![]);
                let k = self.int(pre + post);
                // A trailing comma introduces an implicit, unnamed rest.
                let has_rest = rest.is_some();
                let t = self.send(len, if has_rest { b">=" } else { b"==" }, vec![k]);
                let fmt: &[u8] = if has_rest { b"%p length mismatch (given %p, expected %p+)" } else { b"%p length mismatch (given %p, expected %p)" };
                self.pcheck(t, fail, |s| s.pmsg(fmt, vec![d, len, k]));
                for (i, s) in a.requireds().iter().enumerate() {
                    let k = self.int(i as i64);
                    let e = self.send(d, b"[]", vec![k]);
                    self.pat(&s, e, fail);
                }
                if let Some(Some(t)) = rest.as_ref().and_then(|r| r.as_splat_node()).map(|s| s.expression()) {
                    let lo = self.int(pre);
                    let hi = self.int(-(post + 1));
                    let rg = self.reg();
                    self.emit(Inst::Range { dst: rg, lo, hi, exclusive: false });
                    let s = self.send(d, b"[]", vec![rg]);
                    self.pat(&t, s, fail);
                }
                for (j, s) in a.posts().iter().enumerate() {
                    let k = self.int(-(post - j as i64));
                    let e = self.send(d, b"[]", vec![k]);
                    self.pat(&s, e, fail);
                }
            }
            N::FindPatternNode { .. } => {
                let f = p.as_find_pattern_node().unwrap();
                self.pat_const(f.constant(), v, fail);
                let d = self.deconstruct(v, fail);
                let n = f.requireds().len() as i64;
                let len = self.send(d, b"length", vec![]);
                let i = self.int(0);
                let l = self.nb();
                self.jump(l);
                self.goto(l);
                let nn = self.int(n);
                let limit = self.send(len, b"-", vec![nn]);
                let c = self.send(i, b"<=", vec![limit]);
                self.pcheck(c, fail, |s| s.pmsg(b"%p does not match to find pattern", vec![d]));
                let next = self.nb();
                // element failures inside the scan are not the final message
                let saved = self.pm.last().map(|p| p.single);
                if let Some(p) = self.pm.last_mut() {
                    p.single = false;
                }
                for (j, s) in f.requireds().iter().enumerate() {
                    let jj = self.int(j as i64);
                    let idx = self.send(i, b"+", vec![jj]);
                    let e = self.send(d, b"[]", vec![idx]);
                    self.pat(&s, e, next);
                }
                if let (Some(p), Some(s)) = (self.pm.last_mut(), saved) {
                    p.single = s;
                }
                if let Some(t) = f.left().expression() {
                    let z = self.int(0);
                    let rg = self.reg();
                    self.emit(Inst::Range { dst: rg, lo: z, hi: i, exclusive: true });
                    let s = self.send(d, b"[]", vec![rg]);
                    self.assign(&t, s);
                }
                if let Some(t) = f.right().expression() {
                    let nn = self.int(n);
                    let st = self.send(i, b"+", vec![nn]);
                    let hi = self.int(-1);
                    let rg = self.reg();
                    self.emit(Inst::Range { dst: rg, lo: st, hi, exclusive: false });
                    let s = self.send(d, b"[]", vec![rg]);
                    self.assign(&t, s);
                }
                let done = self.nb();
                self.jump(done);
                self.goto(next);
                let one = self.int(1);
                let i2 = self.send(i, b"+", vec![one]);
                self.mv(i, i2);
                self.emit(Inst::Poll);
                self.jump(l);
                self.goto(done);
            }
            N::HashPatternNode { .. } => {
                let h = p.as_hash_pattern_node().unwrap();
                self.pat_const(h.constant(), v, fail);
                self.respond(v, b"deconstruct_keys", fail);
                let mut keys = vec![];
                for e in h.elements().iter() {
                    if let Some(a) = e.as_assoc_node() {
                        if let Some(s) = a.key().as_symbol_node() {
                            keys.push(s.unescaped().to_vec());
                        }
                    }
                }
                let rest = h.rest();
                let named_rest = rest.as_ref().and_then(|r| r.as_assoc_splat_node()).and_then(|a| a.value());
                let karg = if named_rest.is_some() {
                    self.nil()
                } else {
                    let ks: Vec<Reg> = keys.iter().map(|k| self.symv(k)).collect();
                    let a = self.reg();
                    self.emit(Inst::Array { dst: a, elems: ks });
                    a
                };
                let hv = self.send(v, b"deconstruct_keys", vec![karg]);
                self.type_check(hv, b"Hash", b"deconstruct_keys must return Hash");
                if h.elements().is_empty() && rest.is_none() {
                    let t = self.send(hv, b"empty?", vec![]);
                    self.pcheck(t, fail, |s| s.pmsg(b"%p is not empty", vec![hv]));
                }
                for e in h.elements().iter() {
                    let Some(a) = e.as_assoc_node() else {
                        self.unsup(&e);
                        continue;
                    };
                    let k = self.expr(&a.key());
                    let t = self.send(hv, b"key?", vec![k]);
                    let single = self.pm.last().is_some_and(|p| p.single);
                    if single {
                        let (ok, bad) = (self.nb(), self.nb());
                        self.branch(t, ok, bad);
                        self.goto(bad);
                        let m = self.pmsg(b"key not found: %p", vec![k]);
                        let pm = self.pm.last().unwrap();
                        let (dm, dk, dh) = (pm.msg, pm.key, pm.matchee);
                        self.mv(dm, m);
                        self.mv(dk, k);
                        self.mv(dh, hv);
                        self.jump(fail);
                        self.goto(ok);
                    } else {
                        self.check(t, fail);
                    }
                    let x = self.send(hv, b"[]", vec![k]);
                    let val = a.value();
                    let val = match val.as_implicit_node() {
                        Some(i) => i.value(),
                        None => val,
                    };
                    self.pat(&val, x, fail);
                }
                let has_nokw = rest.as_ref().is_some_and(|r| r.as_no_keywords_parameter_node().is_some());
                if named_rest.is_some() || has_nokw {
                    let ks: Vec<Reg> = keys.iter().map(|k| self.symv(k)).collect();
                    let r = self.send(hv, b"except", ks);
                    if let Some(t) = named_rest {
                        self.pat(&t, r, fail);
                    } else {
                        let t = self.send(r, b"empty?", vec![]);
                        self.pcheck(t, fail, |s| s.pmsg(b"rest of %p is not empty", vec![r]));
                    }
                }
            }
            N::AlternationPatternNode { .. } => {
                let a = p.as_alternation_pattern_node().unwrap();
                let (alt, ok) = (self.nb(), self.nb());
                self.pat(&a.left(), v, alt);
                self.jump(ok);
                self.goto(alt);
                self.pat(&a.right(), v, fail);
                self.jump(ok);
                self.goto(ok);
            }
            N::CapturePatternNode { .. } => {
                let c = p.as_capture_pattern_node().unwrap();
                self.pat(&c.value(), v, fail);
                self.assign(&c.target().as_node(), v);
            }
            N::LocalVariableTargetNode { .. } => self.assign(p, v),
            N::SplatNode { .. } => {
                if let Some(t) = p.as_splat_node().unwrap().expression() {
                    self.assign(&t, v);
                }
            }
            N::PinnedVariableNode { .. } => {
                let x = self.expr(&p.as_pinned_variable_node().unwrap().variable());
                self.pat_eqq(x, v, fail);
            }
            N::PinnedExpressionNode { .. } => {
                let x = self.expr(&p.as_pinned_expression_node().unwrap().expression());
                self.pat_eqq(x, v, fail);
            }
            _ => {
                let x = self.expr(p);
                self.pat_eqq(x, v, fail);
            }
        }
    }
}

fn re_opts(i: bool, x: bool, m: bool, n: bool) -> u32 {
    (i as u32) | ((x as u32) << 1) | ((m as u32) << 2) | ((n as u32) << 5)
}
