# Kernel#warn's signature (prism's polyfill/warn.rb checks it; ActiveRecord
# base_test test_no_anonymous_modules)
p Kernel.instance_method(:warn).parameters
p method(:warn).parameters
p Kernel.method(:warn).parameters
p Object.ancestors.reject(&:name)
