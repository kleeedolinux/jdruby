# The same id must survive young and full collections and must never be
# handed out to a different object whose allocation reuses a freed slot.
Warning[:deprecated] = false
p [false, nil, true, -7, 0, 9, 1.5].map(&:object_id)
keep = [false, nil, true, -7, 0, 9, -(1 << 62), (1 << 62) - 1, 1.5, 0.0,
        1 << 90, :initialize, :not_predefined, Object.new, [], {}, +"abc", proc {}]
ids = keep.map(&:object_id)
3.times do |i|
  GC.start(full_mark: i.odd?)
  p [ids == keep.map(&:object_id), ids.each_with_index.all? { |id,j| ObjectSpace._id2ref(id).equal?(keep[j]) }]
end
p [12, 36, 1 << 60, 1 << 96, -8].map { |n|
  begin
    ObjectSpace._id2ref(n)
    :bad
  rescue RangeError
    :ok
  end
}
used = {}
6.times do
  500.times { used[Object.new.object_id] = true }
  GC.start
end
p used.size
