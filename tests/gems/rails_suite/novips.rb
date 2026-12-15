# Loaded (RUBYOPT=-r) only for the activestorage suite: the box has no libvips, so
# ruby-vips' `module Vips` is left half-defined and activestorage's test_helper.rb:113
# (`rescue ::Vips::Error` around Vips::Image.new_from_file) raises NameError at load time
# (CRuby would do the same without libvips). These stand-ins make that probe report
# "loaders disabled"; tests that really need libvips still fail.
module Vips
  class Error < RuntimeError; end
  class Image
    def self.new_from_file(*) = raise(Error, "libvips is not installed")
  end
end
