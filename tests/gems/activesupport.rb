require "active_support/all"
p 2.days.to_i, (1.hour + 30.minutes).inspect
p "person".pluralize, "people".singularize, "foo_bar".camelize, "FooBar".underscore, "x".presence, "".blank?
Time.zone = "Europe/Lisbon"
p Time.zone.name, Time.zone.parse("2024-07-01 10:00").to_s
h = ActiveSupport::HashWithIndifferentAccess.new(a: 1); p h["a"], h[:a]
class CB; include ActiveSupport::Callbacks; define_callbacks :run
  set_callback :run, :before, -> { puts "before" }
  def go = run_callbacks(:run) { puts "body" }
end
CB.new.go
ev = []; ActiveSupport::Notifications.subscribe("x.y") { |*a| ev << a[0] }
ActiveSupport::Notifications.instrument("x.y") { }; p ev
c = ActiveSupport::Cache::MemoryStore.new; c.write("k", 1); p c.read("k"), c.fetch("z") { 9 }
p [1, 2, 3].sum, { a: { b: 1 } }.deep_symbolize_keys, 1234567.to_fs(:delimited)
