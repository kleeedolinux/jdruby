# connection_pool: checkout across threads, timeout, wrap
require "connection_pool"
n = 0
pool = ConnectionPool.new(size: 2, timeout: 0.2) { n += 1; Object.new }
p 6.times.map { Thread.new { pool.with { |c| sleep 0.02; c.object_id } } }.map(&:value).uniq.size
p n
begin
  pool.with { pool.with { Thread.new { pool.with { } }.join } }
rescue ConnectionPool::TimeoutError => e
  p e.class
end
w = ConnectionPool.wrap(size: 1) { [] }
w.push(1)
p w.size, pool.available
