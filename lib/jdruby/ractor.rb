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
  class Error < StandardError; end
  class RemoteError < Error
    attr_reader :ractor
  end
  class ClosedError < StopIteration; end
  class IsolationError < ArgumentError; end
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
    r = allocate.__send__(:__init, __next_id, name, loc && "#{loc.path}:#{loc.lineno}")
    args = args.map { |a| Ractor.__copy(a) }
    __live(1)
    r.instance_variable_set(:@__thread, Thread.new do
      Thread.current.thread_variable_set(:__jd_ractor, r)
      Fiber[:__jd_ractor] = r
      begin
        r.instance_variable_set(:@__value, Ractor.__copy(r.instance_exec(*args, &block)))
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

  MAIN = allocate.__send__(:__init, 1, nil, nil)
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
    Ractor.mutex.synchronize { @__default_port ||= Port.allocate.tap { |p| p.__send__(:__own, self) } }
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
    true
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
    make_shareable(b)
  end
  def self.shareable_lambda(self: nil, &b)
    raise ArgumentError, "tried to create Proc object without a block" unless b
    make_shareable(lambda(&b))
  end

  def self.[](k) = current.__send__(:__locals)[k.to_sym]
  def self.[]=(k, v)
    current.__send__(:__locals)[k.to_sym] = v
  end
  def [](k) = __locals[k.to_sym]
  def []=(k, v)
    __locals[k.to_sym] = v
  end
  def __locals = (@__locals ||= {}) # :nodoc:
  private :__locals
  def self.store_if_absent(k)
    l = current.__send__(:__locals)
    mutex.synchronize { l.fetch(k.to_sym) { l[k.to_sym] = yield } }
  end

  # Deep-freezes obj (CRuby rb_ractor_make_shareable); copy: true deep-copies first.
  def self.make_shareable(obj, copy: false)
    obj = Marshal.load(Marshal.dump(obj)) if copy && !shareable?(obj)
    seen = {}.compare_by_identity
    stack = [obj]
    until stack.empty?
      o = stack.pop
      next if seen[o] || o.is_a?(Module) || o.is_a?(Ractor) || o.is_a?(Ractor::Port)
      seen[o] = true
      case o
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
