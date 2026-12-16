# jdruby: typed
# cg21: `#:` entry checks on every kind of value, called often enough that
# the methods get compiled (baseline: inline tag/kind test; LLVM: typed
# versions). Same output as CRuby with the shim except where a check
# raises; checked calls that fail are counted, not printed per message.
begin
  require "jdruby/annotations"
rescue LoadError
  $LOAD_PATH.unshift(File.expand_path("../../../shim/jdruby-annotations/lib", __dir__))
  require "jdruby/annotations"
end

class MyStr < String; end
class MyAry < Array; end

#: (Integer) -> untyped
def ti(x) = x
#: (Float) -> untyped
def tf(x) = x
#: (String) -> untyped
def ts(x) = x
#: (Array) -> untyped
def ta(x) = x
#: (Integer?) -> untyped
def tn(x) = x

VALS = [0, -1, 2**64, -(2**70), 1.5, 1e300, -0.0, Float::NAN, "s", MyStr.new("m"), [1], MyAry.new,
        nil, false, true, :sym, Object.new, 1r, {}].freeze

def try(name)
  ok = 0
  bad = 0
  VALS.each do |v|
    begin
      send(name, v)
      ok += 1
    rescue TypeError
      bad += 1
    end
  end
  [ok, bad]
end

res = nil
300.times { res = %i[ti tf ts ta tn].map { |m| try(m) } }
if defined?(JDRUBY_VERSION) || RUBY_ENGINE == "jdruby"
  p res
else
  # CRuby with the shim checks nothing; print what JDRuby must report
  exp = %i[ti tf ts ta tn].map do |m|
    k = { ti: Integer, tf: Float, ts: String, ta: Array }[m]
    ok = VALS.count { |v| m == :tn ? (v.nil? || v.is_a?(Integer)) : v.is_a?(k) }
    [ok, VALS.size - ok]
  end
  p exp
end
