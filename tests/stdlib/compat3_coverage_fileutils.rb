# a library loaded while Coverage runs keeps all its methods (thor: FileUtils.chmod_R under SimpleCov)
require 'coverage'
Coverage.start(lines: true, branches: true, methods: true)
require 'fileutils'
p FileUtils.respond_to?(:chmod_R), FileUtils.respond_to?(:chown_R), FileUtils.respond_to?(:rm_rf)
p FileUtils.singleton_methods.size == FileUtils.private_instance_methods(false).size
r = Coverage.result
p r.keys.any? { |k| k.end_with?("fileutils.rb") }
