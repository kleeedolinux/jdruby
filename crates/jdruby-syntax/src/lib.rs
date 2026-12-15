//! Ruby parsing (Prism) and diagnostics.
//!
//! Thin wrapper around the official Prism parser (`ruby-prism`): parses with
//! Ruby 4.0 syntax and turns Prism errors into `Diagnostic`s formatted like
//! CRuby syntax errors (`file:line: message`).

pub use ruby_prism as prism;

use std::fmt;

/// A compile-time error (syntax error, or an unsupported construct reported
/// by a later phase).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub file: String,
    pub line: u32,
    /// 0-based byte column.
    pub column: u32,
    pub message: String,
}

impl Diagnostic {
    pub fn new(file: &str, line: u32, column: u32, message: impl Into<String>) -> Self {
        Diagnostic { file: file.to_string(), line, column, message: message.into() }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.file, self.line, self.message)
    }
}

/// Formats a list of syntax diagnostics the way CRuby reports a SyntaxError.
pub fn format_syntax_errors(diags: &[Diagnostic]) -> String {
    let mut s = String::new();
    if let Some(d) = diags.first() {
        s.push_str(&format!("{}: syntax error{} found (SyntaxError)\n", d.file, if diags.len() > 1 { "s" } else { "" }));
    }
    for d in diags {
        s.push_str(&format!("{}\n", d));
    }
    s
}

/// Successful parse. Owns the Prism parser state; the AST borrows `source`.
pub struct ParseResult<'a> {
    // Field order matters: `result` must drop before `_opts`.
    result: prism::ParseResult<'a>,
    _opts: Box<prism::ParseOptions>,
    pub file: String,
}

impl<'a> ParseResult<'a> {
    pub fn node(&self) -> prism::Node<'_> {
        self.result.node()
    }
    pub fn prism(&self) -> &prism::ParseResult<'a> {
        &self.result
    }
    /// `# frozen_string_literal: true`
    pub fn frozen_string_literals(&self) -> bool {
        self.result.frozen_string_literals()
    }
    /// Parser warnings (all levels; Prism's Rust API does not expose the level).
    pub fn warnings(&self) -> Vec<Diagnostic> {
        self.result
            .warnings()
            .map(|e| {
                let loc = e.location();
                Diagnostic::new(&self.file, loc.start_line().max(1) as u32, loc.start_column(), String::from_utf8_lossy(e.message()).into_owned())
            })
            .collect()
    }
    /// Byte offset of the text after `__END__` (the `DATA` contents).
    pub fn data_offset(&self) -> Option<usize> {
        self.result.data_loc().map(|l| {
            let s = l.as_slice();
            // data_loc covers `__END__\n...`; skip the marker line.
            let skip = s.iter().position(|&c| c == b'\n').map(|p| p + 1).unwrap_or(s.len());
            l.start() as usize + skip
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct ParseOpts {
    /// Parsing the argument of `eval`: allows top-level `yield`/`return`-like
    /// constructs that are only valid inside a method.
    pub partial: bool,
    /// Locals visible from an enclosing binding (outermost scope first).
    pub scopes: Vec<Vec<String>>,
    pub line: i32,
}

pub fn parse<'a>(source: &'a [u8], file: &str) -> Result<ParseResult<'a>, Vec<Diagnostic>> {
    parse_with(source, file, &ParseOpts { line: 1, ..Default::default() })
}

pub fn parse_with<'a>(source: &'a [u8], file: &str, o: &ParseOpts) -> Result<ParseResult<'a>, Vec<Diagnostic>> {
    let mut options = prism::Options::default()
        .filepath(file)
        .version(prism::Version::CRuby4_0)
        .line(if o.line == 0 { 1 } else { o.line });
    if o.partial {
        options = options.partial_script(true);
    } else {
        options = options.main_script(true);
    }
    if !o.scopes.is_empty() {
        // Prism treats the innermost given scope as the parsed code's own scope, so the
        // binding's scopes get an empty scope appended for the eval's new locals
        // (binding locals are then at depth >= 1, as the lowering expects).
        // anonymous parameters of the enclosing method (hidden locals "*", "**", "&")
        // allow forwarding them inside the eval'ed code: the flags apply to that scope
        // and every scope inside it (blocks), the eval's own scope included
        let (mut pos, mut kw, mut blk) = (false, false, false);
        let mut scopes: Vec<prism::Scope> = Vec::new();
        let flags = |pos: bool, kw: bool, blk: bool| {
            let mut fw = Vec::new();
            if pos {
                fw.push(prism::ScopeForwardingFlag::Positionals);
            }
            if kw {
                fw.push(prism::ScopeForwardingFlag::Keywords);
            }
            if blk {
                fw.push(prism::ScopeForwardingFlag::Block);
            }
            if pos && kw && blk {
                fw.push(prism::ScopeForwardingFlag::All);
            }
            fw
        };
        // (prism looks one scope out from the eval's own scope: eval directly in the
        // method body works; eval in a block inside it is not supported yet)
        for s in o.scopes.iter() {
            let has = |n: &str| s.iter().any(|x| x == n);
            (pos, kw, blk) = (has("*"), has("**"), has("&"));
            let locals = s.iter().filter(|n| !matches!(n.as_str(), "*" | "**" | "&" | "...")).map(|n| n.as_bytes().to_vec()).collect();
            scopes.push(prism::Scope::default().locals(locals).forwarding(flags(pos, kw, blk)));
        }
        let _ = (pos, kw, blk);
        scopes.push(prism::Scope::default());
        options = options.scopes(scopes);
    }
    let opts = Box::new(options.build());
    // SAFETY: `opts` is boxed (stable address) and outlives `result`, which is
    // dropped first (field declaration order).
    let result: prism::ParseResult<'a> = unsafe {
        let r = prism::parse_with_options(source, &*(opts.as_ref() as *const prism::ParseOptions));
        std::mem::transmute::<prism::ParseResult<'_>, prism::ParseResult<'a>>(r)
    };
    let errs: Vec<Diagnostic> = result
        .errors()
        .map(|e| {
            let loc = e.location();
            Diagnostic::new(file, loc.start_line().max(1) as u32, loc.start_column(), String::from_utf8_lossy(e.message()).into_owned())
        })
        .collect();
    if !errs.is_empty() {
        return Err(errs);
    }
    Ok(ParseResult { result, _opts: opts, file: file.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ok() {
        let r = parse(b"puts 1 + 2\n", "t.rb").unwrap();
        assert!(r.node().as_program_node().is_some());
    }

    #[test]
    fn syntax_error_has_location() {
        let e = parse(b"x = 1\ndef (\n", "t.rb").err().unwrap();
        assert!(e[0].to_string().starts_with("t.rb:2: "), "{}", e[0]);
    }

    #[test]
    fn ruby4_syntax() {
        assert!(parse(b"[1].each { p it }\n", "t.rb").is_ok());
    }

    #[test]
    fn eval_scopes_depth() {
        // a local of the enclosing binding is one scope out from the eval's code
        let o = ParseOpts { partial: true, scopes: vec![vec!["x".into()]], line: 1 };
        let r = parse_with(b"x\n", "(eval)", &o).unwrap();
        let prog = r.node();
        let st = prog.as_program_node().unwrap().statements();
        let n = st.body().iter().next().unwrap();
        let lv = n.as_local_variable_read_node().expect("x is a local read");
        assert_eq!(lv.depth(), 1);
    }

    #[test]
    fn data_section() {
        let src = b"p 1\n__END__\nhello\n";
        let r = parse(src, "t.rb").unwrap();
        assert_eq!(&src[r.data_offset().unwrap()..], b"hello\n");
    }
}
