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
        Command::new(JD).arg("-I").arg(&dir).args(["-e", "require 'tracejit'"]).envs([("JDRUBY_TIER", tier), ("JDRUBY_TIERLOG", "1"), ("JDRUBY_JIT_CALLS", "200")]).output().unwrap()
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
        assert_eq!(String::from_utf8_lossy(&o.stdout), "[1, 100, nil, 1]\n", "tier {tier}: {}", String::from_utf8_lossy(&o.stderr));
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
    let f = tmp("tpbl.rb");
    std::fs::write(&f, src).unwrap();
    for (tier, log) in [("1", true), ("0", false)] {
        let o = Command::new(JD).arg(&f).env("JDRUBY_TIER", tier).env("JDRUBY_BLLOG", "1").output().unwrap();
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
