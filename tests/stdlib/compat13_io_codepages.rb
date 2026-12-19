# Every byte in single-byte encodings with an installed UTF-8 converter.
# Compare both the Unicode output and the round trip for assigned bytes.
require "zlib"

Encoding.list.each do |enc|
  next unless enc.name.match?(/\A(?:IBM|CP8|CP7|mac|KOI|TIS|ISO-8859|Windows-(?!31J))/)
  begin
    Encoding::Converter.search_convpath(enc, "UTF-8")
  rescue Encoding::ConverterNotFoundError
    p [enc.name, :missing]
    next
  end
  source = (0..255).to_a.pack("C*").force_encoding(enc)
  unicode = source.encode("UTF-8", undef: :replace)
  assigned = source.encode("UTF-8", undef: :replace, replace: "")
  bytes = assigned.encode(enc)
  p [enc.name, Zlib.crc32(unicode), Zlib.crc32(bytes), bytes.encode("UTF-8") == assigned]
end

["\x81".b.force_encoding("Windows-1252"), "\xa5".b.force_encoding("ISO-8859-3")].each do |c|
  begin
    c.encode("UTF-8")
  rescue Encoding::UndefinedConversionError => e
    p [e.message, e.error_char.bytes, e.source_encoding.name, e.destination_encoding.name]
  end
end
