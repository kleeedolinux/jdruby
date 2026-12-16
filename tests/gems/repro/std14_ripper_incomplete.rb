require "ripper"
class P < Ripper
  PARSER_EVENTS.each do |e|
    define_method("on_#{e}") { |*a| [e, *a] }
  end
  SCANNER_EVENTS.each do |e|
    define_method("on_#{e}") { |tok| [:"@#{e}", tok] }
  end
end
src = " render layout: 'messages/layout' do "
pr = P.new(src)
r = pr.parse
p pr.error?
p r
p Ripper.sexp_raw(src)
