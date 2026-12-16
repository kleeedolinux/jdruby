# test-unit must load and run (power_assert is optional: LoadError rescued on JDRuby).
require 'test/unit'
require 'test/unit/testresult'
Test::Unit::AutoRunner.need_auto_run = false

class Compat5Sample < Test::Unit::TestCase
  def test_pass; assert_equal(3, 1 + 2); end
  def test_fail; assert_equal([1, 2], [1, 3]); end
  def test_error; raise ArgumentError, "boom"; end
  def test_raise; assert_raise(ZeroDivisionError) { 1 / 0 }; end
end

require 'test/unit/ui/console/testrunner'
require 'stringio'
out = StringIO.new
result = Test::Unit::UI::Console::TestRunner.new(Compat5Sample.suite, output: out, use_color: false).start
p [result.run_count, result.assertion_count, result.failure_count, result.error_count]
p result.passed?
result.faults.sort_by(&:test_name).each { |f| puts f.class.name.split('::').last + ' ' + f.test_name }
puts out.string.lines.grep(/tests, .*assertions/).map { |l| l.chomp }
puts out.string.lines.grep(/^(Failure|Error):/).map { |l| l.chomp }
