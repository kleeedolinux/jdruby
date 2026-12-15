def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
module Shout
  refine String do
    def shout = upcase + "!"
    def size = super * 10
  end
  refine Integer do
    def double = self * 2
  end
end
using Shout
t { ["hi".shout, "abc".size, 4.double, Shout.refinements.size, Shout.refinements.map(&:target).sort_by(&:name)] }
module Fmt
  refine Array do
    def to_csv = join(",")
  end
end
using Fmt
t { [[1, 2, 3].to_csv, [].to_csv] }
