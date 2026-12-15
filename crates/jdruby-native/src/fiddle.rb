# Fiddle compatibility (subset) on top of Native: `require "fiddle"`.
unless defined?(::Fiddle::NATIVE_SHIM)
module ::Fiddle
  NATIVE_SHIM = true
  VERSION = "1.1.8"
  TYPE_VOID = 0
  TYPE_VOIDP = 1
  TYPE_CHAR = 2
  TYPE_SHORT = 3
  TYPE_INT = 4
  TYPE_LONG = 5
  TYPE_LONG_LONG = 6
  TYPE_FLOAT = 7
  TYPE_DOUBLE = 8
  TYPE_VARIADIC = 9
  TYPE_CONST_STRING = 10
  TYPE_BOOL = 11
  TYPE_INT8_T = TYPE_CHAR
  TYPE_UINT8_T = -TYPE_CHAR
  TYPE_INT16_T = TYPE_SHORT
  TYPE_UINT16_T = -TYPE_SHORT
  TYPE_INT32_T = TYPE_INT
  TYPE_UINT32_T = -TYPE_INT
  TYPE_INT64_T = TYPE_LONG_LONG
  TYPE_UINT64_T = -TYPE_LONG_LONG
  TYPE_UCHAR = -TYPE_CHAR
  TYPE_USHORT = -TYPE_SHORT
  TYPE_UINT = -TYPE_INT
  TYPE_ULONG = -TYPE_LONG
  TYPE_ULONG_LONG = -TYPE_LONG_LONG
  TYPE_SIZE_T = -TYPE_LONG
  TYPE_SSIZE_T = TYPE_LONG
  TYPE_PTRDIFF_T = TYPE_LONG
  TYPE_INTPTR_T = TYPE_LONG
  TYPE_UINTPTR_T = -TYPE_LONG
  ALIGN_VOIDP = SIZEOF_VOIDP = 8
  ALIGN_CHAR = SIZEOF_CHAR = 1
  ALIGN_SHORT = SIZEOF_SHORT = 2
  ALIGN_INT = SIZEOF_INT = 4
  ALIGN_LONG = SIZEOF_LONG = 8
  ALIGN_LONG_LONG = SIZEOF_LONG_LONG = 8
  ALIGN_FLOAT = SIZEOF_FLOAT = 4
  ALIGN_DOUBLE = SIZEOF_DOUBLE = 8
  ALIGN_SIZE_T = SIZEOF_SIZE_T = 8
  ALIGN_INT8_T = SIZEOF_INT8_T = 1
  ALIGN_INT16_T = SIZEOF_INT16_T = 2
  ALIGN_INT32_T = SIZEOF_INT32_T = 4
  ALIGN_INT64_T = SIZEOF_INT64_T = 8
  SIZEOF_BOOL = 1
  RUBY_FREE = 0
  WINDOWS = false

  class Error < StandardError; end
  class DLError < Error; end
  class ClearedReferenceError < Error; end

  class Pointer < Native::Pointer
    def self.[](v) = to_ptr(v)
    def self.to_ptr(v)
      case v
      when Fiddle::Pointer then v
      when Native::Pointer then new(v.to_i, v.size)
      when String then new(v, v.bytesize + 1)
      when Integer then new(v)
      when nil then new(0)
      else
        v.respond_to?(:to_ptr) ? to_ptr(v.to_ptr) : raise(TypeError, "can't convert #{v.class} to Fiddle::Pointer")
      end
    end
    def self.malloc(size, free = nil)
      p = alloc(size)
      p.autorelease = !free.nil?
      if block_given?
        begin
          return yield(p)
        ensure
          p.free
        end
      end
      p
    end
    def self.read(addr, len) = new(addr).get_bytes(0, len)
    def self.write(addr, str)
      new(addr).put_bytes(0, str)
    end
    def free=(f)
      self.autorelease = !f.nil?
    end
    def to_value = self
    def to_s(len = nil) = read_string(len)
    def to_str(len = nil) = len ? get_bytes(0, len) : get_bytes(0, size || 0)
    def ptr = Fiddle::Pointer.new(get(:pointer, 0).to_i)
    def +@ = ptr
    def -(n) = Fiddle::Pointer.new(to_i - n)
    def <=>(o) = to_i <=> o.to_i
    def [](off, len = nil) = len ? get_bytes(off, len) : get(:uint8, off)
    def []=(off, len, v = nil)
      if v.nil?
        put(:uint8, off, len)
      else
        put_bytes(off, v.is_a?(String) ? v[0, len] : Fiddle::Pointer.to_ptr(v).get_bytes(0, len))
      end
    end
    def inspect = "#<Fiddle::Pointer:0x#{'%016x' % to_i} ptr=0x#{'%016x' % to_i} size=#{size || 0} free=0x0>"
  end
  NULL = Pointer.new(0)

  def self.native_type(t)
    case t
    when Integer
      { TYPE_VOID => :void, TYPE_VOIDP => [:pointer, Fiddle::Pointer], TYPE_CHAR => :int8, -TYPE_CHAR => :uint8,
        TYPE_SHORT => :int16, -TYPE_SHORT => :uint16, TYPE_INT => :int32, -TYPE_INT => :uint32,
        TYPE_LONG => :int64, -TYPE_LONG => :uint64, TYPE_LONG_LONG => :int64, -TYPE_LONG_LONG => :uint64,
        TYPE_FLOAT => :float, TYPE_DOUBLE => :double, TYPE_VARIADIC => :varargs,
        TYPE_CONST_STRING => :string, TYPE_BOOL => :bool }.fetch(t) { raise DLError, "unknown type #{t}" }
    when :voidp then [:pointer, Fiddle::Pointer]
    when :const_string then :string
    when :variadic then :varargs
    when Symbol, String then t.to_sym
    else t
    end
  end

  class Handle
    RTLD_GLOBAL = 0x100
    RTLD_LAZY = 1
    RTLD_NOW = 2
    def initialize(lib = nil, flags = RTLD_LAZY | RTLD_GLOBAL)
      begin
        @h = Native.lib(lib)
      rescue Native::LoadError => e
        raise DLError, e.message
      end
      @open = true
    end
    def [](name)
      raise DLError, "closed handle" unless @open
      @h.address(name) or raise DLError, "unknown symbol \"#{name}\""
    end
    alias sym []
    def sym_defined?(name) = !@h.address(name).nil?
    def self.[](name) = DEFAULT[name]
    def self.sym(name) = DEFAULT[name]
    def close
      @open = false
      0
    end
    def close_enabled? = false
    def disable_close = nil
    def to_i = @h.to_i
    def to_ptr = Fiddle::Pointer.new(to_i)
  end
  Handle::DEFAULT = Handle.new(nil)
  Handle::NEXT = Handle::DEFAULT

  def self.dlopen(lib) = Handle.new(lib)
  def self.malloc(n) = Native.malloc(n).to_i
  def self.free(addr)
    Native::Pointer.new(addr).free
  end
  def self.last_error = Native.errno
  def self.last_error=(e)
    Native.errno = e
  end

  class Function
    DEFAULT = 1
    STDCALL = 2
    attr_reader :abi, :name, :ptr
    def initialize(ptr, args, ret_type, abi = DEFAULT, name: nil, need_gvl: false)
      @ptr = ptr.to_i
      @args = args
      @ret = ret_type
      @abi = abi
      @name = name
      @va = args.include?(TYPE_VARIADIC)
      @f = Native.func(@ptr, args.map { |t| Fiddle.native_type(t) }, Fiddle.native_type(ret_type), blocking: !need_gvl && false, name: name)
    end
    def call(*a)
      if @va
        fixed = @args.length - 1
        rest = a[fixed..]
        conv = []
        rest.each_slice(2) { |t, v| conv << Fiddle.native_type(t) << v }
        @f.call(*a[0, fixed], *conv)
      else
        @f.call(*a)
      end
    end
    def to_i = @ptr
    def to_proc = method(:call).to_proc
    def need_gvl? = false
  end

  class Closure
    attr_reader :ctype, :args
    def initialize(ret, args, abi = Function::DEFAULT)
      @ctype = ret
      @args = args
      me = self
      @cb = Native.callback(args.map { |t| Fiddle.native_type(t) }, Fiddle.native_type(ret)) { |*x| me.call(*x) }
    end
    def to_i = @cb.to_i
    def to_ptr = Fiddle::Pointer.new(to_i)
    def free = nil
    def freed? = false

    class BlockCaller < Closure
      def initialize(ret, args, abi = Function::DEFAULT, &blk)
        @block = blk
        super(ret, args, abi)
      end
      def call(*a) = @block.call(*a)
    end
  end

  module CParser
    TYPES = {
      "void" => TYPE_VOID, "char" => TYPE_CHAR, "signed char" => TYPE_CHAR, "unsigned char" => -TYPE_CHAR,
      "short" => TYPE_SHORT, "short int" => TYPE_SHORT, "unsigned short" => -TYPE_SHORT,
      "int" => TYPE_INT, "signed int" => TYPE_INT, "unsigned int" => -TYPE_INT, "unsigned" => -TYPE_INT,
      "long" => TYPE_LONG, "long int" => TYPE_LONG, "unsigned long" => -TYPE_LONG,
      "long long" => TYPE_LONG_LONG, "unsigned long long" => -TYPE_LONG_LONG,
      "float" => TYPE_FLOAT, "double" => TYPE_DOUBLE, "bool" => TYPE_BOOL, "_Bool" => TYPE_BOOL,
      "size_t" => TYPE_SIZE_T, "ssize_t" => TYPE_SSIZE_T, "intptr_t" => TYPE_INTPTR_T, "uintptr_t" => TYPE_UINTPTR_T,
      "ptrdiff_t" => TYPE_PTRDIFF_T, "int8_t" => TYPE_INT8_T, "uint8_t" => TYPE_UINT8_T,
      "int16_t" => TYPE_INT16_T, "uint16_t" => TYPE_UINT16_T, "int32_t" => TYPE_INT32_T,
      "uint32_t" => TYPE_UINT32_T, "int64_t" => TYPE_INT64_T, "uint64_t" => TYPE_UINT64_T
    }
    def parse_ctype(ty, tymap = nil)
      tymap ||= {}
      t = ty.strip
      return parse_ctype(tymap[t], tymap) if tymap[t].is_a?(String)
      return tymap[t] if tymap[t]
      return TYPE_VARIADIC if t == "..."
      return TYPE_VOIDP if t.include?("*") || t.include?("[") || t.include?("(")
      t = t.gsub(/\b(const|volatile|struct|enum)\b/, "").squeeze(" ").strip
      return tymap[t] if tymap[t]
      TYPES.fetch(t) { raise DLError, "unknown type: #{ty}" }
    end
    def parse_signature(sig, tymap = nil)
      s = sig.strip.sub(/;\z/, "")
      m = s.match(/\A(.*?)\s*\b(\w+)\s*\((.*)\)\z/m) or raise DLError, "can't parse the function prototype: #{sig}"
      ret, name, args = m[1], m[2], m[3]
      ret = "#{ret}*" if ret.empty?
      argt = args.strip.empty? || args.strip == "void" ? [] : split_args(args).map { |a| parse_arg(a, tymap) }
      [name, parse_ctype(ret, tymap), argt]
    end
    def split_args(s)
      out = []
      depth = 0
      cur = +""
      s.each_char do |c|
        depth += 1 if c == "("
        depth -= 1 if c == ")"
        if c == "," && depth.zero?
          out << cur
          cur = +""
        else
          cur << c
        end
      end
      out << cur
      out.map(&:strip)
    end
    def parse_arg(a, tymap)
      return TYPE_VARIADIC if a == "..."
      return TYPE_VOIDP if a.include?("*") || a.include?("(") || a.include?("[")
      # drop a trailing parameter name: "const char s" style is not valid C, but "int x" is
      w = a.split
      if w.length > 1 && !CParser::TYPES.key?(a) && !(tymap || {}).key?(a)
        cand = w[0..-2].join(" ")
        return parse_ctype(cand, tymap) if CParser::TYPES.key?(cand.gsub(/\b(const|volatile)\b/, "").strip) || (tymap || {}).key?(cand)
      end
      parse_ctype(a, tymap)
    end
    def parse_struct_signature(sigs, tymap = nil)
      sigs = sigs.split(/\s*,\s*/) if sigs.is_a?(String)
      names = []
      types = []
      sigs.each do |s|
        s = s.strip
        if (m = s.match(/\A(.*?)\s*\b(\w+)\s*\[(\d+)\]\z/))
          names << m[2]
          types << [parse_ctype(m[1], tymap), m[3].to_i]
        else
          m = s.match(/\A(.*?)\s*\b(\w+)\z/) or raise DLError, "can't parse #{s}"
          names << m[2]
          types << parse_ctype(m[1], tymap)
        end
      end
      [types, names]
    end
  end

  class CStruct < Native::Struct
    def self.malloc(free = nil) = new
    def self.entity_class = self
    def to_i = to_ptr.to_i
  end
  class CUnion < Native::Union
    def self.malloc(free = nil) = new
    def to_i = to_ptr.to_i
  end

  module Importer
    include CParser
    def dlload(*libs)
      @handles = libs.map { |l| l.is_a?(Handle) ? l : Handle.new(l) }
    end
    def handler = (@handles ||= [Handle::DEFAULT])
    def typealias(alias_type, orig_type)
      (@type_alias ||= {})[alias_type] = orig_type
    end
    def type_alias = (@type_alias ||= {})
    def sizeof(t)
      return t.size if t.is_a?(Class) && t <= Native::Struct
      Native.sizeof(Fiddle.native_type(parse_ctype(t, type_alias)))
    end
    def [](name) = (@func_map ||= {})[name]
    def import_symbol(name)
      handler.each { |h| a = h.instance_variable_get(:@h).address(name); return Fiddle::Pointer.new(a) if a }
      raise DLError, "cannot find the symbol: #{name}"
    end
    def import_function(name, ctype, argtype, call_type = nil)
      h = handler.find { |x| x.sym_defined?(name) } or raise DLError, "cannot find the function: #{name}()"
      Function.new(h[name], argtype, ctype, Function::DEFAULT, name: name)
    end
    def extern(signature, *opts)
      name, ret, args = parse_signature(signature, type_alias)
      f = import_function(name, ret, args)
      (@func_map ||= {})[name] = f
      va = args.include?(TYPE_VARIADIC)
      inner = f.instance_variable_get(:@f)
      if va || !Native.__attach(self, name, inner, true)
        define_singleton_method(name) { |*a| f.call(*a) }
      end
      f
    end
    def bind(signature, *opts, &blk)
      name, ret, args = parse_signature(signature, type_alias)
      c = Closure::BlockCaller.new(ret, args, &blk)
      f = Function.new(c.to_i, args, ret, name: name)
      (@func_map ||= {})[name] = f
      define_singleton_method(name) { |*a| f.call(*a) }
      f
    end
    def struct(signature)
      types, names = parse_struct_signature(signature, type_alias)
      cls = Class.new(CStruct)
      names.zip(types).each do |n, t|
        if t.is_a?(Array)
          cls.field(n, Fiddle.native_type(t[0]), t[1])
        else
          cls.field(n, Fiddle.native_type(t))
        end
      end
      cls
    end
    def union(signature)
      types, names = parse_struct_signature(signature, type_alias)
      cls = Class.new(CUnion)
      names.zip(types).each { |n, t| t.is_a?(Array) ? cls.field(n, Fiddle.native_type(t[0]), t[1]) : cls.field(n, Fiddle.native_type(t)) }
      cls
    end
    def create_value(type, val = nil)
      s = struct(["#{type} value"])
      v = s.malloc
      v.value = val if val
      v
    end
    alias value create_value
  end
end
end
