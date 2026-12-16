# cg28: constant definition sites (backtrace_site) for const_source_location and the
# "already initialized constant" warning.
$stderr = $stdout
A = 1
class K; B = 2; end
module M; end
p Object.const_source_location(:A), K.const_source_location(:B), Object.const_source_location(:K), Object.const_source_location(:M)
A = 3
K.const_set(:C, 4); p K.const_source_location(:C)
[1].each { K::D = 5 rescue nil }
eval("E = 6"); p Object.const_source_location(:E)
p Struct.new(:a).const_source_location(:A) rescue p $!.class
p "done"
