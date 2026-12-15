require "erb"
t = ERB.new("Hello <%= name %>!\n<% items.each do |i| -%>\n* <%= i %>\n<% end -%>\n", trim_mode: "-")
name = "World"
items = [1, 2]
puts t.result(binding)
puts ERB.new("<%= 1 + 2 %> <%# comment %>x").result
p ERB::Util.html_escape("<a href='x'>&\"</a>")
class Page
  def initialize(t) = @title = t
  def render = ERB.new("<h1><%= @title %></h1>").result(binding)
end
puts Page.new("T").render
puts ERB.new("a=<%= a %>").result_with_hash(a: 42)
