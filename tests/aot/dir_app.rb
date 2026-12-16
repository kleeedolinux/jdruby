# cg19: embedded directories are listable (Dir.glob / children / each_child /
# entries / exist? / File.directory?), as Zeitwerk-style loaders need; plus
# $0, ARGV, at_exit and the exit status. Built with --with tests/aot/multi/lib.
lib = File.expand_path("multi/lib", __dir__)
puts Dir.glob(File.join(lib, "**", "*.rb")).map { |f| f.delete_prefix(lib + "/") }.sort.inspect
puts Dir.children(lib).sort.inspect
names = []
Dir.each_child(File.join(lib, "shapes")) { |n| names << n }
puts names.inspect
puts Dir.entries(File.join(lib, "shapes")).sort.inspect
puts Dir.exist?(lib), File.directory?(File.join(lib, "shapes")), File.directory?(File.join(lib, "util.rb"))
puts Dir[File.join(lib, "*.txt")].map { |f| File.basename(f) }.inspect
Dir.glob(File.join(lib, "*.rb")).sort.each { |f| require f }
puts defined?(Greeter).inspect
puts __FILE__ == $0
puts ARGV.inspect
at_exit { puts "at_exit ran" }
exit 3
