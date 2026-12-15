# frozen_string_literal: true
# Core Pathname for jdruby. CRuby 4.0 defines Pathname at boot from
# pathname_builtin.rb (copied unmodified by tools/stdlib_sync.sh into
# jdruby/pathname_builtin.rb) plus two C methods from pathname.c, written here in
# Ruby. jdruby autoloads this file on first reference to ::Pathname / Kernel#Pathname.
class Pathname
  # pathname.c path_cmp: compare path strings with '/' sorting before every other byte
  def <=>(other)
    return nil unless Pathname === other
    a = @path.tr("/", "\0")
    b = other.to_s.tr("/", "\0")
    a <=> b
  end

  # pathname.c path_sub
  def sub(*args, &block)
    str = block ? @path.sub(*args, &block) : @path.sub(*args)
    self.class.new(str)
  end
end
require "jdruby/pathname_builtin"
$LOADED_FEATURES << "pathname.so" unless $LOADED_FEATURES.include?("pathname.so")
