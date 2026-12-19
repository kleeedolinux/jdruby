# frozen_string_literal: false
# RbConfig for jdruby. Values describe jdruby itself, not the CRuby it is
# compatible with. Notable choices:
# - arch/sitearch = "<cpu>-jdruby": RubyGems derives Gem::Platform.local from
#   "arch", so precompiled native gems for CRuby (x86_64-linux) are NOT selected;
#   native gems are built from source against jdruby's C API instead (like JRuby's
#   "java" platform). host_os stays "linux" so OS checks keep working.
# - paths are computed from where jdruby and this file live.
module RbConfig
  exe = begin
    File.readlink("/proc/self/exe")
  rescue StandardError
    nil
  end
  exe ||= "jdruby"
  bindir = File.dirname(exe)
  prefix = File.dirname(bindir)
  libdir_here = __dir__
  stdlib = $LOAD_PATH.find { |d| d.is_a?(String) && d.end_with?("/stdlib-4.0", "/lib/jdruby/4.0") } || libdir_here
  archdir = $LOAD_PATH.find { |d| d.is_a?(String) && d.end_with?("/jdruby-ext") } || stdlib
  cpu = `uname -m`.chomp rescue "x86_64"
  cpu = "x86_64" if cpu.nil? || cpu.empty?
  # Development binaries can run with a staged lib/ before the checkout's
  # own copy. Use the headers beside the checkout if none are installed.
  hdrdir = File.join(prefix, "include", "jdruby")
  unless File.file?(File.join(hdrdir, "ruby", "ruby.h"))
    [libdir_here, *$LOAD_PATH].each do |d|
      next unless d.is_a?(String)
      dev_inc = File.expand_path("../include", d)
      next unless File.file?(File.join(dev_inc, "ruby", "jd_api.h"))
      next unless File.file?(File.join(dev_inc, "ruby.h")) && File.file?(File.join(dev_inc, "ruby", "ruby.h"))
      hdrdir = dev_inc
      break
    end
  end
  # JDRuby exports rb_* from the executable and does not build a shared
  # libruby. Its optional archive is located as in the driver's find_staticlib.
  aot = [bindir, prefix].map { |dir| File.join(dir, "libjdruby_aot.a") }.find { |file| File.file?(file) } || ""
  so_name = "jdruby"
  so_ext = "so"

  TOPDIR = prefix
  DESTDIR = ""
  CONFIG = {
    "DESTDIR" => "",
    "MAJOR" => "4", "MINOR" => "0", "TEENY" => "9", "PATCHLEVEL" => "0",
    "ruby_version" => "4.0.0",
    "RUBY_PROGRAM_VERSION" => "4.0.9",
    "RUBY_API_VERSION" => "4.0",
    "RUBY_BASE_NAME" => "jdruby",
    "RUBY_INSTALL_NAME" => File.basename(exe),
    "ruby_install_name" => File.basename(exe),
    "RUBY_SO_NAME" => so_name,
    "RUBYW_INSTALL_NAME" => "",
    "rubyw_install_name" => "",
    "engine" => "jdruby",
    "prefix" => prefix,
    "exec_prefix" => prefix,
    "bindir" => bindir,
    "sbindir" => File.join(prefix, "sbin"),
    "libexecdir" => File.join(prefix, "libexec"),
    "datarootdir" => File.join(prefix, "share"),
    "datadir" => File.join(prefix, "share"),
    "sysconfdir" => File.join(prefix, "etc"),
    "localstatedir" => File.join(prefix, "var"),
    "includedir" => File.join(prefix, "include"),
    "mandir" => File.join(prefix, "share", "man"),
    "libdir" => File.join(prefix, "lib"),
    "libdirname" => "libdir",
    "rubylibprefix" => File.join(prefix, "lib", "jdruby"),
    "rubylibdir" => stdlib,
    "rubyarchdir" => archdir,
    "archdir" => archdir,
    "topdir" => stdlib,
    "rubyhdrdir" => hdrdir,
    "rubyarchhdrdir" => hdrdir,
    "sitehdrdir" => File.join(hdrdir, "site_ruby"), "vendorhdrdir" => File.join(hdrdir, "vendor_ruby"),
    "sitearchhdrdir" => File.join(hdrdir, "site_ruby"), "vendorarchhdrdir" => File.join(hdrdir, "vendor_ruby"),
    "archincludedir" => File.join(prefix, "include"), "sitearchincludedir" => File.join(prefix, "include"),
    "oldincludedir" => "/usr/include", "RUBY_VERSION_NAME" => "jdruby-4.0.0",
    "sitedir" => File.join(prefix, "lib", "jdruby", "site"),
    "sitelibdir" => File.join(prefix, "lib", "jdruby", "site"),
    "sitearchdir" => File.join(prefix, "lib", "jdruby", "site"),
    "vendordir" => File.join(prefix, "lib", "jdruby", "vendor"),
    "vendorlibdir" => File.join(prefix, "lib", "jdruby", "vendor"),
    "vendorarchdir" => File.join(prefix, "lib", "jdruby", "vendor"),
    "arch" => "#{cpu}-jdruby",
    "sitearch" => "#{cpu}-jdruby",
    "platform" => "#{cpu}-jdruby",
    "host" => "#{cpu}-pc-linux", "host_cpu" => cpu, "host_os" => "linux", "host_vendor" => "pc",
    "target" => "#{cpu}-pc-linux", "target_cpu" => cpu, "target_os" => "linux", "target_vendor" => "pc",
    "build" => "#{cpu}-pc-linux", "build_cpu" => cpu, "build_os" => "linux-gnu",
    "EXEEXT" => "", "EXECUTABLE_EXTS" => "",
    "DLEXT" => "so", "SOEXT" => so_ext, "LIBEXT" => "a", "OBJEXT" => "o",
    # Toolchain, as mkmf reads it (values modelled on the reference's rbconfig.rb, gcc on
    # linux). Extensions link against nothing: rb_* symbols stay undefined in the .so and
    # bind to the jdruby executable (exported with -rdynamic) at dlopen. lib/mkmf.rb sets
    # TRY_LINK so conftest programs link against a stub of those symbols.
    "CC" => "gcc", "CPP" => "gcc -E", "CXX" => "g++", "AR" => "ar", "LD" => "ld", "AS" => "as",
    "NM" => "nm", "RANLIB" => "ranlib", "OBJCOPY" => "objcopy", "OBJDUMP" => "objdump", "STRIP" => "strip -S -x",
    "GCC" => "yes", "GNU_LD" => "yes", "CC_WRAPPER" => "", "CC_VERSION" => "gcc --version",
    "optflags" => "-O2", "debugflags" => "-g", "hardenflags" => "",
    "warnflags" => "-Wall -Wno-unused-parameter -Wno-unused-function -Wno-missing-field-initializers",
    "cflags" => "-O2 -g -Wall -Wno-unused-parameter -Wno-unused-function -Wno-missing-field-initializers",
    "cppflags" => "", "cxxflags" => "", "DEFS" => "",
    "CFLAGS" => "-O2 -g -Wall -Wno-unused-parameter -Wno-unused-function -Wno-missing-field-initializers",
    "CPPFLAGS" => "", "CXXFLAGS" => "-O2 -g", "LDFLAGS" => "-L.", "DLDFLAGS" => "", "ARCH_FLAG" => "",
    "EXTDLDFLAGS" => "", "EXTLDFLAGS" => "", "ADDITIONAL_DLDFLAGS" => "",
    "LDSHARED" => "gcc -shared", "LDSHAREDXX" => "g++ -shared", "DLDSHARED" => "gcc -shared",
    "CCDLFLAGS" => "-fPIC", "LIBS" => "-lm -lpthread", "MAINLIBS" => "", "DLDLIBS" => "-lc", "SOLIBS" => "",
    "LIBRUBY" => aot, "LIBRUBYARG" => "", "LIBRUBYARG_SHARED" => "", "LIBRUBYARG_STATIC" => "",
    "LIBRUBY_A" => aot, "LIBRUBY_SO" => "lib#{so_name}.#{so_ext}", "LIBRUBY_SONAME" => "", "LIBRUBY_ALIASES" => "",
    "LIBRUBY_RELATIVE" => "no", "ENABLE_SHARED" => "no", "EXTSTATIC" => "", "ENCSTATIC" => "", "STATIC" => "",
    "OUTFLAG" => "-o ", "COUTFLAG" => "-o ", "CSRCFLAG" => "", "CPPOUTFILE" => "-o conftest.i",
    "LIBPATHFLAG" => "-L%1$-s", "RPATHFLAG" => "-Wl,-rpath,%1$-s", "LINK_SO" => "", "POSTLINK" => ":",
    "TRY_LINK" => "", "try_header" => "", "ARFLAGS" => "rcD ", "ASMEXT" => "S", "EXTOUT" => ".ext",
    "CROSS_COMPILING" => "no", "TEST_RUNNABLE" => "yes", "MKMF_VERBOSE" => "0", "WERRORFLAG" => "-Werror",
    "SYMBOL_PREFIX" => "", "EXPORT_PREFIX" => "", "COMMON_HEADERS" => "", "COMMON_MACROS" => "", "COMMON_LIBS" => "",
    "MAKEFILES" => "Makefile GNUmakefile", "LIBPATHENV" => "LD_LIBRARY_PATH", "PRELOADENV" => "LD_PRELOAD",
    "PATH_SEPARATOR" => ":", "ECHO_N" => "-n", "ECHO_C" => "", "ECHO_T" => "",
    "CHDIR" => "cd -P", "RMALL" => "rm -fr", "RMDIRS" => "rmdir --ignore-fail-on-non-empty -p",
    "RMDIR" => "rmdir --ignore-fail-on-non-empty", "INSTALL_DATA" => "/usr/bin/install -c -m 644",
    "INSTALL_SCRIPT" => "/usr/bin/install -c", "INSTALL_PROGRAM" => "/usr/bin/install -c",
    "PKG_CONFIG" => "pkg-config", "EGREP" => "/usr/bin/grep -E", "GREP" => "/usr/bin/grep",
    "host_alias" => "", "target_alias" => "", "build_alias" => "", "build_vendor" => "pc",
    "config_target" => "#{cpu}-pc-linux-gnu",
    "THREAD_MODEL" => "pthread", "COROUTINE_TYPE" => "amd64", "UNICODE_VERSION" => "17.0.0",
    "UNICODE_EMOJI_VERSION" => "17.0", "PACKAGE" => "jdruby", "CONFIGURE" => "configure",
    "SHELL" => "/bin/sh", "NULLCMD" => ":", "RM" => "rm -f", "CP" => "cp", "LN_S" => "ln -s",
    "INSTALL" => "/usr/bin/install -c", "MKDIR_P" => "mkdir -p", "MAKEDIRS" => "mkdir -p",
    "ruby_pc" => "", "configure_args" => "",
  }
  MAKEFILE_CONFIG = CONFIG.dup

  def self.ruby
    File.join(CONFIG["bindir"], CONFIG["ruby_install_name"] + CONFIG["EXEEXT"])
  end

  def self.expand(val, config = CONFIG)
    newval = val.gsub(/\$\$|\$\(([^()]+)\)|\$\{([^{}]+)\}/) do
      var = $&
      if !(v = $1 || $2)
        "$"
      elsif (key = config[v = v[/\A[^:]+(?=(?::(.*?)=(.*))?\z)/]])
        config[v] = false
        expand(key, config)
        config[v] = key
      else
        var
      end
    end
    val.replace(newval) unless newval == val
    val
  end

  def self.fire_update!(key, val, mkconf = MAKEFILE_CONFIG, conf = CONFIG)
    return if mkconf[key] == val
    mkconf[key] = val
    conf[key] = val
    [key]
  end
end
CROSS_COMPILING = nil unless defined? CROSS_COMPILING
