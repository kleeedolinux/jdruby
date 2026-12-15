# Reference output for cipher_check.rb (Python `cryptography` on the box).
from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes
from cryptography.hazmat.primitives import padding

key = bytes(range(32))
iv16 = bytes(range(100, 116))
iv12 = bytes(range(200, 212))
pt = b"The quick brown fox jumps over the lazy dog. " * 3
for kl in (16, 24, 32):
    k = key[:kl]
    for m in ("cbc", "ctr", "ecb"):
        mode = {"cbc": modes.CBC(iv16), "ctr": modes.CTR(iv16), "ecb": modes.ECB()}[m]
        data = pt
        if m != "ctr":
            p = padding.PKCS7(128).padder()
            data = p.update(pt) + p.finalize()
        e = Cipher(algorithms.AES(k), mode).encryptor()
        ct = e.update(data) + e.finalize()
        print(f"{kl*8}-{m} {ct.hex()} true")
    for iv in (iv12, iv16):
        e = Cipher(algorithms.AES(k), modes.GCM(iv)).encryptor()
        e.authenticate_additional_data(b"hdr")
        ct = e.update(pt) + e.finalize()
        print(f"{kl*8}-gcm-iv{len(iv)} {ct.hex()} {e.tag.hex()} true rejected")
