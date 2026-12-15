# frozen_string_literal: true
# Rack::MockRequest: StringIO.new(frozen literal).set_encoding(BINARY). CRuby: ASCII-8BIT / UTF-8 / ASCII-8BIT
io = StringIO.new("{a:1}")
io.set_encoding(Encoding::BINARY)
p io.external_encoding
p io.string.encoding
io2 = StringIO.new("x")
io2.binmode
p io2.external_encoding
