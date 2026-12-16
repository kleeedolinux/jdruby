# Shift_JIS validity (CRuby 4.0.9 / Onigmo): single bytes 0x00-0x7F and 0xA1-0xDF; 0x80,
# 0xA0, 0xFD-0xFF are invalid; a lead 0x81-0x9F/0xE0-0xFC needs a trail 0x40-0x7E/0x80-0xFC.
# CRuby: false false false false true false. jdruby: all true (actionview render_test
# "not saved as valid Shift_JIS" 2 F: the template is taken as valid, then encode! raises).
sj = ->(s) { s.b.force_encoding("Shift_JIS").valid_encoding? }
p sj.("Русский текст"), sj.("\xA0"), sj.("\x80"), sj.("\xFD"), sj.("\x81\xD1"), sj.("\x81\x7F")
