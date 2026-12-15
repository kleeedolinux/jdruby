# Robustness: truncated / bit-flipped / hostile DER must raise a StandardError (or parse),
# never hang, crash or escape with a non-StandardError. Deterministic (fixed PRNG seed);
# output is only pass/fail lines so it diffs against the reference.
require "openssl"
require_relative "_fixtures"

rng = Random.new(1234)
inputs = {
  "cert" => OpenSSL::X509::Certificate.new(CA_PEM).to_der,
  "rsa" => OpenSSL::PKey::RSA.new(RSA_PEM).to_der,
  "ec" => OpenSSL::PKey.read(EC_PEM).to_der,
}
parsers = {
  "cert" => ->(d) { OpenSSL::X509::Certificate.new(d) },
  "rsa" => ->(d) { OpenSSL::PKey.read(d) },
  "ec" => ->(d) { OpenSSL::PKey.read(d) },
}
bad = 0
inputs.each do |name, der|
  cases = (0...[der.bytesize, 80].min).map { |n| der.byteslice(0, n) }
  200.times do
    d = der.dup
    1.upto(1 + rng.rand(3)) { i = rng.rand(d.bytesize); d.setbyte(i, d.getbyte(i) ^ (1 << rng.rand(8))) }
    cases << d
  end
  cases.each do |d|
    begin
      parsers[name].(d)
      OpenSSL::ASN1.decode(d)
    rescue StandardError
      nil
    rescue Exception => e # rubocop:disable Lint/RescueException
      bad += 1
      warn "#{name}: #{e.class}"
    end
  end
end
# hostile shapes
hostile = {
  "deep nesting" => ("\x30\x80".b * 5000),
  "deep definite" => (1..3000).reduce("".b) { |s, _| "\x30\x82".b + [s.bytesize].pack("n") + s } [0, 60_000],
  "huge length" => "\x04\x88\xff\xff\xff\xff\xff\xff\xff\xff".b,
  "length past end" => "\x30\x84\x00\x01\x00\x00\x02\x01\x01".b,
  "unterminated indefinite" => "\x30\x80\x02\x01\x01".b,
  "long tag" => "\x1f".b + ("\xff".b * 2000) + "\x01\x00".b,
  "empty" => "".b,
  "bad time" => "\x17\x0d991399999999Z".b,
}
# jdruby rejects these two on purpose (nesting > 128, missing end-of-contents); CRuby
# parses them: only "no crash" is compared.
LENIENT = ["deep nesting", "unterminated indefinite"].freeze
hostile.each do |label, d|
  begin
    OpenSSL::ASN1.decode(d)
    puts "#{label}: #{LENIENT.include?(label) ? 'no crash' : 'parsed'}"
  rescue StandardError
    puts "#{label}: #{LENIENT.include?(label) ? 'no crash' : 'error'}"
  rescue Exception => e # rubocop:disable Lint/RescueException
    puts "#{label}: #{e.class}"
  end
end
puts "non-StandardError escapes: #{bad}"
