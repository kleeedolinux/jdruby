hex = ->(str) { str.bytes.map { |byte| "\\x%02X" % byte }.join }
m = format("%s - %s [x]\n", "127.0.0.1", "Jos\xE9".b)
p m.encoding, m.valid_encoding?
s = m.dup.force_encoding(Encoding::UTF_8)
p s.valid_encoding?
p s.scrub(&hex)
p "Jos\xE9".force_encoding("UTF-8").scrub(&hex)
p "Jos\xE9 x".force_encoding("UTF-8").scrub { |b| "<#{b.unpack1('H*')}>" }
p "a\xE3\x81b".force_encoding("UTF-8").scrub(&hex)
p format("[%5s|%-5s]", "\xE9".b, "\xFF".b).bytes
p ("%s!" % "\xE9\xE8".b).bytes, ("%s" % ["ok"]), format("%s-%s", "a", "\xC3".b).bytes
