# env: JDRUBY_ALLOW_NATIVE=m,c
# Native access is a capability: only libm and libc are allowed by the environment
# (the CLI equivalent is --allow-native=m,c); the policy can only be narrowed.
def t
  r = yield
  puts "ok #{r.inspect}"
rescue Exception => e
  puts "#{e.class}: #{e.message}"
end
p Native.policy[:mode], Native.policy[:allow]
t { Native.lib("m").fn(:cos, [:double], :double).call(0.0) }
t { Native.lib("libc.so.6").fn(:abs, [:int], :int).call(-3) }
t { Native.lib("z") }
t { Native.lib(nil) }
t { Native.compile_c("int f(void){return 1;}") }
t { Native.header("zlib.h", lib: "z") }
Native.restrict!(["m"])
t { Native.lib("c") }
t { Native.lib("m").fn(:sqrt, [:double], :double).call(16.0) }
Native.restrict!(["m", "z"])   # cannot widen: z stays denied
t { Native.lib("z") }
Native.restrict!(:deny)
t { Native.lib("m") }
p Native.policy
