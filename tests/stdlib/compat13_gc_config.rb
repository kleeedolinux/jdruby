old = GC.config
begin
  [:stat_heap, :stat, :latest_gc_info, :config, :start, :stress=, :measure_total_time=,
   :compact, :latest_compact_info, :verify_compaction_references, :auto_compact, :auto_compact=].each do |name|
    m = GC.method(name)
    p [name, m.arity, m.parameters, m.unbind.parameters, m.to_proc.parameters, m.to_proc.parameters(lambda: false)]
  end
  p [GC.instance_method(:garbage_collect).parameters, ObjectSpace.method(:garbage_collect).parameters]
  p [GC.method(:auto_compact=).parameters.first.frozen?,
     GC.method(:verify_compaction_references).parameters.first.frozen?]
  p [GC.method(:compact).inspect, GC.method(:verify_compaction_references).inspect]
  implementation = old[:implementation]
  p [GC.method(:config).arity, old.keys, old.frozen?, implementation.frozen?,
     implementation.encoding.name, implementation.equal?(GC.config[:implementation])]
  p [GC.config(nil) == old, GC.config(other: true) == old, GC.config(Hash.new(false)) == old]
  [false, 1, :bad, [], "x", {implementation: nil}, {implementation: false},
   {rgengc_allow_full_mark: !old[:rgengc_allow_full_mark], implementation: "default"}].each do |v|
    begin
      GC.config(v)
      p :accepted
    rescue ArgumentError => e
      p [e.message, GC.config == old]
    end
  end
  nil_like = Object.new
  def nil_like.==(other)
    other.nil?
  end
  p GC.config(nil_like) == old
  hidden = Class.new(Hash) { private :include? }.new
  begin
    GC.config(hidden)
    p :accepted
  rescue NoMethodError => e
    p e.name
  end
  tracked = Class.new(Hash) do
    def include?(name)
      @checked = name
      super
    end
    attr_reader :checked
  end.new
  tracked[:rgengc_allow_full_mark] = nil
  p [GC.config(tracked).fetch(:rgengc_allow_full_mark), tracked.checked]
  p GC.config({rgengc_allow_full_mark: 0}.freeze)[:rgengc_allow_full_mark]
ensure
  GC.config(rgengc_allow_full_mark: old[:rgengc_allow_full_mark])
end
