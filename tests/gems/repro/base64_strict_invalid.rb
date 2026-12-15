# activesupport message_encryptor_test test_invalid_base64_argument. CRuby: ArgumentError x2
require "base64"
["jrcc<!--esi-->rkls<!--esx-->tyx9", "jrcc"].each_with_index do |s, i|
  begin
    r = i == 0 ? Base64.strict_decode64(s) : s.unpack1("m0")
    p [:no_error, r] unless i == 1
    p :ok_decoded if i == 1
  rescue ArgumentError => e
    p e.class
  end
end
begin
  "ab<!".unpack1("m0")
  p :no_error
rescue ArgumentError => e
  p e.class
end
