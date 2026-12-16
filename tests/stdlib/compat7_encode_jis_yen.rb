# compat7: U+00A5 / U+203E have no Shift_JIS / EUC-JP mapping (as CRuby); Windows-1258 has no
# converter in CRuby.
%w[Shift_JIS EUC-JP Windows-31J].each do |e|
  ["¥", "‾", "\\", "~", "猿"].each do |s|
    begin
      p [e, s.encode(e).bytes]
    rescue => x
      p [e, x.class]
    end
  end
  p "a¥b".encode(e, undef: :replace).bytes
  p "a¥b".encode(e, xml: :text).bytes
end
begin
  "a".encode("Windows-1258")
rescue => x
  p x.class
end
begin
  "a".force_encoding("Windows-1258").encode("UTF-8")
rescue => x
  p x.class
end
