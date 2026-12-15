def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { def m1 = (begin; raise "a"; rescue; :rescued; else; :else; ensure; :ens; end) }
t { m1 }
t { def m2 = (begin; 1; rescue; :rescued; else; :else; ensure; :ens; end) }
t { m2 }
def m3
  yield
rescue ArgumentError => e
  "AE #{e.message}"
rescue => e
  "other #{e.class}"
else
  "fine"
ensure
  puts "ensure m3"
end
t { [m3 { raise ArgumentError, "x" }, m3 { raise IOError }, m3 { 1 }] }
def retry_it
  n = 0
  begin
    n += 1
    raise "fail" if n < 3
    n
  rescue
    retry
  end
end
t { retry_it }
t { begin; begin; raise "inner"; rescue => e; raise TypeError, "outer"; end; rescue => e; [e.message, e.cause&.message]; end }
t { begin; raise "x"; rescue => e; $!.message; end }
t { [$!, (raise "y" rescue $!.message), $!] }
t { x = begin; Integer("q"); rescue ArgumentError; -1; end; x }
t { [catch(:t) { throw :t }, catch(:t) { throw :t, 5 }, catch { |tag| throw tag, 9 }, catch(:a) { catch(:b) { throw :a, 1 }; 2 }] }
t { throw :nope }
t { def ens_ret = (begin; return 1; ensure; puts "ens runs"; end) }
t { ens_ret }
begin
  raise Exception, "base"
rescue StandardError
  p :wrong
rescue Exception => e
  p [:right, e.message]
end
