# `rails new` (railties generators/app_base.rb:190 `option_reasons[name].to_a.select(&active)`
# with a Hash) needs Hash#to_proc. CRuby: [[:a], true, 1]
h = { a: 1 }
pr = h.to_proc
p [[:a, :b].select(&h), pr.lambda?, pr.call(:a)]
