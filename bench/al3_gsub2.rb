# al3: journey router/utils.rb escape shape (objects per call)
module U
  US_ASCII = Encoding::US_ASCII
  ESCAPED = /[^\-._~!$&'()*+,;=:@\/a-zA-Z0-9]/
  SEG = /[^\-._~!$&'()*+,;=:@a-zA-Z0-9]/
  def self.percent_encode(u) = "%" + u.unpack1("H2").upcase
  def self.escape(component, pattern) = component.gsub(pattern) { |unsafe| percent_encode(unsafe) }.force_encoding(US_ASCII)
  def self.escape_path(p) = escape(p, ESCAPED)
  def self.escape_segment(s) = escape(s, SEG)
end
def cnt(label, n = 2000)
  yield; yield
  a = GC.stat(:total_allocated_objects)
  n.times { yield }
  printf("%-30s %6.2f\n", label, (GC.stat(:total_allocated_objects) - a).to_f / n)
end
f = "posts".freeze
d = +"posts"
i = "12"
cnt("escape_path frozen") { U.escape_path(f) }
cnt("escape_path unfrozen") { U.escape_path(d) }
cnt("escape_segment 12") { U.escape_segment(i) }
cnt("escape_segment 1.to_s") { U.escape_segment(1.to_s) }
cnt("gsub miss frozen") { f.gsub(U::SEG) { |x| x } }
cnt("force_encoding") { f.dup.force_encoding(U::US_ASCII) }
