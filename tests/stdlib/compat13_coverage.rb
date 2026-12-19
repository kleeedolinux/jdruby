# Files loaded while suspended, method copies and independent snapshots.
require "coverage"
require "tmpdir"

class CoverageCompat
end

def method_counts(result)
  result.fetch(:methods).map do |(owner, name, *range), hits|
    klass = owner == CoverageCompat.singleton_class ? :singleton : owner.name
    [range, klass, name, hits]
  end.sort_by { |row| [row[0], row[1].to_s] }
end

p %i[lines oneshot_lines branches methods eval all].map { |mode| Coverage.supported?(mode) }
path = File.join(Dir.tmpdir, "coverage_compat_#{Process.pid}.rb")
begin
  File.write(path, <<~'CODE')
    class CoverageCompat
      def signed(x)
        x.negative? ? -1 : 1
      end
      alias other signed
      def self.unused; end
      def optional(x = raise("default")); x; end
    end
  CODE
  p Coverage.line_stub(path)
  Coverage.setup(:all)
  load path
  probe = CoverageCompat.new
  probe.signed(1)
  initial = Coverage.peek_result.fetch(path)
  p initial.keys, initial[:lines], initial[:branches], method_counts(initial)
  Coverage.resume
  60.times { probe.other(-1) }
  Coverage.suspend
  probe.signed(1)
  Coverage.resume
  probe.signed(1)
  begin
    probe.optional
  rescue RuntimeError
  end
  first = Coverage.result(clear: true).fetch(path)
  probe.optional(2)
  second = Coverage.result.fetch(path)
  p first[:branches], method_counts(first), second[:branches], method_counts(second)
  p initial[:branches], Coverage.state

  Coverage.start(oneshot_lines: true, methods: true)
  load path
  2.times { probe.signed(1) }
  result = Coverage.result.fetch(path)
  p result.keys, result[:oneshot_lines], method_counts(result)

  File.write(path, <<~'CODE')
    class CoverageCompat
      class_eval <<-BODY, __FILE__, __LINE__ + 1
        def dynamic(n)
          n + 2
        end
      BODY
    end
  CODE
  [false, true].each do |measure_eval|
    Coverage.start(lines: true, eval: measure_eval, methods: true)
    load path
    3.times { probe.dynamic(4) }
    result = Coverage.result.fetch(path)
    p result[:lines], method_counts(result)
  end
ensure
  Coverage.result unless Coverage.state == :idle
  File.delete(path) if File.exist?(path)
end
