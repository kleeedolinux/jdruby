puts "start"
at_exit { puts "bye" }
begin
  exit 3
rescue SystemExit => e
  puts "status #{e.status} #{e.success?}"
end
exit 7
