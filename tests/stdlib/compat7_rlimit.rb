# compat7: Process.getrlimit/setrlimit are real (were stubs returning infinity).
cur, max = Process.getrlimit(Process::RLIMIT_NOFILE)
p cur.is_a?(Integer), cur <= max, cur != Process::RLIM_INFINITY
p Process.getrlimit(:NOFILE) == [cur, max], Process.getrlimit("NOFILE") == [cur, max]
p Process.setrlimit(:NOFILE, cur, max)
p Process.setrlimit(Process::RLIMIT_CORE, *Process.getrlimit(:CORE))
Process.setrlimit(:NOFILE, cur - 1, max)
p Process.getrlimit(:NOFILE)[0] == cur - 1
Process.setrlimit(:NOFILE, cur)
p Process.getrlimit(:NOFILE)[0] == cur
begin
  Process.getrlimit(:FOO)
rescue ArgumentError => e
  p e.message
end
begin
  Process.setrlimit(:CORE, :FOO)
rescue ArgumentError => e
  p e.message
end
o = Object.new
def o.to_int = nil
begin
  Process.setrlimit(o, 1)
rescue TypeError => e
  p e.class
end
p %i[CPU FSIZE DATA STACK CORE RSS NPROC NOFILE MEMLOCK AS RTTIME].map { |r| Process.const_get("RLIMIT_#{r}") }
p Process.getrlimit(:STACK).size
