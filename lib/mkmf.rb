# frozen_string_literal: false
# mkmf for jdruby: the reference's mkmf.rb, unmodified, on top of jdruby's RbConfig
# (lib/rbconfig.rb), plus one adaptation:
#
# jdruby has no libruby. Extensions are linked with no Ruby library at all (their rb_*
# references bind to the jdruby executable at dlopen, see tools/build_ext.sh), but
# mkmf's have_func/have_library/try_link link small conftest *executables* that need
# the rb_* symbols resolved. TRY_LINK therefore links conftest programs against a stub
# shared library holding one dummy definition per symbol the running jdruby exports
# (nm -D). It is generated once per jdruby binary and cached; only conftest uses it, so
# a symbol jdruby lacks makes have_func fail exactly as it would against libruby.
require "rbconfig"
# CRuby boots RubyGems before extconf.rb runs; extconf scripts require gems (sqlite3 and
# nokogiri need mini_portile2) right after mkmf. jdruby does not boot it by itself.
require "rubygems" unless defined?(Gem) || ENV["JDRUBY_MKMF_NO_GEMS"]

module JDRubyMkmf
  module_function

  def stub_dir
    exe = RbConfig.ruby
    stamp = (File.mtime(exe).to_i rescue 0)
    base = File.writable?(File.dirname(exe)) ? File.dirname(exe) : (ENV["TMPDIR"] || "/tmp")
    File.join(base, "jdruby-mkmf-stub-#{stamp}")
  end

  # Returns the directory holding libjdruby-stub.so, or nil if it could not be built.
  def stub_lib
    dir = stub_dir
    so = File.join(dir, "libjdruby-stub.so")
    return dir if File.exist?(so)
    syms = `nm -D --defined-only #{RbConfig.ruby} 2>/dev/null`.lines.filter_map do |l|
      _, t, name = l.split
      next unless name && name.match?(/\A(rb|ruby|st|onig|Init|jd)_\w+\z|\Arb[A-Z]\w*\z/)
      [t, name]
    end
    return nil if syms.empty?
    Dir.mkdir(dir) unless File.directory?(dir)
    src = syms.map { |t, n| t =~ /[TtWwi]/ ? "void #{n}(void) {}\n" : "char #{n}[64];\n" }.join
    tmp = File.join(dir, "stub-#{$$}")
    File.write("#{tmp}.c", src)
    ok = system("#{RbConfig::CONFIG["CC"]} -shared -fPIC -w -o #{tmp}.so #{tmp}.c")
    File.rename("#{tmp}.so", so) if ok
    File.delete("#{tmp}.c") rescue nil
    ok ? dir : nil
  end
end

if (stub = JDRubyMkmf.stub_lib)
  RbConfig::CONFIG["TRY_LINK"] = RbConfig::MAKEFILE_CONFIG["TRY_LINK"] =
    "$(CC) -o conftest$(EXEEXT) $(INCFLAGS) $(CPPFLAGS) $(CFLAGS) $(src) $(LIBPATH) $(LDFLAGS) " \
    "$(ARCH_FLAG) $(LOCAL_LIBS) $(LIBS) -L#{stub} -Wl,-rpath,#{stub} -ljdruby-stub"
end

# The first mkmf.rb on $LOAD_PATH that is not a copy of this file (JDRUBY_LIB and the
# built-in path may both hold one).
ref_mkmf = $LOAD_PATH.map { |d| File.join(d, "mkmf.rb") }.find do |f|
  File.file?(f) && !File.read(f, 200).include?("mkmf for jdruby")
end
raise LoadError, "jdruby mkmf: reference mkmf.rb not found on $LOAD_PATH" unless ref_mkmf
# mkmf identifies an in-tree extension by comparing $0 with the parent
# of its source directory. A symlink to a shared stdlib must keep its
# installed spelling here. Its physical parent may contain another
# project's ext/, enc/, tool/ or test/ directory.
installed = File.join(RbConfig::CONFIG.fetch("rubylibprefix"), RbConfig::CONFIG.fetch("RUBY_API_VERSION"), "mkmf.rb")
if File.file?(installed) && File.identical?(installed, ref_mkmf)
  ref_mkmf = installed
else
  # A development binary can use headers directly from a checkout.
  include_dir = RbConfig::CONFIG.fetch("rubyhdrdir")
  if File.basename(include_dir) == "include" && File.file?(File.join(include_dir, "ruby", "jd_api.h"))
    $top_srcdir ||= File.dirname(include_dir)
  end
end
load ref_mkmf
$LOADED_FEATURES << File.expand_path(__FILE__) unless $LOADED_FEATURES.include?(File.expand_path(__FILE__))
