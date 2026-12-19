GC.enable
GC.start
before = GC.config
p [before[:implementation], before[:rgengc_allow_full_mark]]
begin
  p [GC.disable, GC.disable]
  count = GC.count
  32_768.times { [Object.new, +"churn"] }
  p GC.count == count
  GC.start
  p GC.count > count
  p [GC.enable, GC.enable]
  p GC.config(rgengc_allow_full_mark: nil)[:rgengc_allow_full_mark]
  GC.start
  young, major = GC.stat(:minor_gc_count), GC.stat(:major_gc_count)
  holder = [Object.new]
  4.times do
    ObjectSpace.garbage_collect(full_mark: false)
    holder << holder.last
  end
  p [GC.stat(:minor_gc_count) > young, GC.stat(:major_gc_count) == major, holder.uniq.length]
  GC.start(full_mark: true)
  p [GC.stat(:major_gc_count) > major, GC.config[:rgengc_allow_full_mark]]
  p GC.config(rgengc_allow_full_mark: 0) == before
  begin
    GC.start(unknown: true)
  rescue ArgumentError => e
    p e.message
  end
ensure
  GC.enable
  GC.config(rgengc_allow_full_mark: before[:rgengc_allow_full_mark])
end
