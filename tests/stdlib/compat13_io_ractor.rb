# A Ractor has fresh wrappers around fds 0, 1 and 2. Its threads and
# Fibers share assignments, while the main Ractor retains its streams.
Warning[:experimental] = false
require "stringio"

def stdio_signature(ids)
  [$stdin, $stdout, $stderr].map do |stream|
    [ids.include?(stream.object_id), stream.fileno, stream.sync,
     stream.autoclose?, stream.binmode?, stream.path, stream.external_encoding&.name]
  end
end

def constant_access
  yield
  :accessible
rescue Ractor::IsolationError => error
  [error.class, error.message]
end

original = [$stdin, $stdout, $stderr]
ids = original.map(&:object_id)
p [:main, stdio_signature(ids)]

begin
  $stdin = nil
  $stdout = StringIO.new
  $stderr = StringIO.new
  result = Ractor.new(ids) do |main_ids|
    local = [$stdin, $stdout, $stderr]
    seen = [stdio_signature(main_ids), $>.equal?($stdout)]
    seen << [constant_access { STDIN }, constant_access { ::STDOUT }, constant_access { STDERR }]
    seen << [constant_access { Object.const_get(:STDIN, false) },
             constant_access { Object.const_get("Object::STDOUT") },
             constant_access { Object.const_get(:STDERR) }]
    seen << [defined?(STDOUT), defined?(::STDERR), Object.const_defined?(:STDIN)]
    GC.start
    $stdin = StringIO.new("input")
    $> = StringIO.new
    $stderr = StringIO.new
    GC.start(full_mark: false)
    puts "one"
    Thread.new do
      print "two"
      Fiber.new { $stderr.write($stdin.read) }.resume
    end.join
    seen << [$stdout.string, $stderr.string, $stdout.equal?($>)]
    seen << Ractor.new(local.map(&:object_id)) { |parent_ids| stdio_signature(parent_ids) }.value
    begin
      $stdout = 42
    rescue TypeError => error
      seen << [error.class, $>.equal?($stdout)]
    end
    $stdin, $stdout, $stderr = local
    local.each(&:close)
    seen << local.map(&:closed?)
    seen
  end.value
  redirects = [$stdin.nil?, $stdout.string, $stderr.string, $>.equal?($stdout)]
ensure
  $stdin, $stdout, $stderr = original
end
p [:local, result]
p [:redirects, redirects]
p [:after, [$stdin, $stdout, $stderr] == original, original.map(&:closed?)]

# Changing stream attributes in the parent does not change the default
# wrappers later initialized by another Ractor.
$stdout.sync = true
$stdout.binmode
p [:modes, Ractor.new { [$stdout.sync, $stdout.binmode?, $stdout.autoclose?] }.value]
