# Real process clocks, waits and environment overrides.
require "tmpdir"
p `echo "testing\xC2 a non UTF-8 string"`.bytes
p IO.popen({"JDRUBY_RAW" => "value\xC2".b}, ["sh", "-c", 'printf %s "$JDRUBY_RAW"'], &:read).bytes

def outcome
  yield
rescue StandardError => error
  error.class
end

["", " \t ", " \n "].each do |command|
  p [outcome { system(command) }, $?.exitstatus, outcome { system(command, exception: true) }]
end

[:GETTIMEOFDAY_BASED_CLOCK_REALTIME, :TIME_BASED_CLOCK_REALTIME,
 :GETRUSAGE_BASED_CLOCK_PROCESS_CPUTIME_ID, :TIMES_BASED_CLOCK_MONOTONIC,
 :TIMES_BASED_CLOCK_PROCESS_CPUTIME_ID].each do |clock|
  p [clock, Process.clock_getres(clock, :nanosecond), Process.clock_getres(clock, :hertz),
     Process.clock_gettime(clock, :microsecond).is_a?(Integer)]
end
p [Process.clock_getres(Process::CLOCK_MONOTONIC).class,
   outcome { Process.clock_getres(Process::CLOCK_REALTIME, :bogus) }]
p [Process.getpriority(Process::PRIO_PROCESS, 0).class, Process.groups.all? { |g| g.is_a?(Integer) }]

# Integer conversion must fail before the kernel sees a wrapped pid or fd.
# Signal zero only checks whether the process exists.
overflow = (1 << 32) + Process.pid
p [outcome { Process.kill(0, overflow) }, outcome { Process.getpgid(overflow) },
   outcome { Process.getsid(overflow) }, outcome { Process.waitpid(overflow, Process::WNOHANG) },
   outcome { Process.getpriority(Process::PRIO_PROCESS, overflow) }]
File.open(File::NULL) do |fd|
  p [outcome { IO.new((1 << 32) + fd.fileno, autoclose: false).class },
     outcome { IO.new(-(1 << 32) + fd.fileno, autoclose: false).class }]
end

n = Process.maxgroups
begin
  Process.maxgroups = n - 1
  p [Process.maxgroups == n - 1, outcome { Process.maxgroups = 0 }]
ensure
  Process.maxgroups = n
end

pid = Process.spawn("sh", "-c", "exit 7")
Process.wait(pid)
last = $?
p [last.exitstatus, Process.last_status.equal?(last)]
p [last.frozen?, last.respond_to?(:&), last.respond_to?(:>>), last == last.to_i.to_f,
   last == 1 << 150, last.to_s.encoding, last.inspect.encoding]
p [Process::Status.allocate.inspect, Process::Status.allocate.to_s]
empty = Process::Status.wait(-1, Process::WNOHANG)
p [empty.pid, empty.to_i, empty.exitstatus, empty.success?, empty.frozen?]
copy, link = Marshal.load(Marshal.dump([last, last]))
p [copy.pid == last.pid, copy.to_i, copy == last, copy.equal?(link), copy.frozen?]
p Marshal.dump(Process::Status.allocate).bytes
child = Thread.new { [$?, Process.last_status] }
p [child.value, $?.equal?(last)]
pid = Process.spawn("sh", "-c", "exit 13")
waiter = Process.detach(pid)
p [waiter.class, waiter.is_a?(Thread), waiter.pid == pid, waiter[:pid] == pid,
   waiter.join.equal?(waiter), waiter.value.exitstatus, $?.equal?(last)]
p outcome { Process.wait(pid) }

class WaitScheduler
  attr_reader :calls
  def initialize = @calls = []
  def block(*) = nil
  def unblock(*) = nil
  def kernel_sleep(*) = nil
  def io_wait(*) = nil
  def process_wait(pid, flags)
    @calls << [pid, flags]
    Fiber.blocking { Process::Status.wait(pid, flags) }
  end
end
probe = WaitScheduler.new
Fiber.set_scheduler(probe)
begin
  pid = Process.spawn("sh", "-c", "exit 5")
  pairs = Fiber.new(blocking: false) { Process.waitall }.resume
  p [probe.calls, pairs.length, pairs.first.first == pid, pairs.first.last.exitstatus]
ensure
  Fiber.set_scheduler(nil)
end

Dir.mktmpdir do |name|
  File.symlink("/bin/sh", File.join(name, "cmd"))
  pid = Process.spawn({"PATH" => name}, "cmd", "-c", "exit 3")
  p Process.wait2(pid).last.exitstatus
  script = File.join(name, "plain")
  File.write(script, "#!/bin/sh\n")
  File.chmod(0o600, script)
  p [outcome { Process.spawn({"PATH" => name}, "plain") }, $?.exitstatus,
     outcome { Process.spawn(script) }, $?.exitstatus]
  missing = File.join(name, "missing")
  begin
    Process.spawn("true", chdir: missing)
  rescue Errno::ENOENT => error
    p error.message.end_with?(missing)
  end

  combined = File.join(name, "combined")
  # Aliases use the child's redirected descriptor even if they appear earlier.
  pid = Process.spawn("sh", "-c", "printf one; printf two >&2",
                      err: [:child, 9], 9 => [:child, :out], out: combined)
  p [Process.wait2(pid).last.success?, File.read(combined)]
  pid = Process.spawn("sh", "-c", "printf a; printf b >&2",
                      [:out, :err] => [combined, "ab"])
  p [Process.wait2(pid).last.success?, File.read(combined)]
  p IO.popen(["sh", "-c", "printf stdout; printf stderr >&2"], File::RDONLY,
             err: [:child, :out], &:read)
  p IO.popen(["sh", "-c", "printf bytes"], binmode: true) { |io| [io.binmode?, io.read.encoding.name] }
  raw = File.join(name.b, "out-\xff".b)
  pid = Process.spawn("sh", "-c", "echo data", out: raw)
  p [Process.wait2(pid).last.success?, File.binread(raw)]
  File.unlink(raw)
  p outcome { Process.spawn("true", in: missing) }
  p outcome { IO.popen({}) }
  p outcome { IO.popen(["true"], "bogus") }
  p outcome { Process.spawn("true", out: []) }
  p outcome { Process.spawn("true", out: [:child]) }
  p outcome { Process.spawn("true", out: :invalid) }
  p outcome { Process.spawn("true", err: [:child, :out]) }
  p outcome { Process.spawn("true", err: [:child, :out], out: [:child, :err]) }
  p outcome { Process.spawn("true", out: :close, 1 => :close) }
  p outcome { Process.spawn("true", -1 => :close) }
  p outcome { Process.spawn("true", out: File.open(combined).tap(&:close)) }
  p outcome { Process.spawn("true", rlimit_nofile: []) }
  soft, hard = Process.getrlimit(:NOFILE)
  small = [128, soft].min
  p IO.popen(["sh", "-c", "ulimit -n"], rlimit_nofile: [small, hard], &:read).to_i == small
  p Process.getrlimit(:NOFILE) == [soft, hard]
end
p outcome { Process.spawn("true", umask: Float::NAN) }
p outcome { Process.spawn("true", umask: 2**32) }

# Ruby copies the script name before any process-title updates. Check
# /proc in the child so the parent's arguments and title remain untouched.
require "rbconfig"
code = <<~'RUBY'
  # A self-mapping clears CLOEXEC even if exec fails. The descriptor and
  # the stream itself must remain usable.
  File.open(File::NULL, "w") do |f|
    initial = f.close_on_exec?
    begin
      Process.exec("/", f.fileno => f.fileno)
    rescue Errno::EACCES
      p [:self_mapping, initial, f.close_on_exec?, f.syswrite("x")]
    end
  end
  def cmdline = File.binread("/proc/self/cmdline")
  def checked
    yield
  rescue StandardError => error
    error.class
  end
  initial = Process.argv0
  argv = ARGV.map(&:dup)
  name = +"custom-$0"
  p [initial == $0, initial.frozen?, Process.argv0.equal?(initial)]
  $0 = name
  name.clear
  p [$0, $0.frozen?, $PROGRAM_NAME.equal?($0), cmdline.start_with?($0)]
  obj = Object.new
  def obj.to_str = "program-alias"
  $PROGRAM_NAME = obj
  p [$0, cmdline.start_with?($0), Process.argv0.equal?(initial)]
  p [checked { $0 = "x\0y" }, checked { Process.setproctitle("x\0y") }, $0, cmdline.start_with?($0)]
  long = "title" * 5000
  p [Process.setproctitle(long).equal?(long), cmdline.start_with?("titletitle"), $0]
  Process.setproctitle("tiny")
  p [cmdline.start_with?("tiny"), cmdline.include?("arg-end"), cmdline.include?("title"),
     ENV["JD_TITLE_CHECK"], ARGV == argv, Process.argv0 == initial]
RUBY
puts IO.popen({"JD_TITLE_CHECK" => "unchanged"}, [RbConfig.ruby, "-e", code, "arg-end"], &:read)
