# ActiveSupport::Testing::Isolation (forking) children die with SIGABRT/SIGSEGV after they
# wrote their result (activesupport json_gem_encoding_test: 36 errors; std7).
# Each child does some work and exits normally; every status must be exit 0.
require "json"
def work(i) = 200.times.map { |k| { k => [i, k.to_s * 3, k * 1.5] } }.to_json.size
work(0)
bad = 0
20.times do |i|
  r, w = IO.pipe
  pid = fork do
    r.close
    w.write(Marshal.dump(work(i)))
    w.close
    exit!(0) if ENV["EXIT_BANG"]
  end
  w.close
  r.read
  _, st = Process.wait2(pid)
  bad += 1 unless st.success?
  puts "child #{i}: #{st.inspect}" unless st.success?
end
puts "bad=#{bad}"
