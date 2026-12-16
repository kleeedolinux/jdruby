module C7P; def c7_pm = 1; end
Module.prepend(C7P)
module C7X; end
module C7Y; def self.own = 1; end
p C7X.singleton_methods, C7X.singleton_methods(false), C7Y.singleton_methods, C7Y.singleton_methods(false)
p C7Y.singleton_class.ancestors.take(4)
