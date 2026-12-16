# --disable=/--enable= take unique prefixes of feature names (rspec-support runs
# `ruby --disable=gem`): RubyGems is not loaded.
require "rbconfig"
[
  ["--disable=gem", "-e", "p defined?(Gem)"],
  ["--disable=gems", "-e", "p defined?(Gem)"],
  ["--disable-gems", "-e", "p defined?(Gem)"],
  ["--disable=gem,did-you-mean", "-e", "p defined?(Gem)"],
  ["--enable=frozen-string", "-e", "p 'x'.frozen?"],
  ["--enable=frozen_string_literal", "-e", "p 'x'.frozen?"],
].each do |args|
  puts IO.popen([RbConfig.ruby, *args], err: [:child, :out], &:read)
end
