# al3: objects per op of the String/Regexp shapes on the Rails request path (GC.stat deltas)
def cnt(label, n = 2000)
  yield; yield
  a = GC.stat(:total_allocated_objects)
  n.times { yield }
  printf("%-34s %6.2f\n", label, (GC.stat(:total_allocated_objects) - a).to_f / n)
end
root = "/home/u/app"
id = "/home/u/app/app/views/posts/_post.html.erb"
rel = "app/views/posts/_post.html.erb"
VP = /^app\/views\//
HOST_RE = /(^[^:]+:\/\/)?(\[[^\]]+\]|[^:]+)(?::(\d+$))?/
PROTO_RE = /^([^:]+)(:)?(\/\/)?$/
pat = /[^\-_.!~*'()a-zA-Z\d;:@&=+$,\[\]]/
d = 1.234
cnt("sub(str) match") { id.sub(root, "") }
cnt("sub(str) miss") { rel.sub(root, "") }
cnt("sub!(re) match on dup") { rel.dup.sub!(VP, "") }
cnt("dup") { rel.dup }
cnt("sub!(re) miss") { id.sub!(VP, "") }
cnt("+\"lit \#{s}\"") { +"  Rendered #{rel}" }
cnt("<< \"\#{f.round(1)}ms\"") { m = +""; m << " (Duration: #{d.round(1)}ms | GC: #{0.0.round(1)}ms)" }
cnt("Float#round(1)") { d.round(1) }
cnt("Float#to_s") { d.to_s }
cnt("\"\#{float}\"") { "#{d}" }
cnt("host.match(re) + [1..3]") { m = "localhost".match(HOST_RE); m[1]; m[2]; m[3] }
cnt("re === str (when)") { PROTO_RE === "http" }
cnt("re === str + $1") { PROTO_RE === "http"; $1 }
cnt("re.match?(str)") { PROTO_RE.match?("http") }
cnt("str =~ re") { "posts/index" =~ /\// }
cnt("gsub(re){} miss") { "posts".gsub(pat) { |u| u } }
cnt("gsub(re){} miss .force_enc") { "posts".gsub(pat) { |u| u }.force_encoding(Encoding::US_ASCII) }
cnt("\"http://\".dup << h << \":\" << p.to_s") { r = "http://".dup; r << "localhost"; r << ":" << 3000.to_s; r.concat "/posts" }
parts = ["/", "posts", "/", "1"]
cnt("Array#dup 4") { parts.dup }
cnt("Array#join 4") { parts.join }
cnt("Integer#to_s") { 12345.to_s }
cnt("\"\#{int}\"") { "#{12345}" }
cnt("Symbol#to_s") { :posts.to_s }
cnt("Symbol#name") { :posts.name }
cnt("str.to_s") { rel.to_s }
cnt("ERB-ish << esc") { b = +""; b << ERB::Util.html_escape("title") } if defined?(ERB::Util)
cnt("String#split(\"/\")") { rel.split("/") }
cnt("String#start_with?") { rel.start_with?("app") }
cnt("String#tr") { rel.tr("/", "_") }
cnt("String#downcase same") { "abc".downcase }
cnt("String#strip same") { "abc".strip }
cnt("frozen -\"lit\"") { -"abc" }
cnt("String#* ") { "ab" * 3 }
cnt("format(\"%d\")") { format("%d", 5) }
cnt("String#% arr") { "%s-%s" % ["a", "b"] }
cnt("Array#map(&:to_s)") { [1, 2].map(&:to_s) }
cnt("Time.now") { Time.now }
cnt("Process.clock_gettime") { Process.clock_gettime(Process::CLOCK_MONOTONIC) }
