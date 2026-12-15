# Native.header (loaded on first use).
module ::Native
  class << self
    # Binds a C header: functions found in `lib`, structs, enums, constants.
    def header(h, lib: nil, flags: [], into: nil)
      libs = Array(lib).map { |l| Native.lib(l) }
      libs << Native.lib(nil) if libs.empty?
      mod = into || Module.new
      decls = __header(h, flags)
      structs = {}
      conv = lambda do |t|
        case t
        when Array
          if t[0] == :struct
            structs[t[1]] or raise Native::Error, "struct #{t[1]} is not bindable"
          elsif t[0] == :array then [conv.(t[1]), t[2]]
          end
        else t
        end
      end
      decls.each do |d|
        next unless d[0] == :struct
        _, name, union, fields, aliases = d
        begin
          cls = Class.new(union ? Native::Union : Native::Struct)
          fields.each { |fname, ft| cls.field(fname, conv.(ft)) }
          structs[name] = cls
          ([name] + aliases).each do |n|
            cn = n.sub(/\A_+/, "")
            cn = cn[0].upcase + cn[1..]
            mod.const_set(cn, cls) if cn.match?(/\A[A-Z]\w*\z/) && !mod.const_defined?(cn, false)
          end
        rescue Native::Error, TypeError, ArgumentError
        end
      end
      bound = []
      decls.each do |d|
        case d[0]
        when :const
          mod.const_set(d[1], d[2]) if d[1].match?(/\A[A-Z]\w*\z/) && !mod.const_defined?(d[1], false)
        when :fn
          _, name, args, ret, variadic = d
          h = libs.find { |l| l.address(name) }
          next unless h
          begin
            a = args.map { |t| conv.(t) }
            a << :varargs if variadic
            f = h.fn(name, a, conv.(ret))
            Native.__attach(mod, name, f, true) || mod.define_singleton_method(name) { |*x| f.call(*x) }
            bound << name
          rescue Native::Error, TypeError, ArgumentError
          end
        end
      end
      mod.define_singleton_method(:native_functions) { bound }
      mod
    end
  end
end
