# break/next/return out of an ensure that runs for an exception discards it and restores $!
def ens_break
  [1].each do
    begin
      raise EOFError
    ensure
      break
    end
  end
  $!
end
p ens_break, $!
def ens_return
  begin
    raise IOError
  ensure
    return $!.class
  end
end
p ens_return, $!
r = [1, 2].map { |x| begin; raise KeyError; ensure; next x; end }
p r, $!
begin; raise "z"; rescue; p ens_break; end
p $!
x = loop do
  begin
    raise StopIteration
  ensure
    break :b
  end
end
p x, $!
begin; raise ArgumentError; rescue => e; p e.cause; end
