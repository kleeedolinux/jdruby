# Unreferenced Tempfiles are removed by their finalizer at GC.start (rack-test
# uploaded_file_spec 'removes local paths on garbage collection')
require "tempfile"
def paths(n) = Array.new(n) { Tempfile.new("c4").path }
ps = paths(50)
GC.start
p ps.all? { |f| File.exist?(f) }
ps.each { |f| File.delete(f) if File.exist?(f) }
