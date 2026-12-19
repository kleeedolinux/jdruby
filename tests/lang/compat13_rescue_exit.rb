# Exiting a rescue temporarily changes $!. Both non-local exits and
# exceptions must pass through the cleanup without losing their payload.
def c13_rescue_return
  raise "inner"
rescue
  [1].each { return :returned }
end

def c13_retry(log)
  attempts = 0
  begin
    attempts += 1
    log << [:begin, attempts, $!&.message]
    raise "first" if attempts == 1
  rescue
    begin
      retry
    ensure
      log << [:leaving_rescue, $!&.message]
    end
  ensure
    log << [:leaving_begin, $!&.message]
  end
end

begin
  raise "outer"
rescue
  p [c13_rescue_return, $!&.message]
  log = []
  c13_retry(log)
  p [log, $!&.message]
  val = catch(:done) do
    begin
      raise "nested"
    rescue
      throw :done, $!.message
    ensure
      p [:after_throw, $!&.message]
    end
  end
  p [val, $!&.message]
  begin
    begin
      raise "first"
    rescue
      raise "second"
    ensure
      p [:after_raise, $!&.message]
    end
  rescue => e
    p [e.message, e.cause&.message]
  end
  p $!&.message
end
p $!

# An inner ensure still sees the current exception during unwinding.
# The enclosing ensure (or caller) should see the preceding exception.
def c13_block_unwind(log, region, exit_kind)
  1.times do
    if region == :rescue
      begin
        raise "inner"
      rescue
        begin
          break :break if exit_kind == :break
          return :return if exit_kind == :return
          throw :done, :throw
        ensure
          log << [:inside, $!&.message]
        end
      ensure
        log << [:outside, $!&.message]
      end
    else
      begin
        raise "inner"
      ensure
        begin
          break :break if exit_kind == :break
          return :return if exit_kind == :return
          throw :done, :throw
        ensure
          log << [:inside, $!&.message]
        end
      end
    end
  end
end

[:rescue, :ensure].each do |region|
  [:break, :return, :throw].each do |exit_kind|
    begin
      raise "outer"
    rescue
      log = []
      result = catch(:done) do
        begin
          c13_block_unwind(log, region, exit_kind)
        ensure
          log << [:caller, $!&.message]
        end
      end
      p [region, result, log, $!&.message]
    end
  end
end
p $!
