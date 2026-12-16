# An activated gem's lib goes after -I directories in $LOAD_PATH (CRuby: before site_ruby),
# so `ruby -Ilib` keeps preferring the checkout over the installed gem (puma's integration tests).
require "rbconfig"
require "tmpdir"
Dir.mktmpdir("c6gem") do |d|
  home = File.join(d, "home")
  Dir.mkdir(home)
  Dir.mkdir(File.join(home, "specifications"))
  libdir = File.join(home, "gems", "c6foo-1.0", "lib")
  [File.join(home, "gems"), File.join(home, "gems", "c6foo-1.0"), libdir].each { |x| Dir.mkdir(x) }
  File.write(File.join(libdir, "c6foo.rb"), "C6FOO = :gem\n")
  File.write(File.join(home, "specifications", "c6foo-1.0.gemspec"), <<~SPEC)
    Gem::Specification.new do |s|
      s.name = "c6foo"
      s.version = "1.0"
      s.summary = "x"
      s.authors = ["x"]
      s.files = ["lib/c6foo.rb"]
    end
  SPEC
  local = File.join(d, "local")
  Dir.mkdir(local)
  File.write(File.join(local, "c6foo.rb"), "C6FOO = :local\n")
  code = 'gem "c6foo"; i = $LOAD_PATH.index { |x| x.end_with?("/local") }; g = $LOAD_PATH.index { |x| x.include?("c6foo-1.0") }; p i < g; require "c6foo"; p C6FOO'
  env = { "GEM_HOME" => home, "GEM_PATH" => home }
  puts IO.popen(env, [RbConfig.ruby, "-I#{local}", "-e", code], err: [:child, :out], &:read)
end
