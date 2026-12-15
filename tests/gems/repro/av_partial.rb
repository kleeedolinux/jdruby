# ActionView partial collection outside Rails: rails.rb "GET /pages" fails with
# "undefined local variable or method 'item'" in _item.html.erb.
require "tmpdir"
require "action_view"
if ENV["TRACE_ESC"]
  p ERB::Util.ancestors.first(4), ERB::Util.singleton_class.ancestors.first(4)
  p ERB::Util.instance_method(:html_escape).owner, ERB::Util.private_instance_methods(false).sort.first(5)
  p ActiveSupport::CoreExt::ERBUtilPrivate.private_instance_methods(false).sort
  p defined?(ERB::Escape), (ERB::Escape.instance_method(:html_escape).source_location rescue $!)
  p ERB::Util.html_escape("<")
end
d = Dir.mktmpdir
File.write("#{d}/_item.html.erb", "<li><%= item %></li>")
File.write("#{d}/_one.html.erb", "<b><%= x %></b>")
lookup = ActionView::LookupContext.new([d])
view = ActionView::Base.with_empty_template_cache.new(lookup, {}, nil)
if ENV["TRACE_ESC"]
  a = view.class.ancestors
  p a.each_with_index.select { |m, _| m.name.to_s =~ /ERB|Escape/ }, a.size
  m = view.method(:unwrapped_html_escape) rescue (p $!)
  4.times { break unless m; p [m.owner, m.name, m.original_name]; m = m.super_method }
end
p view.render(partial: "one", locals: { x: 1 })
p view.render(partial: "item", collection: %w[a b], as: :item)
p view.render(partial: "item", collection: %w[c])
