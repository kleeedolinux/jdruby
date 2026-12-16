# Ruby half of the Native API (the Rust half is crates/jdruby-native/src/lib.rs).
module ::Native
  class Pointer
    TYPES = %i[int8 uint8 int16 uint16 int32 uint32 int64 uint64 float double pointer
               char uchar short ushort int uint long ulong long_long ulong_long size_t ssize_t bool]
    TYPES.each do |t|
      define_method(:"read_#{t}") { |off = 0| get(t, off) }
      define_method(:"write_#{t}") { |v| put(t, 0, v); self }
      define_method(:"get_#{t}") { |off| get(t, off) }
      define_method(:"put_#{t}") { |off, v| put(t, off, v); self }
      define_method(:"read_array_of_#{t}") { |n| get_array(t, 0, n) }
      define_method(:"write_array_of_#{t}") { |a| put_array(t, 0, a); self }
    end
    def to_s(len = nil) = read_string(len)
    def get_string(off, len = nil) = read_string(len, off)
    def write_string(s, off = 0)
      put_bytes(off, s, true)
      self
    end
    alias put_string write_string
    def read_bytes(len) = get_bytes(0, len)
    def write_bytes(s, off = 0) = put_bytes(off, s)
    def [](i) = get(:uint8, i)
    def []=(i, v)
      put(:uint8, i, v)
    end
    def zero?
      null?
    end
  end

  class Callback < Pointer
    attr_reader :proc
  end

  class Handle
    attr_reader :name, :path
    def initialize(name = nil)
      @name = name.nil? ? nil : name.to_s
      @handle, @path = Native.__dlopen(@name)
    end
    def address(sym) = Native.__dlsym(@handle, sym.to_s)
    def [](sym) = address(sym)
    def has?(sym) = !address(sym).nil?
    def to_i = @handle
    def find(sym)
      a = address(sym)
      raise Native::SymbolNotFound, "symbol '#{sym}' not found in #{describe}" unless a
      a
    end
    def describe = @name ? "lib#{@name.sub(/\Alib/, '')}" : "the process"
    def fn(name, args, ret, blocking: false, types: nil)
      addr = address(name)
      raise Native::SymbolNotFound, "Function '#{name}' not found in #{describe}" unless addr
      Native.__fn(addr, Native.resolve_types(args, types), Native.resolve_type(ret, types), blocking, name.to_s)
    end
    alias function fn
    def global(name, type)
      Native::Global.new(Native::Pointer.new(find(name)), Native.resolve_type(type))
    end
    def inspect = "#<Native::Handle #{describe}#{@path ? " (#{@path})" : ''}>"
  end

  class JitModule < Handle
    def initialize(id, name)
      @id = id
      @name = name
      @path = nil
    end
    def address(sym) = Native.__jit_sym(@id, sym.to_s)
    def symbols = Native.__jit_syms(@id)
    def describe = "LLVM module #{@name}"
    def inspect = "#<Native::JitModule #{@name} #{symbols.inspect}>"
    # Binds every symbol whose signature is given: m.bind(add: [[:int, :int], :int])
    def bind(sigs)
      mod = Module.new
      sigs.each { |n, (a, r)| Native.__attach(mod, n, fn(n, a, r), false) }
      mod
    end
  end

  class Global
    attr_reader :pointer, :type
    def initialize(ptr, type)
      @pointer = ptr
      @type = type
    end
    def value = @pointer.get(@type, 0)
    def value=(v)
      @pointer.put(@type, 0, v)
    end
  end

  class Enum
    attr_reader :name
    def initialize(spec, name = nil)
      @name = name
      @to_i = {}
      @to_s = {}
      i = 0
      spec = spec.to_a if spec.is_a?(Hash)
      k = 0
      while k < spec.length
        e = spec[k]
        if e.is_a?(Array)
          s, i = e
        elsif spec[k + 1].is_a?(Integer)
          s = e
          i = spec[k + 1]
          k += 1
        else
          s = e
        end
        @to_i[s.to_sym] = i
        @to_s[i] = s.to_sym unless @to_s.key?(i)
        i += 1
        k += 1
      end
    end
    def [](k) = k.is_a?(Integer) ? @to_s[k] : @to_i[k.to_sym]
    def symbol(i) = @to_s.fetch(i, i)
    def symbols = @to_i.keys
    def to_h = @to_i.dup
    def inspect = "#<Native::Enum #{@name ? "#{@name} " : ''}#{@to_i.inspect}>"
  end

  class Struct
    class << self
      def __fields = (@__fields ||= [])
      def union? = false
      # ffi style: layout :x, :int, :y, :double   or   layout x: :int, y: :double
      def layout(*spec)
        spec = spec.first.to_a.flatten(1) if spec.length == 1 && spec.first.is_a?(Hash)
        i = 0
        while i < spec.length
          n = spec[i]
          t = spec[i + 1]
          i += 2
          if spec[i].is_a?(Integer) # explicit offset
            field(n, t, offset: spec[i])
            i += 1
          else
            field(n, t)
          end
        end
        self
      end
      def field(name, type, count = nil, offset: nil)
        type = [type, count] if count
        t = Native.resolve_field(type)
        sz, al = Native.size_align(t)
        cur = @__size || 0
        off = offset || (union? ? 0 : ((cur + al - 1) / al) * al)
        __fields << [name.to_sym, t, off, sz]
        @__size = union? ? [cur, sz].max : [cur, off + sz].max
        @__align = [@__align || 1, al].max
        unless method_defined?(name)
          define_method(name) { self[name] }
          define_method(:"#{name}=") { |v| self[name] = v }
        end
        self
      end
      def size = (((@__size || 0) + align - 1) / align) * align
      def align = (@__align || 1)
      def alignment = align
      def members = __fields.map(&:first)
      def offset_of(n) = __fields.find { |f| f[0] == n.to_sym }&.[](2)
      def offsets = __fields.map { |f| [f[0], f[2]] }
      def __field(n)
        f = __fields.find { |x| x[0] == n.to_sym }
        raise ArgumentError, "no field #{n.inspect} in #{name}" unless f
        f
      end
      # [size, align, [[offset, scalar_type], ...]] for the C ABI classifier
      def __abi
        flat = []
        __fields.each { |_, t, off, _| Native.flatten_type(t, off, flat) }
        [size, align, flat]
      end
      def by_ref = [:pointer, self]
      def ptr = :pointer
      def [](n) = __field(n)
    end

    attr_reader :pointer
    def initialize(ptr = nil, **init)
      @pointer = ptr ? Native.ptr(ptr) : Native.alloc(self.class.size)
      init.each { |k, v| self[k] = v }
    end
    def to_ptr = @pointer
    def [](name)
      _, t, off, sz = self.class.__field(name)
      Native.read_field(@pointer, t, off, sz)
    end
    def []=(name, v)
      _, t, off, sz = self.class.__field(name)
      Native.write_field(@pointer, t, off, sz, v)
    end
    def members = self.class.members
    def values = members.map { |m| self[m] }
    def to_h = members.to_h { |m| v = self[m]; [m, v.is_a?(Native::Struct) ? v.to_h : v] }
    def ==(o) = o.class == self.class && o.to_ptr.get_bytes(0, self.class.size) == @pointer.get_bytes(0, self.class.size)
    def inspect = "#<#{self.class.name || 'struct'} #{members.map { |m| "#{m}=#{self[m].inspect}" }.join(', ')}>"
    def clear
      @pointer.put_bytes(0, "\0" * self.class.size)
      self
    end
  end

  class Union < Struct
    def self.union? = true
  end

  class << self
    def lib(name = nil) = Handle.new(name)
    alias dlopen lib
    def ptr(x)
      return x if x.is_a?(Pointer)
      return x.to_ptr if x.respond_to?(:to_ptr)
      Pointer.new(x)
    end
    def func(addr, args, ret, blocking: false, name: nil) = __fn(addr, resolve_types(args), resolve_type(ret), blocking, name)
    def callback(args, ret, prc = nil, &blk) = __callback(resolve_types(args), resolve_type(ret), prc || blk)
    def enum(*spec)
      spec = spec.first if spec.length == 1 && (spec.first.is_a?(Array) || spec.first.is_a?(Hash))
      Enum.new(spec)
    end
    def compile_c(src, flags: [], lang: "c", libs: [])
      libs.each { |l| lib(l) }
      JitModule.new(__compile_c(src, flags, lang), "compile_c")
    end
    def compile_cpp(src, flags: [], libs: []) = compile_c(src, flags: flags, lang: "c++", libs: libs)
    def load_c(path, flags: [], libs: [])
      lang = path.end_with?(".cpp", ".cc", ".cxx") ? "c++" : "c"
      m = compile_c(File.read(path), flags: flags + ["-I#{File.dirname(File.expand_path(path))}"], lang: lang, libs: libs)
      m
    end
    def load_bitcode(path) = JitModule.new(__load_ir(path), path)
    alias load_ll load_bitcode
    alias load_ir load_bitcode
    # Object files and static code from any compiler: linked into a shared
    # object with the system linker, then opened like a library.
    def load_object(path)
      so = File.join(Dir.tmpdir, "jdruby-native-#{Process.pid}-#{File.basename(path)}.so")
      ok = system("cc", "-shared", "-o", so, path)
      raise Native::LoadError, "cannot link #{path}" unless ok
      lib(so)
    end

    def resolve_type(t, types = nil)
      case t
      when Symbol
        types && types[t] ? types[t] : t
      when String then resolve_type(t.to_sym, types)
      when Array
        if t[0] == :callback then [:callback, resolve_types(t[1], types), resolve_type(t[2], types)]
        else t
        end
      else
        # type objects (FFI::Type::POINTER) stand for their symbol
        t.respond_to?(:__native_type) ? resolve_type(t.__native_type, types) : t
      end
    end
    def resolve_types(a, types = nil) = a.map { |t| resolve_type(t, types) }

    def resolve_field(t)
      t = resolve_type(t)
      if t.is_a?(Array) && t.length == 2 && t[1].is_a?(Integer)
        [:array, resolve_field(t[0]), t[1]]
      else
        t
      end
    end
    def size_align(t)
      if t.is_a?(Array) && t[0] == :array
        s, a = size_align(t[1])
        [s * t[2], a]
      elsif t.is_a?(Class) && t <= Native::Struct
        [t.size, t.align]
      elsif t.is_a?(Native::Enum)
        [4, 4]
      else
        s = sizeof(t)
        [s, [s, 1].max]
      end
    end
    def flatten_type(t, off, out)
      if t.is_a?(Array) && t[0] == :array
        s, = size_align(t[1])
        t[2].times { |i| flatten_type(t[1], off + i * s, out) }
      elsif t.is_a?(Class) && t <= Native::Struct
        t.__abi[2].each { |o, x| out << [off + o, x] }
      elsif t.is_a?(Native::Enum)
        out << [off, :int32]
      elsif t.is_a?(Array)
        out << [off, :pointer]
      else
        out << [off, t]
      end
    end
    def read_field(p, t, off, sz)
      if t.is_a?(Array) && t[0] == :array
        et = t[1]
        if et == :char
          s = p.get_bytes(off, sz)
          i = s.index("\0")
          i ? s[0, i] : s
        elsif et.is_a?(Class)
          es, = size_align(et)
          Array.new(t[2]) { |i| et.new(p.slice(off + i * es, es)) }
        else
          p.get_array(et, off, t[2])
        end
      elsif t.is_a?(Class) && t <= Native::Struct
        t.new(p.slice(off, sz))
      else
        p.get(t, off)
      end
    end
    def write_field(p, t, off, sz, v)
      if t.is_a?(Array) && t[0] == :array
        if v.is_a?(String)
          raise Native::BoundsError, "string of #{v.bytesize} bytes does not fit in #{sz}" if v.bytesize > sz
          p.put_bytes(off, v + ("\0" * (sz - v.bytesize)))
        else
          raise Native::BoundsError, "#{v.length} elements do not fit in #{t[2]}" if v.length > t[2]
          if t[1].is_a?(Class)
            es, = size_align(t[1])
            v.each_with_index { |x, i| p.put_bytes(off + i * es, x.to_ptr.get_bytes(0, es)) }
          else
            p.put_array(t[1], off, v)
          end
        end
      elsif t.is_a?(Class) && t <= Native::Struct
        h = v.is_a?(Hash) ? v : nil
        if h
          s = t.new(p.slice(off, sz))
          h.each { |k, x| s[k] = x }
        else
          p.put_bytes(off, v.to_ptr.get_bytes(0, sz))
        end
      else
        p.put(t, off, v)
      end
      v
    end

  end

  # Declarative binding: `extend Native::Library`.
  module Library
    def lib(*names)
      (@__libs ||= []).concat(names.map { |n| n.is_a?(Native::Handle) ? n : Native.lib(n) })
    end
    def __libs = (@__libs && !@__libs.empty? ? @__libs : [Native.lib(nil)])
    def __types = (@__types ||= {})
    def typedef(old, new)
      __types[new.to_sym] = Native.resolve_type(old, __types)
    end
    def callback(*a)
      if a.length == 3
        __types[a[0].to_sym] = [:callback, Native.resolve_types(a[1], __types), Native.resolve_type(a[2], __types)]
      else
        [:callback, Native.resolve_types(a[0], __types), Native.resolve_type(a[1], __types)]
      end
    end
    def enum(*a)
      if a[0].is_a?(Symbol) && a.length == 2
        __types[a[0]] = Native::Enum.new(a[1], a[0])
      else
        Native.enum(*a)
      end
    end
    def fn(name, args, ret, blocking: false, as: nil)
      h = __libs.find { |l| l.address(name) }
      raise Native::SymbolNotFound, "Function '#{name}' not found in #{__libs.map(&:describe).join(', ')}" unless h
      f = h.fn(name, args, ret, blocking: blocking, types: __types)
      n = (as || name).to_sym
      (@__fns ||= {})[n] = f
      unless Native.__attach(self, n, f, true)
        define_singleton_method(n) { |*x| f.call(*x) }
        define_method(n) { |*x| f.call(*x) }
        private n
      end
      f
    end
    def function(name) = @__fns[name.to_sym]
    def global(name, type, as: nil)
      h = __libs.find { |l| l.address(name) }
      raise Native::SymbolNotFound, "Variable '#{name}' not found" unless h
      g = Native::Global.new(Native::Pointer.new(h.address(name)), Native.resolve_type(type, __types))
      n = (as || name).to_sym
      define_singleton_method(n) { g.value }
      define_singleton_method(:"#{n}=") { |v| g.value = v }
      g
    end
  end
end
