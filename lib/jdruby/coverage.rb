# frozen_string_literal: true
# Coverage on jdruby (CRuby's is ext/coverage): lines / oneshot_lines measurement.
# The loader reports every file compiled while measuring through
# ObjectSpace.__coverage_hook= + Coverage.__loaded(path, executable_lines)
# (runtime entry.rs script_loaded, lines from jdruby_lower::executable_lines);
# executed lines are counted with a :line TracePoint (events come from interpreted
# code; tracing sends promoted methods back to the interpreter).
module Coverage
  @state = :idle
  @files = {}

  LIBDIR = File.dirname(__FILE__) + "/" # :nodoc:
  private_constant :LIBDIR
  MODES = %i[lines oneshot_lines branches methods eval].freeze
  private_constant :MODES

  # CRuby coverage.rb line_stub: one entry per source line, 0 for lines that have code
  # (here: the compiler's line events, ObjectSpace.__executable_lines), nil otherwise
  def self.line_stub(file)
    lines = File.foreach(file).map { nil }
    exec = ObjectSpace.__executable_lines(file.to_s)
    raise SyntaxError, "#{file}: syntax error" if exec.nil?
    exec.each { |n| lines[n - 1] = 0 if n >= 1 && n <= lines.size }
    lines
  end

  def self.supported?(mode)
    raise TypeError, "wrong argument type #{mode.class} (expected Symbol)" unless mode.is_a?(Symbol)
    %i[lines oneshot_lines eval].include?(mode)
  end

  def self.__modes(modes)
    case modes
    when :all then { lines: true, branches: true, methods: true }
    when nil then { legacy: true }
    when Hash
      m = {}
      modes.each { |k, v| m[k] = true if v }
      raise RuntimeError, "cannot enable lines and oneshot_lines simultaneously" if m[:lines] && m[:oneshot_lines]
      m
    else
      raise TypeError, "no implicit conversion of #{modes.class} into Hash"
    end
  end

  def self.setup(modes = nil, **kw)
    modes = kw unless kw.empty?
    raise RuntimeError, "coverage measurement is already setup" unless @state == :idle
    @modes = __modes(modes)
    @files = {}
    @state = :suspended
    ObjectSpace.__coverage_hook = true
    @tp ||= TracePoint.new(:line) do |tp|
      f = Coverage.__file(tp.path)
      if f
        i = tp.lineno - 1
        if f[:oneshot]
          f[:oneshot] << tp.lineno unless f[:oneshot_seen][tp.lineno]
          f[:oneshot_seen][tp.lineno] = true
        elsif f[:lines] && i >= 0 && f[:lines][i]
          f[:lines][i] += 1
        end
      end
    end
    nil
  end

  def self.__file(path) = @files[path]

  def self.__loaded(path, lines)
    return if @state == :idle
    return if path.start_with?(LIBDIR) # compat11: jdruby's own Ruby-level core (tracepoint.rb ...)
    n = lines.max || 0
    # CRuby: one entry per source line (trailing lines without code are nil too)
    begin
      n = [n, File.foreach(path).count].max
    rescue SystemCallError, IOError
    end
    arr = Array.new(n)
    lines.each { |l| arr[l - 1] = 0 if l > 0 }
    if @modes[:oneshot_lines]
      @files[path] = { oneshot: [], oneshot_seen: {}, exec: lines }
    else
      @files[path] = { lines: arr }
    end
    nil
  end

  # :nodoc: Kernel#eval with a file name while measuring (jdruby-core kernel.rs k_eval)
  def self.__eval_loaded(path, lines)
    return if @state == :idle || !@modes[:eval] || @files.key?(path)
    n = lines.max || 0
    arr = Array.new(n)
    lines.each { |l| arr[l - 1] = 0 if l > 0 }
    @files[path] = @modes[:oneshot_lines] ? { oneshot: [], oneshot_seen: {}, exec: lines } : { lines: arr }
    nil
  end

  def self.start(modes = nil, **kw)
    modes = kw unless kw.empty?
    setup(modes)
    resume
  end

  def self.resume
    raise RuntimeError, "coverage measurement is not set up yet" if @state == :idle
    raise RuntimeError, "coverage measurement is already running" if @state == :running
    @state = :running
    @tp.enable
    nil
  end

  def self.suspend
    raise RuntimeError, "coverage measurement is not running" unless @state == :running
    @tp.disable
    @state = :suspended
    nil
  end

  def self.state = @state
  def self.running? = @state == :running

  def self.peek_result
    raise RuntimeError, "coverage measurement is not enabled" if @state == :idle
    out = {}
    @files.each do |path, f|
      out[path] =
        if @modes[:legacy]
          f[:lines].dup
        elsif f[:oneshot]
          { oneshot_lines: f[:oneshot].dup }
        else
          r = {}
          r[:lines] = f[:lines].dup if @modes[:lines]
          r[:branches] = {} if @modes[:branches]
          r[:methods] = {} if @modes[:methods]
          r
        end
    end
    out
  end

  # compat11: CRuby rb_coverage_result: without options stop and clear; with options each
  # is what was given (missing = false); stop without clear warns and clears
  def self.result(**opt)
    stop, clear = opt.empty? ? [true, true] : [opt[:stop] ? true : false, opt[:clear] ? true : false]
    if stop && !clear
      warn "stop implies clear", uplevel: 1
      clear = true
    end
    r = peek_result
    if stop
      @tp.disable if @state == :running
      @state = :idle
      ObjectSpace.__coverage_hook = false
      @files = {}
    elsif clear
      @files.each_value do |f|
        f[:lines]&.map! { |c| c && 0 }
        f[:oneshot]&.clear
      end
    end
    r
  end
end
