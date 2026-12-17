def req(a, k:) = a
def opt(a, k: 1) = a
begin
  req(k: 3)
rescue ArgumentError => e
  p e.message
end
begin
  opt(1, z: 2)
rescue ArgumentError => e
  p e.message
  p e.backtrace_locations[0].lineno, e.backtrace_locations[1].lineno
end
begin
  Object.new.nope(1, k: 2)
rescue NoMethodError => e
  p e.args, e.name
end
begin
  nope2(k: 2, j: 3)
rescue NoMethodError => e
  p e.args
end
