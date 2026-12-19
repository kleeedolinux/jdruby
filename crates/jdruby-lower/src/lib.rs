//! Lowering from the Prism AST to JDRuby IR.
//!
//! `lower(source, opts)` parses with Prism (`jdruby-syntax`), runs the capture
//! analysis (`scope`), and builds one IR `Function` per scope (`lower`).
//! Constructs that are not supported yet produce a `Diagnostic`
//! ("jdruby: unsupported syntax: <node> at file:line") instead of code.
//!
//! Conventions the back end relies on (beyond the IR docs):
//! * `EnvGet/EnvSet.depth` counts lexical *function* hops (a block/lambda/for
//!   body whose own env is empty still counts as one hop).
//! * Env slots start out nil; register locals are explicitly set to nil at
//!   function entry.
//! * `Term::Throw` behaves like `Raise` with respect to handlers: it makes the
//!   non-local exit pending and goes to the current block's handler (so
//!   `ensure` handlers run via PendingSave/PendingRestore and rescue handlers
//!   see `ExcTake` yield UNDEF). Ensure bodies are inlined only before plain
//!   `Return`/`Jump` exits.
//! * `...` parameters: `Params{rest, kwrest, block, forward_all}` with slots
//!   named `*`, `**`, `&`; anonymous `*`/`**`/`&` use those names too.
//! * With both `splat` and `kwargs` flags, `args == [array, kwhash]`.

pub mod annot;
mod lower;
mod node_name;
mod scope;

pub use jdruby_syntax::{parse_errors, Diagnostic};
pub use node_name::node_name;

use jdruby_ir::{FuncKind, Program};

/// Preorder traversal of Prism's source tree. A flat list avoids borrowing
/// parser nodes across the boundary to Ripper, and preserves byte offsets.
pub fn syntax_nodes(source: &[u8], file: &str, line: i32) -> Vec<(&'static str, u32, u32, i32, u32, u32)> {
    use jdruby_syntax::prism::{self, Node, Visit};
    #[derive(Default)]
    struct Visitor {
        nodes: Vec<(&'static str, u32, u32, i32, u32, u32)>,
        depth: u32,
    }
    impl Visitor {
        fn record(&mut self, node: Node<'_>) {
            let loc = node.location();
            let name = node_name(&node).trim_end_matches("Node");
            self.nodes.push((name, loc.start(), loc.end(), loc.start_line(), loc.start_column(), self.depth));
        }

        // Prism's generated visitor enters nodes reached through Node or
        // NodeList, but calls the typed handlers directly for fields with
        // one possible type. Preserve those intermediate nodes as well.
        fn typed(&mut self, node: Node<'_>) -> bool {
            let loc = node.location();
            let name = node_name(&node).trim_end_matches("Node");
            if self.nodes.last().is_some_and(|n| n.0 == name && n.1 == loc.start() && n.2 == loc.end()) {
                return false;
            }
            self.record(node);
            true
        }
    }
    macro_rules! typed_branch {
        ($visit:ident, $kind:ident) => {
            fn $visit(&mut self, node: &prism::$kind<'pr>) {
                let added = self.typed(node.as_node());
                self.depth += u32::from(added);
                prism::$visit(self, node);
                self.depth -= u32::from(added);
            }
        };
    }
    impl<'pr> Visit<'pr> for Visitor {
        typed_branch!(visit_statements_node, StatementsNode);
        typed_branch!(visit_arguments_node, ArgumentsNode);
        typed_branch!(visit_parameters_node, ParametersNode);
        fn visit_block_parameter_node(&mut self, node: &prism::BlockParameterNode<'pr>) {
            self.typed(node.as_node());
        }
        fn visit_rest_parameter_node(&mut self, node: &prism::RestParameterNode<'pr>) {
            self.typed(node.as_node());
        }
        fn visit_keyword_rest_parameter_node(&mut self, node: &prism::KeywordRestParameterNode<'pr>) {
            self.typed(node.as_node());
        }
        fn visit_branch_node_enter(&mut self, node: Node<'pr>) {
            self.record(node);
            self.depth += 1;
        }
        fn visit_branch_node_leave(&mut self) {
            self.depth -= 1;
        }
        fn visit_leaf_node_enter(&mut self, node: Node<'pr>) {
            self.record(node);
        }
    }
    let opts = prism::Options::default().filepath(file).version(prism::Version::CRuby4_0).line(line).main_script(true).build();
    let result = prism::parse_with_options(source, &opts);
    let mut visitor = Visitor::default();
    visitor.visit(&result.node());
    visitor.nodes
}

/// Lexical context of a yield in eval source. The nearest non-block
/// scope determines whether there is a method to yield from at all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EvalYield {
    #[default]
    Method,
    OutsideMethod,
    Isolated,
}

#[derive(Clone, Debug, Default)]
pub struct LowerOptions {
    pub file: String,
    pub is_eval: bool,
    /// For `eval` with a binding: local names of the enclosing scopes,
    /// outermost first. A local found in `outer_scope[k]` is accessed with
    /// `EnvGet{depth: hops + (len - k), slot: index}`.
    pub outer_scope: Option<Vec<Vec<String>>>,
    /// Outermost scopes whose names can be parsed but whose values
    /// cannot be accessed by eval inside an isolated Proc.
    pub isolated_scopes: usize,
    pub eval_yield: EvalYield,
    /// First line number (eval with explicit line).
    pub line: i32,
    /// The program's main script: defines `DATA` when the file has `__END__`.
    pub is_main: bool,
    /// Lazy relowering (cg22): `(symbols, def_spans, wanted functions)` of
    /// the first lowering; only the wanted method bodies are lowered.
    pub partial: Option<std::sync::Arc<(Vec<String>, Vec<(u32, u32, u32)>, Vec<u32>)>>,
    /// cg24: `def` bodies become stubs lowered on the first call
    /// (`Program::lazy`, `lower_def`).
    pub lazy: bool,
    /// Record `Program::def_starts` (`JDRUBY_LAZY_CHECK`).
    pub record_defs: bool,
}

/// Defs of lazily lowered files that stayed eager (endless, or a heredoc
/// opener on their first / last line).
pub static LAZY_EAGER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Defs shorter than this many source bytes stay eager (`JDRUBY_LAZY_MIN`,
/// default 0): a tiny body costs less HIR than the module a lazy lowering
/// creates when it is called.
/// yj8: `f(...)` forwards the hidden `*`/`**` without copying them at the
/// call site (`JDRUBY_FWD_DIRECT=0`: old Array+Splat / Hash+merge). Part of
/// the HIR cache key (driver.rs hir_cache_key).
pub fn fwd_direct() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_FWD_DIRECT").as_deref() != Ok("0"))
}
/// al1: `f(a, k: v)` passes keyword values flat + a marker Symbol, no Hash
/// (runtime args.rs kwflat_names). JDRUBY_KWFLAT=0: always a Hash.
pub fn kwflat_on() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_KWFLAT").as_deref() != Ok("0"))
}
/// al2: flat keywords for `yield k: v` (JDRUBY_KWFLAT_YIELD=0: a Hash).
pub fn kwflat_yield_on() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_KWFLAT_YIELD").as_deref() != Ok("0"))
}
/// al2: flat keywords for `X.new(k: v)` (core Class#new passes them on to
/// initialize; other `new`s get the Hash in invoke). JDRUBY_KWFLAT_NEW=0: off.
pub fn kwflat_new_on() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_KWFLAT_NEW").as_deref() != Ok("0"))
}
/// al3: `f(a, *x)` / `f(a, ...)` pass the lead args + the splat operand
/// (CallFlags::lead) instead of a combined Array. JDRUBY_SPLAT_LEAD=0: old.
pub fn splat_lead_on() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_SPLAT_LEAD").as_deref() != Ok("0"))
}
/// al3: `"#{x}"` starts from a frozen (interned) empty literal, not a new
/// String per evaluation. JDRUBY_INTERP_FROZEN=0: old.
pub fn interp_frozen_on() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_INTERP_FROZEN").as_deref() != Ok("0"))
}
/// al3: `'lit'.freeze` / `-'lit'` start from the interned frozen literal.
/// JDRUBY_LIT_FREEZE=0: old (a new String, then the send).
pub fn lit_freeze_on() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_LIT_FREEZE").as_deref() != Ok("0"))
}
/// al3 lowering switches, for the HIR cache key (driver.rs hir_cache_key).
pub fn al3_lower_bits() -> usize {
    splat_lead_on() as usize | (interp_frozen_on() as usize) << 1 | (lit_freeze_on() as usize) << 2
}
pub fn lazy_min() -> usize {
    static T: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_LAZY_MIN").ok().and_then(|v| v.parse().ok()).unwrap_or(0))
}

/// Lowers the body of lazy def `d` of the file whose source is `src` (cg24):
/// parses only the def's bytes, placed at their line and column, after the
/// file's encoding / `frozen_string_literal` magic comments. The program's
/// entry is the method's function (its top level only defines it and never
/// runs).
pub fn lower_def(src: &[u8], file: &str, d: &jdruby_ir::LazyDef) -> Result<Program, Vec<Diagnostic>> {
    let (s, e) = (d.start as usize, d.end as usize);
    if e > src.len() || s >= e {
        return Err(vec![Diagnostic::new(file, d.line.max(1) as u32, 0, "lazy def: source range out of bounds".to_string())]);
    }
    let mut text: Vec<u8> = Vec::with_capacity(e - s + d.col as usize + 64);
    let mut k = 0i32;
    if let Some(enc) = magic_encoding(src) {
        text.extend_from_slice(format!("# encoding: {enc}\n").as_bytes());
        k += 1;
    }
    if let Some(f) = magic_fsl(src) {
        text.extend_from_slice(format!("# frozen_string_literal: {f}\n").as_bytes());
        k += 1;
    }
    text.resize(text.len() + d.col as usize, b' ');
    let off_base = s as i64 - text.len() as i64;
    text.extend_from_slice(&src[s..e]);
    text.push(b'\n');
    let po = jdruby_syntax::ParseOpts { partial: false, scopes: vec![], line: d.line - k };
    let pr = jdruby_syntax::parse_with(&text, file, &po)?;
    let root = pr.node();
    let caps = scope::analyze(&root);
    let mut l = lower::Lower::new(file, caps, vec![]);
    l.src = &text;
    l.off_base = off_base;
    l.src_enc = magic_encoding(&text).filter(|e| !e.eq_ignore_ascii_case("utf-8"));
    let typed = magic_typed(src);
    l.sigs = if typed { annot::scan_sigs(&text, po.line.max(1) as u32) } else { Default::default() };
    if typed && po.line < 1 {
        // scan_sigs numbers from line 1 at least: renumber
        l.sigs = annot::scan_sigs(&text, 1).into_iter().map(|(ln, s)| ((ln as i32 - 1 + po.line) as u32, s)).collect();
    }
    if let Some(sg) = d.sig.as_ref().filter(|_| typed) {
        l.sigs.insert(d.line.max(1) as u32, (**sg).clone());
    }
    l.set_pending_hints(d.hints);
    l.fsl_mutable = magic_fsl(src) == Some(false);
    l.fsl_force = FROZEN_STRING_LITERAL.load(std::sync::atomic::Ordering::Relaxed) == 1 && !l.fsl_mutable;
    let top = l.program(&root, FuncKind::Top, None);
    if !l.errs.is_empty() {
        return Err(l.errs);
    }
    let mut p = l.prog;
    // the method: the function the top level defines first
    let m = p.funcs[top.0 as usize].blocks.iter().flat_map(|b| b.insts.iter()).find_map(|i| match i {
        jdruby_ir::Inst::DefMethod { func, .. } | jdruby_ir::Inst::DefSingletonMethod { func, .. } => Some(*func),
        _ => None,
    });
    let Some(m) = m else {
        return Err(vec![Diagnostic::new(file, d.line.max(1) as u32, 0, "lazy def: the slice defines no method".to_string())]);
    };
    // never runs: no need to keep its body
    p.funcs[top.0 as usize].blocks = vec![jdruby_ir::Block { insts: vec![jdruby_ir::Inst::Nil(0)], term: jdruby_ir::Term::Return(0), handler: None }];
    p.funcs[top.0 as usize].nregs = p.funcs[top.0 as usize].nregs.max(1);
    p.entry = Some(m);
    Ok(p)
}

/// Prism warnings that CRuby shows without `-w`.
const DEFAULT_WARNINGS: &[&str] = &[
    "END in method; use at_exit",
    "in conditional, should be ==",
    "is duplicated and overwritten",
    "regex literal in condition",
    "is too big for a number variable",
];

/// `# -*- coding: x -*-` / `# encoding: x` on the first line (or the second
/// after a shebang).
fn magic_encoding(src: &[u8]) -> Option<String> {
    let mut lines = src.split(|&c| c == b'\n');
    let first = lines.next()?;
    let cands: Vec<&[u8]> = if first.starts_with(b"#!") { lines.next().into_iter().collect() } else { vec![first] };
    for l in cands {
        let s = String::from_utf8_lossy(l);
        let t = s.trim_start();
        if !t.starts_with('#') {
            continue;
        }
        let lower = t.to_ascii_lowercase();
        if let Some(p) = lower.find("coding") {
            let rest = &t[p + 6..];
            let rest = rest.strip_prefix(':').or_else(|| rest.strip_prefix('=')).map(|r| r.trim_start())?;
            let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_' || *c == '.').collect();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    None
}

/// Process default for string literals without a `frozen_string_literal`
/// magic comment (CLI `--enable-/--disable-frozen-string-literal`):
/// 0 = chilled (Ruby 4.0 default), 1 = frozen, 2 = plain mutable (the
/// runtime skips the chilled bit; set by the driver).
pub static FROZEN_STRING_LITERAL: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// cg26: `# jdruby: typed` among the leading comment lines: the file's `#:`
/// signatures are checked (TypeError) and typed versions are built. Without
/// it signatures are comments, as on CRuby (gems violate their own RBS:
/// zeitwerk 2.8.3). `JDRUBY_SIG_ALL=1` checks every file (old behaviour).
pub fn magic_typed(src: &[u8]) -> bool {
    static ALL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ALL.get_or_init(|| std::env::var("JDRUBY_SIG_ALL").as_deref() == Ok("1")) {
        return true;
    }
    for l in src.split(|&c| c == b'\n') {
        let s = String::from_utf8_lossy(l);
        let t = s.trim();
        if t.is_empty() {
            continue;
        }
        if !t.starts_with('#') {
            break;
        }
        let c = t.trim_start_matches('#').trim();
        if c.strip_prefix("jdruby:").is_some_and(|r| r.trim() == "typed") {
            return true;
        }
    }
    false
}

/// `# frozen_string_literal: true|false` among the leading comment lines.
fn magic_fsl(src: &[u8]) -> Option<bool> {
    let mut r = None;
    for l in src.split(|&c| c == b'\n') {
        let s = String::from_utf8_lossy(l);
        let t = s.trim();
        if t.is_empty() {
            continue;
        }
        if !t.starts_with('#') {
            break;
        }
        let low = t.to_ascii_lowercase().replace('-', "_");
        if let Some(p) = low.find("frozen_string_literal") {
            let rest = low[p + 21..].trim_start();
            if let Some(v) = rest.strip_prefix(':') {
                let v = v.trim_start();
                if v.starts_with("true") {
                    r = Some(true);
                } else if v.starts_with("false") {
                    r = Some(false);
                }
            }
        }
    }
    r
}

/// compat10: `break` / `next` / `redo` that no loop or block encloses inside a method or a
/// class/module body: "Invalid break" & co, a SyntaxError of the whole program as CRuby's
/// compile step reports it (also when the def body itself is lowered lazily later).
fn invalid_jumps(root: &jdruby_syntax::prism::Node<'_>, file: &str) -> Vec<Diagnostic> {
    use jdruby_syntax::prism;
    struct V<'f> {
        loops: u32,
        strict: bool,
        file: &'f str,
        errs: Vec<Diagnostic>,
    }
    impl V<'_> {
        fn scoped(&mut self, strict: bool, loops: u32, f: impl FnOnce(&mut Self)) {
            let (s, l) = (self.strict, self.loops);
            self.strict = strict;
            self.loops = loops;
            f(self);
            self.strict = s;
            self.loops = l;
        }
        fn check(&mut self, loc: prism::Location<'_>, what: &str) {
            if self.strict && self.loops == 0 {
                let line = loc.start_line().max(1) as u32;
                self.errs.push(Diagnostic::new(self.file, line, loc.start_column(), format!("Invalid {}", what)));
            }
        }
    }
    impl<'pr> prism::Visit<'pr> for V<'_> {
        fn visit_def_node(&mut self, n: &prism::DefNode<'pr>) {
            self.scoped(true, 0, |v| prism::visit_def_node(v, n));
        }
        fn visit_class_node(&mut self, n: &prism::ClassNode<'pr>) {
            self.scoped(true, 0, |v| prism::visit_class_node(v, n));
        }
        fn visit_module_node(&mut self, n: &prism::ModuleNode<'pr>) {
            self.scoped(true, 0, |v| prism::visit_module_node(v, n));
        }
        fn visit_singleton_class_node(&mut self, n: &prism::SingletonClassNode<'pr>) {
            self.scoped(true, 0, |v| prism::visit_singleton_class_node(v, n));
        }
        fn visit_block_node(&mut self, n: &prism::BlockNode<'pr>) {
            let l = self.loops + 1;
            self.scoped(self.strict, l, |v| prism::visit_block_node(v, n));
        }
        fn visit_lambda_node(&mut self, n: &prism::LambdaNode<'pr>) {
            let l = self.loops + 1;
            self.scoped(self.strict, l, |v| prism::visit_lambda_node(v, n));
        }
        fn visit_post_execution_node(&mut self, n: &prism::PostExecutionNode<'pr>) {
            let l = self.loops + 1;
            self.scoped(self.strict, l, |v| prism::visit_post_execution_node(v, n));
        }
        fn visit_while_node(&mut self, n: &prism::WhileNode<'pr>) {
            let l = self.loops + 1;
            self.scoped(self.strict, l, |v| prism::visit_while_node(v, n));
        }
        fn visit_until_node(&mut self, n: &prism::UntilNode<'pr>) {
            let l = self.loops + 1;
            self.scoped(self.strict, l, |v| prism::visit_until_node(v, n));
        }
        fn visit_for_node(&mut self, n: &prism::ForNode<'pr>) {
            let l = self.loops + 1;
            self.scoped(self.strict, l, |v| prism::visit_for_node(v, n));
        }
        fn visit_break_node(&mut self, n: &prism::BreakNode<'pr>) {
            self.check(n.location(), "break");
            prism::visit_break_node(self, n);
        }
        fn visit_next_node(&mut self, n: &prism::NextNode<'pr>) {
            self.check(n.location(), "next");
            prism::visit_next_node(self, n);
        }
        fn visit_redo_node(&mut self, n: &prism::RedoNode<'pr>) {
            self.check(n.location(), "redo");
            prism::visit_redo_node(self, n);
        }
    }
    let mut v = V { loops: 0, strict: false, file, errs: Vec::new() };
    prism::Visit::visit(&mut v, root);
    v.errs
}

pub fn lower(source: &[u8], opts: &LowerOptions) -> Result<Program, Vec<Diagnostic>> {
    lower_inner(source, opts, None, None)
}

/// Compile every body now, including uncalled methods. The plan's points
/// refer to the resulting, unoptimised IR and are not stored in the HIR cache.
pub fn lower_covered(source: &[u8], opts: &LowerOptions, modes: jdruby_ir::coverage::Modes) -> Result<(Program, jdruby_ir::coverage::Plan), Vec<Diagnostic>> {
    let mut plan = jdruby_ir::coverage::Plan { modes, ..Default::default() };
    let p = lower_inner(source, opts, Some(&mut plan), None)?;
    Ok((p, plan))
}

/// Report outer accesses as (binding depth, slot, is_write), or None for
/// yield. Even an eval rejected by the isolation check affects future
/// attempts to share a Proc.
pub fn lower_eval(
    source: &[u8], opts: &LowerOptions, plan: Option<&mut jdruby_ir::coverage::Plan>, accesses: &mut Vec<Option<(usize, usize, bool)>>,
) -> Result<Program, Vec<Diagnostic>> {
    debug_assert!(opts.is_eval);
    lower_inner(source, opts, plan, Some(accesses))
}

fn lower_inner(
    source: &[u8], opts: &LowerOptions, plan: Option<&mut jdruby_ir::coverage::Plan>, accesses: Option<&mut Vec<Option<(usize, usize, bool)>>>,
) -> Result<Program, Vec<Diagnostic>> {
    let po = jdruby_syntax::ParseOpts { partial: opts.is_eval, scopes: opts.outer_scope.clone().unwrap_or_default(), line: if opts.line == 0 && !opts.is_eval { 1 } else { opts.line } };
    let pr = jdruby_syntax::parse_with(source, &opts.file, &po)?;
    let root = pr.node();
    if opts.partial.is_none() {
        let bad = invalid_jumps(&root, &opts.file);
        if !bad.is_empty() {
            return Err(bad);
        }
    }
    let mut caps = scope::analyze(&root);
    if opts.is_main {
        // TOPLEVEL_BINDING can be read by a required file, even when the
        // main script never refers to the constant itself.
        caps.full_env.insert(scope::key(&root, scope::K_PROGRAM));
    }
    let mut l = lower::Lower::new(&opts.file, caps, opts.outer_scope.clone().unwrap_or_default());
    l.isolated_scopes = opts.isolated_scopes;
    l.eval_yield = opts.eval_yield;
    l.eval_accesses = accesses.as_ref().map(|_| Vec::new());
    l.src = source;
    // cg29: also under an eval binding: a def body never sees the outer
    // locals (scope gate), so its slice lowers alone (the driver decides)
    l.lazy = opts.lazy && plan.is_none();
    if let Some(p) = plan.as_ref() {
        l.enable_coverage(p.modes);
    }
    l.record_defs = opts.record_defs;
    let kind = if opts.is_eval { FuncKind::Eval } else { FuncKind::Top };
    let data = if opts.is_main && !opts.is_eval { pr.data_offset() } else { None };
    // CRuby prints these at compile time unless $VERBOSE is nil (default level).
    // the others are verbose level: printed only when $VERBOSE is true (-w)
    l.warnings = pr.warnings().into_iter().map(|d| (format!("{}:{}: warning: {}", d.file, d.line, d.message), !DEFAULT_WARNINGS.iter().any(|w| d.message.contains(w)))).collect();
    l.src_enc = magic_encoding(source).filter(|e| !e.eq_ignore_ascii_case("utf-8"));
    // cg26: `#:` signatures are checked only in files that opt in (main 25070)
    l.sigs = if magic_typed(source) { annot::scan_sigs(source, po.line.max(1) as u32) } else { Default::default() };
    if let Some(pa) = &opts.partial {
        let (syms, spans, want) = &**pa;
        // the same symbol table as the first lowering (interning is by
        // position): every symbol id comes out the same
        l.prog.symbols = syms.clone();
        let mut w = want.clone();
        w.sort_unstable();
        l.partial = Some((w, spans.iter().map(|&(f, nf, ns)| (f, (nf, ns))).collect()));
    }
    l.fsl_mutable = magic_fsl(source) == Some(false);
    l.fsl_force = FROZEN_STRING_LITERAL.load(std::sync::atomic::Ordering::Relaxed) == 1 && !l.fsl_mutable;
    let id = l.program(&root, kind, data);
    l.prog.entry = Some(id);
    if let (Some(out), Some(slots)) = (accesses, l.eval_accesses.take()) {
        out.extend(slots);
    }
    if !l.errs.is_empty() {
        return Err(l.errs);
    }
    if let Some(p) = plan {
        *p = l.take_coverage();
    }
    Ok(l.prog)
}

#[cfg(test)]
mod tests;
