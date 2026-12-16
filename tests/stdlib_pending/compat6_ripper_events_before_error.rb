# Event-based Ripper subclasses see the parser events of code before a syntax error
# (actionview's RipperTracker on an ERB template that opens a block it never closes).
require "ripper"
class C6Calls < Ripper
  attr_reader :cmds
  def initialize(*) = (super; @cmds = [])
  def on_command(name, args)
    @cmds << name
    super
  end
end
["render layout: 'messages/layout' do", "render partial: 'a'", "foo 1, 2\nbar(", "x = 1"].each do |src|
  r = C6Calls.new(src)
  v = r.parse
  p [src, r.error?, r.cmds, v.nil?]
end
p Ripper.sexp("render layout: 'x' do")
p Ripper.sexp("render 'x'").nil?
