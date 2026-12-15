# rails generate scaffold: "ActiveRecord::Generators::ActiveModel".constantize must raise
# NameError (then railties falls back to Rails::Generators::ActiveModel). In a "A::B" path,
# segments after the first do not fall back to Object (CRuby rb_const_get_from).
# CRuby: NameError / NameError / true / String
module TopX; end
module Outer; module Inner; end; end
begin
  p Object.const_get("Outer::Inner::TopX")
rescue NameError => e
  p e.class
end
begin
  p Outer.const_get("Inner::TopX")
rescue NameError => e
  p e.class
end
p Outer::Inner.const_get(:TopX) == TopX # single name: modules do see Object
p Object.const_get("Outer::Inner").const_get("String")
