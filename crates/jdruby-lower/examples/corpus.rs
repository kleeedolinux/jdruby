//! Corpus run: lower every `.rb` file under the given directories, verify the
//! IR, and report how many lowered without diagnostics.
//!   cargo run -p jdruby-lower --example corpus -- /usr/lib/ruby/3.2.0

use jdruby_lower::{lower, LowerOptions};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn walk(p: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().and_then(|x| x.to_str()) == Some("rb") {
                out.push(p);
            }
        }
    }
}

fn main() {
    let mut files = vec![];
    for a in std::env::args().skip(1) {
        walk(Path::new(&a), &mut files);
    }
    files.sort();
    let verbose = std::env::var("VERBOSE").is_ok();
    let (mut ok, mut syntax, mut unsup, mut bad_ir) = (0, 0, 0, 0);
    let mut kinds: HashMap<String, usize> = HashMap::new();
    for f in &files {
        let src = std::fs::read(f).unwrap();
        let name = f.display().to_string();
        match lower(&src, &LowerOptions { file: name.clone(), ..Default::default() }) {
            Ok(p) => match jdruby_ir::verify::verify(&p) {
                Ok(()) => ok += 1,
                Err(e) => {
                    bad_ir += 1;
                    println!("VERIFY {}: {}", name, e[0]);
                }
            },
            Err(d) => {
                if d.iter().any(|x| x.message.starts_with("jdruby: unsupported")) {
                    unsup += 1;
                    let mut seen = std::collections::HashSet::new();
                    for x in &d {
                        if let Some(rest) = x.message.strip_prefix("jdruby: unsupported syntax: ") {
                            let k = rest.split(" at ").next().unwrap_or(rest).to_string();
                            if seen.insert(k.clone()) {
                                *kinds.entry(k).or_default() += 1;
                            }
                            if verbose {
                                println!("UNSUP {}", x.message);
                            }
                        }
                    }
                } else {
                    syntax += 1;
                    if verbose {
                        println!("SYNTAX {}", d[0]);
                    }
                }
            }
        }
    }
    let total = files.len();
    println!("files: {}  ok: {}  unsupported: {}  syntax-error: {}  verify-fail: {}", total, ok, unsup, syntax, bad_ir);
    println!("ok rate: {:.2}%  (excluding files CRuby 4.0 syntax rejects: {:.2}%)", 100.0 * ok as f64 / total.max(1) as f64, 100.0 * ok as f64 / (total - syntax).max(1) as f64);
    let mut k: Vec<_> = kinds.into_iter().collect();
    k.sort_by(|a, b| b.1.cmp(&a.1));
    for (n, c) in k.iter().take(15) {
        println!("  {:5} files: {}", c, n);
    }
}
