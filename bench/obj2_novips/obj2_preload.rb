# obj2: RUBYOPT=-r<this file>: make ruby-vips unloadable (LoadError mentioning libvips), so the app
# boots as on a box without libvips (ActiveStorage::VIPS_AVAILABLE = false). Measurement aid only:
# real ruby-vips fails at Rails boot on the current tree (jdruby-native Struct pointer boxing).
module Kernel
  alias obj2_novips_require require
  def require(name)
    n = name.to_s
    if n == "ruby-vips" || n == "vips" || n.match?(%r{/ruby-vips-[^/]+/lib/(ruby-)?vips(\.rb)?\z})
      raise LoadError, "obj2 stub: Could not open library 'libvips'"
    end
    obj2_novips_require(name)
  end
  private :require
end
