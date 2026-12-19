# Keep objects reachable through several reference types across a full
# collection. Movement depends on the collector and the current heap.
def c13_compact_report(result)
  latest = GC.latest_compact_info
  p [result.keys, result == latest, result.equal?(latest), result.values.all? { |counts|
    counts.is_a?(Hash) && counts.all? { |type, count| type.is_a?(Symbol) && count.is_a?(Integer) && count > 0 }
  }]
  latest.fetch(:moved)[:other] = 1
  p [result[:moved].key?(:other), GC.latest_compact_info[:moved].key?(:other)]
end

def c13_register_finalizers(events)
  record = proc { |_| events << GC.stat(:major_gc_count) }
  64.times { ObjectSpace.define_finalizer(Object.new, record) }
end

automatic = GC.auto_compact
full_mark = GC.config[:rgengc_allow_full_mark]
begin
  p [GC.method(:compact).arity, GC.method(:latest_compact_info).arity,
     GC.method(:auto_compact).arity, GC.method(:auto_compact=).arity,
     GC.method(:verify_compaction_references).arity]
  p GC.latest_compact_info.keys
  [nil, false, true, 0, :empty, ""].each do |flag|
    p [GC.send(:auto_compact=, flag).equal?(flag), GC.auto_compact]
  end
  GC.auto_compact = false
  GC.config(rgengc_allow_full_mark: false)
  before = GC.stat(:major_gc_count)
  c13_compact_report(GC.compact)
  p [GC.stat(:major_gc_count) > before, GC.config[:rgengc_allow_full_mark]]
  GC.config(rgengc_allow_full_mark: true)

  object = Object.new
  refs = [{object => [object]}, -> { object }, Struct.new(:value).new(object)]
  [{}, {toward: :empty}, {toward: :other, double_heap: false, expand_heap: false}].each do |kw|
    c13_compact_report(GC.verify_compaction_references(**kw))
    p [refs.first.fetch(object).first.equal?(object), refs[1].call.equal?(object), refs.last.value.equal?(object)]
  end
  # The initial cleanup drains its own finalizers before the checked cycle.
  # A conservative scan may retain some objects, so avoid an exact count.
  disabled = GC.disable
  begin
    events = []
    c13_register_finalizers(events)
    before = GC.stat(:major_gc_count)
    GC.verify_compaction_references(toward: :empty, expand_heap: true)
    p [events.include?(before + 1), GC.stat(:major_gc_count) - before, GC.disable]
  ensure
    GC.enable unless disabled
  end
  [[{}], [nil], [:empty], [true, false]].each do |args|
    begin
      GC.verify_compaction_references(*args)
      p :accepted
    rescue ArgumentError => e
      p e.message
    end
  end
  [{wrong: :empty}, {a: 1, b: 2}, {"toward" => :empty}, {toward: :empty, another: true}].each do |kw|
    begin
      GC.verify_compaction_references(**kw)
      p :accepted
    rescue ArgumentError => e
      p e.message
    end
  end
ensure
  GC.auto_compact = automatic
  GC.config(rgengc_allow_full_mark: full_mark)
end
