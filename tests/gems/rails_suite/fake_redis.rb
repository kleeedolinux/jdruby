# Loaded (RUBYOPT=-r) only for the actioncable suite: the box has no redis-server. This is a
# tiny in-process Redis speaking RESP2/RESP3 with just what ActionCable's redis adapter and
# its tests use: HELLO, PING, SELECT, AUTH, CLIENT (SETINFO/SETNAME/KILL TYPE pubsub), QUIT,
# SUBSCRIBE/UNSUBSCRIBE/PSUBSCRIBE/PUNSUBSCRIBE, PUBLISH, PUBSUB NUMSUB/CHANNELS.
# It listens on a free 127.0.0.1 port and exports REDIS_URL (redis_test.rb reads it).
# Not a Redis: no keys, no persistence. Rails' own test files are unchanged.
require "socket"

module FakeRedis
  class Conn
    attr_reader :sock, :channels, :patterns
    attr_accessor :proto

    def initialize(sock)
      @sock = sock
      @proto = 2
      @channels = []
      @patterns = []
      @wlock = Mutex.new
    end

    def pubsub? = !@channels.empty? || !@patterns.empty?

    def write(s)
      @wlock.synchronize { @sock.write(s) }
    rescue IOError, SystemCallError
      nil
    end
  end

  module_function

  def enc(v, proto, push: false)
    case v
    when nil then proto == 3 ? "_\r\n" : "$-1\r\n"
    when Integer then ":#{v}\r\n"
    when Symbol then "+#{v}\r\n"
    when String then "$#{v.bytesize}\r\n#{v}\r\n"
    when Hash
      if proto == 3
        "%#{v.size}\r\n" + v.map { |k, x| enc(k, proto) + enc(x, proto) }.join
      else
        enc(v.to_a.flatten(1), proto)
      end
    when Array then "#{push && proto == 3 ? ">" : "*"}#{v.size}\r\n" + v.map { |x| enc(x, proto) }.join
    else enc(v.to_s, proto)
    end
  end

  def read_cmd(io)
    line = io.gets("\r\n") or return nil
    unless line.start_with?("*")
      return line.split # inline command
    end
    Array.new(line[1..].to_i) do
      len = io.gets("\r\n")[1..].to_i
      data = io.read(len + 2)
      data[0, len]
    end
  end

  def start
    @mutex = Mutex.new
    @conns = []
    server = TCPServer.new("127.0.0.1", 0)
    ENV["REDIS_URL"] ||= "redis://127.0.0.1:#{server.addr[1]}/0"
    Thread.new do
      loop do
        s = server.accept
        c = Conn.new(s)
        @mutex.synchronize { @conns << c }
        Thread.new { serve(c) }
      end
    end
  end

  def serve(c)
    while (cmd = read_cmd(c.sock))
      break if handle(c, cmd) == :close
    end
  rescue IOError, SystemCallError
    nil
  ensure
    drop(c)
  end

  def drop(c)
    @mutex.synchronize do
      @conns.delete(c)
      c.channels.clear
      c.patterns.clear
    end
    c.sock.close unless c.sock.closed?
  rescue IOError, SystemCallError
    nil
  end

  def reply(c, v) = c.write(enc(v, c.proto))
  def push(c, v) = c.write(enc(v, c.proto, push: true))

  def handle(c, cmd)
    name = cmd[0].to_s.upcase
    args = cmd[1..]
    case name
    when "HELLO"
      c.proto = args[0].to_i if args[0] && %w[2 3].include?(args[0])
      reply(c, { "server" => "redis", "version" => "7.2.0", "proto" => c.proto, "id" => c.object_id, "mode" => "standalone", "role" => "master", "modules" => [] })
    when "PING" then c.pubsub? && c.proto == 2 ? reply(c, ["pong", args[0] || ""]) : reply(c, args[0] ? args[0] : :PONG)
    when "SELECT", "AUTH", "READONLY" then reply(c, :OK)
    when "ECHO" then reply(c, args[0])
    when "QUIT"
      reply(c, :OK)
      return :close
    when "CLIENT"
      sub = args[0].to_s.upcase
      if sub == "KILL" && args[1].to_s.upcase == "TYPE" && args[2].to_s.downcase == "pubsub"
        # removed synchronously, as Redis does: a PUBSUB NUMSUB right after the reply must
        # not count the killed subscribers any more
        victims = @mutex.synchronize do
          v = @conns.select { |x| x.pubsub? && x != c }
          v.each { |x| @conns.delete(x); x.channels.clear; x.patterns.clear }
          v
        end
        # shutdown (not just close) sends FIN although the serving thread is blocked in read
        victims.each { |x| x.sock.shutdown(Socket::SHUT_RDWR) rescue nil }
        reply(c, victims.size)
      elsif sub == "ID"
        reply(c, c.object_id)
      else
        reply(c, :OK)
      end
    when "SUBSCRIBE", "PSUBSCRIBE"
      list = name == "SUBSCRIBE" ? c.channels : c.patterns
      args.each do |ch|
        @mutex.synchronize { list << ch unless list.include?(ch) }
        push(c, [name.downcase, ch, c.channels.size + c.patterns.size])
      end
    when "UNSUBSCRIBE", "PUNSUBSCRIBE"
      list = name == "UNSUBSCRIBE" ? c.channels : c.patterns
      targets = args.empty? ? list.dup : args
      push(c, [name.downcase, nil, 0]) if targets.empty?
      targets.each do |ch|
        @mutex.synchronize { list.delete(ch) }
        push(c, [name.downcase, ch, c.channels.size + c.patterns.size])
      end
    when "PUBLISH"
      ch, msg = args
      subs = @mutex.synchronize { @conns.select { |x| x.channels.include?(ch) } }
      psubs = @mutex.synchronize { @conns.flat_map { |x| x.patterns.select { |pt| File.fnmatch(pt, ch) }.map { |pt| [x, pt] } } }
      subs.each { |x| push(x, ["message", ch, msg]) }
      psubs.each { |x, pt| push(x, ["pmessage", pt, ch, msg]) }
      reply(c, subs.size + psubs.size)
    when "PUBSUB"
      sub = args[0].to_s.upcase
      if sub == "NUMSUB"
        out = args[1..].flat_map { |ch| [ch, @mutex.synchronize { @conns.count { |x| x.channels.include?(ch) } }] }
        reply(c, out)
      elsif sub == "CHANNELS"
        reply(c, @mutex.synchronize { @conns.flat_map(&:channels).uniq })
      else
        reply(c, [])
      end
    else
      c.write("-ERR unknown command '#{cmd[0]}' (fake redis)\r\n")
    end
    nil
  end
end
FakeRedis.start
