# IO#reopen(other_io): the receiver takes the other's fd (dup2) and its path; writes go to
# the other file (rspec-mocks partial_double "reopened file object").
require "tmpdir"
Dir.mktmpdir("c6re") do |d|
  a = File.join(d, "a")
  b = File.join(d, "b")
  f1 = File.open(a, "w")
  f2 = File.open(b, "w")
  f1.reopen(f2)
  p File.basename(f1.path)
  f1.write("foo")
  f1.flush
  p File.read(a), File.read(b)
  p f1.fileno != f2.fileno
  f1.close
  f2.close
  r = File.open(a)
  r.reopen(b)
  p File.basename(r.path)
  r.close
  # sync files (rspec-mocks partial_double): the write is visible without a flush
  g1 = File.open(a, "w").tap { |f| f.sync = true }
  g2 = File.open(b, "w").tap { |f| f.sync = true }
  def g1.write(*) = :stubbed
  g1.reopen(g2)
  # the receiver took g2's class: its singleton method is gone
  begin
    g1.singleton_class.send(:remove_method, :write)
  rescue NameError => e
    p e.class
  end
  p g1.class, g1.sync
  g1.write("bar")
  p File.read(g1.path), File.read(g2.path)
  g3 = File.open(a, "w")
  g3.sync = false
  g4 = File.open(b, "w").tap { |f| f.sync = true }
  g3.reopen(g4)
  p g3.sync
  [g1, g2, g3, g4].each(&:close)
end
