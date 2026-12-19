# Probe source positions, same-line alternatives, folded conditions and
# the effect of loading into an anonymous module.
require "coverage"
require "tmpdir"

def measure(source, **options)
  path = File.join(Dir.tmpdir, "coverage_branches_#{Process.pid}.rb")
  File.write(path, source)
  p Coverage.line_stub(path) if options[:lines]
  Coverage.start(**options)
  load path, true
  result = Coverage.result.fetch(path)
  p result[:lines] if options[:lines]
  p result[:branches] if options[:branches]
ensure
  Coverage.result unless Coverage.state == :idle
  File.delete(path) if path && File.exist?(path)
end

measure(<<~'CODE', lines: true, branches: true)
  def coverage_scoped(x)
    if x > 1
      :large
    elsif x == 1
      :one
    else
      :none
    end
  end
  [0, 1, 2, 3].each { |x| coverage_scoped(x) }
CODE
p Object.private_method_defined?(:coverage_scoped)

measure(<<~'CODE', lines: true)
  def coverage_void(value)
    value
    "unused"
    value = value
    if false
      value = :never
    end
    begin
      copy =
        [value].first
      copy.to_s
          .size
    ensure
      copy = :done
    end
  end
  coverage_void(1)
CODE

measure(<<~'CODE', branches: true)
  [nil, "a", "b"].each do |text|
    text&.upcase()
    text&.each_char { |c| c }
    text&.start_with?("a")
  end
CODE

measure(<<~'CODE', branches: true)
  i = 0
  until i > 2
    i += 1
  end
  i -= 1 while i.positive?
  case i
  when 0 then :zero
  when 1, 2 then :small
  end
  case i
  in Integer => n if n > 1 then :large
  in Integer then :integer
  else :other
  end
CODE

measure(<<~'CODE', branches: true)
  x = false
  x ? [1].map { |v| v } : -> { 1 }
  x = 1 unless x
  if false
    x ? 1 : 2
  end
CODE
