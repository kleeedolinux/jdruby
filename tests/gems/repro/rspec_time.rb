# rspec-core: every example fails in ExecutionResult#ensure_timing_set (example.rb:611/618,
# Time#- with started_at nil) because an earlier error in Example#run left started_at unset.
# This prints the first hidden exception. CRuby: 0 (exit status of a passing run), no "HIDDEN"
require "rspec/core"
require "stringio"
RSpec::Core::Example.prepend(Module.new do
  def run(*a)
    super
  rescue Exception => e
    c = e
    while c
      $stderr.puts "HIDDEN run: #{c.class}: #{c.message}", c.backtrace.to_a.first(5).map { _1.sub(/^.*gems\//, "") }
      c = c.cause
    end
    raise
  end
  def start(reporter)
    super
    $stderr.puts "HIDDEN started_at nil" unless execution_result.started_at
  end
end)
RSpec.describe("x") { it("y") { expect(1).to eq(1) } }
out = StringIO.new
p RSpec::Core::Runner.run([], out, out)
puts out.string.lines.grep(/examples|Error/).first(3)
