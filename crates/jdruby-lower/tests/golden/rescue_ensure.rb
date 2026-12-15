begin
  foo
rescue TypeError => e
  retry
else
  1
ensure
  bar
end
