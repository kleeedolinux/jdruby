# al3: gsub/sub/=~ shapes with and without a match (objects per op)
def cnt(label, n = 2000)
  yield; yield
  a = GC.stat(:total_allocated_objects)
  n.times { yield }
  printf("%-30s %6.2f\n", label, (GC.stat(:total_allocated_objects) - a).to_f / n)
end
pat = /[^\-_.!~*'()a-zA-Z\d;:@&=+$,\[\]]/
s1 = "posts"
s2 = "a b"
s3 = "a b c"
cnt("gsub{} miss") { s1.gsub(pat) { |u| "%" } }
cnt("gsub{} 1 match") { s2.gsub(pat) { |u| "%" } }
cnt("gsub{} 2 match") { s3.gsub(pat) { |u| "%" } }
cnt("gsub(str,str) 1") { s2.gsub(" ", "+") }
cnt("gsub(re,str) 1") { s2.gsub(/ /, "+") }
cnt("sub(re,str) 1") { s2.sub(/ /, "+") }
cnt("sub(re,'\\1') 1") { s2.sub(/(a) /, '\1') }
cnt("=~ match") { s2 =~ / / }
cnt("=~ miss") { s1 =~ / / }
cnt("match? hit") { s2.match?(/ /) }
cnt("re === hit") { / / === s2 }
cnt("re === miss") { / / === s1 }
cnt("$~ after =~") { s2 =~ / /; $~ }
cnt("scan 2") { s3.scan(/\w/) }
cnt("tr") { s2.tr(" ", "+") }
cnt("split re") { s3.split(/ /) }
cnt("start_with? re") { s2.start_with?(/a/) }
