# Character boundaries, conversion state and error metadata.
def transcode_probe(*names)
  p [*names, yield]
rescue Encoding::InvalidByteSequenceError => e
  p [*names, e.message, e.error_bytes.bytes, e.readagain_bytes&.bytes, e.incomplete_input?]
rescue Encoding::UndefinedConversionError => e
  p [*names, e.message, e.source_encoding_name, e.destination_encoding_name, e.error_char.bytes]
end

%w[UTF-16 UTF-32 CESU-8 ISO-2022-JP stateless-ISO-2022-JP].each do |enc|
  transcode_probe(:empty, enc) { ["".encode(enc).bytes, Encoding::Converter.new("UTF-8", enc).finish.bytes] }
  transcode_probe(:whole, enc) do
    s = "A日本B".encode(enc)
    [s.bytes, s.length, s.valid_encoding?, s.encode("UTF-8")]
  end
  transcode_probe(:stream, enc) do
    input = Encoding::Converter.new(enc, "UTF-8")
    output = Encoding::Converter.new("UTF-8", enc)
    converted = %w[A 日 日 B 日].map { |s| output.convert(s).bytes } << output.finish.bytes
    data = "A日B".encode(enc)
    pieces = enc == "CESU-8" ? data.chars : data.each_byte.map(&:chr)
    [pieces.map { |s| input.convert(s).bytes }, input.finish.bytes, converted]
  end
end

%w[ed eda0 eda080 eda080ed eda080edb0 eda080edb080 edb080 eda08020 f09f9881 c281 e280 e28080].each do |hex|
  str = [hex].pack("H*").force_encoding("CESU-8")
  transcode_probe(:cesu, hex) { [str.valid_encoding?, str.length, str.chars.map(&:bytesize), (str.ord rescue nil)] }
  transcode_probe(:cesu_decode, hex) { str.encode("UTF-8").codepoints }
end
transcode_probe(:cesu) { "🌈".encode("CESU-8").bytes }
%w[1b 1b24 1b2442 1b244241 1b24424142 1b24404142 1b284921 1b284a5c7e 1b2843 8e ff].each do |hex|
  transcode_probe(:iso, hex) { [hex].pack("H*").force_encoding("ISO-2022-JP").encode("UTF-8").bytes }
end
%w[UTF-16 UTF-32].each do |enc|
  %w[00 0041 00000041 11223344 fffe feff0041 fffe4100].each do |hex|
    transcode_probe(:bom, enc, hex) { [hex].pack("H*").force_encoding(enc).encode("UTF-8").bytes }
  end
end
%w[Windows-1252 macGreek IBM037 Windows-31J Shift_JIS ISO-2022-JP stateless-ISO-2022-JP].each do |enc|
  transcode_probe(:undef, enc) { "🌈".encode(enc).bytes }
  transcode_probe(:undef_stream, enc) { Encoding::Converter.new("UTF-8", enc).convert("🌈").bytes }
end
%w[ISO-2022-JP stateless-ISO-2022-JP].each do |enc|
  transcode_probe(:replace, enc) { "A日ｶﾞé🌈B".encode(enc, undef: :replace, replace: "*").bytes }
  transcode_probe(:missing_kana, enc) { "ｱ".encode(enc).bytes }
end
