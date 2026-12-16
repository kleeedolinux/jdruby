# ffi gem compatibility (most-used surface) on top of Native: `require "ffi"`.
unless defined?(::FFI::NATIVE_SHIM)
module ::FFI
  NATIVE_SHIM = true
  VERSION = "1.17.99"
  NotFoundError = Native::SymbolNotFound
  class NullPointerError < Native::NullPointerError; end
  LoadError = Native::LoadError

  module Platform
    OS = "linux"
    ARCH = "x86_64"
    LIBC = "libc.so.6"
    LIBSUFFIX = "so"
    ADDRESS_SIZE = 64
    LONG_SIZE = 64
    def self.linux? = true
    def self.mac? = false
    def self.windows? = false
  end

  class Pointer < Native::Pointer
    SIZE = 8
    def self.size = 8
    # ffi: Pointer.new(address) and Pointer.new(type, address) (type = Symbol, Struct
    # class or FFI::Type: sets #type_size, ruby-vips GValue.alloc); Native's own
    # (address, size) form keeps working.
    def self.new(*a)
      # Pointer.new(other_pointer) keeps the other's size (ruby-vips new_from_memory)
      if a.length == 1 && a[0].is_a?(Native::Pointer) && (n = a[0].size)
        return super(a[0], n)
      end
      return super unless a.length == 2 && (a[0].is_a?(Symbol) || a[0].is_a?(Class) || a[0].is_a?(FFI::Type))
      a[0] = a[0].name if a[0].is_a?(FFI::Type)
      t, addr = a
      sz = t.is_a?(Class) ? t.size : Native.sizeof(FFI.native_type(t))
      n = addr.is_a?(Native::Pointer) ? addr.size : nil
      p = n ? super(addr, n) : super(addr)
      p.instance_variable_set(:@type_size, sz)
      p
    end
    def type_size = @type_size || 1
    def [](i) = self + i * type_size
    def read_pointer = FFI::Pointer.new(get(:pointer, 0).to_i)
    def get_pointer(off) = FFI::Pointer.new(get(:pointer, off).to_i)
    def read_array_of_pointer(n) = get_array(:pointer, 0, n).map { |p| FFI::Pointer.new(p.to_i) }
    def read_int = get(:int, 0)
    def write_int(v) = put(:int, 0, v)
    def read_string_length(n) = get_bytes(0, n)
    def get_string(off, len = nil) = read_string(len, off)
    def order(*) = self
    # ffi's typed accessors for every scalar type: get_T(off), put_T(off, v), read_T,
    # write_T(v), get_array_of_T(off, n), put_array_of_T(off, a), read_array_of_T(n),
    # write_array_of_T(a) (ruby-vips GValue#get: get_array_of_double). Existing ones win.
    %i[int8 uint8 int16 uint16 int32 uint32 int64 uint64 char uchar short ushort int uint
       long ulong long_long ulong_long float double pointer].each do |t|
      {
        "get_#{t}" => ->(off) { get(FFI.native_type(t), off) },
        "put_#{t}" => ->(off, v) { put(FFI.native_type(t), off, v); self },
        "read_#{t}" => -> { get(FFI.native_type(t), 0) },
        "write_#{t}" => ->(v) { put(FFI.native_type(t), 0, v); self },
        "get_array_of_#{t}" => ->(off, n) { get_array(FFI.native_type(t), off, n) },
        "put_array_of_#{t}" => ->(off, a) { put_array(FFI.native_type(t), off, a); self },
        "read_array_of_#{t}" => ->(n) { get_array(FFI.native_type(t), 0, n) },
        "write_array_of_#{t}" => ->(a) { put_array(FFI.native_type(t), 0, a); self },
      }.each { |m, body| define_method(m, &body) unless method_defined?(m) }
    end
  end
  Pointer::NULL = Pointer.new(0)

  class MemoryPointer < Pointer
    def self.new(type = :uint8, count = 1, clear = true)
      type = type.name if type.is_a?(FFI::Type)
      sz = type.is_a?(Integer) ? type : (type.is_a?(Class) && type <= Native::Struct ? type.size : Native.sizeof(FFI.native_type(type)))
      p = alloc(sz * count)
      p.instance_variable_set(:@type_size, sz)
      if block_given?
        return yield(p)
      end
      p
    end
    def self.from_string(s)
      p = new(:char, s.bytesize + 1)
      p.put_bytes(0, s, true)
      p
    end
    def type_size = @type_size || 1
    def [](i) = self + i * type_size
  end
  Buffer = MemoryPointer

  class Struct < Native::Struct
    def self.by_value = self
    def self.by_ref(*) = [:pointer, self]
    def self.in = by_ref
    def self.out = by_ref
    def self.ptr = by_ref
    def self.layout(*spec)
      spec = spec.first.to_a.flatten(1) if spec.length == 1 && spec.first.is_a?(Hash)
      spec = FFI.map_layout(spec, self)
      super(*spec)
    end
    def null? = to_ptr.null?
    # instance-side layout queries (rb-inotify: Native::Event#size)
    def size = self.class.size
    def alignment = self.class.align
    alias align alignment
    def offset_of(n) = self.class.offset_of(n)
    def offsets = self.class.offsets
  end
  class Union < Native::Union
    def self.layout(*spec)
      spec = spec.first.to_a.flatten(1) if spec.length == 1 && spec.first.is_a?(Hash)
      super(*FFI.map_layout(spec, self))
    end
    def size = self.class.size
  end
  # ffi frees these through self.class.release(ptr) when they are collected; jdruby keeps
  # the memory alive instead (release is only called on an explicit #free).
  class ManagedStruct < Struct
    def initialize(ptr = nil, **init)
      raise NoMethodError, "release() not implemented for class #{self.class}" unless self.class.respond_to?(:release)
      super
    end
    def free = self.class.release(to_ptr)
  end
  class AutoPointer < Pointer
    # a real initialize (not self.new): subclasses (ethon's OwnedPointer) set state, then super
    def self.new(ptr, *rest, **kw, &blk)
      raise TypeError, "Invalid pointer" if ptr.nil? || (ptr.respond_to?(:null?) && ptr.null?)
      p = super(ptr.to_i) # Native::Pointer.new does not run initialize
      p.__send__(:initialize, ptr, *rest, **kw, &blk)
      p
    end
    def initialize(ptr, releaser = nil)
      @releaser = releaser || (self.class.respond_to?(:release) ? self.class.method(:release) : nil)
      @autorelease = true
    end
    def free
      r = @releaser
      @releaser = nil
      r&.call(self)
      nil
    end
    def autorelease=(v)
      @autorelease = v
    end
    def autorelease? = @autorelease
  end

  # ffi's type objects (FFI::Type::POINTER.size == 8: ruby-vips walks a char** with
  # `p += FFI::Type::POINTER.size`). Wherever a type is accepted they stand for their
  # symbol (FFI.native_type, layouts, Native.resolve_type via #__native_type).
  class Type
    attr_reader :name
    def initialize(name)
      @name = name
    end
    def size
      return 8 if @name == :string || @name == :pointer
      return 1 if @name == :void
      Native.sizeof(FFI.types.fetch(@name, @name))
    rescue StandardError
      8
    end
    def alignment = size
    def to_sym = @name
    def __native_type = @name
    def ==(o) = o.is_a?(Type) ? o.name == @name : o == @name
    alias eql? ==
    def hash = @name.hash
    def inspect = "#<FFI::Type::Builtin::#{@name.to_s.upcase} size=#{size} alignment=#{alignment}>"
    class Builtin < Type; end
    %i[void bool char uchar short ushort int uint long ulong long_long ulong_long
       int8 uint8 int16 uint16 int32 uint32 int64 uint64 float double pointer string size_t].each do |t|
      const_set(t.to_s.upcase, Builtin.new(t))
    end
    FLOAT32 = FLOAT
    FLOAT64 = DOUBLE
    BUFFER_IN = BUFFER_OUT = BUFFER_INOUT = :buffer
    VARARGS = :varargs
    %i[void bool char uchar short ushort int uint long ulong int8 uint8 int16 uint16 int32 uint32 int64 uint64
       float double pointer string].each { |t| Builtin.const_set(t.to_s.upcase, const_get(t.to_s.upcase)) }
  end
  %i[void bool char uchar short ushort int uint long ulong long_long ulong_long
     int8 uint8 int16 uint16 int32 uint32 int64 uint64 float double pointer string].each do |t|
    const_set("TYPE_#{t.to_s.upcase}", Type.const_get(t.to_s.upcase))
  end

  def self.native_type(t)
    t = t.name if t.is_a?(FFI::Type)
    case t
    when :pointer then [:pointer, FFI::Pointer]
    when :strptr then :pointer
    when :float32 then :float
    when :float64 then :double
    when :long_double then raise TypeError, "long double is not supported"
    when Symbol then types.fetch(t, t)
    else t
    end
  end
  # A field type name: built-in, FFI.typedef'd, or a type (enum, typedef, callback) of an
  # enclosing FFI::Library module, as ffi looks it up (ethon: Curl::MsgData's :easy_code).
  def self.struct_type(t, owner = nil)
    return :pointer if t == :pointer
    return native_type(types[t]) if types.key?(t)
    if owner&.name
      parts = owner.name.split("::")
      while parts.pop && !parts.empty?
        m = Object.const_get(parts.join("::")) rescue nil
        if m.respond_to?(:__types, true) && (r = m.__send__(:__types)[t])
          return r.is_a?(Array) && r[0] == :callback ? :pointer : r
        end
      end
    end
    native_type(t)
  end
  # layout :name, type[, offset], ... -> the same list with type names resolved
  def self.map_layout(spec, owner)
    out = []
    i = 0
    while i < spec.length
      out << spec[i]
      t = spec[i + 1]
      t = t.name if t.is_a?(FFI::Type)
      out << (t.is_a?(Symbol) ? struct_type(t, owner) : t)
      i += 2
      if spec[i].is_a?(Integer)
        out << spec[i]
        i += 1
      end
    end
    out
  end
  def self.type_size(t) = Native.sizeof(native_type(t))
  def self.find_type(t) = native_type(t)
  def self.errno = Native.errno
  def self.errno=(e)
    Native.errno = e
  end
  module LastError
    def self.error = Native.errno
    def self.error=(e)
      Native.errno = e
    end
  end
  def self.typedef(old, new)
    (@types ||= {})[new] = native_type(old)
  end
  # ffi's platform types.conf (x86_64-linux), the names real gems use in layouts/signatures
  def self.types
    @types ||= {
      time_t: :long, suseconds_t: :long, ssize_t: :long, off_t: :long, ptrdiff_t: :long,
      intptr_t: :long, uintptr_t: :ulong, clock_t: :long, blksize_t: :long, blkcnt_t: :long,
      nlink_t: :ulong, ino_t: :ulong, dev_t: :ulong, rlim_t: :ulong, fsblkcnt_t: :ulong,
      fsfilcnt_t: :ulong, socklen_t: :uint, sa_family_t: :ushort, in_port_t: :ushort,
      in_addr_t: :uint, mode_t: :uint, pid_t: :int, uid_t: :uint, gid_t: :uint, id_t: :uint,
      key_t: :int, useconds_t: :uint, wchar_t: :int, int8_t: :int8, uint8_t: :uint8,
      int16_t: :int16, uint16_t: :uint16, int32_t: :int32, uint32_t: :uint32,
      int64_t: :int64, uint64_t: :uint64, u_int8_t: :uint8, u_int16_t: :uint16,
      u_int32_t: :uint32, u_int64_t: :uint64, long_long: :long_long, ulong_long: :ulong_long,
      size_t: :size_t
    }
  end

  class Function < Native::Pointer
    def self.new(ret, args, fn = nil, opts = {}, &blk)
      if fn.is_a?(Proc) || blk
        cb = Native.callback(args.map { |t| FFI.native_type(t) }, FFI.native_type(ret), fn || blk)
        f = Native.func(cb.to_i, args.map { |t| FFI.native_type(t) }, FFI.native_type(ret))
        f.instance_variable_set(:@cb, cb)
        f
      else
        Native.func(fn.to_i, args.map { |t| FFI.native_type(t) }, FFI.native_type(ret))
      end
    end
  end

  Enum = Native::Enum
  # ffi's bitmask: symbols are bit numbers (or explicit values); arguments may be a
  # symbol, an Array of symbols/integers or an Integer; results come back as Arrays.
  class Bitmask < Native::Enum
    def initialize(spec, name = nil)
      spec = spec.to_a if spec.is_a?(Hash)
      flat = []
      bit = 0
      k = 0
      while k < spec.length
        s = spec[k]
        if s.nil? # placeholder: skips one bit
          bit += 1
          k += 1
          next
        end
        if spec[k + 1].is_a?(Integer)
          v = spec[k + 1]
          k += 1
        else
          v = 1 << bit
        end
        bit = v.bit_length
        flat << s << v
        k += 1
      end
      super(flat, name)
    end
    def [](*k)
      k = k.flatten
      if k.length == 1 && k[0].is_a?(Integer)
        n = k[0]
        return to_h.select { |_, v| v != 0 && n & v == v }.keys
      end
      k.sum(0) { |x| x.is_a?(Integer) ? x : (to_h[x.to_sym] || 0) }
    end
    def symbol(i) = self[i]
    def inspect = "#<FFI::Bitmask #{name ? "#{name} " : ''}#{to_h.inspect}>"
  end

  module Library
    include Native::Library
    def bitmask(*a)
      name = a[0].is_a?(Symbol) && a.length >= 2 ? a.shift : nil
      a.shift if a[0].is_a?(Symbol) && a.length >= 2 && a[1].is_a?(Array) # native type (:uint32)
      bm = FFI::Bitmask.new(a.length == 1 ? a[0] : a, name)
      __types[name] = bm if name
      bm
    end
    LIBC = FFI::Platform::LIBC
    CURRENT_PROCESS = nil
    def ffi_lib(*names)
      # Each argument is required; an Array argument lists alternatives (first that loads
      # wins), like ffi: `ffi_lib ["libcurl", "libcurl.so.4"]` (ethon).
      names.each do |alts|
        errs = []
        ok = Array(alts).any? do |n|
          if n.nil? || n == FFI::CURRENT_PROCESS
            lib(nil)
            next true
          end
          n = n.to_s
          cands = [n]
          cands << "#{n}.so" if n.start_with?("lib") && !n.include?(".so") # "libcurl" -> libcurl.so
          # ffi map_library_name: "vips.so.42" -> libvips.so.42, "c" -> libc.so
          unless n.include?("/") || n.start_with?("lib")
            cands << (n.include?(".so") ? "lib#{n}" : "lib#{n}.so")
          end
          cands.uniq.any? do |c|
            lib(c)
            true
          rescue Native::LoadError => e
            errs << e.message
            false
          end
        end
        raise ::LoadError, "Could not open library '#{Array(alts).join("', '")}': #{errs.join('; ')}" unless ok
      end
    end
    def ffi_lib_flags(*) = nil
    def ffi_libraries = __libs
    def ffi_convention(*) = nil
    def __types = (@__types ||= { pointer: [:pointer, FFI::Pointer] }.merge(FFI.types))
    def attach_function(name, *rest, **kw)
      cname = name
      cname = rest.shift if (rest[0].is_a?(Symbol) || rest[0].is_a?(String)) && rest[1].is_a?(Array)
      args, ret, opts = rest
      opts = (opts || {}).merge(kw)
      args = args.map { |t| FFI.native_type(t) }
      r = fn(cname, args, FFI.native_type(ret), blocking: opts[:blocking] || false, as: name)
      __wrap_varargs(name, args.length - 1) if args.last == :varargs
      r
    end
    # ffi variadic calls pass (type, value) pairs; the type may be one of this library's
    # typedefs/enums/callbacks (ethon: easy_setopt(h, opt, :debug_callback, proc)). Map
    # those to what Native's variadic call takes; callback Procs become function pointers,
    # kept alive in @__va_callbacks.
    def __wrap_varargs(name, nfixed)
      m = method(name)
      lib = self
      define_singleton_method(name) do |*a|
        out = a[0, nfixed]
        i = nfixed
        while i < a.length
          t, v = a[i], a[i + 1]
          t = t.name if t.is_a?(FFI::Type)
          rt = t.is_a?(Symbol) ? lib.__send__(:__types)[t] : nil
          if rt.is_a?(Array) && rt[0] == :callback
            if v.is_a?(Proc) || v.is_a?(Method)
              cbs = (lib.instance_variable_get(:@__va_callbacks) || lib.instance_variable_set(:@__va_callbacks, {}))
              v = (cbs[v] ||= Native.callback(rt[1], rt[2], v))
            end
            out << :pointer << v
          elsif rt.is_a?(Native::Enum)
            out << :int << (v.is_a?(Integer) ? v : rt[v])
          elsif rt
            out << (rt.is_a?(Array) ? :pointer : rt) << v
          else
            out << t << v
          end
          i += 2
        end
        m.call(*out)
      end
    end
    def attach_variable(name, cname, type = nil)
      cname, type = name, cname if type.nil?
      global(cname, FFI.native_type(type), as: name)
    end
    def find_type(t) = __types[t] || FFI.native_type(t)
    def callback(*a)
      if a.length == 3
        __types[a[0].to_sym] = [:callback, a[1].map { |t| Native.resolve_type(FFI.native_type(t), __types) }, Native.resolve_type(FFI.native_type(a[2]), __types)]
      else
        super
      end
    end
  end
  CURRENT_PROCESS = nil
  USE_THIS_PROCESS_AS_LIBRARY = nil
end
end
