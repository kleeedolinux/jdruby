# frozen_string_literal: true
# objspace for jdruby (CRuby's is a C extension): loadable, with conservative answers.
# Sizes are estimates (one slot = 40 bytes plus String/Array/Hash payload); allocation
# tracing records nothing, so the allocation_* queries return nil.
module ObjectSpace
  SLOT = 40

  def self.memsize_of(obj)
    case obj
    when String then SLOT + obj.bytesize
    when Array then SLOT + 8 * obj.size
    when Hash then SLOT + 24 * obj.size
    else SLOT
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
  def self.trace_object_allocations_start = nil
  def self.trace_object_allocations_stop = nil
  def self.trace_object_allocations_clear = nil
  def self.trace_object_allocations_debug_start = nil
  def self.allocation_sourcefile(_) = nil
  def self.allocation_sourceline(_) = nil
  def self.allocation_class_path(_) = nil
  def self.allocation_method_id(_) = nil
  def self.allocation_generation(_) = nil

  def self.dump(obj, output: :string)
    s = %({"address":"0x#{obj.object_id.to_s(16)}", "type":"#{obj.class.name.to_s.upcase}", "memsize":#{memsize_of(obj)}})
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
