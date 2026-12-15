# errno, blocking calls, library globals, function objects, introspection.
module LibC
  extend Native::Library
  lib "c"
  fn :open, [:string, :int], :int
  fn :close, [:int], :int
  fn :usleep, [:uint], :int, blocking: true
  fn :strtol, [:string, :pointer, :int], :long
  global :optind, :int
end
p LibC.open("/definitely/not/here", 0), Native.errno   # ENOENT = 2
p LibC.close(-1), Native.errno                         # EBADF = 9
t = Process.clock_gettime(Process::CLOCK_MONOTONIC)
p LibC.usleep(20_000)
p Process.clock_gettime(Process::CLOCK_MONOTONIC) - t >= 0.019
p LibC.optind
LibC.optind = 3
p LibC.optind
endp = Native.alloc(8)
p LibC.strtol("123abc", endp, 10), endp.get(:pointer, 0).to_s
f = LibC.function(:strtol)
p f.arity, f.name, f.inspect
p Native.lib("c").fn(:printf, [:string, :varargs], :int).arity
p LibC.method(:usleep).arity
cb = Native.callback([:int], :void) { |x| $seen = x }
Native.func(cb, [:int], :void).call(77)
p $seen
p Native::Callback.ancestors.include?(Native::Pointer), cb.proc.class
