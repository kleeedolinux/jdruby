# IO#external_encoding / internal_encoding / set_encoding (CRuby rb_io_ext_int_to_encs)
$VERBOSE = nil
path = "/tmp/compat4_io_enc_#{$$}.txt"
File.write(path, "x")
show = ->(io) { [io.external_encoding, io.internal_encoding] }
File.open(path, "r") { |f| p show[f] }
File.open(path, "w") { |f| p show[f] }
File.open(path, "r+") { |f| p show[f] }
File.open(path, "r:iso-8859-1") { |f| p show[f] }
File.open(path, "r:iso-8859-1:utf-8") { |f| p show[f] }
File.open(path, "w") do |f|
  f.set_encoding("euc-jp:utf-8"); p show[f]
  f.set_encoding(Encoding::Shift_JIS, "utf-8"); p show[f]
  f.set_encoding("binary", "utf-8"); p show[f]
  f.set_encoding("utf-8", "utf-8"); p show[f]
  f.set_encoding(nil); p show[f]
end
Encoding.default_internal = "euc-jp"
File.open(path, "w") { |f| p show[f]; f.set_encoding(nil, nil); p show[f] }
File.open(path, "r") { |f| p show[f] }
Encoding.default_internal = nil
File.open(path, "r") { |f| p show[f]; f.set_encoding(nil, nil); p show[f] }
File.delete(path)
