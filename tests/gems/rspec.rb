# rspec-core + rspec-expectations: run a spec file in-process (pass, fail, pending)
require "tmpdir"
require "stringio"
require "rspec/core"
Dir.mktmpdir do |d|
  f = "#{d}/calc_spec.rb"
  File.write(f, <<~R)
    RSpec.describe "calc" do
      let(:x) { 2 }
      before { @y = 3 }
      it("adds") { expect(x + @y).to eq(5) }
      it("fails") { expect([1, 2]).to include(3) }
      it("raises") { expect { Integer("z") }.to raise_error(ArgumentError) }
      context "nested" do
        it("matches") { expect("abc").to match(/b/).and start_with("a") }
      end
      it("pending") { pending("later"); expect(1).to eq(2) }
    end
  R
  out = StringIO.new
  rc = RSpec::Core::Runner.run([f, "--seed", "1", "--no-color"], out, out)
  puts rc, out.string.lines.grep(/examples|Failure|expected|got/).map(&:strip).first(5)
end
