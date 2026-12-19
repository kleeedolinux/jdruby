# Orderly exit runs at_exit first, then unwinds the thread's active fiber.
ready = Queue.new
worker = Thread.new do
  Fiber.new do
    Fiber.yield
  ensure
    puts "suspended"
  end.resume
  Fiber.new do
    ready << true
    sleep
  ensure
    puts "active"
  end.resume
ensure
  puts "thread"
end
ready.pop
Thread.pass until worker.stop?
at_exit { p [:at_exit, worker.alive?] }
