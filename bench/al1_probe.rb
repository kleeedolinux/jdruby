# al1: config/initializers probe: frames walked per BacktraceCleaner#first_clean_frame
$al1_calls = 0
$al1_frames = 0
$al1_hist = Hash.new(0)
module Al1Probe
  def first_clean_frame(kind = :silent)
    $al1_calls += 1
    n = 0
    Thread.each_caller_location(2) do |location|
      n += 1
      frame = clean_frame(location, kind)
      if frame
        $al1_frames += n
        $al1_hist[n] += 1
        return frame
      end
    end
    $al1_frames += n
    $al1_hist[-n] += 1
    nil
  end
end
ActiveSupport::BacktraceCleaner.prepend(Al1Probe)
at_exit { $stderr.puts "AL1PROBE calls=#{$al1_calls} frames=#{$al1_frames} hist=#{$al1_hist.sort_by { |k, v| -v }.first(8).inspect}" }
