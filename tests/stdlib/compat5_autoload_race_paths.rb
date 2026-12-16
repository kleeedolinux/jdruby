# Every constant lookup path waits for an autoload running in another thread (16 threads,
# lexical / scoped / const_get / defined? / method-cached), several rounds. CRuby: all :ok.
require "tmpdir"
require "fileutils"
dir = Dir.mktmpdir("c5al")
module Outer
  module Mid
    class Inner
      def self.lex(n) = case n
                        when 0 then K0
                        when 1 then K1
                        when 2 then K2
                        when 3 then K3
                        when 4 then K4
                        when 5 then K5
                        end
    end
  end
end
kinds = %i[lexical scoped const_get const_get_str defined cached]
results = Hash.new(0)
6.times do |round|
  name = "K#{round}"
  File.write(File.join(dir, "k#{round}.rb"), "module Outer\n  sleep 0.03\n  class #{name}; def self.v = :ok; end\nend\n")
  Outer.autoload name.to_sym, File.join(dir, "k#{round}.rb")
  go = Queue.new
  ts = 16.times.map do |i|
    Thread.new do
      go.pop
      kind = kinds[i % kinds.size]
      begin
        c = case kind
            when :lexical then Outer::Mid::Inner.lex(round)
            when :scoped then Outer.const_get(:Outer).equal?(nil) ? nil : eval("Outer::#{name}")
            when :const_get then Outer.const_get(name.to_sym)
            when :const_get_str then Object.const_get("Outer::#{name}")
            when :defined then (eval("defined?(Outer::#{name})") ? eval("Outer::#{name}") : nil)
            when :cached then Outer::Mid::Inner.lex(round)
            end
        c && c.v == :ok ? [kind, :ok] : [kind, :nil]
      rescue NameError => e
        [kind, :name_error]
      end
    end
  end
  16.times { go << 1 }
  ts.each { |t| k, r = t.value; results[[k, r]] += 1 }
end
p results.sort_by { |k, _| k.map(&:to_s) }
FileUtils.rm_rf(dir)
