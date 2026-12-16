# $~ assigned through a block's binding sets the block's frame's $~ (ActiveSupport::SafeBuffer#gsub)
def set_block_back_references(block, match_data)
  block.binding.eval("proc { |m| $~ = m }").call(match_data)
rescue ArgumentError
  p :arg_error
end
def wrapped_gsub(s, pat, &block)
  s.gsub(pat) { |*params|
    set_block_back_references(block, $~)
    block.call(*params)
  }
end
def user
  r = wrapped_gsub("a1b2", /(\d)/) { |m| "<#{$1}:#{$~[0]}>" }
  p r
  p $~ && $~[0]
end
user
def direct
  b = proc { $~ }
  "xyz" =~ /y/
  b.binding.eval("$~ = /z/.match('xyz')")
  p $~[0], b.call[0]
end
direct
def via_local_var
  pr = proc { [$~ && $~[0], $1] }
  pr.binding.eval("proc { |m| $~ = m }").call(/(q)/.match("q"))
  p pr.call
end
via_local_var
