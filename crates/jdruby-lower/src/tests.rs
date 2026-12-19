use super::*;
use jdruby_ir::{print::print_program, verify::verify};

fn lower_ok(src: &str) -> Program {
    let p = lower(src.as_bytes(), &LowerOptions { file: "t.rb".into(), ..Default::default() })
        .unwrap_or_else(|e| panic!("lowering failed: {:?}\n{}", e, src));
    if let Err(e) = verify(&p) {
        panic!("verify failed: {:?}\n{}", e, print_program(&p));
    }
    p
}

#[test]
fn singleton_class_return_is_a_non_local_exit() {
    use jdruby_ir::{FuncKind, Function, Inst, Term, ThrowKind};
    let mut p = lower_ok("def f(receiver); class << receiver; return :done; end; end");
    let body = p.funcs.iter_mut().find(|f| f.kind == FuncKind::ClassBody).unwrap();
    let term = body.blocks.iter_mut().find_map(|b| match &mut b.term {
        Term::Throw { kind, .. } => Some(kind),
        _ => None,
    }).unwrap();
    assert_eq!(*term, ThrowKind::Return);
    *term = ThrowKind::Break;
    assert!(verify(&p).is_err());

    // Unreachable code elimination can remove the defining instruction
    // without renumbering (or deleting) the body in the function table.
    let mut p = lower_ok("def f(x); return; class << x; return :done; end; end");
    let method = p.funcs.iter_mut().find(|f| f.kind == FuncKind::Method).unwrap();
    assert!(method.blocks[0].insts.iter().all(|i| !matches!(i, Inst::SingletonClass { .. })));
    method.blocks.truncate(1);
    assert!(verify(&p).is_ok());

    let mut p = lower_ok("class Example; 1; end");
    let body = p.funcs.iter().position(|f| f.kind == FuncKind::ClassBody).unwrap();
    p.funcs[body].blocks[0].term = Term::Throw { kind: ThrowKind::Return, val: 0 };
    assert!(verify(&p).is_err());
    p.funcs[body].name = Function::SINGLETON_CLASS_NAME.into();
    assert!(verify(&p).is_err());
}

#[test]
fn rescue_exit_preserves_the_pending_exception_or_throw() {
    use jdruby_ir::{Inst, Term};
    for code in ["a rescue b", "begin; a; rescue TypeError; b; rescue; c; end"] {
        let mut p = lower_ok(code);
        let f = &p.funcs[0];
        let (index, previous) = f.blocks.iter().enumerate().find_map(|(index, b)| {
            match b.insts.as_slice() {
                [Inst::PendingSave(r), Inst::ErrinfoSet { src }, Inst::PendingRestore { saved }]
                    if r == saved && r != src && matches!(b.term, Term::Propagate) => Some((index, *src)),
                _ => None,
            }
        }).expect("rescue needs an exceptional exit that restores $!");
        assert!(f.blocks.iter().any(|b| b.handler.is_some_and(|h| h.0 as usize == index)));
        assert!(f.blocks.iter().flat_map(|b| &b.insts).any(|i| {
            matches!(i, Inst::GvarGet { dst, name } if *dst == previous && p.symbols[name.0 as usize] == "$!")
        }));
        // Bad cached or generated handlers must still fail verification.
        p.funcs[0].blocks[index].insts.remove(0);
        assert!(verify(&p).is_err());
    }
}

#[test]
fn block_unwind_restores_errinfo_after_inner_ensure() {
    use jdruby_ir::{FuncKind, Inst, Term};
    for clause in ["rescue", "ensure"] {
        for exit in ["break", "return"] {
            let p = lower_ok(&format!(
                "def f; 1.times do; begin; a; {clause}; begin; {exit}; ensure; b($!); end; end; end; end"
            ));
            let f = p.funcs.iter().find(|f| f.kind == FuncKind::Block).unwrap();
            let mut found = false;
            for b in f.blocks.iter().filter(|b| matches!(b.term, Term::Throw { .. })) {
                // The throw takes the exceptional edge into the inner ensure.
                // Restoring $! here would give b the wrong exception.
                assert!(!b.insts.iter().any(|i| matches!(i, Inst::ErrinfoSet { .. })));
                let inner = &f.blocks[b.handler.unwrap().0 as usize];
                assert!(matches!(inner.insts.first(), Some(Inst::PendingSave(_))));
                let leave = &f.blocks[inner.handler.unwrap().0 as usize];
                assert!(leave.insts.iter().any(|i| matches!(i, Inst::ErrinfoSet { .. })));
                found |= leave.handler.is_some();
            }
            assert!(found, "expected an unwind crossing both the inner ensure and {clause}");
        }
    }
}

#[test]
fn regexp_once_guards_the_interpolation_and_all_exits() {
    use jdruby_ir::Inst;
    let p = lower_ok(r#"def make(x); /#{return :skip if x; x.to_s}/o; end"#);
    let f = p.funcs.iter().find(|f| f.name == "make").unwrap();
    let insts: Vec<_> = f.blocks.iter().flat_map(|b| &b.insts).collect();
    let count = |predicate: fn(&Inst) -> bool| insts.iter().filter(|i| predicate(i)).count();
    assert_eq!(count(|i| matches!(i, Inst::RegexpOnceEnter { .. })), 1);
    assert_eq!(count(|i| matches!(i, Inst::RegexpOnceFinish { src: Some(_), .. })), 1);
    // One cleanup at the inline return, one on exception propagation.
    assert_eq!(count(|i| matches!(i, Inst::RegexpOnceFinish { src: None, .. })), 2);
    let p = lower_ok(r#"def make(x); /#{x}/; end"#);
    assert!(!p.funcs.iter().flat_map(|f| &f.blocks).flat_map(|b| &b.insts)
        .any(|i| matches!(i, Inst::RegexpOnceEnter { .. } | Inst::RegexpOnceFinish { .. })));
}

/// Golden IR dumps: `tests/golden/<name>.rb` -> `<name>.ir`.
/// Regenerate with `UPDATE_GOLDEN=1 cargo test -p jdruby-lower`.
#[test]
fn golden() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let update = std::env::var("UPDATE_GOLDEN").is_ok();
    let mut failed = vec![];
    let mut entries: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
    entries.sort();
    for p in entries {
        if p.extension().and_then(|x| x.to_str()) != Some("rb") {
            continue;
        }
        let src = std::fs::read_to_string(&p).unwrap();
        let out = print_program(&lower_ok(&src));
        let ir = p.with_extension("ir");
        if update || !ir.exists() {
            std::fs::write(&ir, &out).unwrap();
        } else if std::fs::read_to_string(&ir).unwrap() != out {
            failed.push(p.display().to_string());
        }
    }
    assert!(failed.is_empty(), "golden mismatch: {:?}", failed);
}

#[test]
fn captured_local_goes_to_env() {
    let p = lower_ok("x = 1\n[1].each { x += 1 }\np x\n");
    assert_eq!(p.funcs[0].env_slots, vec!["x".to_string()]);
    let s = print_program(&p);
    assert!(s.contains("env[1][0]"), "{}", s);
}

#[test]
fn ractor_captures_distinguish_reads_writes_and_yield() {
    let p = lower_ok("def f(a)\n  b = 1\n  b = 2\n  proc { a += b; yield }\nend\n");
    assert_eq!(p.outer_names.len(), 1);
    let captures = &p.outer_names[0].1;
    assert!(captures.contains(&("a".into(), true, 2)));
    assert!(captures.contains(&("b".into(), false, 2)));
    assert!(captures.contains(&("yield".into(), false, 0)));

    let p = lower_ok("x = 1\nproc { 1.times { x } }\n");
    assert_eq!(p.outer_names.len(), 2);
    for (_, captures) in p.outer_names {
        assert_eq!(captures, vec![("x".into(), false, 1)]);
    }
    let p = lower_ok("if false; x = 2; end; proc { x = 1 if false; x }");
    assert_eq!(p.outer_names[0].1, vec![("x".into(), false, 0)]);
    let p = lower_ok("x = 1; false && (x = 2); proc { x }");
    assert_eq!(p.outer_names[0].1, vec![("x".into(), false, 2)]);
}

#[test]
fn eval_retains_assignment_history_of_lexical_owners() {
    let p = lower_ok("def f(arg); arg = 1; x = 2; y = 3 if false; binding; end");
    assert_eq!(p.slot_writes(1), &[2, 1, 0]);
    let p = lower_ok("x = 1; y = 2; binding");
    assert!(p.env_writes.is_empty());
    let p = lower_ok("x = 1; x = 2; proc { |arg| arg += 1; [binding, x] }");
    assert_eq!(p.slot_writes(0), &[2]);
    assert_eq!(p.slot_writes(1), &[2]);
    assert_eq!(p.outer_names[0].1, vec![("x".into(), false, 2)]);
}

#[test]
fn eval_reports_outer_slot_assignments_during_lowering() {
    let opts = LowerOptions {
        file: "isolated.rb".into(),
        line: 7,
        is_eval: true,
        outer_scope: Some(vec![vec!["x".into(), "y".into()], vec!["x".into()]]),
        isolated_scopes: 1,
        eval_yield: EvalYield::Isolated,
        ..Default::default()
    };
    let mut accesses = Vec::new();
    assert!(lower_eval(b"y", &opts, None, &mut accesses).is_err());
    assert_eq!(accesses, vec![Some((1, 1, false))]);
    accesses.clear();
    assert!(lower_eval(b"[].map { y = 3 }", &opts, None, &mut accesses).is_err());
    assert_eq!(accesses, vec![Some((1, 1, true))]);
    accesses.clear();
    assert!(lower_eval(b"[].map { |y| y = 4 }; if false; y = 3; end", &opts, None, &mut accesses).is_ok());
    assert!(accesses.is_empty());
    assert!(lower_eval(b"x = 5", &opts, None, &mut accesses).is_ok());
    assert_eq!(accesses, vec![Some((0, 0, true))]);
    accesses.clear();
    let err = lower_eval(b"yield", &opts, None, &mut accesses).unwrap_err();
    assert_eq!(err[0].message, "can not yield from isolated Proc");
    assert_eq!(accesses, vec![None]);
    let outside = LowerOptions { eval_yield: EvalYield::OutsideMethod, ..opts.clone() };
    let err = lower_eval(b"-> { yield }", &outside, None, &mut accesses).unwrap_err();
    assert_eq!(err[0].message, "Invalid yield");
    assert!(lower_eval(b"def m; yield; end", &outside, None, &mut accesses).is_ok());
    let err = lower_eval(b"1 +\ny.to_i", &opts, None, &mut accesses).unwrap_err();
    assert_eq!(err[0].line, 7);
}

#[test]
fn uncaptured_local_stays_in_register() {
    let p = lower_ok("x = 1\ny = x + 2\n");
    assert!(p.funcs[0].env_slots.is_empty());
}

#[test]
fn binding_forces_full_env() {
    let p = lower_ok("a = 1\nb = binding\n");
    assert!(p.funcs[0].full_env);
    assert_eq!(p.funcs[0].env_slots.len(), 2);
}

#[test]
fn def_does_not_see_outer_locals() {
    let p = lower_ok("x = 1\ndef f\n  x = 2\nend\n");
    assert!(p.funcs[0].env_slots.is_empty());
    assert!(p.funcs[1].env_slots.is_empty());
}

#[test]
fn block_break_uses_catchbreak() {
    let s = print_program(&lower_ok("r = [1,2].each { |x| break x * 10 }\n"));
    assert!(s.contains("catchbreak") && s.contains("throw Break"), "{}", s);
}

#[test]
fn return_in_block_marks_home() {
    let p = lower_ok("def f\n  [1].each { return 5 }\nend\n");
    assert!(p.funcs[1].catches_return);
}

// A scope that creates a block keeps all its locals in the env (scope.rs
// `all_locals`: `Proc#binding` sees them, cg13); the block's own parameter
// and block-local variable are its own, not the outer ones.
#[test]
fn shadowing_block_param() {
    let p = lower_ok("x = 1\n[2].each { |x| p x }\n");
    assert_eq!(p.funcs[0].env_slots, vec!["x".to_string()]);
    assert!(!print_program(&p).contains("env[1]"), "the block reads its own x");
}

#[test]
fn block_local_var() {
    let p = lower_ok("y = 1\n[2].each { |x; y| y = x }\np y\n");
    assert_eq!(p.funcs[0].env_slots, vec!["y".to_string()]);
    assert!(!print_program(&p).contains("env[1]"), "the block writes its own y");
}

#[test]
fn block_creating_scope_keeps_all_locals_in_env() {
    let p = lower_ok("def t\n  a = 1\n  b = 2\n  helper { 3 }\nend\ndef u\n  c = 1\n  c + 1\nend\n");
    let t = p.funcs.iter().find(|f| f.name == "t").unwrap();
    assert_eq!(t.env_slots, vec!["a".to_string(), "b".to_string()]);
    let u = p.funcs.iter().find(|f| f.name == "u").unwrap();
    assert!(u.env_slots.is_empty());
}

#[test]
fn optional_params_prologue() {
    let s = print_program(&lower_ok("def f(a, b = a + 1, *r, k: 2, **o, &blk); end\n"));
    assert!(s.contains("brundef %1"), "{}", s);
    assert!(s.contains("brundef %3"), "{}", s);
}

#[test]
fn many_constructs_verify() {
    let mut bad: Vec<String> = vec![];
    for src in [
        "a, (b, *c), d = 1, [2, 3, 4], 5",
        "a = *nil",
        "h = {x: 1, **{y: 2}}; x = 1; {x:}",
        "def f(...) = g(...)",
        "def f(*, **, &) = g(*, **, &)",
        "a&.b&.c = 1",
        "a ||= 1; @b ||= 2; $c &&= 3; X ||= 4; A::B ||= 5; @@d ||= 6 rescue nil",
        "x = [1]; x[0] += 1; x[0] ||= 2; o = Object.new; o.foo ||= 1",
        "case 1 when Integer, *[String] then 1 when 2 then 2 else 3 end",
        "case [1, [2, 3]]
in [Integer => a, [b, *c]] if a > 0 then a
in {x: 1, **r} then r
in [*, 3, *post] then post
in ^a | nil then 0
else 1
end",
        "x = {name: 'a'}; x => {name:}; p name; p((1 in Integer))",
        "i = 0; while i < 10; i += 1; next if i == 2; break if i == 8; redo if false; end",
        "begin; x = 1; end while x < 0; until true; end",
        "for a, b in [[1, 2]]; p a + b; end; p a",
        "if (a == 1)..(a == 2) then 1 end",
        "begin; raise 'x'; rescue TypeError, ArgumentError => e; retry; rescue => e; p e; else; 1; ensure; p 2; end",
        "def f; yield 1; ensure; p 1; end",
        "def f; [1].each { |x| return x }; ensure; p 1; end",
        "while true; begin; break; ensure; p 1; end; end",
        "x = \"a#{1}b#@c\" ; y = :\"s#{2}\"; z = /a#{3}/i; w = `ls #{4}`; q = <<~E\n  hi #{x}\nE\n",
        "p __FILE__, __LINE__, __method__, __dir__, __ENCODING__",
        "p defined?(x), defined?(@a), defined?(String), defined?(A::B), defined?(puts), defined?(a.b), defined?(yield), defined?(super)",
        "BEGIN { p 1 }; END { p 2 }",
        "alias foo bar; alias $a $b; undef foo, :bar",
        "class A < B; class << self; def x = 1; end; def self.y; end; end; module M::N; end; class ::C; end",
        "private def foo; end",
        "p 3r, 2i, 1.5r, 10**30, 0x7fffffffffffffff",
        "p [1].map(&:to_s); x = -> (a, b = 1) { a + b }; l = lambda { |z| return z }",
        "[[1, 2]].each { |a, b| p a }; [1].each { p it }; [1].each { p _1 + 1 }",
        "super; super(1, &b); def m; super; end",
        "$~; $1; $&; /(?<nm>x)/ =~ 'x'; p nm",
        "if /x/ then 1 end",
        "a = 1; a = a rescue 2",
        "def f(a, (b, c), *d, e); end",
        "obj.meth(1, *r, k: 2, **o, &blk)",
        "x = 1; pr = proc { x }; 1.then { |y| [y].each { x + y } }",
        "begin; p 1; rescue *[TypeError]; end",
        "eval('1'); instance_eval('x')",
        "p(a: 1, 'b' => 2)",
        "foo[1, 2] = 3; a.b, c[1] = 1, 2",
        "def ==(o) = true; def []=(k, v); end",
        "x = 1 if false; p x",
        "loop do break end",
        "Foo::Bar = 1; ::Baz = 2",
        "p !x, (not y), a != b",
        "def m = puts 'hi'",
        "1.times { |i| next i }",
        "z = 0; [1].each { |x; z| z = x }",
        "def f(**nil); end",
        "x = if a then b elsif c then d else e end",
        "p ->(x) { x }.(1)",
        "a, = *[1]",
        "begin; ensure; end",
        "f(&nil)",
    ] {
        match lower(src.as_bytes(), &LowerOptions { file: "t.rb".into(), ..Default::default() }) {
            Err(e) => bad.push(format!("{}
  => {:?}", src, e)),
            Ok(p) => {
                if let Err(e) = verify(&p) {
                    bad.push(format!("{}
  => verify {:?}
{}", src, e, print_program(&p)));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("
"));
}

#[test]
fn unsupported_is_a_diagnostic() {
    // Errors carry a location; never panic.
    let e = lower(b"def (\n", &LowerOptions { file: "x.rb".into(), ..Default::default() }).unwrap_err();
    assert!(e[0].to_string().starts_with("x.rb:"));
}

#[test]
fn data_only_for_main() {
    let src = b"p DATA.read
__END__
hi
";
    let main = lower(src, &LowerOptions { file: "m.rb".into(), is_main: true, ..Default::default() }).unwrap();
    assert!(print_program(&main).contains("const %"));
    assert!(print_program(&main).contains(":DATA") || print_program(&main).contains("DATA ="));
    let lib = lower(src, &LowerOptions { file: "l.rb".into(), ..Default::default() }).unwrap();
    assert!(!print_program(&lib).contains("seek"));
}

/// cg26 (main 25071): `Inst::map_regs` and `verify::inst_regs` agree on
/// every operand of every instruction the lowering produces for the
/// conformance corpus (tests/lang) and the golden files: a register one of
/// them misses (DefModule's scoped base did) breaks register renaming in
/// the optimisers and the interpreter's dead-temporary clearing.
#[test]
fn map_regs_lists_every_operand() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = vec![];
    let mut st = vec![root.join("tests/lang"), root.join("crates/jdruby-lower/tests/golden")];
    while let Some(d) = st.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                st.push(p);
            } else if p.extension().is_some_and(|x| x == "rb") {
                files.push(p);
            }
        }
    }
    let extra = "module A; end; module A::B; end; x = A; module x::C; end; class x::D < Object; end; defined?(x::E); defined?(x.foo)\n";
    let mut n = 0usize;
    let mut srcs: Vec<Vec<u8>> = files.iter().filter_map(|f| std::fs::read(f).ok()).collect();
    srcs.push(extra.as_bytes().to_vec());
    for src in &srcs {
        let Ok(p) = lower(src, &LowerOptions { file: "t.rb".into(), ..Default::default() }) else { continue };
        for f in &p.funcs {
            for b in &f.blocks {
                for i in &b.insts {
                    let mut a = vec![];
                    jdruby_ir::verify::inst_regs(i, &mut a);
                    let mut j = i.clone();
                    let mut seen = vec![];
                    j.map_regs(&mut |r| {
                        seen.push(r);
                        r + 1_000_000
                    });
                    let mut b2 = vec![];
                    jdruby_ir::verify::inst_regs(&j, &mut b2);
                    let mut sa = a.clone();
                    sa.sort_unstable();
                    seen.sort_unstable();
                    assert_eq!(sa, seen, "map_regs and inst_regs differ on {i:?}");
                    assert!(b2.iter().all(|&r| r >= 1_000_000), "map_regs left a register of {i:?} unmapped");
                    n += 1;
                }
            }
        }
    }
    assert!(n > 10_000, "corpus too small: {n} instructions");
}
