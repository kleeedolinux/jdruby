# Probe for activerecord base_test test_no_anonymous_modules: which ancestors of a model
# have no name. Run from rails/activerecord with -Itest -Ilib (ARCONN=sqlite3).
ENV["MT_NO_AUTORUN"] = "1"
require "cases/helper"
class SecondAbstractClass < ActiveRecord::Base
  self.abstract_class = true
end
class Photo < SecondAbstractClass; end
Photo.ancestors.reject(&:name).each do |m|
  i = Photo.ancestors.index(m)
  p m.private_instance_methods(false).map { |x| m.instance_method(x).source_location }
  p [m, m.instance_methods(false).first(5), m.private_instance_methods(false).first(5), i, Photo.ancestors[i - 1], Photo.ancestors[i + 1]]
end
