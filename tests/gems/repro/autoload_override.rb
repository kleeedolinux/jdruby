# Zeitwerk eager load: autoload replaced by a second Module#autoload, then triggered via
# const_get(name, false). CRuby: "<dir>/autoload_override_b.rb" / 42
module AOv; end
AOv.autoload(:X, File.join(__dir__, "autoload_override_dir"))
AOv.autoload(:X, File.join(__dir__, "autoload_override_b.rb"))
p AOv.autoload?(:X)
p AOv.const_get(:X, false)
