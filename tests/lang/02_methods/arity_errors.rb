def m0; end
def m2(a, b); end
def mo(a, b = 1); end
def mr(a, *r); end
def mk(a:, b: 1); end
def try
  yield
rescue ArgumentError, NoMethodError, NameError, TypeError => e
  puts "#{e.class}: #{e.message}"
end
try { m0(1) }
try { m2(1) }
try { m2(1, 2, 3) }
try { mo }
try { mo(1, 2, 3) }
try { mr }
try { mk }
try { mk(a: 1, c: 2) }
try { mk(1) }
try { ->(x) {}.call }
try { proc { |x| x }.call(1, 2, 3); puts "proc ok" }
try { nil.foo }
try { 5.bar(1) }
try { undefined_thing }
try { Object.new.instance_eval { zork() } }
try { Integer("abc") }
try { 1 + nil }
try { 1 + "a" }
try { "a" + 1 }
try { [1] + nil }
try { nil + 1 }
