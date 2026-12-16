# SyntaxError from eval: message starts with "(eval at ...)" and backtrace_locations points
# at the eval caller (ActiveSupport::SyntaxErrorProxy builds Rails' error-page trace from it)
begin
  eval "broke_syntax ="
rescue SyntaxError => e
end
p e.to_s.start_with?("(eval"), e.message.lines.first.sub(/at .*?:\d+\)/, "at X)")
l = e.backtrace_locations&.first
p l.class, File.basename(l.path), l.lineno
p e.backtrace.first.sub(/^.*\//, "")
p e.to_s.split("\n").grep(/:\d+/).size
