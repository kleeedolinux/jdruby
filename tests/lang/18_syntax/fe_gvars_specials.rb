"hello world" =~ /(o) (w)/
p $~[0], $1, $2, $`, $', $+, $~.pre_match, Regexp.last_match(1)
"abc" =~ /z/
p $~, $1
if /(?<k>\w+)=(?<v>\w+)/ =~ "key=val"
  p k, v
end
/(?<named>\d+)/ =~ "n 42"
p named
$, = nil
p $/, $;.inspect
$counter = 0
def bump = $counter += 1
3.times { bump }
p $counter, defined?($counter), defined?($undefined_gv)
p $0.end_with?(".rb"), __FILE__ == $0, $PROGRAM_NAME == $0
p $stdout.class, $stderr.fileno, $stdin.fileno
p [$!, $@]
begin
  raise "err"
rescue
  p $!.message, $@.class
end
p $~.class
"x1y2".scan(/\d/) { print $& }
puts
p "a-b".gsub(/(\w)/) { $1.upcase }
p "2024-01-02".match(/(\d+)-(\d+)/).captures, "2024-01-02"[/\d+/], "2024-01-02"[/(\d+)-(\d+)/, 2]
md = "John Smith".match(/(?<first>\w+) (?<last>\w+)/)
p md[:first], md["last"], md.names, md.named_captures, md.begin(0), md.end(:last)
p "aaa".sub(/a/, '\0\0'), "abc".gsub(/b/, "b" => "B"), "path/to/file.rb".sub(/\.rb\z/, "")
p $_ .nil?
alias $my_out $stdout
p $my_out == $stdout
p defined?($counter)
def m_with_match
  "q9" =~ /(\d)/
  $1
end
p m_with_match, $1
