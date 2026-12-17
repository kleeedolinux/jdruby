require "al3_fstr"

a = AL3FS.enc_interned(+"hello")
p a, a.frozen?, a.encoding, a.equal?("hello".freeze), a.equal?(-"hello"), a.equal?(AL3FS.enc_interned("hel" + "lo"))
b = AL3FS.to_interned("wor" + "ld")
p b, b.frozen?, b.equal?("world".freeze), b.equal?(-("wor" + "ld"))
c = AL3FS.enc_interned(+"zz_new_key")
p c.equal?("zz_new_key".freeze)
