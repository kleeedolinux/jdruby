# Binding#implicit_parameters / implicit_parameter_get / implicit_parameter_defined? (Ruby 4.0)
p proc { it; binding.implicit_parameters }.call(1)
p proc { _3; binding.implicit_parameters }.call(1, 2, 3, 4)
p proc { binding.implicit_parameters }.call
p proc { _2; [binding.implicit_parameter_get(:_1), binding.implicit_parameter_get("_2")] }.call(:a, :b)
p -> { r = binding.implicit_parameter_get(:it); it; r }.call(:x)
p proc { foo = it; proc { binding.implicit_parameter_defined?(:it) }.call }.call(1)
p proc { _1; binding.implicit_parameter_defined?(:_2) }.call(1)
p proc { -> { it }; binding.implicit_parameters }.call(1)
begin
  proc { binding.implicit_parameter_get(:_1) }.call
rescue NameError => e
  p e.message.sub(/#<Binding.*/, "B"), e.name
end
begin
  binding.implicit_parameter_get(:a)
rescue NameError => e
  p e.message
end
begin
  binding.implicit_parameter_defined?(1)
rescue TypeError => e
  p e.message
end
p binding.local_variables.include?(:it)
