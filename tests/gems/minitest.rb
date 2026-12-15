gem "minitest"
require "minitest"
require "stringio"
puts Minitest::VERSION =~ /\A\d+\.\d+/ ? "version ok" : "bad version"

class SmokeTest < Minitest::Test
  def test_pass; assert_equal 4, 2 + 2; end
  def test_fail; assert_equal [1, 2], [1, 3]; end
  def test_error; raise ArgumentError, "boom"; end
  def test_skip; skip "later"; end
  def test_raises; assert_raises(ZeroDivisionError) { 1 / 0 }; end
  def test_match; assert_match(/ab+/, "xabbby"); assert_in_delta 1.0, 1.05, 0.1; end
end

class SpecLike < Minitest::Test
  def setup; @a = [3, 1, 2]; end
  def test_sort; assert_equal [1, 2, 3], @a.sort; refute_empty @a; end
end

out = StringIO.new
old = $stdout
$stdout = out
ok = Minitest.run(["--seed", "42"])
$stdout = old
p ok
out.string.each_line do |l|
  next if l =~ /Finished in|runs\/s|^Run options/
  puts l.gsub(%r{/\S+/(tests/gems/)}, '\1').gsub(/:\d+:in/, ":N:in")
end
