# frozen_string_literal: true
# Ractor for jdruby (autoloaded from misc.rs), compat7 (main's decision 25822): GREEN Ractors.
# Ractor.new runs its block in a green Thread, with the Ruby 4.0 API on top (ractor.rb of
# CRuby 4.0): Ractor::Port (send/<</receive/close), Ractor#send/<<, Ractor.receive,
# #join/#value, #monitor/#unmonitor, Ractor.select, ractor-local storage, make_shareable /
# shareable?. Messages and arguments are deep-copied unless shareable (move: true copies and
# turns the sender's object into a Ractor::MovedObject, compat8). Ractors are CONCURRENT, NOT
# PARALLEL. A block using outer locals raises CRuby's "can not isolate a Proc" ArgumentError
# (compat9: names recorded by lowering, Proc#__jd_outer_vars).
class Ractor
  class Error < RuntimeError; end
  class RemoteError < Error
    attr_reader :ractor
  end
  class ClosedError < StopIteration; end
  class IsolationError < Error; end
  class MovedError < Error; end
  class UnsafeError < Error; end
  # what the sender's object becomes after send(obj, move: true) (CRuby ractor.c)
  class MovedObject < BasicObject
    def method_missing(*) = ::Kernel.raise(::Ractor::MovedError, "can not send any methods to a moved object")
    %i[__send__ ! == != __id__ equal? instance_eval instance_exec].each do |m|
      define_method(m) { |*| ::Kernel.raise(::Ractor::MovedError, "can not send any methods to a moved object") }
    end
  end

  @next_id = 1
  @mutex = Thread::Mutex.new
  @warned = false
  @live = 0
  class << self
    # compat11: Ractor.allocate / #dup / #clone raise as CRuby (rb_undef_alloc_func)
    alias __jd_alloc allocate # :nodoc:
    def allocate = raise(TypeError, "allocator undefined for Ractor")
    attr_reader :mutex # :nodoc:
    def __next_id # :nodoc:
      @mutex.synchronize { @next_id += 1 }
    end
    def __live(d) # :nodoc:
      @mutex.synchronize { @live += d }
    end
  end

  # :nodoc: the per-Ractor state (Ractor objects themselves stay plain)
  def __init(id, name, loc)
    @__id = id
    @__name = name
    @__loc = loc
    @__status = "running"
    @__locals = {}
    @__monitors = []
    @__default_port = nil
    @__value = nil
    @__exc = nil
    @__thread = nil
    self
  end
  private :__init

  def self.new(*args, name: nil, &block)
    raise ArgumentError, "must be called with a block" unless block
    raise TypeError, "no implicit conversion of #{name.class} into String" unless name.nil? || name.is_a?(String)
    # CRuby rb_proc_isolate: the block must not use outer locals (lowering records them)
    outer = block.__jd_outer_vars
    raise ArgumentError, "can not isolate a Proc because it accesses outer variables (#{outer.join(", ")})." unless outer.empty?
    __jd_ractor_seen
    unless @warned
      @warned = true
      Kernel.warn("Ractor API is experimental and may change in future versions of Ruby.", uplevel: 1, category: :experimental)
    end
    loc = caller_locations(1, 1).first
    r = __jd_alloc.__send__(:__init, __next_id, name, loc && "#{loc.path}:#{loc.lineno}")
    args = args.map { |a| Ractor.__copy(a) }
    __live(1)
    r.instance_variable_set(:@__thread, Thread.new do
      Thread.current.thread_variable_set(:__jd_ractor, r)
      Fiber[:__jd_ractor] = r
      begin
        # (compat11: the value is moved to the successor, not copied: same object)
        r.instance_variable_set(:@__value, r.instance_exec(*args, &block))
        r.__send__(:__finish, :exited)
      rescue Exception => e # rubocop:disable Lint/RescueException
        r.instance_variable_set(:@__exc, e)
        r.__send__(:__finish, :aborted)
        # CRuby: the Ractor's thread reports on the Ractor's own STDERR (not the caller's
        # $stderr), as a Thread with report_on_exception would
        begin
          STDERR.write("#<Thread:0x#{format("%016x", Thread.current.object_id)} run> terminated with exception (report_on_exception is true):\n#{e.full_message(highlight: false)}")
        rescue StandardError
          nil
        end
      end
    end)
    r
  end

  def __finish(how) # :nodoc:
    @__status = "terminated"
    Ractor.__live(-1)
    @__default_port&.close
    ms = Ractor.mutex.synchronize { @__monitors.dup }
    ms.each { |p| p.send(how) rescue nil }
  end
  private :__finish

  MAIN = __jd_alloc.__send__(:__init, 1, nil, nil)
  def dup = raise(TypeError, "allocator undefined for Ractor")
  def clone(freeze: nil) = raise(TypeError, "allocator undefined for Ractor")
  def self.current
    t = Thread.current
    t.thread_variable_get(:__jd_ractor) || Fiber[:__jd_ractor] || MAIN
  end
  # :nodoc: runtime vm.rs, plain global read/written once a Ractor exists (CRuby rb_gvar_get)
  def self.__jd_gv_check(name)
    return if (Thread.current.thread_variable_get(:__jd_ractor) || Fiber[:__jd_ractor]).nil?
    bt = caller(1).reject { |l| l.start_with?(__FILE__) }
    raise Ractor::IsolationError, "can not access global variable #{name} from non-main Ractor", bt
  end
  # :nodoc: compat11, runtime vm.rs ractor_iso_check: kind 0 class variable read, 1 constant
  # read, 2 constant write from a non-main Ractor with an unshareable value
  def self.__jd_iso_check(kind, base, name, val)
    return if (Thread.current.thread_variable_get(:__jd_ractor) || Fiber[:__jd_ractor]).nil?
    # compat12: kind 4 = instance_variable_get/set on a shareable unfrozen object (val = it)
    if kind == 4
      return unless shareable?(val)
      # this file's own bookkeeping on Ractor objects is not user access
      loc = caller_locations(1, 3).reject { |l| l.label.to_s.include?("instance_variable_") }.first
      return if loc.nil? || loc.path == __FILE__
      raise Ractor::IsolationError, "can not access instance variables of shareable objects from non-main Ractors", caller(1).reject { |l| l.start_with?(__FILE__) }
    end
    return if shareable?(val)
    if kind == 3 || kind == 1
      # JDRuby's own library code (this file, Monitor, socket_so.rb ...) keeps state in
      # class ivars and constants that CRuby keeps in C
      loc = caller_locations(1, 3).reject { |l| l.label.to_s.include?("instance_variable_") }.first
      return if loc.nil? || loc.path.start_with?(__dir__)
    end
    # the standard IOs (and ENV) are per-Ractor / special in CRuby
    return if kind == 1 && %i[STDIN STDOUT STDERR ENV ARGF].include?(name)
    # require/load from a Ractor runs as on the main Ractor in CRuby 4.0
    return if caller_locations.any? { |l| (lb = l.label.to_s).include?("<top (required)>") || lb.end_with?("#require", "#require_relative", "#load") }
    bt = caller(1).reject { |l| l.start_with?(__FILE__) }
    case kind
    when 0
      raise Ractor::IsolationError, "can not access class variables from non-main Ractors (#{name} from #{base})", bt
    when 1
      owner = ([base] + base.ancestors + [Object]).find { |m| m.const_defined?(name, false) } || base
      raise Ractor::IsolationError, "can not access non-shareable objects in constant #{owner}::#{name} by non-main Ractor.", bt
    when 3
      raise Ractor::IsolationError, "can not get unshareable values from instance variables of classes/modules from non-main Ractors (#{name} from #{base})", bt
    else
      raise Ractor::IsolationError, "can not set constants with non-shareable objects by non-main Ractors", bt
    end
  end
  def self.main = MAIN
  def self.main? = current.equal?(MAIN)
  def self.count = 1 + @live

  def name = @__name
  def inspect
    "#<Ractor:##{@__id}#{@__name ? " #{@__name}" : ""}#{@__loc ? " #{@__loc}" : ""} #{@__status}>"
  end
  alias to_s inspect

  # Deep copy of an unshareable object for another Ractor (CRuby ractor_copy).
  def self.__copy(obj) # :nodoc:
    return obj if shareable?(obj)
    seen = {}.compare_by_identity
    cp = lambda do |o|
      next o if shareable?(o)
      next seen[o] if seen.key?(o)
      if o.is_a?(Proc) || o.is_a?(Method) || o.is_a?(Thread) || o.is_a?(Binding)
        raise TypeError, "allocator undefined for #{o.class}"
      end
      n = o.dup
      seen[o] = n
      case o
      when Array then n.map! { |x| cp.(x) }
      when Hash
        n.clear
        o.each_pair { |k, v| n[cp.(k)] = cp.(v) }
      when Struct then o.each_pair { |k, v| n[k] = cp.(v) }
      end
      o.instance_variables.each { |iv| n.instance_variable_set(iv, cp.(o.instance_variable_get(iv))) }
      n.freeze if o.frozen? # compat11: the copy of a frozen object is frozen (elements as they are)
      n
    end
    cp.(obj)
  end

  # Ractor::Port: a queue owned by the Ractor that created it (only it receives).
  class Port
    @ids = 0
    class << self
      def __id = (@ids += 1) # :nodoc:
    end
    def initialize
      @owner = Ractor.current
      @id = Port.__id
      @q = Thread::Queue.new
      @closed = false
    end
    def receive
      unless Ractor.current.equal?(@owner)
        raise Ractor::Error, "only allowed from the creator Ractor of this port"
      end
      raise Ractor::ClosedError, "The port was already closed" if @closed && @q.empty?
      v = @q.pop
      raise Ractor::ClosedError, "The port was already closed" if v.equal?(CLOSED)
      v
    end
    CLOSED = Object.new.freeze # :nodoc:
    def send(obj, move: false)
      raise Ractor::ClosedError, "The port was already closed" if @closed
      c = Ractor.__copy(obj)
      c.freeze if move && obj.frozen? # compat11: a moved object keeps its frozen state
      # move: the receiver gets the object, the sender's reference becomes a MovedObject
      ObjectSpace.__jd_move(obj, Ractor::MovedObject) if move && !c.equal?(obj)
      @q << c
      self
    end
    alias << send
    def close
      return nil if @closed
      @closed = true
      @q << CLOSED
      nil
    end
    def closed? = @closed
    def __ready? = !@q.empty? # :nodoc:
    def inspect = "#<Ractor::Port to:##{@owner.instance_variable_get(:@__id)} id:#{@id}>"
    alias to_s inspect
  end

  def default_port
    # compat11: the port of a terminated Ractor is closed (send raises Ractor::ClosedError)
    Ractor.mutex.synchronize { @__default_port ||= Port.allocate.tap { |p| p.__send__(:__own, self); p.close if @__status == "terminated" } }
  end
  class Port
    def __own(r) # :nodoc:
      @owner = r
      @id = Port.__id
      @q = Thread::Queue.new
      @closed = false
      self
    end
    private :__own
  end

  def send(obj, move: false)
    default_port.send(obj, move: move)
    self
  end
  alias << send
  def self.receive = current.default_port.receive
  class << self
    alias recv receive
  end
  private def receive = default_port.receive
  alias recv receive
  def close = default_port.close

  def join
    begin
      @__thread&.join
    rescue Exception # rubocop:disable Lint/RescueException
      raise unless @__exc
    end
    # CRuby 4.0 ractor.rb: join is `value; self` (an aborted Ractor raises RemoteError)
    __raise_remote
    self
  end
  def value
    raise Ractor::Error, "Ractor#value cannot be called on the main Ractor" if equal?(MAIN)
    # compat11: the first Ractor taking the value is its only successor
    me = Ractor.current
    ok = Ractor.mutex.synchronize { (@__taker ||= me).equal?(me) }
    raise Ractor::Error, "Only the successor ractor can take a value" unless ok
    join
    @__value
  end
  def __raise_remote # :nodoc:
    if (e = @__exc)
      err = RemoteError.new("thrown by remote Ractor.")
      err.instance_variable_set(:@ractor, self)
      raise err, cause: e
    end
  end
  private :__raise_remote
  def monitor(port)
    done = Ractor.mutex.synchronize do
      @__monitors << port
      @__status == "terminated"
    end
    port.send(@__exc ? :aborted : :exited) if done
    !done # compat11: false for an already terminated Ractor (CRuby)
  end
  def unmonitor(port)
    Ractor.mutex.synchronize { @__monitors.delete(port) }
    self
  end
  def alive? = @__status != "terminated" # :nodoc:

  # Ractor.select(*ports_or_ractors): the first ready one, [port, obj] or [ractor, value]
  def self.select(*ports)
    raise ArgumentError, "specify at least one Ractor::Port or Ractor" if ports.empty?
    ports.each { |a| raise ArgumentError, "should be Ractor::Port or Ractor" unless a.is_a?(Ractor) || a.is_a?(Port) }
    loop do
      ports.each do |a|
        if a.is_a?(Ractor)
          return [a, a.value] unless a.alive?
        elsif a.__ready?
          return [a, a.receive]
        end
      end
      sleep 0.001
    end
  end

  def self.shareable_proc(self: nil, &b)
    raise ArgumentError, "tried to create Proc object without a block" unless b
    # compat12: a copy whose self is the self: argument (the original keeps its self)
    s = binding.local_variable_get(:self)
    raise Ractor::IsolationError, "self should be shareable: #{s.inspect}" unless shareable?(s)
    make_shareable(b.__send__(:__jd_with_self, s), __jd_self: false)
  end
  def self.shareable_lambda(self: nil, &b)
    raise ArgumentError, "tried to create Proc object without a block" unless b
    s = binding.local_variable_get(:self)
    raise Ractor::IsolationError, "self should be shareable: #{s.inspect}" unless shareable?(s)
    make_shareable(lambda(&b).__send__(:__jd_with_self, s), __jd_self: false)
  end

  def self.[](k) = current.__send__(:__locals)[k.to_sym]
  def self.[]=(k, v)
    current.__send__(:__locals)[k.to_sym] = v
  end
  def [](k)
    raise Ractor::Error, "Cannot get ractor local storage for non-current ractor" unless equal?(Ractor.current)
    __locals[k.to_sym]
  end
  def []=(k, v)
    raise Ractor::Error, "Cannot set ractor local storage for non-current ractor" unless equal?(Ractor.current)
    __locals[k.to_sym] = v
  end
  def __locals = (@__locals ||= {}) # :nodoc:
  private :__locals
  def self.store_if_absent(k)
    l = current.__send__(:__locals)
    mutex.synchronize { l.fetch(k.to_sym) { l[k.to_sym] = yield } }
  end

  # Deep-freezes obj (CRuby rb_ractor_make_shareable); copy: true deep-copies first.
  def self.make_shareable(obj, copy: false, __jd_self: true)
    obj = Marshal.load(Marshal.dump(obj)) if copy && !shareable?(obj)
    seen = {}.compare_by_identity
    stack = [obj]
    until stack.empty?
      o = stack.pop
      next if seen[o] || o.is_a?(Module) || o.is_a?(Ractor) || o.is_a?(Ractor::Port)
      seen[o] = true
      case o
      when Proc
        rs = __jd_self ? (o.binding.receiver rescue nil) : nil
        raise Ractor::IsolationError, "Proc's self is not shareable: #{o.inspect}" unless shareable?(rs)
      when Method
        raise Ractor::Error, "can not make shareable object for #{o.inspect} because it refers unshareable objects" unless shareable?(o.receiver)
      when Array then stack.concat(o)
      when Hash
        o.each_pair { |k, v| stack << k << v }
        stack << o.default unless o.default_proc
      when Struct then stack.concat(o.to_a)
      when Range then stack << o.begin << o.end
      end
      o.instance_variables.each { |iv| stack << o.instance_variable_get(iv) }
      o.freeze
    end
    obj
  end

  # :nodoc: compat11: a non-main Ractor sees only shareable objects in ObjectSpace.each_object
  ObjectSpace.singleton_class.prepend(Module.new do
    def each_object(*a, &b)
      return super if b.nil? || Ractor.main?
      super(*a) { |o| b.call(o) if Ractor.shareable?(o) }
    end
  end)

  # :nodoc: compat11: trap from a non-main Ractor needs an isolated handler (CRuby)
  module TrapIsolation
    def trap(*a, &b)
      if b && !Ractor.main? && !(outer = b.__jd_outer_vars).empty?
        raise ArgumentError, "can not isolate a Proc because it accesses outer variables (#{outer.join(", ")})."
      end
      super
    end
    private :trap
  end
  Kernel.prepend(TrapIsolation)
  Signal.singleton_class.prepend(TrapIsolation)

  def self.shareable?(obj)
    # Ractors and ports are shareable by definition
    return true if obj.is_a?(Ractor) || obj.is_a?(Ractor::Port)
    seen = {}.compare_by_identity
    stack = [obj]
    until stack.empty?
      o = stack.pop
      next if seen[o] || o.is_a?(Module) || o.is_a?(Ractor) || o.is_a?(Ractor::Port)
      return false unless o.frozen?
      seen[o] = true
      case o
      when Array then stack.concat(o)
      when Hash then o.each_pair { |k, v| stack << k << v }
      when Struct then stack.concat(o.to_a)
      when Range then stack << o.begin << o.end
      end
      o.instance_variables.each { |iv| stack << o.instance_variable_get(iv) }
    end
    true
  end
end
