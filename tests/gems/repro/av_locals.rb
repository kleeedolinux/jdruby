# ActionView partial locals (template.rb:575 locals_code): the local names are filtered with
# this regexp; jdruby's partial rendering raised "undefined local variable 'item'".
re = /\A(?![A-Z0-9])(?:[[:alnum:]_]|[^\0-\177])+\z/
p ["item", "item_counter", "Foo", "1a", "ü"].grep(re)
p "item" =~ re, re.source
m = Module.new
m.module_eval("def t(local_assigns) = (item = local_assigns[:item]; item = item; item)", "x.erb", 0)
o = Object.new.extend(m)
p o.t({item: 3})
