module C13EncodedNames
end
eval("# frozen_string_literal: true\n# encoding: UTF-8\nmodule C13EncodedNames\n Vπ = 'one'\n Vβ = Vπ.dup\nend\n".b)
mod = C13EncodedNames
name = "Vπ".b
value = mod.const_get(name.to_sym, false)
p [mod.const_defined?(name), mod.const_defined?("Vπ"), mod.constants(false).include?(name.to_sym)]
p [value, value.encoding.name, value.frozen?, mod.const_get("Vβ".b)]
p [Object.const_get("C13EncodedNames::Vπ".b), mod.send(:remove_const, name)]
eval("# encoding: UTF-8\nmodule C13EncodedNames\n Vπ = 'two'\nend\n".b)
p [mod.const_get("Vπ"), mod.const_defined?(name), mod.const_get("Vπ").encoding.name]
