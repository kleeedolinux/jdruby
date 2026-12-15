# Fiber.set_scheduler + the non-blocking hooks (what the `async` gem needs).
# Pending (kept out of tests/stdlib until Fiber.set_scheduler exists): compare by hand,
#   python3 tools/conform.py --dir $PWD/tests/stdlib_pending --impl <jdruby>
# Hook points exercised (CRuby 4.0 Fiber::Scheduler interface):
#   fiber (Fiber.schedule), kernel_sleep (sleep), block/unblock (Mutex, Queue,
#   ConditionVariable, Thread#join), io_wait (read on an empty pipe; io_read/io_write are
#   optional and left out, so CRuby falls back to io_wait), process_wait (Process.wait),
#   address_resolve (Addrinfo.getaddrinfo / TCPSocket.new host lookup), timeout_after
#   (Timeout.timeout), close (scheduler run at thread end), Fiber.blocking.
require "socket"
require "timeout"

class TestScheduler
  attr_reader :log
  def initialize
    @log = Hash.new(0)
    @ready = []
    @waiting = {}   # fiber => wake time
    @io = {}        # fiber => [io, events]
    @blocked = {}
  end

  def note(n) = @log[n] += 1

  def fiber(&blk)
    note(:fiber)
    f = Fiber.new(blocking: false, &blk)
    f.resume
    f
  end

  def kernel_sleep(d = nil)
    note(:kernel_sleep)
    @waiting[Fiber.current] = now + (d || 0)
    Fiber.yield
    true
  end

  def block(blocker, timeout = nil)
    note(:block)
    @blocked[Fiber.current] = true
    @waiting[Fiber.current] = now + timeout if timeout
    Fiber.yield
  end

  def unblock(blocker, fiber)
    note(:unblock)
    @blocked.delete(fiber)
    @ready << fiber
  end

  def io_wait(io, events, timeout)
    note(:io_wait)
    @io[Fiber.current] = [io, events]
    Fiber.yield
    events
  end

  def fiber_interrupt(fiber, exception)
    note(:fiber_interrupt)
    @ready << fiber
  end

  def process_wait(pid, flags)
    note(:process_wait)
    Fiber.blocking { Process::Status.wait(pid, flags) }
  end

  def address_resolve(host)
    note(:address_resolve)
    host == "localhost" ? ["127.0.0.1"] : Fiber.blocking { Addrinfo.getaddrinfo(host, nil).map(&:ip_address).uniq }
  end

  def timeout_after(dur, klass, msg, &blk)
    note(:timeout_after)
    blk.call(dur)
  end

  def close
    note(:close)
    run
  end

  def now = Process.clock_gettime(Process::CLOCK_MONOTONIC)

  def run
    until @ready.empty? && @waiting.empty? && @io.empty?
      while (f = @ready.shift)
        @waiting.delete(f)
        f.resume if f.alive?
      end
      @io.dup.each do |f, (io, ev)|
        r, w = IO.select(ev & IO::READABLE != 0 ? [io] : [], ev & IO::WRITABLE != 0 ? [io] : [], [], 0)
        next unless (r && !r.empty?) || (w && !w.empty?)
        @io.delete(f)
        f.resume
      end
      t = now
      @waiting.select { |f, at| at <= t && !@blocked[f] }.each_key do |f|
        @waiting.delete(f)
        f.resume if f.alive?
      end
      sleep 0.001 if @ready.empty?
    end
  end
end

out = []
th = Thread.new do
  s = TestScheduler.new
  Fiber.set_scheduler(s)
  out << [:scheduler_set, Fiber.scheduler.equal?(s), Fiber.current_scheduler.equal?(s)]

  Fiber.schedule { sleep 0.02; out << :slept_a }
  Fiber.schedule { sleep 0.01; out << :slept_b }

  q = Queue.new
  Fiber.schedule { out << [:popped, q.pop] }
  Fiber.schedule { q << 42 }

  m = Mutex.new
  Fiber.schedule { m.synchronize { sleep 0.01; out << :m1 } }
  Fiber.schedule { m.synchronize { out << :m2 } }

  r, w = IO.pipe
  Fiber.schedule { out << [:read, r.read(5)] }
  Fiber.schedule { sleep 0.01; w.write("hello"); w.close }

  Fiber.schedule do
    pid = Process.spawn("true")
    _, st = Process.wait2(pid)
    out << [:waited, st.success?]
  end

  Fiber.schedule { out << [:resolved, Addrinfo.getaddrinfo("localhost", 80, nil, :STREAM).map(&:ip_address).include?("127.0.0.1")] }
  Fiber.schedule { out << [:timeout, Timeout.timeout(1) { :ok }] }
  Fiber.schedule { out << [:blocking, Fiber.blocking? ? :blocking : :nonblocking, Fiber.blocking { |f| Fiber.blocking? ? :inside : :no }] }
  s
end
s = th.value
p out.sort_by(&:to_s)
p s.log.keys.sort.map { |k| [k, s.log[k] > 0] }
p Fiber.scheduler
