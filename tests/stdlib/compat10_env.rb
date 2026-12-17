# compat10: ENV key/value conversion (#to_str), delete with a block, dup/clone, to_h with a block
k = Object.new
def k.to_str = "C10_FOO"
ENV["C10_FOO"] = "bar"
p ENV[k], ENV.fetch(k), ENV.assoc(k), ENV.include?(k), ENV.key?(k), ENV.values_at(k), ENV.slice(k).values
v = Object.new
def v.to_str = "bar"
p ENV.key(v), ENV.rassoc(v), ENV.value?(v), ENV.value?(Object.new), ENV.rassoc(Object.new)
[-> { ENV[Object.new] }, -> { ENV.fetch(Object.new) }, -> { ENV.key(Object.new) }, -> { ENV.delete(Object.new) },
 -> { ENV.dup }, -> { ENV.clone }, -> { ENV.clone(freeze: 1) }, -> { ENV.clone(foo: nil) }].each do |l|
  l.call
  p :no_error
rescue StandardError => e
  p [e.class, e.message]
end
p ENV.delete("C10_FOO"), ENV.delete("C10_FOO"), ENV.delete("C10_FOO") { |n| "blk #{n}" }
ENV["C10_A"] = "b"
p ENV.to_h { |a, b| [a, b.upcase] }.select { |a, _| a == "C10_A" }
p ENV.to_h { |a, b| [a.to_sym, b.to_sym] }.select { |a, _| a == :C10_A }
begin
  ENV.to_h { |a, b| [a] }
rescue ArgumentError => e
  p e.class
end
ENV.delete("C10_A")
