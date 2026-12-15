# Other languages through LLVM: C source, C++ (extern "C"), bitcode and textual IR
# files, Rust, object files.
dir = Dir.mktmpdir("jdn")

c = Native.compile_c(<<~C, flags: ["-DSCALE=3"])
  #include <string.h>
  #include <stdlib.h>
  static int sq(int x) { return x * x; }
  int scaled_sq(int x) { return SCALE * sq(x); }
  size_t my_strlen(const char *s) { return strlen(s); }      /* calls into libc */
  char *dup_upper(const char *s) {
    char *r = strdup(s); for (char *p = r; *p; p++) if (*p >= 'a' && *p <= 'z') *p -= 32; return r;
  }
  double table[4] = {1.5, 2.5, 3.5, 4.5};
C
p c.fn(:scaled_sq, [:int], :int).call(7)
p c.fn(:my_strlen, [:string], :size_t).call("twelve chars")
up = c.fn(:dup_upper, [:string], :pointer).call("mixed Case")
p up.to_s
up.free
t = c.global(:table, :double)
p Native::Pointer.new(c.address(:table), 32).get_array(:double, 0, 4)
p c.symbols.sort

cpp = Native.compile_cpp(<<~CPP)
  #include <vector>
  #include <numeric>
  extern "C" long vec_sum(const long *xs, int n) {
    std::vector<long> v(xs, xs + n);
    return std::accumulate(v.begin(), v.end(), 0L);
  }
CPP
buf = Native.alloc(8 * 5)
buf.put_array(:long, 0, [1, 2, 3, 4, 5])
p cpp.fn(:vec_sum, [:pointer, :int], :long).call(buf, 5)

# bitcode file produced by clang
File.write("#{dir}/k.c", "int k_mul(int a, int b) { return a * b; }\nint k_magic = 42;\n")
system("clang-18", "-O2", "-emit-llvm", "-c", "#{dir}/k.c", "-o", "#{dir}/k.bc") or raise "clang"
bc = Native.load_bitcode("#{dir}/k.bc")
p bc.fn(:k_mul, [:int, :int], :int).call(6, 7)
p bc.global(:k_magic, :int).value

# textual LLVM IR written by hand
File.write("#{dir}/h.ll", <<~LL)
  define i64 @ll_fib(i64 %n) {
  entry:
    %c = icmp slt i64 %n, 2
    br i1 %c, label %base, label %rec
  base:
    ret i64 %n
  rec:
    %a = sub i64 %n, 1
    %b = sub i64 %n, 2
    %x = call i64 @ll_fib(i64 %a)
    %y = call i64 @ll_fib(i64 %b)
    %s = add i64 %x, %y
    ret i64 %s
  }
LL
ll = Native.load_ll("#{dir}/h.ll")
fib = ll.fn(:ll_fib, [:int64], :int64)
p fib.call(30)

# Rust: textual IR from rustc (its LLVM may be newer than ours: fall back to a cdylib)
File.write("#{dir}/r.rs", <<~RS)
  #[no_mangle]
  pub extern "C" fn rs_gcd(mut a: u64, mut b: u64) -> u64 { while b != 0 { let t = a % b; a = b; b = t; } a }
RS
rust = nil
if system("rustc", "--crate-type=cdylib", "-O", "--emit=llvm-ir", "-o", "#{dir}/r.ll", "#{dir}/r.rs", err: "/dev/null")
  begin
    rust = Native.load_ll("#{dir}/r.ll")
    via = "llvm-ir"
  rescue Native::CompileError
    rust = nil
  end
end
unless rust
  system("rustc", "--crate-type=cdylib", "-O", "-o", "#{dir}/librs.so", "#{dir}/r.rs") or raise "rustc"
  rust = Native.lib("#{dir}/librs.so")
  via = "cdylib"
end
p rust.fn(:rs_gcd, [:uint64, :uint64], :uint64).call(2**40 * 3, 2**35 * 9)
$stderr.puts "rust loaded via #{via}"

# object file from any compiler
File.write("#{dir}/o.c", "int o_tri(int n) { return n * (n + 1) / 2; }\n")
system("cc", "-O2", "-fPIC", "-c", "#{dir}/o.c", "-o", "#{dir}/o.o") or raise "cc"
obj = Native.load_object("#{dir}/o.o")
p obj.fn(:o_tri, [:int], :int).call(100)

begin
  Native.compile_c("int broken( { return 0; }")
rescue Native::CompileError => e
  p e.message.include?("error")
end
