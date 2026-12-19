# Readers on the same source line can capture different locals.
Warning[:experimental] = false
left = :left
right = :right
first, second = Ractor.shareable_proc { left }, Ractor.shareable_proc { right }
p [first.call, second.call]

# Dynamic method bodies must retain the key in a separate environment per call.
require "ostruct"
record = OpenStruct.new(first: 1, second: 2)
record.second = 3
GC.start
p [record.first, record.second, record.to_h]

eval(<<~'RUBY', nil, "captures.rb", 1)
  class CaptureRecord
    def self.install(key)
      reader = Ractor.shareable_proc { @data[key] }
      writer = Ractor.shareable_proc { |value| @data[key] = value }
      define_method(key, &reader)
      define_method("#{key}=", &writer)
    end
    def initialize
      @data = {}
    end
  end
RUBY
CaptureRecord.install(:a)
CaptureRecord.install(:b)
item = CaptureRecord.new
item.a = 7
item.b = 8
GC.start
p [item.a, item.b]

# Isolation checks must survive compilation of eval and repeated source locations.
%w[foo bar].each do |name|
  source = "#{name} = 23; Ractor.shareable_lambda { |n| [#{name}, n] }.call(4)"
  p eval(source, nil, "captures.rb", 1)
end
begin
  eval("n = 0; Ractor.shareable_proc { n += 1 }")
rescue ArgumentError => e
  p e.class
end
begin
  eval("n = 0; n = 1; Ractor.shareable_proc { n }")
rescue Ractor::IsolationError => e
  p e.class
end
