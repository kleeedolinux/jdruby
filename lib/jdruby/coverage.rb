# frozen_string_literal: true
# The driver instruments code compiled after setup, including suspended
# periods. The interpreter owns the counters and returns detached snapshots.
module Coverage
  @state = :idle
  LIBDIR = File.dirname(__FILE__) + "/"
  MODES = %i[lines oneshot_lines branches methods eval].freeze
  private_constant :LIBDIR, :MODES

  def self.line_stub(file)
    ObjectSpace.__coverage_line_stub(file)
  end

  def self.supported?(mode)
    raise TypeError, "wrong argument type #{mode.class} (expected Symbol)" unless mode.is_a?(Symbol)
    MODES.include?(mode)
  end

  def self.setup(modes = {})
    raise RuntimeError, "coverage measurement is already setup" unless @state == :idle
    modes = { lines: true, branches: true, methods: true } if :all.equal?(modes)
    unless (options = Hash.try_convert(modes))
      type = case modes
             when nil, true, false then modes.inspect
             else modes.class
             end
      raise TypeError, "no implicit conversion of #{type} into Hash"
    end
    lines, oneshot, branches, methods, eval_mode = MODES.map { |name| options.fetch(name, false) }
    if lines && oneshot
      raise RuntimeError, "cannot enable lines and oneshot_lines simultaneously"
    end
    line_mode = :lines if lines
    line_mode = :oneshot_lines if oneshot
    line_mode = :legacy unless line_mode || branches || methods || eval_mode
    ObjectSpace.__coverage_setup(line_mode, branches, methods, eval_mode, LIBDIR)
    @state = :suspended
    nil
  end

  def self.start(modes = {})
    setup(modes)
    resume
  end

  def self.resume
    raise RuntimeError, "coverage measurement is not set up yet" if @state == :idle
    raise RuntimeError, "coverage measurement is already running" if @state == :running
    ObjectSpace.__coverage_running = true
    @state = :running
    nil
  end

  def self.suspend
    raise RuntimeError, "coverage measurement is not running" unless @state == :running
    ObjectSpace.__coverage_running = false
    @state = :suspended
    nil
  end

  def self.state = @state
  def self.running? = @state == :running

  def self.peek_result
    raise RuntimeError, "coverage measurement is not enabled" if @state == :idle
    ObjectSpace.__coverage_result(false, false)
  end

  def self.result(**opt)
    raise RuntimeError, "coverage measurement is not enabled" if @state == :idle
    stop = opt.empty? || opt[:stop]
    clear = opt.empty? || opt[:clear]
    if stop && !clear
      warn "stop implies clear", uplevel: 1
      clear = true
    end
    result = ObjectSpace.__coverage_result(clear, stop)
    @state = :idle if stop
    result
  end
end
