# jwt: HS256 encode/decode (deterministic token), exp verification, tampering detection
require "jwt"
k = "secret"
t = JWT.encode({ "sub" => "1", "n" => 2 }, k, "HS256")
p t
p JWT.decode(t, k, true, algorithm: "HS256")
begin
  JWT.decode(t + "x", k, true, algorithm: "HS256")
rescue JWT::VerificationError, JWT::DecodeError => e
  p e.class
end
old = JWT.encode({ "exp" => 1 }, k, "HS256")
begin
  JWT.decode(old, k, true, algorithm: "HS256")
rescue JWT::ExpiredSignature => e
  p e.class
end
p JWT.decode(JWT.encode({ "a" => 1 }, nil, "none"), nil, false)
