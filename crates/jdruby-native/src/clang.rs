//! clang integration: C (or C++/Objective-C) source to LLVM bitcode, and C
//! header auto-binding from clang's JSON AST plus its macro table.
use jdruby_runtime::*;
use std::collections::HashMap;
use std::process::Command;

fn clang_bin() -> Vec<String> {
    let mut v = vec![];
    if let Ok(c) = std::env::var("JDRUBY_CLANG") {
        v.push(c);
    }
    v.push("clang-18".into());
    v.push("clang".into());
    v
}
fn run_clang(args: &[String]) -> Result<std::process::Output, String> {
    let mut last = String::new();
    for c in clang_bin() {
        match Command::new(&c).args(args).output() {
            Ok(o) => return Ok(o),
            Err(e) => last = format!("{c}: {e}"),
        }
    }
    Err(format!("cannot run clang ({last})"))
}
fn tmp(ext: &str) -> std::path::PathBuf {
    let st = crate::st();
    st.tmp_n += 1;
    std::env::temp_dir().join(format!("jdruby-native-{}-{}.{}", std::process::id(), st.tmp_n, ext))
}

/// Compiles source to bitcode with `clang -O2 -emit-llvm`.
pub fn compile(src: &str, flags: &[String], lang: &str) -> Result<Vec<u8>, String> {
    let ext = match lang {
        "c++" | "cpp" | "cxx" => "cpp",
        "objc" => "m",
        _ => "c",
    };
    let inp = tmp(ext);
    let out = tmp("bc");
    std::fs::write(&inp, src).map_err(|e| e.to_string())?;
    let mut args: Vec<String> = vec!["-O2".into(), "-emit-llvm".into(), "-c".into(), "-fPIC".into(), "-o".into(), out.display().to_string()];
    args.extend(flags.iter().cloned());
    args.push(inp.display().to_string());
    let o = run_clang(&args);
    let _ = std::fs::remove_file(&inp);
    let o = o?;
    if !o.status.success() {
        let _ = std::fs::remove_file(&out);
        return Err(format!("clang failed:\n{}", String::from_utf8_lossy(&o.stderr).trim_end()));
    }
    let bc = std::fs::read(&out).map_err(|e| e.to_string());
    let _ = std::fs::remove_file(&out);
    bc
}

// ---- minimal JSON ------------------------------------------------------------------------
#[derive(Debug)]
pub enum J {
    N,
    B(bool),
    Num(String),
    S(String),
    A(Vec<J>),
    O(Vec<(String, J)>),
}
impl J {
    pub fn get(&self, k: &str) -> Option<&J> {
        match self {
            J::O(v) => v.iter().find(|(a, _)| a == k).map(|(_, b)| b),
            _ => None,
        }
    }
    pub fn str(&self) -> Option<&str> {
        match self {
            J::S(s) => Some(s),
            J::Num(s) => Some(s),
            _ => None,
        }
    }
    pub fn arr(&self) -> &[J] {
        match self {
            J::A(v) => v,
            _ => &[],
        }
    }
}
struct P<'a> {
    b: &'a [u8],
    i: usize,
}
impl P<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn val(&mut self) -> Result<J, String> {
        self.ws();
        let c = *self.b.get(self.i).ok_or("unexpected end of JSON")?;
        match c {
            b'{' => {
                self.i += 1;
                let mut v = vec![];
                loop {
                    self.ws();
                    if self.b[self.i] == b'}' {
                        self.i += 1;
                        break;
                    }
                    let k = match self.val()? {
                        J::S(s) => s,
                        _ => return Err("bad JSON key".into()),
                    };
                    self.ws();
                    self.i += 1; // ':'
                    let x = self.val()?;
                    v.push((k, x));
                    self.ws();
                    if self.b[self.i] == b',' {
                        self.i += 1;
                    }
                }
                Ok(J::O(v))
            }
            b'[' => {
                self.i += 1;
                let mut v = vec![];
                loop {
                    self.ws();
                    if self.b[self.i] == b']' {
                        self.i += 1;
                        break;
                    }
                    v.push(self.val()?);
                    self.ws();
                    if self.b[self.i] == b',' {
                        self.i += 1;
                    }
                }
                Ok(J::A(v))
            }
            b'"' => {
                self.i += 1;
                let mut s = Vec::new();
                while self.b[self.i] != b'"' {
                    if self.b[self.i] == b'\\' {
                        self.i += 1;
                        let e = self.b[self.i];
                        match e {
                            b'n' => s.push(b'\n'),
                            b't' => s.push(b'\t'),
                            b'r' => s.push(b'\r'),
                            b'b' => s.push(8),
                            b'f' => s.push(12),
                            b'u' => {
                                let h = std::str::from_utf8(&self.b[self.i + 1..self.i + 5]).unwrap_or("0");
                                let c = u32::from_str_radix(h, 16).unwrap_or(63);
                                let mut buf = [0u8; 4];
                                s.extend_from_slice(char::from_u32(c).unwrap_or('?').encode_utf8(&mut buf).as_bytes());
                                self.i += 4;
                            }
                            _ => s.push(e),
                        }
                    } else {
                        s.push(self.b[self.i]);
                    }
                    self.i += 1;
                }
                self.i += 1;
                Ok(J::S(String::from_utf8_lossy(&s).into_owned()))
            }
            b't' => {
                self.i += 4;
                Ok(J::B(true))
            }
            b'f' => {
                self.i += 5;
                Ok(J::B(false))
            }
            b'n' => {
                self.i += 4;
                Ok(J::N)
            }
            _ => {
                let st = self.i;
                while self.i < self.b.len() && matches!(self.b[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                    self.i += 1;
                }
                Ok(J::Num(String::from_utf8_lossy(&self.b[st..self.i]).into_owned()))
            }
        }
    }
}
pub fn parse_json(b: &[u8]) -> Result<J, String> {
    P { b, i: 0 }.val()
}

// ---- header binding ----------------------------------------------------------------------
#[derive(Debug, Clone)]
pub enum CT {
    Prim(&'static str),
    Struct(String),
    Array(Box<CT>, usize),
}
#[derive(Debug)]
pub enum Decl {
    Fn { name: String, args: Vec<CT>, ret: CT, variadic: bool },
    Const { name: String, val: ConstV },
    Struct { name: String, union: bool, fields: Vec<(String, CT)>, aliases: Vec<String> },
}
#[derive(Debug)]
pub enum ConstV {
    I(i128),
    F(f64),
    S(String),
}

struct Ctx {
    typedefs: HashMap<String, String>,
}
fn strip_quals(s: &str) -> String {
    let mut out = vec![];
    for w in s.split_whitespace() {
        if !matches!(w, "const" | "volatile" | "restrict" | "__restrict" | "_Nonnull" | "_Nullable" | "struct" | "union" | "enum") {
            out.push(w);
        }
    }
    out.join(" ")
}
impl Ctx {
    fn resolve(&self, ty: &str, depth: usize) -> Option<CT> {
        let t = ty.trim();
        if depth > 20 {
            return None;
        }
        if t.contains('(') {
            return Some(CT::Prim("pointer")); // function pointer
        }
        if let Some(i) = t.rfind('[') {
            if t.ends_with(']') {
                let n: usize = t[i + 1..t.len() - 1].trim().parse().ok()?;
                let el = self.resolve(&t[..i], depth + 1)?;
                return Some(CT::Array(Box::new(el), n));
            }
        }
        if let Some(base) = t.strip_suffix('*') {
            let b = base.trim();
            let is_const = b.split_whitespace().any(|w| w == "const");
            if !b.contains('*') && is_const && strip_quals(b) == "char" {
                return Some(CT::Prim("string"));
            }
            return Some(CT::Prim("pointer"));
        }
        let words: Vec<&str> = t.split_whitespace().filter(|w| !matches!(*w, "const" | "volatile" | "restrict")).collect();
        let n = words.join(" ");
        if let Some(r) = n.strip_prefix("struct ").or_else(|| n.strip_prefix("union ")) {
            return Some(CT::Struct(r.to_string()));
        }
        if n.starts_with("enum ") {
            return Some(CT::Prim("int32"));
        }
        let p = match n.as_str() {
            "void" => "void",
            "_Bool" | "bool" => "bool",
            "char" | "signed char" => "int8",
            "unsigned char" => "uint8",
            "short" | "short int" | "signed short" => "int16",
            "unsigned short" | "unsigned short int" => "uint16",
            "int" | "signed" | "signed int" => "int32",
            "unsigned int" | "unsigned" => "uint32",
            "long" | "long int" | "signed long" | "long long" | "long long int" | "signed long long" => "int64",
            "unsigned long" | "unsigned long int" | "unsigned long long" | "unsigned long long int" => "uint64",
            "float" => "float",
            "double" => "double",
            "__int128" | "unsigned __int128" | "long double" => return None,
            _ => {
                let td = self.typedefs.get(&n)?;
                return self.resolve(td, depth + 1);
            }
        };
        Some(CT::Prim(p))
    }
}

fn scan_files(j: &J, cur: &mut String) {
    match j {
        J::O(v) => {
            for (k, x) in v {
                if k == "includedFrom" {
                    continue;
                }
                if k == "file" {
                    if let Some(s) = x.str() {
                        *cur = s.to_string();
                    }
                } else {
                    scan_files(x, cur);
                }
            }
        }
        J::A(v) => {
            for x in v {
                scan_files(x, cur);
            }
        }
        _ => {}
    }
}
fn ty_of(n: &J) -> String {
    n.get("type").and_then(|t| t.get("qualType")).and_then(|q| q.str()).unwrap_or("").to_string()
}

/// Extracts functions, structs/unions, enum constants and integer, float and
/// string macros declared by `header` (not by the headers it includes).
pub fn header(header: &str, flags: &[String]) -> Result<Vec<Decl>, String> {
    let wrap = tmp("c");
    let inc = if std::path::Path::new(header).exists() {
        format!("#include \"{}\"\n", std::fs::canonicalize(header).map(|p| p.display().to_string()).unwrap_or(header.to_string()))
    } else {
        format!("#include <{}>\n", header)
    };
    std::fs::write(&wrap, &inc).map_err(|e| e.to_string())?;
    let w = wrap.display().to_string();
    let mut a: Vec<String> = vec!["-Xclang".into(), "-ast-dump=json".into(), "-fsyntax-only".into()];
    a.extend(flags.iter().cloned());
    a.push(w.clone());
    let o = run_clang(&a)?;
    if !o.status.success() {
        let _ = std::fs::remove_file(&wrap);
        return Err(format!("clang failed on {}:\n{}", header, String::from_utf8_lossy(&o.stderr).trim_end()));
    }
    let mut m: Vec<String> = vec!["-E".into(), "-dD".into()];
    m.extend(flags.iter().cloned());
    m.push(w);
    let mo = run_clang(&m)?;
    let _ = std::fs::remove_file(&wrap);
    let base = header.rsplit('/').next().unwrap_or(header).to_string();
    let mine = |f: &str| f.ends_with(&format!("/{}", base)) || f == base;

    let root = parse_json(&o.stdout)?;
    let mut ctx = Ctx { typedefs: HashMap::new() };
    let mut cur = String::new();
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut struct_alias: HashMap<String, Vec<String>> = HashMap::new();
    let mut records = vec![];
    let empty = vec![];
    let top = root.get("inner").map(|x| x.arr()).unwrap_or(&empty);
    for n in top {
        if let Some(l) = n.get("loc") {
            scan_files(l, &mut cur);
        }
        let file = cur.clone();
        if let Some(r) = n.get("range") {
            scan_files(r, &mut cur);
        }
        let kind = n.get("kind").and_then(|k| k.str()).unwrap_or("");
        let name = n.get("name").and_then(|k| k.str()).unwrap_or("").to_string();
        match kind {
            "TypedefDecl" => {
                let t = ty_of(n);
                if let Some(s) = t.strip_prefix("struct ").or_else(|| t.strip_prefix("union ")) {
                    struct_alias.entry(s.trim().to_string()).or_default().push(name.clone());
                }
                ctx.typedefs.insert(name, t);
            }
            "FunctionDecl" if mine(&file) && !seen.contains(&name) => {
                if n.get("storageClass").and_then(|s| s.str()) == Some("static") {
                    continue;
                }
                let ft = ty_of(n);
                let ret_s = match ft.find('(') {
                    Some(i) => ft[..i].to_string(),
                    None => continue,
                };
                let mut ok = true;
                let mut args = vec![];
                for p in n.get("inner").map(|x| x.arr()).unwrap_or(&empty) {
                    if p.get("kind").and_then(|k| k.str()) == Some("ParmVarDecl") {
                        match ctx.resolve(&ty_of(p), 0) {
                            Some(t) => args.push(t),
                            None => ok = false,
                        }
                    }
                }
                let ret = ctx.resolve(&ret_s, 0);
                if let (true, Some(ret)) = (ok, ret) {
                    let variadic = matches!(n.get("variadic"), Some(J::B(true)));
                    seen.insert(name.clone());
                    out.push(Decl::Fn { name, args, ret, variadic });
                }
            }
            "RecordDecl" if matches!(n.get("completeDefinition"), Some(J::B(true))) && !name.is_empty() => {
                records.push((n, name, file));
            }
            "EnumDecl" if mine(&file) => {
                let mut next: i128 = 0;
                for c in n.get("inner").map(|x| x.arr()).unwrap_or(&empty) {
                    if c.get("kind").and_then(|k| k.str()) != Some("EnumConstantDecl") {
                        continue;
                    }
                    let cn = c.get("name").and_then(|k| k.str()).unwrap_or("").to_string();
                    let mut v = next;
                    if let Some(e) = c.get("inner").map(|x| x.arr()).and_then(|a| a.first()) {
                        if let Some(x) = e.get("value").and_then(|x| x.str()) {
                            v = x.parse().unwrap_or(next);
                        }
                    }
                    next = v + 1;
                    out.push(Decl::Const { name: cn, val: ConstV::I(v) });
                }
            }
            _ => {}
        }
    }
    for (n, name, file) in records {
        if !mine(&file) {
            continue;
        }
        let union = n.get("tagUsed").and_then(|t| t.str()) == Some("union");
        let mut fields = vec![];
        let mut ok = true;
        for f in n.get("inner").map(|x| x.arr()).unwrap_or(&empty) {
            if f.get("kind").and_then(|k| k.str()) != Some("FieldDecl") {
                continue;
            }
            if f.get("isBitfield").is_some() {
                ok = false;
            }
            let fname = f.get("name").and_then(|k| k.str()).unwrap_or("").to_string();
            match ctx.resolve(&ty_of(f), 0) {
                Some(CT::Prim("string")) => fields.push((fname, CT::Prim("pointer"))),
                Some(t) => fields.push((fname, t)),
                None => ok = false,
            }
        }
        if ok {
            let aliases = struct_alias.get(&name).cloned().unwrap_or_default();
            out.push(Decl::Struct { name, union, fields, aliases });
        }
    }
    // macros
    let text = String::from_utf8_lossy(&mo.stdout);
    let mut cur_file = String::new();
    let mut macros: Vec<(String, String)> = vec![];
    for line in text.lines() {
        if let Some(r) = line.strip_prefix("# ") {
            if let Some(q) = r.find('"') {
                let rest = &r[q + 1..];
                if let Some(e) = rest.find('"') {
                    cur_file = rest[..e].to_string();
                }
            }
            continue;
        }
        if !mine(&cur_file) {
            continue;
        }
        if let Some(d) = line.strip_prefix("#define ") {
            let mut it = d.splitn(2, ' ');
            let name = it.next().unwrap_or("");
            if name.contains('(') {
                continue;
            }
            let body = it.next().unwrap_or("").trim().to_string();
            macros.push((name.to_string(), body));
        }
    }
    let mut known: HashMap<String, i128> = HashMap::new();
    for (name, body) in macros {
        if body.is_empty() {
            continue;
        }
        let val = if body.starts_with('"') && body.ends_with('"') && body.len() >= 2 {
            Some(ConstV::S(body[1..body.len() - 1].to_string()))
        } else if let Some(i) = eval_int(&body, &known) {
            known.insert(name.clone(), i);
            Some(ConstV::I(i))
        } else {
            body.trim_matches(|c| c == '(' || c == ')').trim_end_matches(['f', 'F']).parse::<f64>().ok().filter(|_| body.contains('.')).map(ConstV::F)
        };
        if let Some(v) = val {
            out.push(Decl::Const { name, val: v });
        }
    }
    Ok(out)
}

/// Integer constant expressions of macros: literals (hex/octal, U/L suffixes),
/// other known macros, unary -, ~, parentheses, casts to integer types,
/// + - * << >> | &.
fn eval_int(s: &str, known: &HashMap<String, i128>) -> Option<i128> {
    let toks = tokenize(s)?;
    let mut p = 0;
    let v = expr(&toks, &mut p, known, 0)?;
    (p == toks.len()).then_some(v)
}
fn tokenize(s: &str) -> Option<Vec<String>> {
    let b = s.as_bytes();
    let mut v = vec![];
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if c.is_ascii_alphanumeric() || c == b'_' {
            let st = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            v.push(s[st..i].to_string());
        } else if (c == b'<' || c == b'>') && b.get(i + 1) == Some(&c) {
            v.push(s[i..i + 2].to_string());
            i += 2;
        } else if b"()+-*~|&".contains(&c) {
            v.push((c as char).to_string());
            i += 1;
        } else {
            return None;
        }
    }
    Some(v)
}
fn lit(t: &str) -> Option<i128> {
    let t = t.trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i128::from_str_radix(h, 16).ok()
    } else if t.len() > 1 && t.starts_with('0') {
        i128::from_str_radix(&t[1..], 8).ok()
    } else {
        t.parse().ok()
    }
}
fn prec(op: &str) -> u8 {
    match op {
        "|" => 1,
        "&" => 2,
        "<<" | ">>" => 3,
        "+" | "-" => 4,
        "*" => 5,
        _ => 0,
    }
}
fn expr(t: &[String], p: &mut usize, k: &HashMap<String, i128>, min: u8) -> Option<i128> {
    let mut l = unary(t, p, k)?;
    while *p < t.len() {
        let op = t[*p].as_str();
        let pr = prec(op);
        if pr == 0 || pr <= min {
            break;
        }
        *p += 1;
        let r = expr(t, p, k, pr)?;
        l = match op {
            "|" => l | r,
            "&" => l & r,
            "<<" => l.checked_shl(r as u32)?,
            ">>" => l >> r,
            "+" => l + r,
            "-" => l - r,
            "*" => l.checked_mul(r)?,
            _ => return None,
        };
    }
    Some(l)
}
fn unary(t: &[String], p: &mut usize, k: &HashMap<String, i128>) -> Option<i128> {
    let x = t.get(*p)?.clone();
    *p += 1;
    match x.as_str() {
        "-" => Some(-unary(t, p, k)?),
        "~" => Some(!unary(t, p, k)?),
        "(" => {
            // cast like (int) or (unsigned long)
            let mut q = *p;
            let mut is_cast = false;
            while q < t.len() && t[q] != ")" {
                if !matches!(t[q].as_str(), "int" | "unsigned" | "long" | "short" | "char" | "signed" | "size_t" | "uint32_t" | "int32_t" | "uint64_t" | "int64_t") {
                    break;
                }
                q += 1;
                is_cast = true;
            }
            if is_cast && q < t.len() && t[q] == ")" {
                *p = q + 1;
                return unary(t, p, k);
            }
            let v = expr(t, p, k, 0)?;
            if t.get(*p).map(|s| s.as_str()) != Some(")") {
                return None;
            }
            *p += 1;
            Some(v)
        }
        _ => lit(&x).or_else(|| k.get(&x).copied()),
    }
}

fn ct_ruby(t: &CT) -> Value {
    match t {
        CT::Prim(p) => intern(p),
        CT::Struct(n) => ary_new(vec![intern("struct"), str_from(n)]),
        CT::Array(e, n) => ary_new(vec![intern("array"), ct_ruby(e), int_from_i64(*n as i64)]),
    }
}
/// `[[:fn, name, [args], ret, variadic], [:const, name, value], [:struct, name, union, [[field, type]], [aliases]]]`
pub fn to_ruby(d: &[Decl]) -> Value {
    let out = ary_new(vec![]);
    for x in d {
        let v = match x {
            Decl::Fn { name, args, ret, variadic } => {
                let a = ary_new(vec![]);
                for t in args {
                    ary_push(a, ct_ruby(t));
                }
                ary_new(vec![intern("fn"), str_from(name), a, ct_ruby(ret), Value::from_bool(*variadic)])
            }
            Decl::Const { name, val } => {
                let v = match val {
                    ConstV::I(i) => int_from_i128(*i),
                    ConstV::F(f) => float_new(*f),
                    ConstV::S(s) => str_from(s),
                };
                ary_new(vec![intern("const"), str_from(name), v])
            }
            Decl::Struct { name, union, fields, aliases } => {
                let fs = ary_new(vec![]);
                for (n, t) in fields {
                    let pair = ary_new(vec![str_from(n), ct_ruby(t)]);
                    ary_push(fs, pair);
                }
                let al = ary_new(aliases.iter().map(str_from).collect());
                ary_new(vec![intern("struct"), str_from(name), Value::from_bool(*union), fs, al])
            }
        };
        ary_push(out, v);
    }
    out
}
