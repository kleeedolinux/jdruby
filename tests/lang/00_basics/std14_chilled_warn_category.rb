# deprecation warnings (chilled String mutation) reach Warning.warn with category: :deprecated
module Warning
  def self.warn(m, category: nil)
    $out << [m.sub(/\A.*?warning: /, ""), category]
  end
end
$out = []
Warning[:deprecated] = true
s = "a"
s << "b"
:sym.to_s << "x"
p $out
module Warning
  class << self
    remove_method :warn
    def warn(m) = $out << [:one, m.sub(/\A.*?warning: /, "")]
  end
end
$out = []
t = "c"
t << "d"
p $out
