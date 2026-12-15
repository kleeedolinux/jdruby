# CRuby: Time.local with a fractional-second String raises ArgumentError.
# CRuby output: ArgumentError / ArgumentError / 2000-01-01 00:00:01 / 1.5
%w[1.5 1.0].each do |s|
  begin
    Time.local(2000, 1, 1, 0, 0, s)
    puts "no error"
  rescue ArgumentError => e
    puts e.class
  end
end
puts Time.local(2000, 1, 1, 0, 0, "01").strftime("%F %T")
p Time.local(2000, 1, 1, 0, 0, 1.5).to_f % 60 - Time.local(2000, 1, 1).to_f % 60
