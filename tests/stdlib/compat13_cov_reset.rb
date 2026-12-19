# Reset, reload, and code whose lifetime extends beyond a Coverage session.
require "coverage"
require "tmpdir"

path = File.join(Dir.tmpdir, "coverage_reset_#{Process.pid}.rb")
begin
  [nil, false, true, 42].each do |invalid|
    begin
      Coverage.start(invalid)
    rescue TypeError => error
      p [error.class, error.message]
    ensure
      Coverage.result unless Coverage.state == :idle
    end
  end

  File.write(path, "def coverage_reset; 42; end\ncoverage_reset\n")
  [{}, {unknown: true}, {lines: false}, {eval: true}, {oneshot_lines: true}].each do |modes|
    Coverage.start(modes)
    load path
    p Coverage.result(clear: true).fetch(path)
    coverage_reset
    p Coverage.result.fetch(path)
  end

  Coverage.start(:all)
  load path
  old = method(:coverage_reset)
  p Coverage.peek_result.fetch(path)
  load path
  GC.start
  p Coverage.peek_result.fetch(path)
  old.call
  p Coverage.result(clear: true).fetch(path)
  old.call
  coverage_reset
  p Coverage.result.fetch(path)

  Coverage.start(:all)
  old.call
  coverage_reset
  p Coverage.result

  Coverage.start(lines: true, branches: true, methods: true, eval: true)
  eval("def coverage_eval(a); a ? 1 : 0; end\ncoverage_eval(true)\n")
  eval("Object.new\n", nil, "(named)", 3)
  p Coverage.result.values

  Coverage.start(lines: true, eval: true)
  eval("Object.new\n\n", nil, "offset", 100_000)
  lines = Coverage.result.fetch("offset").fetch(:lines)
  p [lines.size, lines[0], lines[99_998], lines[99_999], lines[100_000]]

  File.write(path, <<~'CODE')
    def coverage_ensure(x)
      raise "error" if x
    ensure
      x&.to_s()
    end
  CODE
  Coverage.start(:all)
  load path
  coverage_ensure(nil)
  begin
    coverage_ensure(true)
  rescue RuntimeError
  end
  result = Coverage.result.fetch(path)
  p result[:lines], result[:branches]
  p result[:methods].sort_by { |(owner, name, *range), _| [owner.name, name.to_s, range] }
ensure
  Coverage.result unless Coverage.state == :idle
  File.delete(path) if File.exist?(path)
end
