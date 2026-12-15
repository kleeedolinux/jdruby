# Run by the reference ruby over the test GEM_HOME that jdruby installed into.
# The reference build has neither openssl nor psych, so it cannot `gem install`; the
# pure-Ruby files jdruby installed are shared as-is, and native extensions are built
# here a second time for the reference (into extensions/<ref platform>/..., next to
# jdruby's extensions/<cpu>-jdruby/...) with RubyGems' own builder, which needs no YAML.
require "rubygems"
require "rubygems/ext"
Gem.configuration.install_extension_in_lib = false # shared gem dirs: see tests/gems/gem.rb
Gem::Specification.each do |spec|
  # only gems of the test home: never touch the reference's own (default/bundled) gems
  next unless spec.base_dir == Gem.dir && !spec.default_gem?
  next if spec.extensions.empty? || File.exist?(spec.gem_build_complete_path)
  puts "building #{spec.full_name} for the reference"
  # the ext source dir is shared with jdruby's build: drop its objects so make rebuilds
  Dir.glob(File.join(spec.full_gem_path, "ext", "**", "*.{o,so,bundle}")).each { |f| File.delete(f) }
  begin
    Gem::Ext::Builder.new(spec).build_extensions
    puts "ok #{spec.full_name}"
  rescue StandardError, Gem::Exception => e
    puts "FAILED #{spec.full_name}: #{e.class}: #{e.message.lines.last(12).join}"
  end
end
