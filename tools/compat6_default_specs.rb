# compat6: write JDRuby default gem specs (lib/jdruby/gems/specifications/default) for the
# pure-Ruby CRuby default gems whose files the stdlib dir has, from CRuby's own default specs.
#   ruby tools/compat6_default_specs.rb <cruby default specs dir> <stdlib dir> <out dir> names...
src, std, out, *names = ARGV
names.each do |n|
  f = Dir[File.join(src, "#{n}-[0-9]*.gemspec")].max or next
  spec = Gem::Specification.load(f) or next
  # CRuby's default specs list some files twice (lib/x.rb, lib/lib/x.rb) and win32 extconfs:
  # keep the lib/ files the stdlib dir really has
  files = spec.files.select { |x| x.end_with?(".rb") && x.start_with?("lib/") && !x.start_with?("lib/lib/") }
  files = files.select { |x| File.file?(File.join(std, x.sub(%r{\Alib/}, ""))) }
  if files.empty?
    warn "skip #{n}: no stdlib files"
    next
  end
  deps = spec.runtime_dependencies.map { |d| "  s.add_runtime_dependency(#{d.name.dump}, #{d.requirement.as_list.inspect})\n" }.join
  body = <<~RUBY
    # -*- encoding: utf-8 -*-
    # stub: #{spec.name} #{spec.version} ruby lib
    # JDRuby default gem spec (tools/compat6_default_specs.rb, from CRuby 4.0.9's
    # specifications/default): the stdlib copy counts as an installed #{spec.name} #{spec.version},
    # so gems depending on it activate (bundled net-ftp needs net-protocol, prime needs
    # singleton: ruby/spec library/net-ftp and library/prime).

    Gem::Specification.new do |s|
      s.name = #{spec.name.dump}.freeze
      s.version = #{spec.version.to_s.dump}.freeze
      s.required_rubygems_version = Gem::Requirement.new(">= 0".freeze) if s.respond_to? :required_rubygems_version=
      s.require_paths = ["lib".freeze]
      s.authors = #{spec.authors.inspect}
      s.files = #{files.inspect}
      s.licenses = #{spec.licenses.inspect}
      s.required_ruby_version = Gem::Requirement.new(#{spec.required_ruby_version.as_list.inspect})
      s.summary = #{spec.summary.to_s.dump}.freeze
    #{deps}end
  RUBY
  File.write(File.join(out, "#{spec.name}-#{spec.version}.gemspec"), body)
  puts "#{spec.name}-#{spec.version}"
end
