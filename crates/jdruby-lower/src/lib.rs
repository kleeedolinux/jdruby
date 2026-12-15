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

mod lower;
mod node_name;
mod scope;

pub use jdruby_syntax::Diagnostic;
pub use node_name::node_name;

use jdruby_ir::{FuncKind, Program};

#[derive(Clone, Debug, Default)]
pub struct LowerOptions {
    pub file: String,
    pub is_eval: bool,
    /// For `eval` with a binding: local names of the enclosing scopes,
    /// outermost first. A local found in `outer_scope[k]` is accessed with
    /// `EnvGet{depth: hops + (len - k), slot: index}`.
    pub outer_scope: Option<Vec<Vec<String>>>,
    /// First line number (eval with explicit line).
    pub line: i32,
    /// The program's main script: defines `DATA` when the file has `__END__`.
    pub is_main: bool,
}

/// Prism warnings that CRuby shows without `-w`.
const DEFAULT_WARNINGS: &[&str] = &["END in method; use at_exit", "in conditional, should be ==", "is duplicated and overwritten"];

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

/// Sorted, deduplicated line numbers of every `Line` op in `p` (all functions: the
/// script body, methods, blocks): the "executable lines" Coverage's lines mode reports
/// as 0 before they run (for the loader's script-loaded hook).
pub fn executable_lines(p: &Program) -> Vec<u32> {
    let mut v: Vec<u32> = p
        .funcs
        .iter()
        .flat_map(|f| f.blocks.iter())
        .flat_map(|b| b.insts.iter())
        .filter_map(|i| if let jdruby_ir::Inst::Line(l) = i { Some(*l) } else { None })
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

pub fn lower(source: &[u8], opts: &LowerOptions) -> Result<Program, Vec<Diagnostic>> {
    let po = jdruby_syntax::ParseOpts { partial: opts.is_eval, scopes: opts.outer_scope.clone().unwrap_or_default(), line: opts.line };
    let pr = jdruby_syntax::parse_with(source, &opts.file, &po)?;
    let root = pr.node();
    let caps = scope::analyze(&root);
    let mut l = lower::Lower::new(&opts.file, caps, opts.outer_scope.clone().unwrap_or_default());
    let kind = if opts.is_eval { FuncKind::Eval } else { FuncKind::Top };
    let data = if opts.is_main && !opts.is_eval { pr.data_offset() } else { None };
    // CRuby prints these at compile time unless $VERBOSE is nil (default level).
    l.warnings = pr.warnings().into_iter().filter(|d| DEFAULT_WARNINGS.iter().any(|w| d.message.contains(w))).map(|d| format!("{}:{}: warning: {}", d.file, d.line, d.message)).collect();
    l.src_enc = magic_encoding(source).filter(|e| !e.eq_ignore_ascii_case("utf-8"));
    let id = l.program(&root, kind, data);
    l.prog.entry = Some(id);
    if !l.errs.is_empty() {
        return Err(l.errs);
    }
    Ok(l.prog)
}

#[cfg(test)]
mod tests;
