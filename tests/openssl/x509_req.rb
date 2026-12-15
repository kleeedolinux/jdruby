# Differential: X509::Request (PKCS#10) build / sign / parse / verify.
require "openssl"
require_relative "_fixtures"

ec = OpenSSL::PKey.read(EC_PEM)
rsa = OpenSSL::PKey::RSA.new(RSA_PEM)
[[ec, "SHA256"], [rsa, "SHA256"], [rsa, "SHA384"]].each do |key, dg|
  r = OpenSSL::X509::Request.new
  r.version = 0
  r.subject = OpenSSL::X509::Name.parse("/C=US/O=Example/CN=csr.example.com")
  r.public_key = key
  ext = OpenSSL::X509::ExtensionFactory.new.create_extension("subjectAltName", "DNS:csr.example.com,DNS:www.csr.example.com")
  r.add_attribute(OpenSSL::X509::Attribute.new("extReq", OpenSSL::ASN1::Set([OpenSSL::ASN1::Sequence([ext])])))
  r.sign(key, dg)
  pem = r.to_pem
  q = OpenSSL::X509::Request.new(pem)
  p q.version, q.subject.to_s, q.signature_algorithm, q.public_key.public_to_der == key.public_to_der
  other = begin
    q.verify(key.equal?(ec) ? rsa : ec)
  rescue OpenSSL::X509::RequestError => e
    e.message[/wrong public key type/] ? :wrong_type : e.class
  end
  p q.verify(key), other, q.attributes.map(&:oid), q.to_der == r.to_der
  p pem.lines.first
  tampered = q.to_der.b
  tampered.setbyte(40, tampered.getbyte(40) ^ 1)
  begin
    t = OpenSSL::X509::Request.new(tampered)
    p t.verify(key)
  rescue OpenSSL::X509::RequestError
    p :parse_error
  end
end
