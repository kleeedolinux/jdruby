require 'mail'
s = "Mikel Linds\xE4r <mikel@test.lindsaar.net>".dup.force_encoding('ISO8859-1')
p s.encoding, s.ascii_only?, s.split(/\s/)
p Mail::Encodings.encode_non_usascii(s, 'ISO-8859-1')
m = Mail.new
m.charset = 'ISO-8859-1'
m.to = s
p m[:to].value
p m[:to].field.class
p m[:to].encoded
