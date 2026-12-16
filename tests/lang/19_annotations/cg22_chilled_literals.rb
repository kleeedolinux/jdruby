# Chilled string literals (no magic comment): fresh object per evaluation,
# not frozen, first mutation warns only with Warning[:deprecated].
$warn = []
module Warning
  def self.warn(msg, category: nil)
    $warn << [msg.sub(/\A.*?warning: /, ""), category]
  end
end

def lit = "hello"

p lit.frozen?
p lit.equal?(lit)
s = lit
s << "!"
p s
p $warn
Warning[:deprecated] = true
t = lit
t << "?"
p t
p $warn.size
u = lit
u << "x"
p $warn.size
Warning[:deprecated] = false
