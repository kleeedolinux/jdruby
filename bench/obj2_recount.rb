# obj2: who calls Regexp.new during requests (rails runner), top callers by count.
$obj2_re = Hash.new(0)
$obj2_on = false
module Obj2ReNew
  def new(*a, **k)
    if $obj2_on && !$obj2_in
      $obj2_in = true
      loc = caller_locations(1, 1)[0]
      $obj2_re["#{loc.path.sub(%r{.*/gems/}, '')}:#{loc.lineno} #{a[0].is_a?(Regexp) ? 're' : a[0].to_s.bytesize}"] += 1
      $obj2_in = false
    end
    k.empty? ? super(*a) : super(*a, **k)
  end
end
Regexp.singleton_class.prepend(Obj2ReNew)
app = Rails.application
req = Rack::MockRequest.new(app)
4.times { |i| req.get(%w[/posts /authors /posts/new /][i], "HTTP_HOST" => "localhost") }
$obj2_on = true
n = 100
n.times { |i| req.get(%w[/posts /authors /posts/new /][i % 4], "HTTP_HOST" => "localhost") }
$obj2_on = false
STDERR.puts "Regexp.new calls in #{n} requests: #{$obj2_re.values.sum}"
$obj2_re.sort_by { |_, v| -v }.first(15).each { |k, v| STDERR.puts "#{v} #{k}" }
