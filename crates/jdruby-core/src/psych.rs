//! "psych.so": the C part of Psych (ext/psych) on the pure-Rust yaml-rust2 event
//! parser plus a libyaml-style block emitter written here. The reference's
//! psych.rb / psych/*.rb are loaded unmodified on top (Psych::Parser#parse,
//! handlers, TreeBuilder, ToRuby, YAMLTree, safe_load, ...).
//! Differences from libyaml: anchors are renamed (aliases still resolve), flow vs
//! block style of collections is not reported (always BLOCK), syntax error texts
//! come from yaml-rust2.
use crate::util::*;
use jdruby_runtime::*;
use yaml_rust2::parser::{Event, Parser, Tag};
use yaml_rust2::scanner::TScalarStyle;

fn psych() -> Value {
    define_module("Psych")
}
fn tag_str(t: &Option<Tag>) -> Value {
    match t {
        None => Value::NIL,
        Some(t) => {
            let s = if t.handle == "!!" {
                format!("tag:yaml.org,2002:{}", t.suffix)
            } else {
                format!("{}{}", t.handle, t.suffix)
            };
            str_from(s)
        }
    }
}
fn anchor_str(id: usize) -> Value {
    if id == 0 { Value::NIL } else { str_from(format!("{}", id)) }
}

fn native_parse(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let handler = a[0];
    let mut src = a[1];
    let path = a[2];
    if !is_string(src) {
        if respond_to(src, intern("read"), false) {
            src = call(th, src, intern("read"), &[])?;
        } else {
            // StringValue: implicit conversion, TypeError when there is none (CRuby)
            src = expect_str(th, src)?;
        }
    }
    let _g = root_scope();
    root(src);
    root(handler);
    let text = String::from_utf8_lossy(str_bytes(src)).into_owned();
    let chars: Vec<char> = text.chars().collect();
    let mut p = Parser::new_from_str(&text);
    let mark_set = |s: Value, line: usize, col: usize, idx: usize| {
        ivar_set_raw(s, intern("__mark"), ary_from_slice(&[fix(idx as i64), fix(line as i64), fix(col as i64)]));
    };
    let mut prev = (0usize, 0usize);
    loop {
        let (ev, m) = match p.next_token() {
            Ok(x) => x,
            Err(e) => {
                let mk = e.marker();
                let line = mk.line();
                let col = mk.col() + 1;
                let file = if path.is_nil() { str_from("<unknown>") } else { path };
                let msg = e.info().to_string();
                let se = const_get_own(psych(), intern("SyntaxError")).unwrap_or(vm().c.runtime_error);
                let ex = call(th, se, sym::NEW, &[file, fix(line as i64), fix(col as i64), fix(mk.index() as i64), str_from(&msg), str_from("while parsing")])?;
                return Err(raise_value(th, ex));
            }
        };
        let (line, col) = (m.line().saturating_sub(1), m.col());
        mark_set(s, line, col, m.index());
        call(th, handler, intern("event_location"), &[fix(prev.0 as i64), fix(prev.1 as i64), fix(line as i64), fix(col as i64)])?;
        prev = (line, col);
        match ev {
            Event::Nothing => {}
            Event::StreamStart => {
                call(th, handler, intern("start_stream"), &[fix(1)])?;
            }
            Event::StreamEnd => {
                call(th, handler, intern("end_stream"), &[])?;
                break;
            }
            Event::DocumentStart => {
                let ix = m.index();
                let explicit = chars.len() >= ix + 3 && chars[ix..ix + 3] == ['-', '-', '-'];
                let ver = ary_new(vec![]);
                let tags = ary_new(vec![]);
                call(th, handler, intern("start_document"), &[ver, tags, bool_v(!explicit)])?;
            }
            Event::DocumentEnd => {
                call(th, handler, intern("end_document"), &[Value::TRUE])?;
            }
            Event::Alias(id) => {
                call(th, handler, intern("alias"), &[anchor_str(id)])?;
            }
            Event::Scalar(v, style, id, tag) => {
                let plain = matches!(style, TScalarStyle::Plain);
                let quoted = matches!(style, TScalarStyle::SingleQuoted | TScalarStyle::DoubleQuoted);
                let st = match style {
                    TScalarStyle::Plain => 1,
                    TScalarStyle::SingleQuoted => 2,
                    TScalarStyle::DoubleQuoted => 3,
                    TScalarStyle::Literal => 4,
                    TScalarStyle::Folded => 5,
                    _ => 0,
                };
                let t = tag_str(&tag);
                let notag = t.is_nil() || (tag.as_ref().is_some_and(|x| x.handle == "!" && x.suffix.is_empty()));
                let val = str_from_vec(v.into_bytes(), ENC_UTF8);
                call(th, handler, intern("scalar"), &[val, anchor_str(id), t, bool_v(notag && plain), bool_v(notag && !plain && quoted || notag && !plain), fix(st)])?;
            }
            Event::SequenceStart(id, tag) => {
                let t = tag_str(&tag);
                let imp = t.is_nil();
                call(th, handler, intern("start_sequence"), &[anchor_str(id), t, bool_v(imp), fix(1)])?;
            }
            Event::SequenceEnd => {
                call(th, handler, intern("end_sequence"), &[])?;
            }
            Event::MappingStart(id, tag) => {
                let t = tag_str(&tag);
                let imp = t.is_nil();
                call(th, handler, intern("start_mapping"), &[anchor_str(id), t, bool_v(imp), fix(1)])?;
            }
            Event::MappingEnd => {
                call(th, handler, intern("end_mapping"), &[])?;
            }
        }
    }
    Ok(s)
}

// ---- emitter: collects one document's node tree, renders at end_document ----
enum Node {
    Scalar { v: Vec<u8>, anchor: Option<String>, tag: Option<String>, plain: bool, quoted: bool, style: i64 },
    Seq { anchor: Option<String>, tag: Option<String>, flow: bool, items: Vec<Node> },
    Map { anchor: Option<String>, tag: Option<String>, flow: bool, items: Vec<Node> },
    Alias(String),
}
struct Em {
    io: Value,
    stack: Vec<Node>,
    root: Option<Node>,
    doc_implicit: bool,
    out: Vec<u8>,
    indent: usize,
    width: i64,
    canonical: bool,
    started_docs: usize,
    version: Option<(i64, i64)>,
}
impl Payload for Em {}
fn em(th: &mut Thread, s: Value) -> R<&'static mut Em> {
    typed::<Em>(s).ok_or_else(|| th.type_error("uninitialized emitter"))
}
fn em_alloc(_th: &mut Thread, c: Value) -> R {
    Ok(typed_new(c, Kind::Struct, Box::new(Em { io: Value::NIL, stack: vec![], root: None, doc_implicit: true, out: vec![], indent: 2, width: 80, canonical: false, started_docs: 0, version: None })))
}
fn opt_s(v: Value) -> Option<String> {
    if v.is_nil() { None } else { Some(str_lossy(v)) }
}
fn push_node(e: &mut Em, n: Node) {
    match e.stack.last_mut() {
        Some(Node::Seq { items, .. }) | Some(Node::Map { items, .. }) => items.push(n),
        _ => e.root = Some(n),
    }
}

fn is_printable(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{85}') || (c >= ' ' && c <= '~') || (c >= '\u{a0}' && c <= '\u{d7ff}') || (c >= '\u{e000}' && c <= '\u{fffd}' && c != '\u{feff}') || (c >= '\u{10000}')
}

struct Analysis {
    multiline: bool,
    flow_plain: bool,
    block_plain: bool,
    single: bool,
    block: bool,
    empty: bool,
}
/// yaml_emitter_analyze_scalar of libyaml
fn analyze(v: &str) -> Analysis {
    if v.is_empty() {
        return Analysis { multiline: false, flow_plain: false, block_plain: true, single: true, block: false, empty: true };
    }
    let chars: Vec<char> = v.chars().collect();
    let (mut block_ind, mut flow_ind, mut line_breaks, mut special) = (false, false, false, false);
    let (mut lead_space, mut lead_break, mut trail_space, mut trail_break, mut break_space, mut space_break) = (false, false, false, false, false, false);
    let (mut prev_space, mut prev_break) = (false, false);
    if v.starts_with("---") || v.starts_with("...") {
        block_ind = true;
        flow_ind = true;
    }
    let mut preceded_by_ws = true;
    let n = chars.len();
    for (i, &c) in chars.iter().enumerate() {
        let followed_by_ws = i + 1 >= n || matches!(chars[i + 1], ' ' | '\t' | '\r' | '\n' | '\u{85}' | '\u{2028}' | '\u{2029}');
        if i == 0 {
            match c {
                '#' | ',' | '[' | ']' | '{' | '}' | '&' | '*' | '!' | '|' | '>' | '\'' | '"' | '%' | '@' | '`' => {
                    flow_ind = true;
                    block_ind = true;
                }
                '?' | ':' => {
                    flow_ind = true;
                    if followed_by_ws {
                        block_ind = true;
                    }
                }
                '-' => {
                    if followed_by_ws {
                        flow_ind = true;
                        block_ind = true;
                    }
                }
                _ => {}
            }
        } else {
            match c {
                ',' | '?' | '[' | ']' | '{' | '}' => flow_ind = true,
                ':' => {
                    flow_ind = true;
                    if followed_by_ws {
                        block_ind = true;
                    }
                }
                '#' => {
                    if preceded_by_ws {
                        flow_ind = true;
                        block_ind = true;
                    }
                }
                _ => {}
            }
        }
        if !is_printable(c) || (!c.is_ascii() && false) {
            special = true;
        }
        if c == '\n' || c == '\r' || c == '\u{85}' || c == '\u{2028}' || c == '\u{2029}' {
            line_breaks = true;
        }
        if c == ' ' {
            if i == 0 {
                lead_space = true;
            }
            if i + 1 == n {
                trail_space = true;
            }
            if prev_break {
                break_space = true;
            }
            prev_space = true;
            prev_break = false;
        } else if c == '\n' || c == '\r' || c == '\u{85}' || c == '\u{2028}' || c == '\u{2029}' {
            if i == 0 {
                lead_break = true;
            }
            if i + 1 == n {
                trail_break = true;
            }
            if prev_space {
                space_break = true;
            }
            prev_break = true;
            prev_space = false;
        } else {
            prev_space = false;
            prev_break = false;
        }
        preceded_by_ws = matches!(c, ' ' | '\t' | '\r' | '\n' | '\u{85}' | '\u{2028}' | '\u{2029}');
    }
    let mut a = Analysis { multiline: line_breaks, flow_plain: true, block_plain: true, single: true, block: true, empty: false };
    if lead_space || lead_break || trail_space || trail_break {
        a.flow_plain = false;
        a.block_plain = false;
    }
    if trail_space {
        a.block = false;
    }
    if break_space {
        a.flow_plain = false;
        a.block_plain = false;
        a.single = false;
    }
    if space_break || special {
        a.flow_plain = false;
        a.block_plain = false;
        a.single = false;
        a.block = false;
    }
    if line_breaks {
        a.flow_plain = false;
        a.block_plain = false;
    }
    if flow_ind {
        a.flow_plain = false;
    }
    if block_ind {
        a.block_plain = false;
    }
    a
}

impl Em {
    fn w(&mut self, s: &str) {
        self.out.extend_from_slice(s.as_bytes());
    }
    fn props(&mut self, anchor: &Option<String>, tag: &Option<String>, implicit_ok: bool) -> bool {
        let mut any = false;
        if let Some(a) = anchor {
            self.w(&format!("&{}", a));
            any = true;
        }
        if let Some(t) = tag {
            if !implicit_ok {
                if any {
                    self.w(" ");
                }
                let tt = if let Some(rest) = t.strip_prefix("tag:yaml.org,2002:") { format!("!!{}", rest) } else if t.starts_with('!') { t.clone() } else { format!("!<{}>", t) };
                self.w(&tt);
                any = true;
            }
        }
        any
    }
    /// scalar text for the chosen style; `simple_key` / `flow` contexts restrict plain
    fn scalar(&mut self, v: &[u8], tag: &Option<String>, plain_imp: bool, quoted_imp: bool, style: i64, indent: usize, simple_key: bool) {
        let s = String::from_utf8_lossy(v).into_owned();
        let a = analyze(&s);
        // yaml_emitter_select_scalar_style
        let mut st = style;
        if st == 0 {
            st = 1;
        }
        if st == 1 {
            if (simple_key && a.multiline) || !a.block_plain {
                st = 2;
            }
            if a.empty && simple_key {
                st = 2;
            }
            if tag.is_none() && !plain_imp {
                st = 2;
            }
        }
        if st == 2 && !a.single {
            st = 3;
        }
        if (st == 4 || st == 5) && (!a.block || simple_key) {
            st = 3;
        }
        if tag.is_some() && !quoted_imp && !plain_imp && st != 1 {
            // tag will be written by the caller
        }
        match st {
            1 => self.write_plain(&s, indent, !simple_key),
            2 => self.write_single(&s, indent, !simple_key),
            3 => self.write_double(&s, indent, !simple_key),
            _ => self.write_block(&s, indent, st == 5),
        }
    }
    fn col(&self) -> usize {
        let last_nl = self.out.iter().rposition(|&b| b == b'\n').map_or(0, |p| p + 1);
        String::from_utf8_lossy(&self.out[last_nl..]).chars().count()
    }
    fn write_plain(&mut self, s: &str, indent: usize, allow_breaks: bool) {
        let mut spaces = false;
        let words: Vec<&str> = s.split(' ').collect();
        for (i, w) in words.iter().enumerate() {
            if i > 0 {
                if allow_breaks && !spaces && self.col() as i64 > self.width && !w.is_empty() && i + 0 < words.len() {
                    self.w("\n");
                    self.w(&" ".repeat(indent));
                } else {
                    self.w(" ");
                }
                spaces = w.is_empty();
            }
            self.w(w);
        }
    }
    fn write_single(&mut self, s: &str, indent: usize, allow_breaks: bool) {
        self.w("'");
        let chars: Vec<char> = s.chars().collect();
        let mut i = 0;
        let mut spaces = false;
        let mut breaks = false;
        while i < chars.len() {
            let c = chars[i];
            if c == ' ' {
                if allow_breaks && !spaces && self.col() as i64 > self.width && i != 0 && i != chars.len() - 1 && chars.get(i + 1) != Some(&' ') {
                    self.w("\n");
                    self.w(&" ".repeat(indent));
                } else {
                    self.w(" ");
                }
                spaces = true;
            } else if c == '\n' {
                if !breaks && c == '\n' {
                    self.w("\n");
                }
                self.w("\n");
                breaks = true;
            } else {
                if breaks {
                    self.w(&" ".repeat(indent));
                }
                if c == '\'' {
                    self.w("'");
                }
                let mut b = [0u8; 4];
                self.w(c.encode_utf8(&mut b));
                spaces = false;
                breaks = false;
            }
            i += 1;
        }
        if breaks {
            self.w(&" ".repeat(indent));
        }
        self.w("'");
    }
    fn write_double(&mut self, s: &str, indent: usize, allow_breaks: bool) {
        self.w("\"");
        let chars: Vec<char> = s.chars().collect();
        let mut spaces = false;
        for (i, &c) in chars.iter().enumerate() {
            let esc = !is_printable(c) || c == '\u{feff}' || matches!(c, '\n' | '\r' | '\t' | '"' | '\\' | '\u{85}' | '\u{2028}' | '\u{2029}') || (c as u32) < 0x20;
            if esc {
                let e = match c {
                    '\0' => "\\0".to_string(),
                    '\u{7}' => "\\a".into(),
                    '\u{8}' => "\\b".into(),
                    '\t' => "\\t".into(),
                    '\n' => "\\n".into(),
                    '\u{b}' => "\\v".into(),
                    '\u{c}' => "\\f".into(),
                    '\r' => "\\r".into(),
                    '\u{1b}' => "\\e".into(),
                    '"' => "\\\"".into(),
                    '\\' => "\\\\".into(),
                    '\u{85}' => "\\N".into(),
                    '\u{a0}' => "\\_".into(),
                    '\u{2028}' => "\\L".into(),
                    '\u{2029}' => "\\P".into(),
                    c if (c as u32) <= 0xff => format!("\\x{:02X}", c as u32),
                    c if (c as u32) <= 0xffff => format!("\\u{:04X}", c as u32),
                    c => format!("\\U{:08X}", c as u32),
                };
                self.w(&e);
                spaces = false;
            } else if c == ' ' {
                if allow_breaks && !spaces && self.col() as i64 > self.width && i != 0 && i != chars.len() - 1 {
                    self.w("\n");
                    self.w(&" ".repeat(indent));
                    if chars.get(i + 1) == Some(&' ') {
                        self.w("\\");
                    }
                } else {
                    self.w(" ");
                }
                spaces = true;
            } else {
                let mut b = [0u8; 4];
                self.w(c.encode_utf8(&mut b));
                spaces = false;
            }
        }
        self.w("\"");
    }
    fn write_block(&mut self, s: &str, indent: usize, folded: bool) {
        self.w(if folded { ">" } else { "|" });
        if s.starts_with(' ') || s.starts_with('\n') {
            self.w(&format!("{}", self.indent));
        }
        let chomp = if !s.ends_with('\n') {
            "-"
        } else if s.ends_with("\n\n") || s == "\n" {
            "+"
        } else {
            ""
        };
        self.w(chomp);
        self.w("\n");
        let body = s.strip_suffix('\n').unwrap_or(s);
        let lines: Vec<&str> = if body.is_empty() && !s.is_empty() { vec![] } else { body.split('\n').collect() };
        let ind = " ".repeat(indent);
        for (k, l) in lines.iter().enumerate() {
            if !l.is_empty() {
                self.w(&ind);
                self.w(l);
            }
            if k + 1 < lines.len() {
                self.w("\n");
            }
        }
        if !lines.is_empty() || s.is_empty() {
            self.w("\n");
        }
        if chomp == "+" {
            // keep the trailing breaks
            let extra = s.len() - s.trim_end_matches('\n').len();
            for _ in 1..extra {
                self.w("\n");
            }
        }
    }
}

// rendering
impl Em {
    fn nl(&mut self) {
        if !self.out.ends_with(b"\n") {
            self.w("\n");
        }
    }
    fn is_empty_coll(n: &Node) -> bool {
        matches!(n, Node::Seq { items, .. } | Node::Map { items, .. } if items.is_empty())
    }
    fn is_block_coll(n: &Node) -> bool {
        matches!(n, Node::Seq { items, flow: false, .. } | Node::Map { items, flow: false, .. } if !items.is_empty())
    }
    /// writes node `n` after the current position (which is just after "key:", "- " or "---")
    fn node(&mut self, n: &Node, indent: usize, ctx: Ctx) {
        match n {
            Node::Alias(a) => {
                self.sep(ctx);
                self.w(&format!("*{}", a));
            }
            Node::Scalar { v, anchor, tag, plain, quoted, style } => {
                self.sep(ctx);
                let implicit_tag = (*plain && *style <= 1) || (*quoted && *style > 1);
                let had = self.props(anchor, tag, implicit_tag && tag.is_none() || (tag.is_some() && *plain && *style <= 1 && false));
                if had {
                    self.w(" ");
                }
                let tg = if implicit_tag { None } else { tag.clone() };
                let v = v.clone();
                self.scalar(&v, &tg.or(if *plain || *quoted { None } else { Some(String::new()) }), *plain, *quoted, *style, indent, ctx == Ctx::Key);
            }
            Node::Seq { anchor, tag, flow, items } => {
                if items.is_empty() || *flow {
                    self.sep(ctx);
                    if self.props(anchor, tag, false) {
                        self.w(" ");
                    }
                    self.flow_seq(items);
                    return;
                }
                let has_props = anchor.is_some() || tag.is_some();
                if has_props {
                    self.sep(ctx);
                    self.props(anchor, tag, false);
                }
                // a sequence directly in a mapping value is written at the key's indentation
                let ind = if ctx == Ctx::MapValue { indent.saturating_sub(self.indent) } else { indent };
                let inline_first = ctx == Ctx::SeqItem && !has_props;
                for (k, it) in items.iter().enumerate() {
                    if k > 0 || !inline_first {
                        self.nl();
                        self.w(&" ".repeat(ind));
                    } else {
                        self.w(" ");
                    }
                    self.w("-");
                    self.node(it, ind + self.indent, Ctx::SeqItem);
                }
            }
            Node::Map { anchor, tag, flow, items } => {
                if items.is_empty() || *flow {
                    self.sep(ctx);
                    if self.props(anchor, tag, false) {
                        self.w(" ");
                    }
                    self.flow_map(items);
                    return;
                }
                let has_props = anchor.is_some() || tag.is_some();
                if has_props {
                    self.sep(ctx);
                    self.props(anchor, tag, false);
                }
                let inline_first = ctx == Ctx::SeqItem && !has_props;
                let ind = indent;
                for (k, pair) in items.chunks(2).enumerate() {
                    if k > 0 || !inline_first {
                        self.nl();
                        self.w(&" ".repeat(ind));
                    } else {
                        self.w(" ");
                    }
                    let key = &pair[0];
                    let simple = match key {
                        Node::Scalar { v, .. } => !v.contains(&b'\n') && v.len() <= 128,
                        Node::Alias(_) => true,
                        n => Self::is_empty_coll(n),
                    };
                    if simple {
                        self.node(key, ind, Ctx::Key);
                        self.w(":");
                    } else {
                        self.w("?");
                        self.node(key, ind + self.indent, Ctx::SeqItem);
                        self.nl();
                        self.w(&" ".repeat(ind));
                        self.w(":");
                    }
                    if let Some(v) = pair.get(1) {
                        self.node(v, ind + self.indent, Ctx::MapValue);
                    }
                }
            }
        }
    }
    fn sep(&mut self, ctx: Ctx) {
        match ctx {
            Ctx::Key => {}
            _ => {
                if !self.out.ends_with(b" ") && !self.out.ends_with(b"\n") {
                    self.w(" ");
                }
            }
        }
    }
    fn flow_scalar(&mut self, n: &Node) {
        match n {
            Node::Scalar { v, plain, quoted, style, tag, anchor } => {
                if self.props(anchor, tag, *plain || *quoted) {
                    self.w(" ");
                }
                let s = String::from_utf8_lossy(v).into_owned();
                let a = analyze(&s);
                if *style <= 1 && a.flow_plain && !a.empty {
                    self.w(&s);
                } else if a.single && *style != 3 {
                    self.write_single(&s, 0, false);
                } else {
                    self.write_double(&s, 0, false);
                }
            }
            Node::Alias(a) => self.w(&format!("*{}", a)),
            Node::Seq { items, .. } => self.flow_seq(items),
            Node::Map { items, .. } => self.flow_map(items),
        }
    }
    fn flow_seq(&mut self, items: &[Node]) {
        self.w("[");
        for (k, it) in items.iter().enumerate() {
            if k > 0 {
                self.w(", ");
            }
            self.flow_scalar(it);
        }
        self.w("]");
    }
    fn flow_map(&mut self, items: &[Node]) {
        self.w("{");
        for (k, p) in items.chunks(2).enumerate() {
            if k > 0 {
                self.w(", ");
            }
            self.flow_scalar(&p[0]);
            self.w(": ");
            if let Some(v) = p.get(1) {
                self.flow_scalar(v);
            }
        }
        self.w("}");
    }
}
#[derive(PartialEq, Clone, Copy)]
enum Ctx {
    Doc,
    Key,
    MapValue,
    SeqItem,
}

fn flush(th: &mut Thread, e: &mut Em) -> R<()> {
    if e.out.is_empty() {
        return Ok(());
    }
    let s = str_from_vec(std::mem::take(&mut e.out), ENC_UTF8);
    call(th, e.io, intern("write"), &[s])?;
    Ok(())
}

fn define(th: &mut Thread) -> R<()> {
    let p = psych();
    def_s(p, "libyaml_version", 0, |_, _, _, _| Ok(ary_from_slice(&[fix(0), fix(2), fix(5)])));
    let handler = define_class_under(p, "Handler", vm().c.object);
    // parser
    let parser = define_class_under(p, "Parser", vm().c.object);
    for (n, v) in [("ANY", 0), ("UTF8", 1), ("UTF16LE", 2), ("UTF16BE", 3)] {
        const_set(parser, intern(n), fix(v));
    }
    require(th, "psych/syntax_error")?;
    def_private(parser, "_native_parse", 3, native_parse);
    def(parser, "mark", 0, |th, s, _, _| {
        let m = ivar_get(s, intern("__mark"));
        let mc = call(th, s, intern("class"), &[])?;
        let mark_c = const_get_own(mc, intern("Mark")).or_else(|| const_get_own(const_get_own(psych(), intern("Parser")).unwrap(), intern("Mark"))).unwrap();
        let (i, l, c) = if is_array(m) { let v = ary_ref(m); (v[0], v[1], v[2]) } else { (fix(0), fix(0), fix(0)) };
        call(th, mark_c, sym::NEW, &[i, l, c])
    });
    // emitter
    let emc = define_class_under(p, "Emitter", handler);
    cdata(emc).alloc = Some(em_alloc);
    def_private(emc, "initialize", -1, |th, s, a, _| {
        check_args(th, a, 1, 2)?;
        let e = em(th, s)?;
        e.io = a[0];
        ivar_set_raw(s, intern("__io"), a[0]);
        if let Some(&o) = a.get(1) {
            let lw = call(th, o, intern("line_width"), &[])?;
            let ind = call(th, o, intern("indentation"), &[])?;
            let can = call(th, o, intern("canonical"), &[])?;
            let e = em(th, s)?;
            if is_integer(lw) {
                e.width = lw.as_fixnum();
            }
            if is_integer(ind) {
                e.indent = ind.as_fixnum().clamp(2, 9) as usize;
            }
            e.canonical = can.truthy();
        }
        Ok(s)
    });
    def(emc, "start_stream", 1, |_, s, _, _| Ok(s));
    def(emc, "end_stream", 0, |th, s, _, _| { let e = em(th, s)?; flush(th, e)?; Ok(s) });
    def(emc, "start_document", 3, |th, s, a, _| {
        let e = em(th, s)?;
        e.doc_implicit = a[2].truthy();
        e.version = if is_array(a[0]) && ary_ref(a[0]).len() == 2 { Some((ary_ref(a[0])[0].as_fixnum(), ary_ref(a[0])[1].as_fixnum())) } else { None };
        e.root = None;
        e.stack.clear();
        Ok(s)
    });
    def(emc, "end_document", 1, |th, s, a, _| {
        let e = em(th, s)?;
        let root = e.root.take();
        if let Some((ma, mi)) = e.version {
            e.w(&format!("%YAML {}.{}\n", ma, mi));
        }
        let explicit = !e.doc_implicit || e.started_docs > 0 || e.version.is_some();
        if let Some(r) = root {
            if explicit {
                e.w("---");
                if matches!(r, Node::Map { .. } | Node::Seq { .. }) && Em::is_block_coll(&r) && !matches!(&r, Node::Map { anchor: Some(_), .. } | Node::Map { tag: Some(_), .. } | Node::Seq { anchor: Some(_), .. } | Node::Seq { tag: Some(_), .. }) {
                    // block collection starts on the next line
                }
            }
            let ctx = if explicit { Ctx::Doc } else { Ctx::Doc };
            match &r {
                Node::Map { anchor, tag, items, flow: false } | Node::Seq { anchor, tag, items, flow: false } if !items.is_empty() => {
                    let has = anchor.is_some() || tag.is_some();
                    if has {
                        e.w(" ");
                        e.props(anchor, tag, false);
                    }
                    if explicit || has {
                        e.w("\n");
                    }
                    let stripped = match &r {
                        Node::Map { items, .. } => Node::Map { anchor: None, tag: None, flow: false, items: std::mem::take(&mut items.iter().map(clone_node).collect()) },
                        Node::Seq { items, .. } => Node::Seq { anchor: None, tag: None, flow: false, items: items.iter().map(clone_node).collect() },
                        _ => unreachable!(),
                    };
                    render_top(e, &stripped);
                }
                _ => {
                    e.node(&r, e.indent, ctx);
                }
            }
            e.nl();
            // a plain root scalar that ends a document is "open ended"
            if !a[0].truthy() {
                e.w("...\n");
            } else if let Node::Scalar { style, v, .. } = &r {
                if (*style == 4 || *style == 5) && v.ends_with(b"\n\n") {
                    e.w("...\n");
                }
            }
        }
        e.started_docs += 1;
        let _ = th;
        Ok(s)
    });
    def(emc, "scalar", 6, |th, s, a, _| {
        let v = if is_string(a[0]) { str_bytes(a[0]).to_vec() } else { let x = call(th, a[0], intern("to_s"), &[])?; str_bytes(x).to_vec() };
        let e = em(th, s)?;
        let n = Node::Scalar { v, anchor: opt_s(a[1]), tag: opt_s(a[2]), plain: a[3].truthy(), quoted: a[4].truthy(), style: if is_integer(a[5]) { a[5].as_fixnum() } else { 0 } };
        push_node(e, n);
        Ok(s)
    });
    def(emc, "start_sequence", 4, |th, s, a, _| {
        let e = em(th, s)?;
        e.stack.push(Node::Seq { anchor: opt_s(a[0]), tag: if a[2].truthy() { None } else { opt_s(a[1]) }, flow: a[3].as_fixnum() == 2, items: vec![] });
        Ok(s)
    });
    def(emc, "end_sequence", 0, |th, s, _, _| {
        let e = em(th, s)?;
        if let Some(n) = e.stack.pop() {
            push_node(e, n);
        }
        Ok(s)
    });
    def(emc, "start_mapping", 4, |th, s, a, _| {
        let e = em(th, s)?;
        e.stack.push(Node::Map { anchor: opt_s(a[0]), tag: if a[2].truthy() { None } else { opt_s(a[1]) }, flow: a[3].as_fixnum() == 2, items: vec![] });
        Ok(s)
    });
    def(emc, "end_mapping", 0, |th, s, _, _| {
        let e = em(th, s)?;
        if let Some(n) = e.stack.pop() {
            push_node(e, n);
        }
        Ok(s)
    });
    def(emc, "alias", 1, |th, s, a, _| {
        let e = em(th, s)?;
        let n = Node::Alias(str_lossy(a[0]));
        push_node(e, n);
        Ok(s)
    });
    def(emc, "canonical", 0, |th, s, _, _| Ok(bool_v(em(th, s)?.canonical)));
    def(emc, "canonical=", 1, |th, s, a, _| { em(th, s)?.canonical = a[0].truthy(); Ok(a[0]) });
    def(emc, "indentation", 0, |th, s, _, _| Ok(usz(em(th, s)?.indent)));
    def(emc, "indentation=", 1, |th, s, a, _| { em(th, s)?.indent = a[0].as_fixnum().clamp(2, 9) as usize; Ok(a[0]) });
    def(emc, "line_width", 0, |th, s, _, _| Ok(fix(em(th, s)?.width)));
    def(emc, "line_width=", 1, |th, s, a, _| { em(th, s)?.width = a[0].as_fixnum(); Ok(a[0]) });
    // class loader / visitors
    let cl = define_class_under(p, "ClassLoader", vm().c.object);
    def_private(cl, "path2class", 1, |th, _, a, _| {
        let path = expect_string(th, a[0])?;
        let mut c = vm().c.object;
        for part in path.split("::") {
            if part.is_empty() {
                continue;
            }
            match const_get_own(c, intern(part)).or_else(|| if c == vm().c.object { None } else { None }) {
                Some(v) => c = v,
                None => {
                    let v = call(th, c, intern("const_get"), &[str_from(part)]);
                    match v {
                        Ok(v) => c = v,
                        Err(_) => {
                            th.head.pending = Value::NIL;
                            return Err(th.arg_error(format!("undefined class/module {}", path)));
                        }
                    }
                }
            }
        }
        Ok(c)
    });
    let vis = define_module_under(p, "Visitors");
    let visitor = define_class_under(vis, "Visitor", vm().c.object);
    let tr = define_class_under(vis, "ToRuby", visitor);
    def_private(tr, "build_exception", 2, |th, _, a, _| {
        let e = call(th, a[0], intern("allocate"), &[])?;
        call(th, e, intern("initialize"), &[a[1]])?;
        Ok(e)
    });
    define_class_under(vis, "YAMLTree", visitor);
    Ok(())
}

fn clone_node(n: &Node) -> Node {
    match n {
        Node::Scalar { v, anchor, tag, plain, quoted, style } => Node::Scalar { v: v.clone(), anchor: anchor.clone(), tag: tag.clone(), plain: *plain, quoted: *quoted, style: *style },
        Node::Seq { anchor, tag, flow, items } => Node::Seq { anchor: anchor.clone(), tag: tag.clone(), flow: *flow, items: items.iter().map(clone_node).collect() },
        Node::Map { anchor, tag, flow, items } => Node::Map { anchor: anchor.clone(), tag: tag.clone(), flow: *flow, items: items.iter().map(clone_node).collect() },
        Node::Alias(a) => Node::Alias(a.clone()),
    }
}
/// a root block collection: items start at column 0
fn render_top(e: &mut Em, n: &Node) {
    match n {
        Node::Map { items, .. } => {
            for (k, pair) in items.chunks(2).enumerate() {
                if k > 0 {
                    e.nl();
                }
                let key = &pair[0];
                let simple = match key {
                    Node::Scalar { v, .. } => !v.contains(&b'\n') && v.len() <= 128,
                    Node::Alias(_) => true,
                    n => Em::is_empty_coll(n),
                };
                if simple {
                    e.node(key, 0, Ctx::Key);
                    e.w(":");
                } else {
                    e.w("?");
                    e.node(key, e.indent, Ctx::SeqItem);
                    e.nl();
                    e.w(":");
                }
                if let Some(v) = pair.get(1) {
                    let ind = e.indent;
                    e.node(v, ind, Ctx::MapValue);
                }
            }
        }
        Node::Seq { items, .. } => {
            for (k, it) in items.iter().enumerate() {
                if k > 0 {
                    e.nl();
                }
                e.w("-");
                let ind = e.indent;
                e.node(it, ind, Ctx::SeqItem);
            }
        }
        _ => {}
    }
}

pub fn init() {
    vm().builtin_features.insert("psych.so".into(), define);
}
