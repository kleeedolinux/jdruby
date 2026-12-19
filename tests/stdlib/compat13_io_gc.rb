# Linux integration test using real descriptors, not ObjectSpace counts.
require "socket"
require "tmpdir"
require "fcntl"

def open_count
  Dir.children("/proc/self/fd").size
end

def collect_descriptors
  3.times { GC.start(full_mark: true, immediate_sweep: true) }
  GC.compact
end

def abandon_files(path)
  80.times do
    file = File.open(path, "rb")
    file.dup
    file.reopen(path, "rb")
  end
end

def abandon_pipes(_path)
  48.times { IO.pipe }
end

def abandon_sockets(_path)
  48.times { UNIXSocket.pair }
end

def abandon_transfers(path)
  File.open(path, "rb") do |file|
    UNIXSocket.pair do |sender, receiver|
      48.times do
        sender.send_io(file)
        receiver.recv_io(File)
      end
    end
  end
end

def abandon_clients(_path)
  TCPServer.open("127.0.0.1", 0) do |server|
    port = server.addr[1]
    24.times do
      TCPSocket.new("127.0.0.1", port)
      server.accept
    end
  end
end

def leave_open(path)
  file = File.open(path, "rb")
  file.autoclose = false
  file.fileno
end

def close_and_replace(path)
  file = File.open(path, "rb")
  file.close
  File.open(path, "rb")
end

def abandon_buffer(path)
  file = File.open(path, "wb")
  file.write("written")
  fd = file.fileno
  file = nil
  fd
end

Dir.mktmpdir do |dir|
  path = File.join(dir, "data")
  File.binwrite(path, "content")
  collect_descriptors
  [:abandon_files, :abandon_pipes, :abandon_sockets, :abandon_clients, :abandon_transfers].each do |test|
    before = open_count
    send(test, path)
    collect_descriptors
    # Conservative stack scans can retain a few local references.
    p [test, open_count - before < 10]
  end
  fd = leave_open(path)
  collect_descriptors
  reader = IO.for_fd(fd)
  begin
    p [:external, reader.read]
  ensure
    reader.close
  end
  replacement = close_and_replace(path)
  begin
    collect_descriptors
    p [:reuse, replacement.fcntl(Fcntl::F_GETFD).is_a?(Integer), replacement.read]
  ensure
    replacement.close
  end
  File.open(path, "rb") do |file|
    begin
      file.autoclose = false
      file.reopen(path)
      copy = file.dup
      begin
        p [:reopen, file.autoclose?, copy.autoclose?, file.reopen(file).equal?(file)]
      ensure
        copy.close
      end
    ensure
      file.autoclose = true
    end
  end
  paths = 24.times.map { |n| File.join(dir, "buffer-#{n}") }
  buffers = paths.map { |name| [name, abandon_buffer(name)] }
  collect_descriptors
  # Check every file whose descriptor was actually reclaimed. A live IO is
  # permitted to retain buffered output until it closes.
  closed = buffers.reject do |name, number|
    (File.readlink("/proc/self/fd/#{number}") rescue nil) == name
  end
  p [:buffered, closed.length >= 20, closed.all? { |name, _| File.binread(name) == "written" }]
end
