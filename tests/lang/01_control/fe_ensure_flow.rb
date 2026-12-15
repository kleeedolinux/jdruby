def log = $log ||= []
def a
  log << :a_start
  yield
  log << :a_end
ensure
  log << :a_ensure
end
def run_break
  a { break }
  log << :after_break
end
run_break
p $log
$log = []
def run_return
  a { return :ret }
ensure
  log << :run_return_ensure
end
p run_return, $log
$log = []
def run_next
  a { next :n }
end
run_next
p $log
$log = []
def run_throw
  catch(:t) { a { throw :t, :thrown } }
end
p run_throw, $log
$log = []
def run_raise
  a { raise "x" }
rescue => e
  e.message
end
p run_raise, $log
def loop_ensure
  out = []
  3.times do |i|
    begin
      next if i == 0
      break if i == 2
      out << i
    ensure
      out << "e#{i}"
    end
  end
  out
end
p loop_ensure
def while_ensure
  i = 0
  out = []
  while i < 3
    begin
      i += 1
      next if i == 1
      out << i
    ensure
      out << :e
    end
  end
  out
end
p while_ensure
def nested_ensure
  out = []
  begin
    begin
      return out << :inner
    ensure
      out << :ens1
    end
  ensure
    out << :ens2
  end
end
p nested_ensure
def ensure_modifies
  x = 1
  begin
    return x
  ensure
    x = 2
  end
end
p ensure_modifies
def retry_count
  n = 0
  begin
    n += 1
    raise "r" if n < 3
  rescue
    retry
  ensure
    $ens_count = ($ens_count || 0) + 1
  end
  [n, $ens_count]
end
p retry_count
r = begin
  :body
rescue
  :rescue
else
  :else
ensure
  :ensure
end
p r
def break_from_while_in_begin
  i = 0
  while true
    begin
      i += 1
      break if i > 2
    ensure
      $wb = i
    end
  end
  [i, $wb]
end
p break_from_while_in_begin
