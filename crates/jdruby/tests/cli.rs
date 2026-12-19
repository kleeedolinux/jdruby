//! End-to-end tests of the `jdruby` command (JIT and ahead-of-time).

use std::process::Command;

const JD: &str = env!("CARGO_BIN_EXE_jdruby");

const PROGRAM: &str = r##"
class Pt
  attr_reader :x
  def initialize(x) = @x = x
  def +(o) = Pt.new(@x + o.x)
end
acc = 0
[1, 2, 3].each { |i| acc += i }
v = [1, 2, 3].map { |i| Pt.new(i * 2) }.reduce(:+).x
h = { "a" => v, b: acc }
s = +"str"
s << "ing"
begin
  raise ArgumentError, "boom #{h}"
rescue => e
  puts "#{e.class}: #{e.message}"
ensure
  puts s.upcase
end
def fib(n) = n < 2 ? n : fib(n - 1) + fib(n - 2)
p fib(20), 7 / -2, -7 % 3, 1.5 * 2, 2**70
p ARGV
"##;

const EXPECTED: &str = "ArgumentError: boom {\"a\" => 12, b: 6}\nSTRING\n6765\n-4\n2\n3.0\n1180591620717411303424\n[\"x\", \"y\"]\n";

fn tmp(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("jdruby-cli-{}-{name}", std::process::id()))
}

#[test]
fn version() {
    let o = Command::new(JD).arg("-v").output().unwrap();
    let s = String::from_utf8_lossy(&o.stdout);
    assert!(s.starts_with("jdruby ") && s.contains("ruby 4.0"), "{s}");
}

#[test]
fn bundled_openssl_uses_matching_primitives() {
    let src = r#"
# Simulate a require cache that resolves a conventional extension name
# before the VM can dispatch it to the built-in implementation.
module Kernel
  alias before_cached_require require
  def require(name)
    raise "unexpected extension" if name == "openssl.so" && !$LOADED_FEATURES.include?(name)
    before_cached_require(name)
  end
end
require "openssl"
raise if require("openssl.so")
raise if require("openssl")
cipher = OpenSSL::Cipher.new("aes-128-gcm")
cipher.encrypt
cipher.key = "\0" * 16
cipher.iv = "\0" * 12
cipher.auth_data = ""
out = cipher.update("\0" * 16) + cipher.final
raise unless out.unpack1("H*") == "0388dace60b6a392f328c2b971b2fe78"
raise unless cipher.auth_tag.unpack1("H*") == "ab6e47d42cec13bdf53a67b21257bddf"
"#;
    for args in [vec!["-e", src], vec!["-ropenssl.so", "-e", src]] {
        let o = Command::new(JD).args(args).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
}

#[test]
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn etc_loads_from_the_native_library_directory() {
    let src = r#"
require "rbconfig"
kind, file = $LOAD_PATH.resolve_feature_path("etc")
raise unless kind == :so && File.identical?(file, File.join(RbConfig::CONFIG["archdir"], "etc.so"))
require "etc.so"
raise if require("etc")
raise unless Etc.getpwuid.uid == Process.uid
raise unless Etc::SC_PAGESIZE == Etc::SC_PAGE_SIZE && Etc.sysconf(Etc::SC_PAGE_SIZE) > 0
raise unless Etc.confstr(Etc::CS_PATH).is_a?(String)
IO.pipe { |r, _| raise unless r.pathconf(Etc::PC_PIPE_BUF) > 0 }
"#;
    let o = Command::new(JD).args(["-e", src]).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}

#[test]
fn yaml_scalars_use_implicit_tags_for_the_final_style() {
    let src = r#"
require "yaml"
raise unless nil.to_yaml == "--- \n"
raise unless YAML.dump({ "a" => nil }) == "---\na: \n"
raise unless YAML.unsafe_load(YAML.dump([nil, "", "null", "~", false])) == [nil, "", "null", "~", false]
"#;
    let o = Command::new(JD).args(["-e", src]).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}

#[test]
fn jit_runs_program() {
    let f = tmp("p.rb");
    std::fs::write(&f, PROGRAM).unwrap();
    let o = Command::new(JD).arg(&f).args(["x", "y"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), EXPECTED, "stderr: {}", String::from_utf8_lossy(&o.stderr));
    assert!(o.status.success());
}

#[test]
fn inline_and_exit_status() {
    let o = Command::new(JD).args(["-e", "puts 1+2"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), "3\n");
    let o = Command::new(JD).args(["-e", "raise 'x'"]).output().unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("x (RuntimeError)"));
}

/// cg20: -W0 / -W1 / -W2 / -w / -W set `$VERBOSE` like CRuby (nil, false,
/// true); -W:category is accepted.
#[test]
fn warning_level_flags() {
    for (flags, want) in [
        (&[][..], "false"),
        (&["-W0"][..], "nil"),
        (&["-W1"][..], "false"),
        (&["-W2"][..], "true"),
        (&["-w"][..], "true"),
        (&["-W"][..], "true"),
        (&["-W:no-deprecated"][..], "false"),
    ] {
        let o = Command::new(JD).args(flags).args(["-e", "p $VERBOSE"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), want, "{flags:?} stderr: {}", String::from_utf8_lossy(&o.stderr));
    }
}

/// cg15: the baseline tier from the first call (no LLVM promotion): handlers,
/// raise without handler, loops, fixnum overflow, redefined Integer#+, ivars,
/// line numbers in backtraces; and a process that never promotes does not
/// load libLLVM.
#[test]
fn baseline_tier_semantics_and_lazy_llvm() {
    let src = r#"
class C
  def initialize = @n = 0
  def add(x) = @n += x
  attr_reader :n
end
def loop_sum(k) = (i = 0; s = 0; while i < k; s += i; i += 1; end; s)
def safe(x)
  begin
    raise "bad" if x > 2
    x * 4611686018427387903
  rescue => e
    "rescued #{e.message}"
  end
end
def deep(x) = x < 1 ? raise(ArgumentError, "deep") : deep(x - 1)
def cmp(a, b) = [a < b, a <= b, a > b, a >= b, a == b, a != b, !a, a.nil?]
c = C.new
5.times { |i| c.add(i) }
p c.n, loop_sum(1000), safe(2), safe(3), cmp(1, 2), cmp(2.5, 2)
p((cmp(nil, nil) rescue $!.class))
begin
  deep(3)
rescue ArgumentError => e
  p e.backtrace.size >= 4, e.backtrace[0][/:\d+:/]
end
class Integer
  def +(o) = 42
end
p loop_sum(3)
"#;
    let exp = "10\n499500\n9223372036854775806\n\"rescued bad\"\n[true, true, false, false, false, true, false, false]\n[false, false, true, true, false, true, false, false]\nNoMethodError\ntrue\n\":16:\"\n42\n";
    let f = tmp("baseline.rb");
    std::fs::write(&f, src).unwrap();
    for calls in ["1", "2"] {
        let o = Command::new(JD)
            .arg(&f)
            .env("JDRUBY_BASELINE", "1")
            .env("JDRUBY_BASELINE_CALLS", calls)
            .env("JDRUBY_JIT_CALLS", "2000000000")
            .env("JDRUBY_JIT_LOOPS", "2000000000")
            .env("JDRUBY_TIER_MAIN", "interp")
            .env("JDRUBY_STATS", "1")
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&o.stderr);
        assert_eq!(String::from_utf8_lossy(&o.stdout), exp, "calls={calls} stderr: {err}");
        assert!(err.contains("libLLVM loaded: false"), "{err}");
        assert!(!err.contains("baseline 0 functions"), "{err}");
    }
    let _ = std::fs::remove_file(&f);
}

#[test]
fn require_compiles_with_jit() {
    let dir = tmp("lib");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("helper.rb"), "module Helper\n  def self.twice(x) = x * 2\nend\n").unwrap();
    let o = Command::new(JD)
        .arg("-I")
        .arg(&dir)
        .args(["-r", "helper", "-e", "p Helper.twice(21)"])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), "42\n", "stderr: {}", String::from_utf8_lossy(&o.stderr));
}

/// OSR entry into a main-script loop whose optimised copy has more registers
/// than the interpreter's array (inlined callees, scalar-replaced objects):
/// only the interpreter's registers may be read (the rest start as nil).
#[test]
fn osr_entry_with_extra_registers() {
    let src = r#"
class V
  attr_reader :a, :b
  def initialize(a, b) = (@a = a; @b = b)
  def add(o) = V.new(@a + o.a, @b + o.b)
  def dot(o) = @a * o.a + @b * o.b
end
def sq(x) = x * x
acc = V.new(0, 0)
s = 0
i = 0
while i < 20000
  acc = acc.add(V.new(i % 7, 1))
  s += sq(i % 5) + acc.dot(V.new(1, 0)) % 3
  i += 1
end
p [acc.a, acc.b, s]
"#;
    let f = tmp("osr.rb");
    std::fs::write(&f, src).unwrap();
    let o = Command::new(JD)
        .arg(&f)
        .envs([("JDRUBY_TIER", "1"), ("JDRUBY_TIER_MAIN", "interp"), ("JDRUBY_JIT_SYNC", "1"), ("JDRUBY_JIT_CALLS", "2"), ("JDRUBY_JIT_LOOPS", "20")])
        .output()
        .unwrap();
    let r = Command::new(JD).arg(&f).env("JDRUBY_TIER", "0").output().unwrap();
    assert!(o.status.success(), "stderr: {}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&r.stdout));
}

/// Baseline tier inline paths (cg16) against the interpreter: fixnum floor
/// division / modulo signs, Float and mixed Integer/Float arithmetic incl.
/// heap floats and NaN comparisons, Integer#& | ^ >> incl. redefinition,
/// attr readers/writers incl. frozen receivers, polymorphic call sites,
/// Array literal / [] / []= incl. negative and out-of-range indices and
/// subclasses, block-local env slots, yield, constants.
#[test]
fn baseline_inline_paths_match_interpreter() {
    let src = r#"
class P; attr_accessor :x; def initialize(x) = @x = x; end
class Q; attr_reader :x; def initialize = @x = :q; end
class Sub < Array; def [](i) = :sub; end
K = 3
def dm(a, b) = [a / b, a % b, a.fdiv(b).round(3)]
def fl(a, b) = [a + b, a - b, a * b, a / b, a < b, a <= b, a > b, a >= b]
def bits(a, b) = [a & b, a | b, a ^ b, a >> (b % 64)]
def rd(o) = o.x
def wr(o, v) = (o.x = v)
def ar(a, i) = a[i]
def as(a, i, v) = (a[i] = v)
def lit(a, b) = [a, b, [a], K]
def y2 = yield(1, 2)
def env_sum(n) = (s = 0; n.times { |i| s += i * K }; s)
out = []
3.times do |r|
  [[7, 2], [-7, 2], [7, -2], [-7, -2], [0, 5], [2**61, 3], [-(2**62), -1]].each { |a, b| out << dm(a, b) }
  [[1.5, 2.0], [1.5, 2], [3, 0.5], [1e300, 1e300], [0.0, -0.0], [Float::NAN, 1.0], [-1.0, 0.0], [1.0, 3]].each { |a, b| out << fl(a, b).inspect }
  [[12, 10], [-12, 3], [2**61, 7], [-1, 70]].each { |a, b| out << bits(a, b) }
  ps = [P.new(1), Q.new, P.new(nil)]
  ps.each { |o| out << rd(o) }
  out << wr(P.new(0), r)
  fz = P.new(5).freeze
  out << (begin; wr(fz, 1); rescue => e; e.class; end)
  a = [1, 2, 3]
  out << [ar(a, 0), ar(a, -1), ar(a, 5), ar(a, -9), ar(Sub.new, 0), ar({ 1 => 2 }, 1)]
  out << [as(a, 1, :x), as(a, 4, :y), a]
  out << (begin; as([1].freeze, 0, 2); rescue => e; e.class; end)
  out << lit(r, "s") << y2 { |p, q| p + q } << env_sum(10)
  out << [nil.nil?, [].nil?, 1.nil?]
  if r == 1
    class Integer; def &(o) = :redefined; end
  end
end
p out
"#;
    let f = tmp("bl_inline.rb");
    std::fs::write(&f, src).unwrap();
    let o = Command::new(JD)
        .arg(&f)
        .envs([
            ("JDRUBY_TIER", "1"),
            ("JDRUBY_TIER_MAIN", "interp"),
            ("JDRUBY_BASELINE_CALLS", "1"),
            ("JDRUBY_BASELINE_LOOPS", "1"),
            ("JDRUBY_JIT_CALLS", "2000000000"),
            ("JDRUBY_JIT_LOOPS", "2000000000"),
        ])
        .output()
        .unwrap();
    let r = Command::new(JD).arg(&f).env("JDRUBY_TIER", "0").output().unwrap();
    assert!(o.status.success(), "stderr: {}", String::from_utf8_lossy(&o.stderr));
    assert!(r.status.success(), "stderr: {}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&r.stdout));
}

/// `exit!` while the background compiler thread is inside LLVM: it must
/// `_exit` (running LLVM's static destructors under it aborted: the
/// SIGABRT of Rails' ActiveSupport::Testing::Isolation subprocesses).
#[test]
fn exit_bang_during_background_compile() {
    let mut src = String::new();
    for k in 0..150 {
        src.push_str(&format!("def m{k}(a, b)\n  x = a * {k} + b\n  y = [x, a, b].map {{ |v| v.to_s * 2 }}.join(',')\n  h = {{ x => y, a => b }}\n  h.size + y.size + (x > 3 ? x - 1 : x + 1)\nend\n"));
    }
    src.push_str("s = 0\n");
    for k in 0..150 {
        src.push_str(&format!("3.times {{ |i| s += m{k}(i, 2) }}\n"));
    }
    src.push_str("$stdout.write(s.to_s)\nexit!(0)\n");
    // a required file is interpreted; its hot methods compile in the background
    let dir = tmp("exitbang");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("exitbang.rb"), src).unwrap();
    for _ in 0..8 {
        let o = Command::new(JD)
            .arg("-I")
            .arg(&dir)
            .args(["-e", "require 'exitbang'"])
            .envs([("JDRUBY_JIT_CALLS", "2"), ("JDRUBY_JIT_LOOPS", "2")])
            .output()
            .unwrap();
        assert!(o.status.success() && !o.stdout.is_empty(), "status {:?} stderr: {}", o.status, String::from_utf8_lossy(&o.stderr));
    }
}

/// Forked children while the parent's compiler thread is busy: fork waits
/// for the running compile (no LLVM/allocator lock is inherited held), and
/// a child starts its own compiler thread (fork copies only the caller).
#[test]
fn fork_while_compiling_and_child_compiles() {
    let mut src = String::new();
    for k in 0..60 {
        src.push_str(&format!("def m{k}(a) = [a, {k}].map {{ |v| v.to_s * 2 }}.join(',').size + (a > 3 ? a - 1 : a + 1)\n"));
    }
    src.push_str("def only_in_child(x) = x * 3 + 1\n");
    src.push_str("bad = 0\n8.times do |j|\n");
    for k in 0..60 {
        src.push_str(&format!("  3.times {{ |i| m{k}(i + j) }}\n"));
    }
    src.push_str("  pid = fork do\n    s = 0\n    300.times { |i| s += only_in_child(i) }\n    sleep 0.2\n    s += only_in_child(1)\n    $stdout.write(\"#{s}\\n\")\n    exit!(0) if j.odd?\n  end\n  _, st = Process.wait2(pid)\n  bad += 1 unless st.success?\nend\nputs \"bad=#{bad}\"\n");
    let dir = tmp("forkjit");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("forkjit.rb"), src).unwrap();
    let o = Command::new(JD)
        .arg("-I")
        .arg(&dir)
        .args(["-e", "require 'forkjit'"])
        .envs([("JDRUBY_JIT_CALLS", "2"), ("JDRUBY_JIT_LOOPS", "2"), ("JDRUBY_TIERLOG", "1")])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&o.stdout);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success() && out.ends_with("bad=0\n"), "status {:?} stdout: {out} stderr: {err}", o.status);
    assert_eq!(out.matches("134854\n").count(), 8, "stdout: {out}");
    assert!(err.contains("compiled only_in_child"), "children compiled nothing: {err}");
}

/// cg18: a forked child that baseline-compiles must not overwrite the code the
/// parent compiled after the fork (shared memfd code pages; activerecord
/// reaper_test SEGV / "uninitialized class variable" at wrong lines).
#[test]
fn fork_child_baseline_code_keeps_parent_code() {
    let f = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/lang/02_methods/cg18_fork_baseline_code.rb");
    for (tier, calls) in [("1", "30"), ("1", "2"), ("0", "30")] {
        let o = Command::new(JD).arg(&f).env("JDRUBY_TIER", tier).env("JDRUBY_BASELINE_CALLS", calls).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout), "[431100, 431100, true, true]\n", "tier {tier} calls {calls}: status {:?} {}", o.status, String::from_utf8_lossy(&o.stderr));
    }
}

/// A TracePoint enabled after a method was compiled still sees its calls
/// and lines (its method entries go back to the interpreter while tracing).
#[test]
fn tracepoint_sees_promoted_method() {
    let dir = tmp("tracejit");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("tracejit.rb"),
        "def hot(x)\n  x + 1\nend\ns = 0\n500.times { |i| s += hot(i) }\nsleep 0.3\n500.times { |i| s += hot(i) }\n\
         calls = 0\nlines = 0\ntp = TracePoint.new(:call, :line) { |t| t.event == :call ? calls += 1 : (lines += 1 if t.lineno == 2) }\n\
         tp.enable\n10.times { |i| s += hot(i) }\ntp.disable\n500.times { |i| s += hot(i) }\np [calls, lines, s]\n",
    )
    .unwrap();
    let run = |tier: &str| {
        Command::new(JD).arg("-I").arg(&dir).args(["-e", "require 'tracejit'"]).envs([("JDRUBY_TIER", tier), ("JDRUBY_TIERLOG", "1"), ("JDRUBY_JIT_CALLS", "200"), ("JDRUBY_JIT_SYNC", "1")]).output().unwrap()
    };
    let o = run("1");
    let r = run("0");
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("compiled hot"), "hot was not compiled: {err}");
    assert_eq!(String::from_utf8_lossy(&o.stdout), "[10, 10, 375805]\n", "stderr: {err}");
    assert_eq!(String::from_utf8_lossy(&r.stdout), "[10, 10, 375805]\n");
}

/// `Proc#binding` sees locals of the creating method the block does not
/// reference (Rails `assert_difference` eval / `atom_feed`), in every tier,
/// also after the creating method was promoted to compiled code and with the
/// optimiser's env demotion (lowering `scope.rs` all_locals, opt
/// `envdemote.rs`).
#[test]
fn block_binding_sees_unreferenced_locals() {
    let dir = tmp("bbind");
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("bbind.rb");
    std::fs::write(
        &f,
        "def helper(&b) = b.binding.local_variable_get(:xml)\n\
         def ev(&b) = eval('post + 1', b.binding)\n\
         def setz(&b) = b.binding.local_variable_set(:z, 9)\n\
         def t1\n  xml = :builder\n  helper { |f| f }\nend\n\
         def t2\n  post = 41\n  ev { nil }\nend\n\
         def t3\n  z = 1\n  setz { }\n  z\nend\n\
         def t4\n  xml = :x4\n  [1].map { |i| helper { i } }\nend\n\
         r = nil\n2000.times { r = [t1, t2, t3, t4] }\np r\n",
    )
    .unwrap();
    for tier in ["0", "1", "2"] {
        let o = Command::new(JD).arg(&f).env("JDRUBY_TIER", tier).output().unwrap();
        assert_eq!(
            String::from_utf8_lossy(&o.stdout),
            "[:builder, 42, 9, [:x4]]\n",
            "tier {tier}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
}

/// Binding of an escaped block (stored by a non-core method, read and
/// written after the creating call returned, also after the creating method
/// returned), and a user redefinition of a core iterator name (`each`,
/// `times`) that reads `blk.binding`: identical to CRuby in every tier, also
/// after promotion (cg14, envdemote.rs).
#[test]
fn block_binding_escaped_and_redefined_iterators() {
    let dir = tmp("bbind2");
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("bbind2.rb");
    std::fs::write(
        &f,
        "$keep = nil\n\
         def keep(&b) = ($keep = b)\n\
         def bget(n) = $keep.binding.local_variable_get(n)\n\
         def bset(n, v) = $keep.binding.local_variable_set(n, v)\n\
         def e1\n  a = 1\n  keep { }\n  a = 2\n  r = bget(:a)\n  bset(:a, 5)\n  [r, a]\nend\n\
         def e2\n  q = 7\n  keep { }\n  q = 8\n  nil\nend\n\
         def e3\n  w = 1\n  pr = proc { }\n  w = 3\n  pr.binding.local_variable_get(:w)\nend\n\
         r = nil\n3000.times { e2; x = bget(:q); r = [e1, x, e3] }\np r\n\
         def t1\n  s = :before\n  [1].each { }\n  s\nend\n\
         def t2\n  u = 10\n  3.times { }\n  u\nend\n\
         3000.times { t1; t2 }\n\
         class Array\n  def each(&b)\n    $seen = b.binding.local_variable_get(:s)\n    b.binding.local_variable_set(:s, :after)\n    self\n  end\nend\n\
         class Integer\n  def times(&b) = ($keep = b; self)\nend\n\
         r2 = [t1, $seen]\nr3 = t2\nbset(:u, 99)\np [r2, r3, bget(:u)]\n",
    )
    .unwrap();
    for tier in ["0", "1", "2"] {
        let o = Command::new(JD).arg(&f).env("JDRUBY_TIER", tier).output().unwrap();
        assert_eq!(
            String::from_utf8_lossy(&o.stdout),
            "[[2, 5], 8, 3]\n[[:after, :before], 10, 99]\n",
            "tier {tier}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
}

/// Unique-definition self-recursive direct calls (cg14, assume.rs
/// `jd_rt_name_word`): a second definition of the name (a subclass override
/// reached through `super`), a redefinition and `remove_method` after the
/// recursive method was compiled are all seen.
#[test]
fn unique_definition_self_calls_see_new_definitions() {
    let dir = tmp("uniq");
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("uniq.rb");
    std::fs::write(
        &f,
        "def fib(n) = n < 2 ? n : fib(n - 1) + fib(n - 2)\n\
         class A\n  def f(n) = n == 0 ? :a : f(n - 1)\nend\n\
         r = nil\n300.times { r = [fib(12), A.new.f(3)] }\np r\n\
         class B < A\n  def f(n) = n == 3 ? super : :b\nend\n\
         p [B.new.f(3), A.new.f(3), fib(10)]\n\
         def fib(n) = n < 1 ? 1 : 2 * fib(n - 1)\n\
         p fib(4)\n\
         class Object\n  remove_method :fib\nend\n\
         p((fib(2) rescue :gone))\n",
    )
    .unwrap();
    for (tier, calls) in [("0", "200"), ("1", "200"), ("1", "2"), ("2", "200")] {
        let o = Command::new(JD).arg(&f).env("JDRUBY_TIER", tier).env("JDRUBY_JIT_CALLS", calls).env("JDRUBY_JIT_SYNC", "1").output().unwrap();
        assert_eq!(
            String::from_utf8_lossy(&o.stdout),
            "[144, :a]\n[:b, :a, 55]\n16\n:gone\n",
            "tier {tier} calls {calls}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
}

/// The runtime's copy of the core iterator names equals envdemote's.
#[test]
fn core_iter_lists_agree() {
    assert_eq!(jdruby_runtime::assume::CORE_ITER_NAMES, jdruby_opt::envdemote::NO_SPILL);
}

/// Coverage sees required files: the loader reports their executable lines.
#[test]
fn coverage_sees_required_file() {
    let dir = tmp("cov");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("covlib.rb"), "def cv(x)\n  x + 1\nend\ncv(1)\ncv(2)\n").unwrap();
    let o = Command::new(JD)
        .arg("-I")
        .arg(&dir)
        // (lib/coverage.rb is still the stub; jdruby/coverage is the real one)
        .args(["-e", "require 'jdruby/coverage'; Coverage.start; require 'covlib'; r = Coverage.result.find { |k, _| k.end_with?('covlib.rb') }; p r && r[1]"])
        .output()
        .unwrap();
    let s = String::from_utf8_lossy(&o.stdout);
    assert!(s.contains('2') && s.contains("nil"), "stdout: {s} stderr: {}", String::from_utf8_lossy(&o.stderr));
}

/// Coverage line counts of a required file are the same in every tier
/// (cg17): under `JDRUBY_TIER=2` a file loaded while Coverage is on is
/// interpreted (eager code fires no line events), and baseline code (the
/// method is called 100 times: baseline-compiled at 30) counts like the
/// interpreter. Expected = CRuby 4.0.
#[test]
fn coverage_counts_in_every_tier() {
    let dir = tmp("cov2");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("covlib2.rb"), "def cv(x)\n  x + 1\nend\n100.times { |i| cv(i) }\n").unwrap();
    for tier in ["0", "1", "2"] {
        let o = Command::new(JD)
            .arg("-I")
            .arg(&dir)
            .args(["-e", "require 'jdruby/coverage'; Coverage.start; require 'covlib2'; r = Coverage.result.find { |k, _| k.end_with?('covlib2.rb') }; p r && r[1]"])
            .env("JDRUBY_TIER", tier)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout), "[1, 100, nil, 101]\n", "tier {tier}: {}", String::from_utf8_lossy(&o.stderr));
    }
}

/// A TracePoint sees call, return and line events of a method running
/// baseline code at the default thresholds (cg17; the LLVM variant of this
/// is `tracepoint_sees_promoted_method`).
#[test]
fn tracepoint_sees_baseline_method() {
    let src = "def warm(x)\n  x + 1\nend\ns = 0\n200.times { |i| s += warm(i) }\n\
               ev = Hash.new(0)\ntp = TracePoint.new(:call, :return, :line) { |t| ev[t.event] += 1 if t.method_id == :warm }\n\
               tp.enable\n10.times { |i| s += warm(i) }\ntp.disable\n200.times { |i| s += warm(i) }\np [ev[:call], ev[:return], ev[:line], s]\n";
    let dir = tmp("tpbl");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tpbl.rb"), src).unwrap();
    for (tier, log) in [("1", true), ("0", false)] {
        let o = Command::new(JD).arg("-I").arg(&dir).args(["-e", "require 'tpbl'"]).env("JDRUBY_TIER", tier).env("JDRUBY_BLLOG", "1").output().unwrap();
        let err = String::from_utf8_lossy(&o.stderr);
        if log {
            assert!(err.contains("jdruby baseline: warm"), "warm was not baseline-compiled: {err}");
        }
        assert_eq!(String::from_utf8_lossy(&o.stdout), "[10, 10, 10, 40255]\n", "tier {tier}: {err}");
    }
}

#[test]
fn aot_build_runs() {
    let f = tmp("a.rb");
    let exe = tmp("a.exe");
    std::fs::write(&f, PROGRAM).unwrap();
    let o = Command::new(JD).arg("build").arg(&f).arg("-o").arg(&exe).output().unwrap();
    assert!(o.status.success(), "build: {}", String::from_utf8_lossy(&o.stderr));
    let o = Command::new(&exe).args(["x", "y"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), EXPECTED, "stderr: {}", String::from_utf8_lossy(&o.stderr));
}

/// cg18: `jdruby build` makes one self-contained executable. It is copied
/// alone into an empty directory and run with an empty environment (no
/// JDRUBY_LIB, no HOME, libLLVM pointed nowhere) and must print what CRuby
/// prints for the same script. Returns (stdout, stderr, status).
fn aot_isolated(script: &str, extra: &[&str], name: &str) -> (String, String, std::process::ExitStatus) {
    aot_isolated_args(script, extra, name, &[], &[])
}

/// `aot_isolated` with run arguments and build-time environment.
fn aot_isolated_args(script: &str, extra: &[&str], name: &str, args: &[&str], benv: &[(&str, &str)]) -> (String, String, std::process::ExitStatus) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = tmp(&format!("aot-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("run")).unwrap();
    let exe = dir.join(name);
    let o = Command::new(JD).current_dir(&root).arg("build").arg(script).args(extra).arg("-o").arg(&exe).envs(benv.iter().copied()).output().unwrap();
    assert!(o.status.success(), "build {script}: {}", String::from_utf8_lossy(&o.stderr));
    let run_exe = dir.join("run").join(name);
    std::fs::copy(&exe, &run_exe).unwrap();
    std::fs::remove_file(&exe).unwrap();
    let o = Command::new(&run_exe)
        .args(args)
        .current_dir(dir.join("run"))
        .env_clear()
        .env("JDRUBY_LLVM_LIB", "/nonexistent/libLLVM.so")
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .output()
        .unwrap();
    let r = (String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned(), o.status);
    let _ = std::fs::remove_dir_all(&dir);
    r
}

#[test]
fn aot_multi_file_app_isolated() {
    let (out, err, st) = aot_isolated("tests/aot/multi/app.rb", &["--with", "tests/aot/multi/lib"], "multi");
    assert!(st.success(), "status {st:?}: {err}");
    assert_eq!(
        out,
        "hello AOT! from lib\n12.566\napp.rb\nembedded data file\ntrue\n{\"a\":[1,2,2]}\n{\"x\" => [true, nil, 1.5]}\n18\n6765\ntrue\ndata after end\n",
        "stderr: {err}"
    );
}

#[test]
fn aot_eval_isolated() {
    let (out, err, st) = aot_isolated("tests/aot/eval_app.rb", &[], "evalapp");
    assert!(st.success(), "status {st:?}: {err}");
    assert_eq!(out, "20\n5\n42\nCalc\n4072000\n[\"virt.rb\", 42]\n", "stderr: {err}");
}

#[test]
fn aot_stdlib_isolated() {
    let (out, err, st) = aot_isolated("tests/aot/stdlib_app.rb", &["--strip"], "stdapp");
    assert!(st.success(), "status {st:?}: {err}");
    assert_eq!(
        out,
        "{\"a\":1,\"b\":[3,7]}\n{\n  \"k\": [\n    1,\n    2,\n    3\n  ]\n}\n[1, {z: \"w\"}]\ntrue\n",
        "stderr: {err}"
    );
}

/// An AOT executable never loads libLLVM (it does not promote by default),
/// also when the library exists, and embedded files appear under
/// /jdruby-embedded/.
#[test]
fn aot_maps_no_llvm() {
    let src = tmp("aotmaps.rb");
    std::fs::write(
        &src,
        "def fib(n) = n < 2 ? n : fib(n - 1) + fib(n - 2)\np fib(24)\n\
         eval('def g(x) = x + 1'); s = 0; 30000.times { |i| s += g(i) }; p s\n\
         p File.read('/proc/self/maps').include?('libLLVM')\np __FILE__.start_with?('/jdruby-embedded/')\n",
    )
    .unwrap();
    let exe = tmp("aotmaps");
    let o = Command::new(JD).arg("build").arg(&src).arg("-o").arg(&exe).output().unwrap();
    assert!(o.status.success(), "build: {}", String::from_utf8_lossy(&o.stderr));
    let o = Command::new(&exe).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), "46368\n450015000\nfalse\ntrue\n", "stderr: {}", String::from_utf8_lossy(&o.stderr));
}

const LIBS_APP_OUT: &str = "{\"n\":4,\"s\":[1,2,3]}\n{\"a\" => [1, 2.5, nil]}\n0,4,8,\nINFO: hello\nDEBUG: dbg\n2024-02-29T12:34:56Z\n2024\n981173106\ntrue\n";

/// cg19: `--release` compiles every required file (json, set, optparse,
/// erb, logger, time) ahead of time; the output is CRuby's and every
/// required file is reported compiled.
#[test]
fn aot_release_libs_isolated() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let exe = tmp("libs-rel");
    let o = Command::new(JD).current_dir(&root).args(["build", "--release", "tests/aot/libs_app.rb", "-o"]).arg(&exe).output().unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "build: {err}");
    let line = err.lines().find(|l| l.contains("required files compiled ahead of time")).unwrap_or_else(|| panic!("no coverage line: {err}"));
    let w: Vec<&str> = line.split_whitespace().collect();
    assert_eq!(w[2], w[4], "not every file compiled: {line}");
    let _ = std::fs::remove_file(&exe);
    let (out, err, st) = aot_isolated("tests/aot/libs_app.rb", &["--release"], "libsrel");
    assert!(st.success(), "status {st:?}: {err}");
    assert_eq!(out, LIBS_APP_OUT, "stderr: {err}");
    // a default (fast) build gives the same output
    let (out, err, st) = aot_isolated("tests/aot/libs_app.rb", &[], "libsdef");
    assert!(st.success(), "status {st:?}: {err}");
    assert_eq!(out, LIBS_APP_OUT, "stderr: {err}");
}

/// cg19: embedded directories are listable, `__FILE__ == $0`, ARGV,
/// at_exit and the exit status.
#[test]
fn aot_dir_listing_isolated() {
    for rel in [&[][..], &["--release"][..]] {
        let mut extra = vec!["--with", "tests/aot/multi/lib"];
        extra.extend_from_slice(rel);
        let (out, err, st) = aot_isolated_args("tests/aot/dir_app.rb", &extra, "dirapp", &["a", "b"], &[]);
        assert_eq!(st.code(), Some(3), "status {st:?}: {err}");
        assert_eq!(
            out,
            "[\"greeter.rb\", \"shapes/circle.rb\", \"util.rb\"]\n[\"data.txt\", \"greeter.rb\", \"shapes\", \"util.rb\"]\n[\"circle.rb\"]\n\
             [\".\", \"..\", \"circle.rb\"]\ntrue\ntrue\nfalse\n[\"data.txt\"]\n\"constant\"\ntrue\n[\"a\", \"b\"]\nat_exit ran\n",
            "stderr: {err}"
        );
    }
}

/// cg19: signals, uncaught exceptions and `exit!` in an AOT executable.
#[test]
fn aot_signals_and_exit_codes() {
    let cases: [(&str, &str, i32); 3] = [
        ("Signal.trap('TERM') { puts 'term'; exit 7 }\nProcess.kill('TERM', Process.pid)\nsleep 5\nputs 'not reached'\n", "term\n", 7),
        ("at_exit { puts 'bye' }\nraise ArgumentError, 'boom'\n", "bye\n", 1),
        ("at_exit { puts 'skipped' }\n$stdout.flush\nexit!(4)\n", "", 4),
    ];
    for (i, (src, want, code)) in cases.iter().enumerate() {
        let f = tmp(&format!("sig{i}.rb"));
        let exe = tmp(&format!("sig{i}"));
        std::fs::write(&f, src).unwrap();
        let o = Command::new(JD).arg("build").arg(&f).arg("-o").arg(&exe).output().unwrap();
        assert!(o.status.success(), "build: {}", String::from_utf8_lossy(&o.stderr));
        let o = Command::new(&exe).env_clear().output().unwrap();
        let err = String::from_utf8_lossy(&o.stderr);
        assert_eq!(String::from_utf8_lossy(&o.stdout), *want, "case {i}: {err}");
        assert_eq!(o.status.code(), Some(*code), "case {i}: {err}");
        if i == 1 {
            assert!(err.contains("boom (ArgumentError)"), "{err}");
        }
        let _ = std::fs::remove_file(&exe);
    }
}

/// cg19: a pure-Ruby gem (rack: Rack app served over TCPServer) and a C
/// extension gem (msgpack) embedded with `--gem`. Needs an installed gem
/// home with both (JDRUBY_TEST_GEM_HOME, default ~/jdruby/gems-test/home):
/// skipped when absent.
#[test]
fn aot_gems_isolated() {
    let home = std::env::var("JDRUBY_TEST_GEM_HOME")
        .unwrap_or_else(|_| format!("{}/jdruby/gems-test/home", std::env::var("HOME").unwrap_or_default()));
    let has = |g: &str| std::fs::read_dir(format!("{home}/gems")).is_ok_and(|rd| rd.flatten().any(|e| e.file_name().to_string_lossy().starts_with(g)));
    if !has("rack-3") || !has("msgpack-") {
        eprintln!("aot_gems_isolated: skipped (no rack/msgpack in {home})");
        return;
    }
    for rel in [&[][..], &["--release"][..]] {
        let mut extra = vec!["--gem", "rack", "--gem", "msgpack", "--strip"];
        extra.extend_from_slice(rel);
        let (out, err, st) = aot_isolated_args("tests/aot/gem_app.rb", &extra, "gemapp", &[], &[("GEM_HOME", &home)]);
        assert!(st.success(), "status {st:?}: {err}");
        assert_eq!(out, "200\nhi 1\n4\nhi 2\n17\n{\"a\" => [1, 2.5, nil, \"s\"]}\n", "stderr: {err}");
    }
}

/// cg19: the precompiled library (`jdruby build-lib`, next to the binary)
/// runs required stdlib files compiled, with the same output; a stale
/// entry (source changed) and `--interp` fall back to the source. Skipped
/// when the library has not been built (it takes minutes on a cold cache).
#[test]
fn precomp_library_used_and_falls_back() {
    let lib = std::path::Path::new(JD).with_file_name("jdruby-precomp.so");
    if !lib.exists() {
        eprintln!("precomp test: skipped ({} not built)", lib.display());
        return;
    }
    let code = "require 'set'; require 'json'; puts JSON.generate(Set[3, 1].to_a), Set[1].include?(1)";
    let run = |env: &[(&str, &str)], extra: &[&str]| {
        let o = Command::new(JD).args(extra).args(["-e", code]).env("JDRUBY_PRECOMP_LOG", "1").envs(env.iter().copied()).output().unwrap();
        (String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
    };
    let (a, ea) = run(&[], &[]);
    if ea.contains("precompiled library ignored") {
        eprintln!("precomp test: skipped (library built by another jdruby: run jdruby build-lib)");
        return;
    }
    let (b, eb) = run(&[("JDRUBY_PRECOMP", "0")], &[]);
    let (c, ec) = run(&[], &["--interp"]);
    assert_eq!(a, "[3,1]\ntrue\n", "{ea}");
    assert_eq!(a, b, "{eb}");
    assert_eq!(a, c, "{ec}");
    assert!(ea.contains("jdruby: precompiled ") && ea.contains("/json/common.rb"), "no precompiled file used: {ea}");
    assert!(!eb.contains("jdruby: precompiled ") && !ec.contains("jdruby: precompiled "));
    // stale: a copy of a library file with other contents at the same path is not covered
    let dir = tmp("precomp-stale");
    let _ = std::fs::create_dir_all(&dir);
    std::fs::write(dir.join("shellwords.rb"), "puts 'my shellwords'\n").unwrap();
    let o = Command::new(JD).arg("-I").arg(&dir).args(["-e", "require 'shellwords'"]).env("JDRUBY_PRECOMP_LOG", "1").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), "my shellwords\n");
    let _ = std::fs::remove_dir_all(&dir);
}

/// cg19: violations of checked annotations raise at the point of violation
/// (docs/annotations.md), in every tier.
/// cg22 lazy lowering: method bodies of a required file are lowered on
/// their first call; metadata works before that, a changed source raises.
#[test]
fn lazy_lowering_of_required_methods() {
    let lib = tmp("cg22_lazy_lib.rb");
    std::fs::write(&lib, "class L\n  def a(x, y = 1, *r, k:, &b) = [x, y, r, k]\n  def blk = [1, 2].map { |v| v * 2 }\n  def later = :later\nend\n").unwrap();
    let main = format!(
        "require {:?}\nm = L.instance_method(:a)\np m.parameters, m.arity, m.source_location[1]\nFile.write({:?}, File.read({:?}) + \"\\n# edited\\n\")\nbegin; p L.new.a(1, k: 2); rescue RuntimeError => e; p e.message.include?(\"source changed\"); end\n",
        lib.display().to_string(),
        lib.display().to_string(),
        lib.display().to_string()
    );
    for (lazy, last) in [("1", "true"), ("0", "[1, 1, [], 2]")] {
        for tier in ["0", "1"] {
            std::fs::write(&lib, "class L\n  def a(x, y = 1, *r, k:, &b) = [x, y, r, k]\n  def blk = [1, 2].map { |v| v * 2 }\n  def later = :later\nend\n").unwrap();
            // cg22's opt-in scheme: only without cg24 lazy defs
            let o = Command::new(JD)
                .args(["-e", &main])
                .env("JDRUBY_TIER", tier)
                .env("JDRUBY_LAZY_LOWER", lazy)
                .env("JDRUBY_LAZY_WINDOW", "0")
                .env("JDRUBY_LAZY_DEF", "0")
                .output()
                .unwrap();
            assert_eq!(
                String::from_utf8_lossy(&o.stdout),
                format!("[[:req, :x], [:opt, :y], [:rest, :r], [:keyreq, :k], [:block, :b]]\n-3\n2\n{last}\n"),
                "lazy {lazy} tier {tier}: {}",
                String::from_utf8_lossy(&o.stderr)
            );
        }
    }
}

/// cg24 lazy defs: a file loaded by a relative path, then `Dir.chdir`, then
/// changed on disk: its methods are lowered on the first call from the
/// source read at load (kept in memory), with the right lines and frozen
/// literals; `JDRUBY_LAZY_CHECK=1` compares every lazily lowered method with
/// the eager lowering. (Replaces cg22's re-reading scheme test.)
#[test]
fn lazy_defs_after_chdir_and_edit() {
    let lib = tmp("cg24_lazy_rel.rb");
    let src = "# frozen_string_literal: true\nclass LR\n  def m(a, b = 2, *r, k: 1, &blk)\n    [a + b, 'lit'.frozen?, __LINE__, [1].map { |x| x + a }]\n  end\n  def e = :endless\n  def boom\n    raise 'x'\n  end\nend\n";
    std::fs::write(&lib, src).unwrap();
    let dir = lib.parent().unwrap();
    let name = lib.file_name().unwrap().to_string_lossy().into_owned();
    let code = format!(
        "load '{name}'\nDir.chdir('/')\nFile.write({:?}, 'garbage(')\np LR.instance_method(:m).parameters\np LR.new.m(1), LR.new.e\nbegin; LR.new.boom; rescue => x; p x.backtrace[0][/\\d+:in/]; end\n",
        lib.to_string_lossy()
    );
    for check in ["0", "1"] {
        let o = Command::new(JD)
            .current_dir(dir)
            .args(["-e", &code])
            .env("JDRUBY_LAZY_DEF", "1")
            .env("JDRUBY_LAZY_CHECK", check)
            .env("JDRUBY_HIR_CACHE", "0")
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&o.stdout),
            "[[:req, :a], [:opt, :b], [:rest, :r], [:key, :k], [:block, :blk]]\n[3, true, 4, [2]]\n:endless\n\"8:in\"\n",
            "check={check} {}",
            String::from_utf8_lossy(&o.stderr)
        );
        std::fs::write(&lib, src).unwrap();
    }
    // installed-file mode (`JDRUBY_LAZY_SRC=disk`): the source is read again
    // at the first call; unchanged works, changed raises (never wrong code)
    let lib2 = tmp("cg24_lazy_disk.rb");
    std::fs::write(&lib2, "class LD\n  def a = :a\n  def b\n    :b\n  end\nend\n").unwrap();
    let code2 = format!(
        "load {p:?}\nsleep 0.02\nFile.write({p:?}, File.read({p:?}).sub('def b', 'def c'))\nbegin; p LD.new.b; rescue RuntimeError => e; p e.message.include?('changed'); end\nload {p:?}\np LD.new.c\n",
        p = lib2.to_string_lossy()
    );
    let o = Command::new(JD).args(["-e", &code2]).env("JDRUBY_LAZY_DEF", "1").env("JDRUBY_LAZY_SRC", "disk").env("JDRUBY_HIR_CACHE", "0").output().unwrap();
    // (the edited file's `c` keeps `b`'s body)
    assert_eq!(String::from_utf8_lossy(&o.stdout), "true\n:b\n", "{}", String::from_utf8_lossy(&o.stderr));
    let _ = std::fs::remove_file(&lib2);
    let _ = std::fs::remove_file(&lib);
}

/// cg24 HIR cache: a cold run writes the entry, a warm run uses it, an
/// edited file is lowered again, a read-only cache directory is harmless.
#[test]
fn hir_cache_cold_warm_edit_readonly() {
    let lib = tmp("cg24_cache_lib.rb");
    let cache = tmp("cg24_cache_dir");
    let _ = std::fs::remove_dir_all(&cache);
    std::fs::create_dir_all(&cache).unwrap();
    let run = |want: &str| {
        let o = Command::new(JD)
            .args(["-e", &format!("load {:?}; p CL.new.v", lib.to_string_lossy())])
            .env("JDRUBY_LAZY_DEF", "1")
            .env("XDG_CACHE_HOME", &cache)
            .env("JDRUBY_MEM_STATS", "1")
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout), want, "{}", String::from_utf8_lossy(&o.stderr));
        let e = String::from_utf8_lossy(&o.stderr).into_owned();
        e.lines().find(|l| l.contains("hir_cache")).unwrap_or("").to_string()
    };
    std::fs::write(&lib, "class CL\n  def v = 1\n  def w\n    :w\n  end\nend\n").unwrap();
    let a = run("1\n");
    assert!(a.contains("misses=1 writes=1"), "{a}");
    let b = run("1\n");
    assert!(b.contains("hits=1 misses=0"), "{b}");
    // same size, other content
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&lib, "class CL\n  def v = 2\n  def w\n    :w\n  end\nend\n").unwrap();
    let c = run("2\n");
    assert!(c.contains("misses=1"), "{c}");
    // read-only cache directory: still runs, nothing written
    let d = cache.join("jdruby-hir");
    for e in std::fs::read_dir(&d).unwrap() {
        std::fs::remove_file(e.unwrap().path()).unwrap();
    }
    let mut perm = std::fs::metadata(&d).unwrap().permissions();
    perm.set_readonly(true);
    std::fs::set_permissions(&d, perm.clone()).unwrap();
    let r = run("2\n");
    assert!(r.contains("writes=0"), "{r}");
    #[allow(clippy::permissions_set_readonly_false)]
    perm.set_readonly(false);
    std::fs::set_permissions(&d, perm).unwrap();
    let _ = std::fs::remove_dir_all(&cache);
    let _ = std::fs::remove_file(&lib);
}

/// cg22: `--enable/--disable-frozen-string-literal` (CRuby 4.0 semantics:
/// the magic comment wins; the default is chilled), every tier.
#[test]
fn frozen_string_literal_switches() {
    let src = "s = 'a'; p s.frozen?, 'a'.equal?('a')\nbegin; s << 'b'; p s; rescue FrozenError => e; p e.class; end\n";
    let off = "# frozen_string_literal: false\ns = 'a'; p s.frozen?\n";
    let on = "# frozen_string_literal: true\ns = 'a'; p s.frozen?\n";
    for tier in ["0", "1", "2"] {
        let run = |args: &[&str], code: &str| {
            let mut a: Vec<&str> = args.to_vec();
            a.extend(["-e", code]);
            let o = Command::new(JD).args(&a).env("JDRUBY_TIER", tier).output().unwrap();
            String::from_utf8_lossy(&o.stdout).into_owned()
        };
        assert_eq!(run(&[], src), "false\nfalse\n\"ab\"\n", "tier {tier}");
        for f in ["--enable-frozen-string-literal", "--enable=frozen-string-literal"] {
            assert_eq!(run(&[f], src), "true\ntrue\nFrozenError\n", "tier {tier} {f}");
            assert_eq!(run(&[f], off), "false\n", "tier {tier} {f}");
        }
        for f in ["--disable-frozen-string-literal", "--disable=frozen-string-literal"] {
            assert_eq!(run(&[f], src), "false\nfalse\n\"ab\"\n", "tier {tier} {f}");
            assert_eq!(run(&[f], on), "true\n", "tier {tier} {f}");
        }
    }
}

#[test]
fn annotations_violations_raise() {
    let pre = "# jdruby: typed\nrequire 'jdruby/annotations'\n";
    let cases: [(&str, &str); 9] = [
        ("class A; extend JDRuby::Annotations\n#: (Integer, Integer) -> Integer\ndef add(a, b) = a + b\nend\nbegin; A.new.add(1, 'x'); rescue TypeError => e; puts e.message; end\np A.new.add(1, 2)\n",
         "add: parameter b must be Integer (got String)\n3\n"),
        ("class A; extend JDRuby::Annotations\n#: (Float?) -> Float\ndef f(x) = x || 0.5\nend\np A.new.f(nil)\nbegin; A.new.f(1); rescue TypeError => e; puts e.message; end\n",
         "0.5\nf: parameter x must be Float or nil (got Integer)\n"),
        ("class A; extend JDRuby::Annotations\nfinal def k = 1\nend\nbegin; class A; def k = 2; end; rescue FrozenError => e; puts e.message; end\np A.new.k\n",
         "can't redefine final method A#k\n1\n"),
        ("class A; extend JDRuby::Annotations\nfinal def k = 1\nend\nclass B < A\nbegin; def k = 2; rescue FrozenError => e; puts e.message; end\nend\np B.new.k\n",
         "can't override final method A#k in B\n1\n"),
        ("class A; extend JDRuby::Annotations\ndef m = 1\nsealed!\nend\nbegin; class A; def m = 2; end; rescue JDRuby::SealedError => e; puts e.message; end\np A.new.m\n",
         "can't add method m to sealed A\n1\n"),
        ("class A; extend JDRuby::Annotations\ndef m = 1\nsealed!\nend\nbegin; A.send(:remove_method, :m); rescue JDRuby::SealedError => e; puts e.message; end\n",
         "can't remove method m from sealed A\n"),
        ("class A; extend JDRuby::Annotations\nsealed!\nend\nmodule M; end\nbegin; A.include(M); rescue JDRuby::SealedError => e; puts e.message; end\np A.ancestors.include?(M)\n",
         "can't include into sealed A\nfalse\n"),
        ("class A; extend JDRuby::Annotations\nsealed!\nend\nbegin; class A; alias_method :x, :to_s; end; rescue JDRuby::SealedError => e; puts e.message; end\n",
         "can't add method x to sealed A\n"),
        ("class A; extend JDRuby::Annotations\nsealed!\nend\neval('class B < A; end', binding, 'other.rb'); puts 'no'\n",
         ""),
    ];
    for tier in ["0", "1", "2"] {
        for (i, (src, want)) in cases.iter().enumerate() {
            let o = Command::new(JD).args(["-e", &format!("{pre}{src}")]).env("JDRUBY_TIER", tier).output().unwrap();
            let err = String::from_utf8_lossy(&o.stderr);
            assert_eq!(String::from_utf8_lossy(&o.stdout), *want, "tier {tier} case {i}: {err}");
            if i == 8 {
                assert!(err.contains("can't subclass sealed A outside") && err.contains("SealedError"), "tier {tier}: {err}");
            }
        }
    }
}

/// cg19: HIR release is on by default (run-once bodies of files that can be
/// lowered again); output unchanged, `load` of the same file again works and
/// the memory report lists never-called HIR. (A re-entered released body is
/// re-lowered: jdruby_interp enter_once; no Ruby-level trigger is known.)
#[test]
fn hir_release_default_on() {
    let dir = tmp("relower");
    let _ = std::fs::create_dir_all(&dir);
    std::fs::write(
        dir.join("rel.rb"),
        "class K\n  X = [1, 2].sum\n  def self.again = 1\n  $body = instance_exec { binding }\nend\nmodule Twice\n  def self.run = (1..2).map { |i| i * K::X }\nend\n",
    )
    .unwrap();
    let o = Command::new(JD)
        .arg("-I")
        .arg(&dir)
        .args(["-e", "require 'rel'; p Twice.run; load File.join($LOAD_PATH[0], 'rel.rb'); p K::X"])
        .env("JDRUBY_MEM_STATS", "1")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(String::from_utf8_lossy(&o.stdout), "[3, 6]\n3\n", "{err}");
    assert!(err.contains("never_called_hir="), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// cg25: -n / -p / -l / -a / -S and bundled switches (-lane, -ne, -we).
#[test]
fn loop_switches() {
    use std::io::Write;
    let run = |args: &[&str], input: &str| -> String {
        let mut c = Command::new(JD).args(args).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
        c.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let o = c.wait_with_output().unwrap();
        assert!(o.status.success(), "{args:?}");
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    assert_eq!(run(&["-ne", "print $_ if /b/"], "a\nb\nab\n"), "b\nab\n");
    assert_eq!(run(&["-pe", "$_.upcase!; next if $_ =~ /B/; $_ << '!'"], "a\nb\n"), "A\n!");
    // (print does not append $\ yet: core io, reported to compat1)
    assert_eq!(run(&["-lane", "puts $F[1]"], "a b\nc d\n"), "b\nd\n");
    assert_eq!(run(&["-l", "-n", "-e", "p $_.size"], "abc\nd\n"), "3\n1\n");
    assert_eq!(run(&["-we", "p $VERBOSE"], ""), "true\n");
    let d = tmp("spath");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("cg25_s.rb"), "puts :found\n").unwrap();
    let o = Command::new(JD).args(["-S", "cg25_s.rb"]).env("RUBYPATH", &d).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), "found\n");
}

/// cg19: `jdruby build --help` and clear build errors.
#[test]
fn aot_build_help_and_errors() {
    let o = Command::new(JD).args(["build", "--help"]).output().unwrap();
    assert!(o.status.success());
    let out = String::from_utf8_lossy(&o.stdout);
    for w in ["--release", "--with", "--strip", "--gem", "--gemfile", "-o FILE"] {
        assert!(out.contains(w), "help lacks {w}: {out}");
    }
    let o = Command::new(JD).arg("build").output().unwrap();
    assert!(!o.status.success() && String::from_utf8_lossy(&o.stderr).contains("no script given"));
    let f = tmp("gemerr.rb");
    std::fs::write(&f, "p 1\n").unwrap();
    let o = Command::new(JD).arg("build").arg(&f).args(["--gem", "no-such-gem-xyz", "-o"]).arg(tmp("gemerr")).env("GEM_HOME", tmp("nohome")).output().unwrap();
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("gem no-such-gem-xyz not installed"), "{}", String::from_utf8_lossy(&o.stderr));
    let o = Command::new(JD).arg("build").arg(&f).args(["--with", "/nonexistent-dir", "-o"]).arg(tmp("gemerr")).output().unwrap();
    assert!(!o.status.success() && String::from_utf8_lossy(&o.stderr).contains("not a directory"));
}

/// cg26: with JDRUBY_TIER=2 and no reachable compile server, required files
/// and evals are interpreted (they raised LoadError before).
#[test]
fn tier2_without_compile_server() {
    let f = tmp("t2nosrv.rb");
    std::fs::write(&f, "require \"set\"\np eval(\"1 + 1\")\np Set[3, 4].size\nclass C; end\nC.class_eval(\"def z = 7\")\np C.new.z\n").unwrap();
    let o = Command::new(JD).arg(&f).env("JDRUBY_TIER", "2").env("JDRUBY_JIT_SERVER_EXE", "/nonexistent").output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8_lossy(&o.stdout), "2\n2\n7\n", "{}", String::from_utf8_lossy(&o.stderr));
}

/// cg27: the String#== operator fast path stays off for subclasses with
/// their own ==, other encodings, and after String#== is redefined.
#[test]
fn string_eq_fast_path_redef() {
    let src = "class S < String; def ==(o) = :sub; end\ndef t(a, b) = a == b\nr = []\n40.times { r = [t(\"a\", \"a\"), t(\"a\", \"b\"), t(S.new(\"a\"), \"a\"), t(\"\\xff\".b, \"\\xff\".force_encoding(\"ISO-8859-1\")), t(\"a\".b, \"a\")] }\np r\nclass String; def ==(o) = :redef; end\np t(\"a\", \"b\")\n";
    for tier in ["0", "1", "2"] {
        let o = Command::new(JD).args(["-e", src]).env("JDRUBY_TIER", tier).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout), "[true, false, :sub, false, true]\n:redef\n", "tier {tier}: {}", String::from_utf8_lossy(&o.stderr));
    }
}

/// cg27: identity `==`/`!=` fast path, Array any?/all?/none?/one? walk and
/// the direct initialize_copy of dup keep user overrides working.
#[test]
fn ident_ops_array_pred_dup() {
    let src = "class A; end\nclass B; def ==(o) = true; end\nclass C < Array; def each = yield(:c); end\nclass D < Hash; def initialize_copy(o) = (super; self[:copied] = 1); end\nclass E; def initialize_dup(o) = (@d = 1; super); attr_reader :d; end\ndef t(a, b) = [a == b, a != b]\nr = nil\n40.times { r = [t(nil, nil), t(:a, :b), t(A, A), t(A.new, 1), t(B.new, 1), [1, nil].any?, [1, 2].all? { _1 > 1 }, [].none?, [1, :x].one?(Symbol), C.new([1]).any? { _1 == :c }, D.new.dup[:copied], E.new.dup.d, [1, 2].dup] }\np r\nclass Object; def ==(o) = :redef; end\np nil == 1, A.new != 1\n";
    for tier in ["0", "1", "2"] {
        let o = Command::new(JD).args(["-e", src]).env("JDRUBY_TIER", tier).output().unwrap();
        assert_eq!(
            String::from_utf8_lossy(&o.stdout),
            "[[true, false], [false, true], [true, false], [false, true], [true, false], true, false, true, true, false, 1, 1, [1, 2]]\n:redef\nfalse\n",
            "tier {tier}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
}

/// cg27: caller / caller_locations with Integer arguments (streamed) give
/// the same lines as the full path (CRuby 4.0.9 output).
#[test]
fn caller_streamed() {
    let src = "def a = b\ndef b = [caller(0, 2).size, caller_locations(1, 1).map(&:label), caller(1).size, caller(5), caller(3), caller(2, 0), caller_locations(0)[0].lineno, caller(1..1)]\np a\n";
    let o = Command::new(JD).args(["-e", src]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), "[2, [\"Object#a\"], 2, nil, [], [], 2, [\"-e:1:in 'Object#a'\"]]\n", "{}", String::from_utf8_lossy(&o.stderr));
}

/// cg27: Thread.each_caller_location streams frames: an early return and a
/// length limit give the same locations as CRuby 4.0.9.
#[test]
fn each_caller_location_streamed() {
    let src = "def a = b\ndef b\n  Thread.each_caller_location { |l| p l.label; return 1 if l.lineno == 1 }\nend\np a\ndef c = Thread.each_caller_location(0, 2) { |l| p [l.lineno, l.label] }\nc\n";
    let o = Command::new(JD).args(["-e", src]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), "\"Object#a\"\n1\n[6, \"Object#c\"]\n[7, \"<main>\"]\n", "{}", String::from_utf8_lossy(&o.stderr));
}

/// A SyntaxError from eval has backtrace lines and backtrace_locations whose
/// first entry is the eval caller (CRuby 4.0.9).
#[test]
fn eval_syntax_error_locations() {
    let o = Command::new(JD).args(["-e", "e = begin; eval \"class Foo; yield; end\"; rescue SyntaxError => x; x; end; p [e.class, e.backtrace.is_a?(Array), e.backtrace_locations.first.lineno]"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), "[SyntaxError, true, 1]\n", "{}", String::from_utf8_lossy(&o.stderr));
}

/// cg26: `/#{x}/o` builds its Regexp once per site, in every tier.
#[test]
fn regexp_once_flag() {
    for t in ["0", "1", "2"] {
        let o = Command::new(JD).env("JDRUBY_TIER", t).args(["-e", "r = []; 3.times { |i| r << /a#{i}/o }; p r.map(&:source), r.uniq.size; def m(x) = /x#{x}/o; p m(1), m(2)"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout), "[\"a0\", \"a0\", \"a0\"]\n1\n/x1/\n/x1/\n", "tier {t}: {}", String::from_utf8_lossy(&o.stderr));
    }
}

/// cpx2: every entry point compiled code may call (`jdruby_abi::all_fns`: the
/// runtime table and the driver's) is a defined global symbol of the AOT
/// runtime library, or `jdruby build` fails at link time with "undefined
/// reference to jd_rt_*" for the first program that uses the new entry.
#[test]
fn aot_runtime_lib_defines_every_rt_fn() {
    let dir = std::path::Path::new(JD).parent().unwrap();
    let lib = [dir.join("libjdruby_aot.a"), dir.join("../libjdruby_aot.a")].into_iter().find(|p| p.exists()).expect("libjdruby_aot.a next to the jdruby executable");
    let o = Command::new("nm").args(["-g", "--defined-only", "--format=posix"]).arg(&lib).output().expect("nm");
    assert!(o.status.success(), "nm: {}", String::from_utf8_lossy(&o.stderr));
    let out = String::from_utf8_lossy(&o.stdout);
    let defined: std::collections::HashSet<&str> = out.lines().filter(|l| l.starts_with("jd_")).filter_map(|l| l.split_whitespace().next()).collect();
    let missing: Vec<&str> = jdruby_abi::all_fns().map(|f| f.name).filter(|n| !defined.contains(n)).collect();
    assert!(missing.is_empty(), "entry points missing from {}: {missing:?}", lib.display());
    assert!(defined.len() >= jdruby_abi::all_fns().count());
}
