# activesupport multibyte_chars_test aborts the whole process (Rust panic, string.rs
# "index out of bounds: the len is 0 but the index is 0") in
# test_rjust_should_raise_argument_errors_on_bad_arguments: `@chars.rjust` with NO arguments
# reaching String#rjust through Chars#method_missing (public_send / send with zero args).
# CRuby: [:rjust, ArgumentError] x2, [:ljust, ArgumentError], [:center, ArgumentError]
begin
  "abc".rjust
rescue ArgumentError => e
  p [:rjust, e.class]
end
%i[rjust ljust center].each do |m|
  "abc".public_send(m)
rescue ArgumentError => e
  p [m, e.class]
end
