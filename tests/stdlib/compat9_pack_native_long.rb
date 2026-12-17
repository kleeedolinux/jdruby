p [33].pack("L_<"), [-1].pack("l!>"), [1, 2].pack("L_*").bytesize, [1].pack("l").bytesize
p "\xff\xff\xff\xff\xff\xff\xff\xff".b.unpack("l_"), "\x01\x00\x00\x00\x00\x00\x00\x00".b.unpack1("L!<")
p [2**63 - 1].pack("l_").unpack1("l_") == 2**63 - 1, [1].pack("i_").bytesize, [1].pack("s!").bytesize
