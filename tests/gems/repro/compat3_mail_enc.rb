require 'mail'
p Mail::Encodings.value_decode("=?UTF-16?B?MEIwRDBGMEgwSg==?=") rescue p $!
p Mail::Encodings.value_decode("=?UTF-32?B?AAAwQgAAMEQAADBGAAAwSAAAMEo=?=") rescue p $!
p Mail::Encodings.value_decode("ISO-2022-JP =?iso-2022-jp?B?GyRCJCQkPSRLITwkXiRrJEskSyE8JDgkJyQkJFQhPBsoQg==?=") rescue p $!
e = Mail::Encodings.get_encoding(:quoted_printable).encode('something_with_underscores')
p e, e.unpack("M")
p ["something_with_underscores"].pack("M")
p "\x30\x42".dup.force_encoding("UTF-16").encode("UTF-8") rescue p $!
p "\x30\x42".dup.force_encoding("UTF-16BE").encode("UTF-8") rescue p $!
p "\e$B$$\e(B".dup.force_encoding("ISO-2022-JP").encode("UTF-8") rescue p $!
p Encoding.find("UTF-16").dummy?, Encoding.find("ISO-2022-JP").dummy?
