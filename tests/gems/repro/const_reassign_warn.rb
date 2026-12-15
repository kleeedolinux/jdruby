# "already initialized constant" warnings (core/module/autoload_spec, language/constants_spec).
# CRuby prints to stderr:
#   ...:5: warning: already initialized constant X
#   ...:4: warning: previous definition of X was here
X = 1
X = 2
module M; Y = 1; end
M.const_set(:Y, 3)
p [X, M::Y]
