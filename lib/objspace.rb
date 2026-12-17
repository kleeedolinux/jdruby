# frozen_string_literal: true
# objspace for jdruby (CRuby's is a C extension): loadable, with conservative answers.
# Sizes are estimates (one slot = 40 bytes plus String/Array/Hash payload); allocation
# tracing records objects returned by #new (compat11, a :c_return TracePoint).
module ObjectSpace
  SLOT = 40
  # CRuby 4.0 (64-bit, variable width allocation) slot sizes: an object that fits in a
  # slot is embedded (memsize = the slot), else one 40-byte slot + its heap buffer.
  SLOTS = [40, 80, 160, 320, 640].freeze

  def self.__slot(bytes) = SLOTS.find { |s| bytes <= s }

  def self.__st_size(n)
    capa = 16
    capa *= 2 while capa < n
    bins = capa * 2 * (capa <= 128 ? 1 : capa <= 32768 ? 2 : 4)
    24 * capa + bins + 88
  end

  def self.memsize_of(obj)
    case obj
    when nil, true, false, Symbol, Float then 0 # immediates (flonum floats)
    when Integer then (-2**62...2**62).cover?(obj) ? 0 : SLOT
    when String
      __slot(24 + obj.bytesize + 1) || SLOT + obj.bytesize + 1
    when Array
      n = obj.size
      (16 + 8 * n <= 160 && __slot(16 + 8 * n)) || SLOT + 8 * n
    when Hash
      obj.size <= 8 ? 160 : SLOT + __st_size(obj.size)
    when Struct
      __slot(16 + 8 * obj.size) || SLOT + 8 * obj.size
    when Proc, Time, Method, UnboundMethod then 80
    when Regexp then 40 + 12 * obj.source.bytesize + 438
    when Module then 1048
    else
      # C-extension typed data: slot + the type's dsize (gc.c rb_obj_memsize_of)
      ds = ObjectSpace.respond_to?(:__jd_dsize, true) ? ObjectSpace.__jd_dsize(obj) : nil
      return SLOT + ds if ds
      n = obj.instance_variables.size
      __slot(16 + 8 * [n, 3].max) || SLOT + 8 * n
    end
  end

  def self.memsize_of_all(klass = nil)
    n = 0
    each_object(klass || Object) { |o| n += memsize_of(o) }
    n
  end

  def self.count_objects_size(h = {})
    h[:TOTAL] = memsize_of_all
    h
  end

  def self.count_nodes(h = {}) = h
  def self.count_tdata_objects(h = {}) = h
  def self.count_imemo_objects(h = {}) = h
  def self.count_symbols(h = {}) = (h[:immortal_symbol] = Symbol.all_symbols.size; h)
  def self.reachable_objects_from(_obj) = []
  def self.reachable_objects_from_root = {}
  def self.internal_class_of(obj) = obj.class
  def self.internal_super_of(klass) = klass.superclass

  def self.trace_object_allocations
    trace_object_allocations_start
    yield
  ensure
    trace_object_allocations_stop
  end
  # compat11: allocations through a method returning a new object (Class#new and other
  # C methods) are recorded with a :c_return TracePoint: file/line of the caller, the
  # defining class path, the method id and GC.count (literals are not recorded)
  @__alloc_depth = 0
  @__alloc_info = ObjectSpace::WeakMap.new
  def self.trace_object_allocations_start
    @__alloc_depth += 1
    @__alloc_tp ||= TracePoint.new(:c_return) do |tp|
      next unless tp.method_id == :new
      o = tp.return_value
      # (no method calls on the object itself: mocks and matchers record them)
      next if Module === o || FROZEN.bind_call(o)
      dc = tp.defined_class
      cp = dc.singleton_class? ? (dc.attached_object.name rescue nil) : dc.name
      @__alloc_info[o] = [-tp.path, tp.lineno, cp, tp.method_id, GC.count]
    end
    @__alloc_tp.enable unless @__alloc_tp.enabled?
    nil
  end
  def self.trace_object_allocations_stop
    @__alloc_depth -= 1 if @__alloc_depth > 0
    @__alloc_tp&.disable if @__alloc_depth == 0
    nil
  end
  def self.trace_object_allocations_clear
    @__alloc_info = ObjectSpace::WeakMap.new
    nil
  end
  def self.trace_object_allocations_debug_start = trace_object_allocations_start
  FROZEN = Kernel.instance_method(:frozen?) # :nodoc:
  private_constant :FROZEN
  def self.__alloc(o, i) = (FROZEN.bind_call(o) ? nil : @__alloc_info[o]&.at(i)) # :nodoc:
  def self.allocation_sourcefile(o) = __alloc(o, 0)
  def self.allocation_sourceline(o) = __alloc(o, 1)
  def self.allocation_class_path(o) = __alloc(o, 2)
  def self.allocation_method_id(o) = __alloc(o, 3)
  def self.allocation_generation(o) = __alloc(o, 4)

  def self.dump(obj, output: :string)
    # C-extension typed data: "type":"DATA" and the rb_data_type_t wrap_struct_name (compat5)
    sn = ObjectSpace.respond_to?(:__jd_struct_name, true) ? ObjectSpace.__jd_struct_name(obj) : nil
    if sn
      s = %({"address":"0x#{obj.object_id.to_s(16)}", "type":"DATA", "class":"0x#{obj.class.object_id.to_s(16)}", "struct":#{sn.dump}, "memsize":#{memsize_of(obj)}})
    else
      s = %({"address":"0x#{obj.object_id.to_s(16)}", "type":"#{obj.class.name.to_s.upcase}", "memsize":#{memsize_of(obj)}})
    end
    case output
    when :string then s
    when :stdout then ($stdout.puts(s); nil)
    when IO then (output.puts(s); output)
    else s
    end
  end

  def self.dump_all(output: :file, **)
    out = output == :string ? +"" : nil
    each_object(Object) { |o| out ? out << dump(o) << "\n" : nil }
    out
  end
end
