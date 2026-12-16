# compat7: Module.constants (lexical + Object), constants lists only uppercase names.
n = Module.constants.size
module C7Added; end
p Module.constants.size - n
p (%i[Array Class Kernel Object String Thread] - Module.constants)
module C7Outer
  INNER_C7 = 1
  p Module.constants.include?(:INNER_C7), Module.constants.include?(:String)
end
p Object.constants.all? { |c| c[0] == c[0].upcase }, IO.constants.all? { |c| c[0] == c[0].upcase }
p Class.constants == Class.constants(true)
p Module.constants(false).include?(:INNER_C7)
p BasicObject.constants.include?(:BasicObject), BasicObject::BasicObject.equal?(BasicObject)
class C7BO < BasicObject; def self.bo = BasicObject; end
p C7BO.bo.equal?(BasicObject)
