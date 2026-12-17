# compat11: Coverage.result option semantics (stop/clear), jdruby's own lib files not covered
require "coverage"
require "tmpdir"
$stderr = $stdout
path = File.join(Dir.tmpdir, "compat11_cov_#{Process.pid}.rb")
File.write(path, "a = 1\nb = 2\n")
begin
  Coverage.start
  load path
  p Coverage.result(clear: true)[path], Coverage.running?
  load path
  p Coverage.result(stop: false, clear: false)[path], Coverage.running?
  r = Coverage.result(stop: true)
  p r[path], Coverage.running?
  Coverage.start
  load path
  p Coverage.result.keys.grep(/tracepoint|coverage\.rb/)
ensure
  File.delete(path)
end
