# EUC-JP JIS X 0212 characters (CRuby's EUC-JP has them), never in ISO-2022-JP
p "é".encode("EUC-JP").bytes, "ü".encode("EUC-JP").bytes, "é".encode("eucJP-ms").bytes
p "é".encode("EUC-JP").encode("UTF-8")
p "aé".encode("ISO-2022-JP", undef: :replace).bytes
p(("é".encode("ISO-2022-JP") rescue $!.class))
p(("é".encode("CP51932") rescue $!.class))
p "あé".encode("EUC-JP").bytes
