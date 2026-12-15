def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
def a
  yield
ensure
  puts "a-ensure"
end
def b
  a { return :from_block }
ensure
  puts "b-ensure"
end
t { b }
def c
  [1, 2].each do |x|
    begin
      raise "boom #{x}" if x == 2
    ensure
      puts "inner ensure #{x}"
    end
  end
rescue => e
  e.message
ensure
  puts "c-ensure"
end
t { c }
def d
  return 1
ensure
  puts "d-ensure"
end
t { d }
def e1
  begin
    raise TypeError, "t"
  rescue ArgumentError
    :no
  end
rescue TypeError => err
  [:outer, err.message]
end
t { e1 }
x = begin
  Integer("bad")
rescue ArgumentError
  -1
else
  0
ensure
  puts "x-ensure"
end
t { x }
