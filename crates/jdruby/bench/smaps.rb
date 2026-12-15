# Per-mapping RSS of this process at exit (KB, mappings >= 300 KB).
#   jdruby -r ./crates/jdruby/bench/smaps.rb script.rb
at_exit do
  tot = Hash.new(0)
  name = nil
  File.read("/proc/self/smaps").each_line do |l|
    if l =~ /\A[0-9a-f]+-[0-9a-f]+ (\S+) \S+ \S+ \S+\s*(.*)$/
      name = "#{$2.empty? ? '[anon]' : $2} #{$1}"
    elsif l.start_with?("Rss:")
      tot[name] += l.split[1].to_i
    end
  end
  $stderr.puts "smaps total #{tot.values.sum} KB"
  tot.sort_by { |_, v| -v }.each { |k, v| $stderr.puts format("%8d %s", v, k) if v >= 300 }
end
