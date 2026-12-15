# Including a module M whose own included module D is already in the class's ancestors
# must not insert D again above the modules that were included after it (CRuby skips it).
# ActionController::TestCase: Behavior (defines document_root_element) includes
# Rails::Dom::Testing::Assertions, then `include ActionDispatch::Assertions` (which includes
# Rails::Dom::Testing::Assertions too) - jdruby finds the dom-testing version that raises
# NotImplementedError: 84 actionpack errors (std7). CRuby: [C, AD, Behavior, Dom, Object] / :behavior
module Dom; def root = :dom; end
module AD; include Dom; end
module Behavior; include Dom; def root = :behavior; end
class C
  include Behavior
  include AD
end
p C.ancestors.take(4)
p C.new.root
