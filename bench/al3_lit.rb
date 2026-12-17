# al3: objects per op for frozen-literal shapes (ERB templates: `@output_buffer.safe_append='..'.freeze`)
def cnt(label, n = 2000)
  yield; yield
  a = GC.stat(:total_allocated_objects)
  n.times { yield }
  printf("%-28s %6.2f\n", label, (GC.stat(:total_allocated_objects) - a).to_f / n)
end
buf = +""
cnt("'lit'.freeze") { 'abc'.freeze }
cnt("\"lit\".freeze") { "abc".freeze }
cnt("-'lit'") { -'abc' }
cnt("'lit'.dup") { 'abc'.dup }
cnt("+'lit'") { +'abc' }
cnt("buf << 'lit'.freeze") { buf << '<div>'.freeze; buf.clear }
cnt("'lit'") { 'abc' }
cnt("'lit'.frozen?") { 'abc'.frozen? }
cnt("%w[a b].freeze") { %w[a b].freeze }
