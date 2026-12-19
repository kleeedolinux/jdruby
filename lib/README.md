# jdruby's Ruby library

jdruby runs CRuby 4.0.9's pure-Ruby standard library unmodified. This directory holds
only jdruby's own replacements and Ruby-source core parts.

## Load path (crates/jdruby-core/src/misc.rs `default_load_path`)

1. `$JDRUBY_LIB` (':'-separated), for development;
2. installed libraries under `<prefix>/lib/jdruby/{site,jdruby,jdruby-ext,4.0}`
   and native extensions under `<bindir>/jdruby-ext`;
3. development layout: this repo's `lib/` and `<repo>/../stdlib-4.0`.

Our files always come before the reference copy. `tools/stdlib_sync.sh [dest]` copies
the reference's `lib/ruby/4.0.0/**/*.rb` (without the arch dir and `rbconfig.rb`), the
`lib/` of every bundled gem (jdruby does not boot RubyGems, so bundled gems such as
`base64`, `ostruct`, `logger`, `minitest` are merged in without overwriting the stdlib)
and `pathname_builtin.rb` from the CRuby source tree into `~/jdruby/stdlib-4.0`.

## C extensions

A C-extension feature `foo.so` is provided natively by jdruby-core and registered in
`vm().builtin_features` under the key `"foo.so"` (strscan.rs, zlib.rs, conc.rs
`monitor.so`). `Kernel#require` (kernel.rs `k_require`) maps `require "foo.so"`, and a
bare `require "foo"` with no `foo.rb` on the load path, to that entry and records
`"foo.so"` in `$LOADED_FEATURES`. The reference's Ruby wrapper (e.g. `monitor.rb`)
is then loaded unmodified from the stdlib copy. Where the Ruby API of an extension is
large, the native part is small and the API is Ruby here (`zlib.rb` on `Zlib::Native`).

## Security differences from CRuby/OpenSSL

`openssl` here is Rust (RustCrypto, rustls) plus Ruby (`lib/openssl*.rb`), not
libssl. These differences are deliberate (decided by main) and covered by
`tests/openssl/` (`negative.rb`, `x509_verify.rb`, `tls_negative.rb`, `fuzz_asn1.rb`):

- **AEAD tags**: decryption with a tag shorter than 12 bytes set via `auth_tag=` fails
  (`Cipher#final` raises `CipherError`, `lib/openssl.rb`) for GCM and ChaCha20-Poly1305 (OpenSSL accepts 1..16 bytes; short tags make forgery cheap).
- **Hostname verification**: a wildcard is accepted only as the whole left-most label
  (`*.example.com`); `a*.example.com`, `*.*.example.com` and `a.*.example.com` never match; a wildcard
  matches exactly one label (`*.example.com` does not match `a.b.example.com`).
- **No CN fallback when a SAN exists**: if the certificate has a subjectAltName with
  DNS/IP entries, the subject CN is never used for hostname matching.
- **Trust roots**: an explicit `ca_file` or `cert_store` is the whole trust set:
  it never falls back to the built-in roots; an empty or unreadable `ca_file` raises
  `OpenSSL::SSL::SSLError` instead of silently trusting nothing or everything.
- **Chain checks**: issuers must be CA (basicConstraints CA:TRUE, keyCertSign when
  keyUsage present) and pathLenConstraint is enforced (errors 79 / 25, as OpenSSL).
- **ASN.1 parser limits** (`lib/openssl/asn1.rb`): nesting depth at most 128
  (`MAX_DEPTH`), tag numbers at most 0xffffff, lengths must fit in the input; all
  malformed input raises `OpenSSL::ASN1::ASN1Error` (a StandardError), never a crash.
- **PBES2 (encrypted PKCS#8)**: PBKDF2 iteration count must be 1..10,000,000 when
  reading a key (`lib/openssl/pkey.rb`), so a hostile key file cannot pin the CPU.
- **RSA PKCS#1 v1.5 decryption**: done in constant-time Rust (`rsa` crate, blinded);
  any padding failure raises `RSAError "padding check failed"` with one uniform
  message. OpenSSL 3.2+ instead performs implicit rejection (returns a synthetic random
  plaintext); code that relies on that behaviour will see an exception here.
- **CBC unpadding** (`Cipher#final`, `lib/openssl.rb`) examines all 16 bytes of the last
  block with masks, no early exit (same results as OpenSSL, `tests/openssl/cbc_padding.rb`).
  `KDF.scrypt` keeps its bounds (N power of 2, r*p < 2^30, 128*r*N <= 1 GiB).
- `Random.urandom` / `SecureRandom` always read getrandom(2); `srand` never affects them.

## Files

- `rbconfig.rb`: RbConfig with jdruby's own values (`arch` = `<cpu>-jdruby`, so
  RubyGems does not pick CRuby's precompiled native gems).
- `timeout.rb`: Timeout without a watcher thread (deadline enforced by blocking calls).
- `zlib.rb`: Zlib API over the system libz.
- `jdruby/pathname.rb`: core Pathname (autoloaded), `<=>` and `sub` from pathname.c.
- `jdruby/socket_so.rb`: the C-level classes of ext/socket (BasicSocket, Socket, TCPSocket,
  TCPServer, UDPSocket, UNIXSocket/Server, Addrinfo, Socket::Option) over the syscall
  primitives of module `JDSock` (crates/jdruby-core/src/socket.rs); "socket.so" loads it, the
  reference's socket.rb is loaded on top.
- `openssl.rb`: OpenSSL subset (Digest, HMAC, Random, PKCS5/KDF.pbkdf2_hmac, SSL::SSLSocket
  client on rustls with webpki roots; Cipher AES-128/192/256 GCM/CBC/CTR/ECB on an own
  pure-Rust AES in openssl.rs `mod aes`, cross-checked with Python `cryptography` by
  tests/gems/repro/cipher_check.{rb,py}; ChaCha20-Poly1305, KDF.scrypt/hkdf). SSL is client
  and server (SSLServer, SSLSocket#accept: rustls ServerConnection, cert chain + PKCS#8 key;
  client trust anchors from ca_file / ca_path / a non-default cert_store, else webpki roots).
- `openssl/asn1.rb`: OpenSSL::BN (over Integer) and OpenSSL::ASN1 (DER encode/decode, OID table).
- `openssl/pkey.rb`: PKey::RSA (Integer#pow; PKCS#1 v1.5, PSS, OAEP; generate via
  `OpenSSL::JDPK.prime`), PKey::EC P-256/P-384 (ECDSA, ECDH) and Ed25519 on RustCrypto
  primitives in `crates/jdruby-core/src/openssl_pk.rs` (`OpenSSL::JDPK`); PEM/DER in PKCS#1,
  SEC1, PKCS#8 (also PBES2-encrypted), SPKI and legacy encrypted PEM. No DSA / DH.
- `openssl/x509.rb`: X509 Name, Extension(+Factory), Certificate (parse, build, sign,
  verify), Store/StoreContext (chain building, validity, callbacks). No CRL / Request.
  Differential tests: tests/openssl/*.rb against /usr/bin/ruby (the 4.0 reference has no
  openssl): `bash tests/openssl/_diff.sh <jdruby>`, TLS interop `bash tests/openssl/_cross.sh <jdruby>`.
- `mkmf.rb`: the reference's mkmf.rb loaded unmodified over jdruby's RbConfig, plus a
  `TRY_LINK` that links conftest programs against a stub library of the rb_* symbols the
  running jdruby exports (built once per binary next to it); extensions themselves link
  nothing. Also boots RubyGems for extconf.rb (CRuby does that before any script).
- `rbconfig.rb` carries the toolchain keys mkmf reads (gcc, -fPIC, LIBRUBYARG empty, hdrdir =
  `<prefix>/include/jdruby` or the checkout's `include/`).
- On GNU/Linux Cargo builds `jdruby-ext/etc.so` next to the executable.
  Copy the directory with the binary or install it in `<prefix>/lib/jdruby/`.
  The extension reads POSIX constants from the target headers. NSS lookups,
  system queries and the Ruby wrappers in `jdruby/etc.rb` are shared with
  self-contained binaries. Without the extension the VM uses a smaller set
  of Linux configuration keys.
- `fcntl.rb` (std12): the Fcntl constants (Linux values, = CRuby 4.0 Fcntl 1.3.0); IO#fcntl
  itself is native (io.rs).
- `jdruby/gems/specifications/default/prism-1.8.2.gemspec` (std12): default-gem spec for the
  stdlib prism, so `require "prism"` activates the newest installed prism gem first (no mix of
  stdlib prism.rb with a gem's prism.so / translation/ripper.rb).

Native features in jdruby-core (no .rb in lib/): `digest.so` + `digest/{md5,sha1,sha2,rmd160,
bubblebabble}.so` (digest.rs, RustCrypto), `psych.so` (psych.rs: yaml-rust2 event parser +
own block emitter under the reference psych/*.rb, which tools/stdlib_sync.sh copies from the
CRuby source because the reference box has no libyaml), `io/wait.so`, `io/nonblock.so`.
The reference's C extensions json, date_core and bigdecimal are compiled by
tools/stdlib_sync.sh into the stdlib dir (tests/capi/ext.sh) and loaded through jdruby-capi.

- `objspace.rb` and `objspace/trace.rb` load the native `objspace.so` feature in
  `jdruby-core`. It tracks allocation sites through JDGC, walks Ruby object references
  and exports JSON heap dumps. Memory sizes approximate CRuby's 64-bit slot sizes.
  JDGC has a different set of internal objects and roots. Allocations in compiled
  frames already running when tracing starts may bypass the allocation hook.
- `coverage.rb` measures lines, one-shot lines, branches, and method calls in
  files compiled after `Coverage.setup` or `Coverage.start`. Pass `eval: true`
  to include evaluated source. The interpreter and baseline compiler share
  the counters. `Coverage.line_stub` compiles a file without executing it.
- `io/console.rb` and `ripper.rb` stand in for CRuby C extensions.
  io/console drives stty(1). ripper is Prism::Translation::Ripper when prism loads
  (taken from the same prism copy as the loaded prism.rb), else it raises NotImplementedError
  from every parse entry point.
