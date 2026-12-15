# jwt with asymmetric keys (RS256/RS384/PS256/ES256/ES384, JWK export/import) on the fixed keys
# of tests/openssl/_fixtures.rb. Reference: SMOKE=... REF=/usr/bin/ruby tools/gemtest.sh jwt
# (the 4.0 reference has no openssl). RS* signatures are deterministic: tokens printed;
# PS*/ES* are randomized: only verification results printed.
require "jwt"
require_relative "../openssl/_fixtures"
rsa = OpenSSL::PKey.read(RSA2048_PEM)
ec = OpenSSL::PKey.read(EC_PEM)
ec384 = OpenSSL::PKey.read(EC384_PEM)
payload = { "sub" => "42", "name" => "jd", "iat" => 1_700_000_000 }
%w[RS256 RS384 RS512].each do |alg|
  t = JWT.encode(payload, rsa, alg)
  p [alg, OpenSSL::Digest.hexdigest("SHA256", t)[0, 16], JWT.decode(t, rsa.public_key, true, algorithm: alg)[0].to_a]
end
%w[PS256 PS384].each do |alg|
  t = JWT.encode(payload, rsa, alg)
  p [alg, JWT.decode(t, rsa.public_key, true, algorithm: alg)[1].to_a]
end
[[ec, "ES256"], [ec384, "ES384"]].each do |k, alg|
  t = JWT.encode(payload, k, alg)
  p [alg, JWT.decode(t, k, true, algorithm: alg)[0]["sub"], t.split(".").last.size]
  begin
    JWT.decode(t, OpenSSL::PKey::EC.generate(k.group.curve_name), true, algorithm: alg)
  rescue JWT::VerificationError => e
    p e.class
  end
end
begin
  JWT.decode(JWT.encode(payload, rsa, "RS256"), OpenSSL::PKey::RSA.new(1024).public_key, true, algorithm: "RS256")
rescue JWT::VerificationError => e
  p e.class
end
if defined?(JWT::JWK)
  [rsa, ec].each do |k|
    jwk = JWT::JWK.new(k)
    exp = jwk.export
    p exp.keys.sort, exp[:kty], exp[:kid]
    imp = JWT::JWK.import(exp)
    p imp.public_key.public_to_der == k.public_to_der
    t = JWT.encode(payload, k, k.is_a?(OpenSSL::PKey::RSA) ? "RS256" : "ES256", kid: jwk.kid)
    jwks = { keys: [exp] }
    p JWT.decode(t, nil, true, algorithms: %w[RS256 ES256], jwks: jwks)[0]["name"]
  end
end
