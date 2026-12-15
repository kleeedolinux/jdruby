# ActiveRecord Relation#where(...).count -> QueryMethods#unscope (query_methods.rb:815) uses
# Kernel#__callee__ (missing in jdruby). Reference: [:a, :b, :a]
def a = __callee__
alias b a
p [a, b, __method__ || :a]
