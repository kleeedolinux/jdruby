class K
  def self._load(s) = (p [s, s.instance_variables, s.instance_variable_get(:@a)]; new)
  def _dump(_) = (s = +"xy"; s.instance_variable_set(:@a, 5); s)
end
Marshal.load(Marshal.dump(K.new))
t = Time.at(1_700_000_000, 123_456_789, :nsec)
p Marshal.load(Marshal.dump(t)).nsec
p Marshal.load("\x04\bIu:\tTime\r\xD6\xE9\x1E\x80@\xE2A5\a:\rnano_numi\x02\x15\x03:\rnano_deni\x06".b).nsec
