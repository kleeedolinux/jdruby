# TracePoint on top of the runtime trace hooks (crates/jdruby-runtime
# src/entry.rs "trace hooks"): the runtime calls one dispatcher proc per
# event; this file keeps the enabled TracePoints (most recently enabled
# first) and the event mask the runtime tests.
class TracePoint
  EVENT_BITS = {
    line: 1, class: 2, end: 4, call: 8, return: 16, c_call: 32, c_return: 64, raise: 128,
    b_call: 256, b_return: 512, thread_begin: 1024, thread_end: 2048, rescue: 4096,
    script_compiled: 8192, fiber_switch: 16384,
  }.freeze
  ALIAS_BITS = { a_call: 8 | 32 | 256, a_return: 16 | 64 | 512 }.freeze
  PROC_EVENTS = 1 | 128 | 256 | 512 | 4096 | 32 | 64
  @active = []

  FILE = __FILE__
  # captured once: user code may stub or remove Thread.current while a TracePoint is on
  # (rspec-support's specs do; CRuby's TracePoint is C and never calls Ruby methods)
  THREAD_CURRENT = Thread.method(:current)
  DISPATCH = proc do |ev, path, line, mid, klass, slf, val, code_line|
    # events of this implementation file are not user events (CRuby's are C)
    next if path == FILE
    th = THREAD_CURRENT.call
    # untargeted hooks first, each group most recently enabled first
    act = TracePoint.__active
    (act.reject(&:__targeted?) + act.select(&:__targeted?)).each do |tp|
      tp.__fire(ev, path, line, mid, klass, slf, val, code_line, th)
    end
  end

  class << self
    def __active = @active

    def __sync
      mask = 0
      @active.each { |tp| mask |= tp.__mask }
      __jd_trace_set(mask, DISPATCH)
    end

    def trace(*events, &blk)
      tp = new(*events, &blk)
      tp.enable
      tp
    end

    def stat = {}

    def allow_reentry
      raise RuntimeError, "No need to allow reentrance." unless @active.any?(&:__inside?)
      old = __jd_trace_in(false)
      begin
        yield
      ensure
        __jd_trace_in(old)
      end
    end

    def __set_trace_func(pr, thread)
      key = thread || :global
      @trace_funcs ||= {}
      if (old = @trace_funcs.delete(key))
        old.disable
      end
      return nil if pr.nil?
      raise TypeError, "trace_func needs to be Proc" unless pr.is_a?(Proc)
      names = { c_call: "c-call", c_return: "c-return" }
      tp = new(:line, :class, :end, :call, :return, :c_call, :c_return, :raise) do |t|
        ev = t.event
        pr.call(names[ev] || ev.to_s, t.path, t.lineno, t.method_id, t.binding, t.defined_class)
      end
      tp.instance_variable_set(:@thread, thread)
      tp.enable
      tp.instance_variable_set(:@thread, thread)
      @trace_funcs[key] = tp
      pr
    end
  end

  def initialize(*events, &blk)
    mask = 0
    events.each do |e|
      unless e.is_a?(Symbol)
        s = e.respond_to?(:to_sym) ? e.to_sym : nil
        raise TypeError, "wrong argument type #{e.class} (expected Symbol)" unless s.is_a?(Symbol)
        e = s
      end
      bit = EVENT_BITS[e] || ALIAS_BITS[e]
      raise ArgumentError, "unknown event: #{e}" unless bit
      mask |= bit
    end
    raise ArgumentError, "must be called with a block" unless blk
    mask = 0xffff if events.empty?
    @mask = mask
    @blk = blk
    @enabled = false
    @inside = false
    @target = nil
    @target_line = nil
    @thread = nil
  end

  def __mask = @mask
  def __inside? = @inside

  def enable(target: nil, target_line: nil, target_thread: :default)
    if target || target_line
      raise ArgumentError, "can't nest-enable a targeting TracePoint" if @enabled
    elsif @target && @enabled
      raise ArgumentError, "can't nest-enable a targeting TracePoint"
    end
    if target
      unless target.is_a?(Method) || target.is_a?(UnboundMethod) || target.is_a?(Proc)
        raise ArgumentError, "specified target is not supported"
      end
      if target_line && @mask & 1 == 0
        raise ArgumentError, "target_line is specified, but line event is not specified"
      end
      if target.is_a?(Proc) && @mask & PROC_EVENTS == 0
        raise ArgumentError, "can not enable any hooks"
      end
      loc = target.source_location
      raise ArgumentError, "specified target is not supported" unless loc
      name = target.is_a?(Proc) ? nil : target.name
      if target_line
        target_line = Integer === target_line ? target_line : __int(target_line)
        raise ArgumentError, "target_line is specified, but line event is not specified" if @mask & 1 == 0
        raise ArgumentError, "can not enable any hooks" if target_line < loc[1]
      end
      @target = [loc[0], loc[1], name]
    elsif target_line
      raise ArgumentError, "only target_line is specified"
    end
    @target_line = target_line if target_line
    if target_thread == :default
      target_thread = (block_given? && target.nil? && target_line.nil?) ? Thread.current : nil
    end
    was = @enabled
    @thread = target_thread if target_thread || !was
    unless was
      @enabled = true
      TracePoint.__active.unshift(self)
      TracePoint.__sync
    end
    return was unless block_given?
    begin
      yield
    ensure
      __off unless was
    end
  end

  def disable
    was = @enabled
    if block_given?
      raise ArgumentError, "can't disable a targeting TracePoint in a block" if @target
      __off
      begin
        return yield
      ensure
        if was
          @enabled = true
          TracePoint.__active.unshift(self)
          TracePoint.__sync
        end
      end
    end
    __off
    was
  end

  def __off
    return unless @enabled
    @enabled = false
    TracePoint.__active.delete(self)
    TracePoint.__sync
    @target = nil
    @target_line = nil
    @thread = nil
  end

  def enabled? = @enabled
  def __targeted? = !@target.nil?

  def __int(x)
    raise TypeError, "no implicit conversion of #{x.class} into Integer" unless x.respond_to?(:to_int)
    x.to_int
  end

  def __fire(ev, path, line, mid, klass, slf, val, code_line, th)
    return if @mask & EVENT_BITS[ev] == 0
    return if @thread && @thread != th
    if @target
      return unless path == @target[0]
      # the target's own code, or blocks inside the target method
      return unless code_line == @target[1] || (@target[2] && mid == @target[2] && code_line && code_line > @target[1] && ev != :call && ev != :return)
    end
    return if @target_line && (ev != :line || line != @target_line)
    saved = [@event, @path, @lineno, @method_id, @defined_class, @self, @value, @inside]
    @event, @path, @lineno, @method_id, @defined_class, @self, @value = ev, path, line, mid, klass, slf, val
    @inside = true
    begin
      @blk.call(self)
    ensure
      @event, @path, @lineno, @method_id, @defined_class, @self, @value, @inside = saved
    end
  end

  def __check
    raise RuntimeError, "access from outside" unless @inside
  end

  def event = (__check; @event)
  def path = (__check; @path)
  def lineno = (__check; @lineno)
  def method_id = (__check; @method_id)
  def callee_id = (__check; @method_id)
  def defined_class = (__check; @defined_class)
  define_method(:self) { __check; @self }

  def binding
    __check
    return nil if @event == :c_call || @event == :c_return
    __jd_trace_binding
  end

  def return_value
    __check
    raise RuntimeError, "not supported by this event" unless %i[return c_return b_return].include?(@event)
    @value
  end

  def raised_exception
    __check
    raise RuntimeError, "not supported by this event" unless @event == :raise || @event == :rescue
    @value
  end

  def parameters
    __check
    case @event
    when :call, :return, :c_call, :c_return
      return [] unless @method_id && @defined_class
      @defined_class.instance_method(@method_id).parameters
    when :b_call, :b_return
      pr = __jd_trace_proc
      pr ? pr.parameters : []
    else
      raise RuntimeError, "not supported by this event"
    end
  end

  def eval_script
    __check
    raise RuntimeError, "not supported by this event" unless @event == :script_compiled
    @value
  end

  def instruction_sequence
    __check
    raise RuntimeError, "not supported by this event" unless @event == :script_compiled
    nil
  end

  def inspect
    return(@enabled ? "#<TracePoint:enabled>" : "#<TracePoint:disabled>") unless @inside
    case @event
    when :call, :c_call, :return, :c_return
      "#<TracePoint:#{@event} '#{@method_id}' #{@path}:#{@lineno}>"
    when :thread_begin, :thread_end
      "#<TracePoint:#{@event} #{Thread.current.inspect}>"
    else
      "#<TracePoint:#{@event} #{@path}:#{@lineno}>"
    end
  end
  alias to_s inspect
end
