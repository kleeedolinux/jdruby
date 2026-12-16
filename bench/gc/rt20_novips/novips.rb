# rt20: load with RUBYOPT=-r<this file>. Makes libvips look absent to
# ruby-vips on JDRuby (ffi_lib raises LoadError, as on a box without
# libvips), because the real ruby-vips trips a jdruby-native bug at Rails
# boot. No-op on CRuby (the load client inherits RUBYOPT). Measurement aid.
if defined?(JDRuby)
  require "ffi"
  module RT20NoVips
    def ffi_lib(*names)
      if names.flatten.any? { |n| n.to_s.include?("vips") }
        raise LoadError, "Could not open library 'vips' (rt20 novips)"
      end
      super
    end
  end
  FFI::Library.prepend(RT20NoVips)
end
