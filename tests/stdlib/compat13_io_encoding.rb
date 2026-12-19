require "rbconfig"

p [Encoding.list.length, Encoding.name_list.length, Encoding.aliases.length]
p Encoding.list.map(&:name)
p Encoding.name_list
p Encoding.aliases.to_a
p %w[CP850 IBM850 CP852 IBM852 CP855 IBM855 CP950 Big5].map { |n| Encoding.find(n).names }
p [Encoding::Big5_HKSCS_2008.name, Encoding::EBCDIC_CP_US.name]
coercion = Object.new
def coercion.to_str
  raise "converted twice" if @called
  @called = true
  "Shift_JIS"
end
p Encoding.find(coercion).name
["UTF-8\0bad", "a".encode("UTF-16BE")].each do |bad|
  begin
    Encoding.find(bad)
  rescue ArgumentError => e
    p e.message
  end
end
IO.pipe do |r, _|
  %w[US-ASCII Windows-31J UTF-8 ASCII-8BIT UTF-16LE].each do |enc|
    r.binmode.set_encoding(enc)
    p [enc, Encoding.compatible?(r, "a")&.name, Encoding.compatible?("a", r)&.name]
  end
end

p Encoding::US_ASCII.respond_to?(:replicate, true)
p Encoding::InvalidByteSequenceError.new.incomplete_input?
p [Encoding::UTF_8.name.encoding.name, Encoding.name_list.include?("internal")]
encoding = Encoding::UTF_8
name = encoding._dump(-1)
p [name == encoding.name, name.frozen?, name.encoding, Encoding._load(name).equal?(name)]
dump = Marshal.dump([encoding, Encoding::BINARY, encoding])
loaded = Marshal.load(dump)
p [dump.bytes, loaded.map { |v| [v.class, v.to_s] }, loaded.first.equal?(loaded.last)]
["\xc2", "\xc2a", "\xf1\x80\xff", "\xff", "\x00\xd8A\x00".b.force_encoding("UTF-16LE")].each do |s|
  begin
    s.encode("US-ASCII")
  rescue Encoding::InvalidByteSequenceError => e
    p [e.message, e.source_encoding.name, e.destination_encoding.name, e.error_bytes.bytes,
       e.readagain_bytes&.bytes, e.incomplete_input?, e.error_bytes.encoding.name]
  end
end
["\u3042", "\u3042".encode("EUC-JP"), "\xff".b].each do |s|
  begin
    s.encode("US-ASCII")
  rescue Encoding::UndefinedConversionError => e
    p [e.message, e.source_encoding_name, e.destination_encoding_name, e.error_char.encoding.name, e.error_char.bytes]
  end
end
conversion = Encoding::Converter.new("ASCII-8BIT", "US-ASCII", undef: :replace)
p [conversion.convpath.map { |step| step.map(&:name) }, conversion.convert("a\xffb".b)]
conversion = Encoding::Converter.new("UTF-8", "US-ASCII", invalid: :replace)
p [conversion.convert("a\xC2"), conversion.finish]
left = "".dup.force_encoding("UTF-8")
["UTF-32LE", "ISO-2022-JP", "US-ASCII"].each do |encoding|
  right = "abc".dup.force_encoding(encoding)
  p [right.ascii_only?, Encoding.compatible?(left, right)&.name]
end
pattern = Regexp.new("\xa4\xa2".b.force_encoding("EUC-JP"))
ascii = "hello".dup.force_encoding("UTF-8")
p [Encoding.compatible?(pattern, ascii)&.name, Encoding.compatible?(ascii, pattern)&.name]
p [Encoding.compatible?(Encoding::EUC_JP, ascii)&.name, Encoding.compatible?(ascii, Encoding::EUC_JP)&.name]
["\xff".b, "\u3042", "\u3042".encode("EUC-JP")].each do |name|
  p Encoding.compatible?(name.to_sym, :abc)&.name
end
old = ENV["LC_ALL"]
mapping = Encoding.locale_charmap
begin
  ENV["LC_ALL"] = "C"
  p Encoding.locale_charmap == mapping
  puts IO.popen([RbConfig.ruby, "-e", 'p [Encoding.locale_charmap, Encoding.default_external.name, Encoding.find("filesystem").name]'], &:read)
ensure
  ENV["LC_ALL"] = old
end
external, internal = Encoding.default_external, Encoding.default_internal
begin
  Encoding.default_external = "ISO-8859-1"
  Encoding.default_internal = "Shift_JIS"
  %w[external filesystem internal].each do |name|
    p [name, Encoding.aliases[name], Encoding.find(name).names.include?(name)]
  end
ensure
  Encoding.default_external, Encoding.default_internal = external, internal
end
