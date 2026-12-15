# rubocop load (stdlib uri/common.rb:30 `remove_const(:Parser) if defined?(::URI::Parser)`)
# with the parser gem's top-level ::Parser: a scoped `Mod::X` lookup on a module must not
# fall back to Object. CRuby: [nil, nil, "NameError", "expression"]
module Parser; end
module U; end
class K; end
p defined?(U::Parser), defined?(::U::Parser)
p((U::Parser rescue $!.class.name))
p defined?(K::Parser) # classes inherit from Object: found (CRuby warns nothing for defined?)
