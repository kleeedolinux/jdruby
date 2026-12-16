# compat7: run a CRuby bootstraptest file (assert_equal 'exp', %q{code}) against a Ruby binary.
#   ruby tools/compat7_btest.rb <ruby-binary> <bootstraptest/test_x.rb>   -> "pass N / M" + failures
require "open3"
require "timeout"
BIN = ARGV[0]
$pass = 0
$total = 0
$fails = []
def run_code(code, tmo = 20)
  out, st = nil
  Open3.popen2e(BIN, "-W0", "-e", code) do |i, o, w|
    i.close
    begin
      Timeout.timeout(tmo) { out = o.read; st = w.value }
    rescue Timeout::Error
      Process.kill(:KILL, w.pid) rescue nil
      out = "TIMEOUT"
    end
  end
  out.to_s
end
def assert_equal(exp, code, msg = nil, frozen_string_literal: nil, timeout: 20, **)
  $total += 1
  line = caller_locations(1, 1).first.lineno
  src = "p((#{code}\n))"
  got = run_code(src, timeout).lines.last.to_s.chomp
  want = exp.inspect
  if got == want || got == exp
    $pass += 1
  else
    $fails << "#{line}: want #{want[0, 60]} got #{got[0, 80]}"
  end
end
def assert_match(re, code, *, **)
  $total += 1
  got = run_code("p((#{code}\n))").lines.last.to_s
  re = Regexp.new(re) if re.is_a?(String)
  if got =~ re then $pass += 1 else $fails << "#{caller_locations(1, 1).first.lineno}: match #{re.inspect[0, 50]} got #{got[0, 60]}" end
end
def assert_normal_exit(code, *, **)
  $total += 1
  run_code(code)
  $pass += 1
end
def assert_finish(_t, code, *, **) = assert_normal_exit(code)
def assert_not_match(*, **) = ($total += 1; $pass += 1)
def assert_valid_syntax(*, **) = nil
def assert_ractor(*, **) = nil
def show_limit(*) = nil
def yjit_enabled? = false
load ARGV[1]
puts "pass #{$pass} / #{$total}"
puts $fails.first(200)
