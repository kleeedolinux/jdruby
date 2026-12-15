require "erubi"
src = Erubi::Engine.new("<% 3.times do |i| %>i=<%= i %>\n<% end %><%== '<b>' %>\n", escape: false).src
puts eval(src)
puts eval(Erubi::Engine.new("<%= '<x>' %>", escape: true).src)
