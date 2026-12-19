require "rbconfig"
require "tempfile"

Tempfile.create(["jd_preload", ".rb"]) do |file|
  file.puts 'at_exit { puts "preload exit" }'
  file.puts 'END { puts "preload end" }'
  file.flush
  output = IO.popen([RbConfig.ruby, "-r#{file.path}", "-e", "{"], err: [:child, :out], &:read)
  p [$?.exitstatus, output.lines.grep(/\Apreload /), output.include?("SyntaxError")]
end
