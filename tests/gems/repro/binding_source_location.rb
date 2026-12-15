# bundler rubygems_integration.rb:301 (Bundler.reset! after `bundle install`):
# `proc.binding.source_location[0] == __FILE__`. Reference: [true, 3]
pr = proc { 1 }
p [pr.binding.source_location[0] == __FILE__, pr.binding.source_location[1]]
