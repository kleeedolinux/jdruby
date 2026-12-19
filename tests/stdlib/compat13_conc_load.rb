# Kernel#load gives $LOAD_PATH priority and retains the resolved name in caller_locations.
require "tmpdir"
Dir.mktmpdir do |base|
  Dir.chdir(base) do
    Dir.mkdir("lib")
    file = "compat13_source.rb"
    source = 'loc = caller_locations(0, 1).first
              p [File.basename(File.dirname(__FILE__)), loc.path == __FILE__, loc.absolute_path == File.realpath(__FILE__)]'
    File.write(file, 'p [__FILE__ == File.expand_path(__FILE__), :cwd]')
    File.write("lib/#{file}", source)
    path = Object.new
    def path.to_path
      "lib"
    end
    $LOAD_PATH.unshift(path, ".")
    begin
      load(file)
      load(file, true)
      $LOAD_PATH.shift
      load(file)
    ensure
      $LOAD_PATH.delete(path)
      $LOAD_PATH.shift
    end
  end
end
