# Kernel#__dir__ is resolved when the file is loaded (CRuby keeps the realpath of the
# script), so it still works after Dir.chdir when the script was started with a relative
# path; jdruby calls File.realpath(__FILE__) lazily -> Errno::ENOENT (railties
# app_generator_test, 2 E). Run as: cd tests/gems && <ruby> repro/dir_absolute.rb
# CRuby: true / true
p __dir__.start_with?("/")
Dir.chdir("/") { p((__dir__.end_with?("/repro") rescue $!.class)) }
