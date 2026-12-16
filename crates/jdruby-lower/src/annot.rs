//! Source annotations, v0 (docs/annotations.md, cg19): `#:` method
//! signatures in the RBS-inline comment form and the hint calls
//! (`inline`/`never_inline`/`hot`/`cold`/`aot`/`final` wrapped around a `def`).

use jdruby_ir::{DeclTy, HINT_AOT, HINT_COLD, HINT_FINAL, HINT_HOT, HINT_INLINE, HINT_NEVER_INLINE};
use std::collections::HashMap;

/// Hint bit of an annotation call name.
pub fn hint_bit(name: &[u8]) -> Option<u8> {
    Some(match name {
        b"inline" => HINT_INLINE,
        b"never_inline" => HINT_NEVER_INLINE,
        b"hot" => HINT_HOT,
        b"cold" => HINT_COLD,
        b"aot" => HINT_AOT,
        b"final" => HINT_FINAL,
        _ => return None,
    })
}

/// `#: (T, ...) -> R` comment lines directly above a line holding `def`
/// (possibly after annotation calls: `final def f`): the def's line (1-based,
/// shifted to start at `first_line`) -> the method type text. Several `#:`
/// lines (overloads) are joined with `|`; v0 checks only a single overload.
pub fn scan_sigs(src: &[u8], first_line: u32) -> HashMap<u32, String> {
    let mut out = HashMap::new();
    if !src.windows(2).any(|w| w == b"#:") {
        return out;
    }
    let text = String::from_utf8_lossy(src);
    let mut pending: Vec<String> = vec![];
    for (i, l) in text.lines().enumerate() {
        let t = l.trim_start();
        if let Some(s) = t.strip_prefix("#:") {
            pending.push(s.trim().to_string());
            continue;
        }
        if !pending.is_empty() {
            let words: Vec<&str> = t.split_whitespace().collect();
            let k = words.iter().position(|w| *w == "def");
            if k.is_some_and(|k| words[..k].iter().all(|w| hint_bit(w.as_bytes()).is_some())) {
                out.insert(i as u32 + first_line, pending.join(" | "));
            }
            pending.clear();
        }
    }
    out
}

/// Positional parameter types of a method type `(A, ?B, C?) -> R`.
/// Unknown types are `Untyped` (not checked). Overloads (`|` at the top
/// level) give no checks in v0.
pub fn parse_sig(s: &str) -> Vec<(DeclTy, bool)> {
    let s = s.trim();
    let Some(body) = s.strip_prefix('(') else { return vec![] };
    // matching ')'
    let mut depth = 1;
    let mut end = None;
    for (i, c) in body.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(end) = end else { return vec![] };
    if body[end + 1..].contains("| (") {
        return vec![];
    }
    let mut parts = vec![];
    let (mut d, mut start) = (0, 0);
    let inner = &body[..end];
    for (i, c) in inner.char_indices() {
        match c {
            '(' | '[' | '{' => d += 1,
            ')' | ']' | '}' => d -= 1,
            ',' if d == 0 => {
                parts.push(&inner[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if !inner.trim().is_empty() {
        parts.push(&inner[start..]);
    }
    let mut out = vec![];
    for p in parts {
        let p = p.trim();
        // rest / keyword / block parameters end the positional list
        if p.starts_with('*') || p.starts_with('&') || p.contains(':') {
            break;
        }
        let p = p.strip_prefix('?').unwrap_or(p).trim();
        // cg26: a union (`String | Pathname`) is not checked (it was checked
        // as its first member; zeitwerk 2.8.3)
        if p.contains('|') {
            out.push((DeclTy::Untyped, false));
            continue;
        }
        // an optional parameter name after the type: `Integer x`
        let p = p.split_whitespace().next().unwrap_or("");
        let (base, nilable) = match p.strip_suffix('?') {
            Some(b) => (b, true),
            None => (p, false),
        };
        let t = match base {
            "Integer" => DeclTy::Integer,
            "Float" => DeclTy::Float,
            "String" => DeclTy::String,
            "Array" => DeclTy::Array,
            "nil" | "NilClass" => DeclTy::Nil,
            _ => DeclTy::Untyped,
        };
        out.push((t, nilable));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sigs_and_types() {
        let src = b"class A\n  #: (Integer, Float?) -> Integer\n  final def f(a, b) = a\n  #: (String) -> void\n  x = 1\n  def g(s) = s\nend\n";
        let m = scan_sigs(src, 1);
        assert_eq!(m.get(&3).map(|s| s.as_str()), Some("(Integer, Float?) -> Integer"));
        assert!(!m.contains_key(&6), "a non-def line between drops the signature");
        assert_eq!(parse_sig("(Integer, Float?) -> Integer"), vec![(DeclTy::Integer, false), (DeclTy::Float, true)]);
        assert_eq!(parse_sig("(?String, Array[Integer], untyped, *Integer) -> nil"), vec![(DeclTy::String, false), (DeclTy::Untyped, false), (DeclTy::Untyped, false)]);
        assert_eq!(parse_sig("(Integer) -> Integer | (Float) -> Float"), vec![]);
        assert_eq!(parse_sig("(Integer x, y: Integer) -> void"), vec![(DeclTy::Integer, false)]);
        assert_eq!(parse_sig("(String | Pathname, Integer | nil) -> void"), vec![(DeclTy::Untyped, false), (DeclTy::Untyped, false)]);
    }
}
