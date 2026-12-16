# debug preload (-r): print String#scan receiver encoding + pattern before each call
class String
  alias_method :__std14_scan, :scan
  def scan(pat, &b)
    $stderr.puts "SCAN #{encoding} #{pat.is_a?(Regexp) ? [pat.source[0, 60], pat.encoding, pat.options] : pat.inspect[0, 40]} #{inspect[0, 60]}"
    __std14_scan(pat, &b)
  end
end
