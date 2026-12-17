# cpx3: regexp/subject encoding matrix (match?, =~, sub). jdruby differs from CRuby 4.0.9 in the
# fixed-encoding rows (no CompatibilityError, no "historical binary regexp" warning): compat lane.
subjects = ["abc", "héllo", "abc".b, "\xff\xfeabc".b, "abc".encode("UTF-16LE"), "abc".encode("EUC-JP"), "\xA4\xA2".dup.force_encoding("EUC-JP"),
            "abc".dup.force_encoding("US-ASCII"), "café".encode("ISO-8859-1"), "abc".encode("Windows-31J"), "\xff".dup.force_encoding("UTF-8")]
regexps = [/b/, /é/, /b/n, /b/u, /b/e, /b/s, Regexp.new("b".encode("EUC-JP")), Regexp.new("\xA4\xA2".dup.force_encoding("EUC-JP")), /[[:alpha:]]+/, /\xff/n, /\w\z/i]
regexps.each do |r|
  row = subjects.map do |s|
    begin
      [r.match?(s), (s =~ r), s.sub(r, "_").bytesize]
    rescue => e
      "#{e.class}: #{e.message}"
    end
  end
  p [r.source.b, r.encoding.to_s, r.fixed_encoding?, row]
end
