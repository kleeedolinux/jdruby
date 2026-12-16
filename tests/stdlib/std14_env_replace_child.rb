# ENV.replace / update / delete_if / select! ... are seen by child processes
# (Bundler.with_unbundled_env uses ENV.replace)
def kids = `env`.lines.grep(/^STD14_/).sort.join(" ").gsub("\n", "")
ENV["STD14_A"] = "1"
ENV["STD14_B"] = "2"
h = ENV.to_h
h.delete("STD14_A")
h["STD14_C"] = "3"
p ENV.replace(h).equal?(ENV)
p kids
ENV.delete("STD14_B")
ENV.update("STD14_D" => "4")
ENV.merge!("STD14_E" => "5") { |_, o, n| o + n }
p kids
ENV.delete_if { |k, _| k == "STD14_C" }
p kids
p ENV.reject! { |k, _| k == "nope" }
ENV.select! { |k, _| !k.start_with?("STD14_E") }
p kids, ENV["STD14_E"], ENV.key?("STD14_D")
begin
  ENV.replace(ENV.to_h.merge("STD14_X" => 1))
rescue TypeError => e
  p e.class
end
p kids
saved = ENV.to_h
ENV.clear
p ENV.size, `env`.lines.size
ENV.replace(saved)
p kids
# Bundler.with_env pattern: ENV.to_hash is a copy
backup = ENV.to_hash
p backup.equal?(ENV), backup.class
ENV.replace({"STD14_ONLY" => "1"})
p kids
ENV.replace(backup)
p kids, ENV.key?("STD14_ONLY")
p ENV.to_h { |k, v| [k, v] }.key?("STD14_D")
