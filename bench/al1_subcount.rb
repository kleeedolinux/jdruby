# al1: objects allocated per op of the BacktraceCleaner per-frame path
re = %r{\A(/home/u/gems|/opt/g)/(bundler/)?gems/([^/]+)-([\w.]+)/(.*)}
res = '\3 (\4) \5'
line = "/home/u/gems/gems/activesupport-8.1.4.1/lib/active_support/notifications.rb:210:in 'block in instrument'"
miss = "/app/root/app/controllers/posts_controller.rb:27:in 'create'"
root = "/app/root/"
app = /\A(?:\.\/)?(?:app|config|lib|test|\(\w+(?:-\w+)*\))/
def cnt(label)
  GC.disable
  a = GC.stat(:total_allocated_objects)
  1000.times { yield }
  b = GC.stat(:total_allocated_objects)
  GC.enable
  puts "#{label}: #{(b - a) / 1000.0}"
end
cnt("sub hit") { line.sub(re, res) }
cnt("sub miss") { miss.sub(re, res) }
cnt("delete_prefix hit") { miss.delete_prefix(root) }
cnt("delete_prefix miss") { line.delete_prefix(root) }
cnt("match? ") { app.match?(line) }
cnt("include?") { line.include?("<internal:") }
f = proc { |l| l.sub(re, res) }
cnt("proc call sub") { f.call(line) }
cnt("caller_loc 10") { n = 0; Thread.each_caller_location { |l| l.to_s; n += 1; break if n == 10 } }
def deep(n, &b) = n == 0 ? b.call : deep(n - 1, &b)
deep(20) { cnt("each_caller_location to_s 10 deep") { n = 0; Thread.each_caller_location { |l| l.to_s; n += 1; break if n == 10 } } }
