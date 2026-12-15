# UTF-16 strings vs Regexp / split (activesupport blank_test 1 F, activestorage
# disk_service_test 1 F). CRuby 4.0 output in comments.
s = "abc".encode("UTF-16LE")
p((/\A[[:space:]]*\z/.match?(s) rescue $!.class))            # Encoding::CompatibilityError
re = Regexp.new("\\A[[:space:]]*\\z".encode("UTF-16LE")) rescue p($!.class)
p((Regexp.new("[[:space:]]".encode("UTF-16BE")) rescue $!.class))  # Regexp? (or error)
p((s.split("/") rescue $!.class))                             # Encoding::CompatibilityError
b = "\x00 ".dup.force_encoding("UTF-16BE")
p b.valid_encoding?, (b.strip rescue $!.class)
p((Regexp.new("\\A[[:space:]]*\\z".encode("UTF-16BE"), Regexp::FIXEDENCODING).match?(b) rescue $!.class))
