//! TLS client for OpenSSL::SSL::SSLSocket (lib/openssl.rb) on rustls (ring
//! provider, Mozilla roots from webpki-roots). Module JDTLS: handles over the fd
//! of a connected socket; waits go through the green-thread scheduler.
use crate::util::*;
use jdruby_runtime::*;
use rustls::pki_types::ServerName;
use std::io::{Read, Write};
use std::sync::Arc;

/// fd, body bytes left in the current TLS record, header bytes seen, header.
/// Reads never cross a record boundary (OpenSSL's default, read_ahead off): records that
/// follow stay in the kernel, so select/epoll on the socket still report it readable
/// (nio4r ssl_socket_spec: application data right behind the TLS 1.2 Finished).
struct FdIo(i32, usize, usize, [u8; 5]);
impl FdIo {
    fn new(fd: i32) -> FdIo {
        FdIo(fd, 0, 0, [0; 5])
    }
}
impl Read for FdIo {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        loop {
            let want = if self.1 > 0 { self.1 } else { 5 - self.2 }.min(b.len());
            let n = unsafe { libc::read(self.0, b.as_mut_ptr() as *mut _, want) };
            if n >= 0 {
                let n = n as usize;
                if self.1 > 0 {
                    self.1 -= n;
                } else {
                    self.3[self.2..self.2 + n].copy_from_slice(&b[..n]);
                    self.2 += n;
                    if self.2 == 5 {
                        self.1 = u16::from_be_bytes([self.3[3], self.3[4]]) as usize;
                        self.2 = 0;
                    }
                }
                return Ok(n);
            }
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
    }
}
impl Write for FdIo {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        loop {
            let n = unsafe { libc::send(self.0, b.as_ptr() as *const _, b.len(), libc::MSG_NOSIGNAL | libc::MSG_DONTWAIT) };
            if n >= 0 {
                return Ok(n as usize);
            }
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            if e.kind() == std::io::ErrorKind::WouldBlock {
                crate::sys::wait_fd_sched(self.0, libc::POLLOUT, -1);
                continue;
            }
            return Err(e);
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[derive(Debug)]
struct NoVerify(Arc<rustls::crypto::CryptoProvider>);
impl rustls::client::danger::ServerCertVerifier for NoVerify {
    fn verify_server_cert(&self, _: &rustls::pki_types::CertificateDer<'_>, _: &[rustls::pki_types::CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: rustls::pki_types::UnixTime) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &rustls::pki_types::CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &rustls::pki_types::CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// verify_mode VERIFY_PEER on webpki with OpenSSL's differences (compat5):
/// verify_hostname false accepts a name mismatch (chain still checked), and a peer
/// certificate that is itself in the trust store is accepted although it is a CA
/// certificate (OpenSSL finds it as a trusted anchor; webpki: CaUsedAsEndEntity).
#[derive(Debug)]
struct OsslVerify {
    inner: Arc<rustls::client::WebPkiServerVerifier>,
    check_name: bool,
    trusted: Vec<Vec<u8>>,
}
impl rustls::client::danger::ServerCertVerifier for OsslVerify {
    fn verify_server_cert(&self, e: &rustls::pki_types::CertificateDer<'_>, i: &[rustls::pki_types::CertificateDer<'_>], n: &ServerName<'_>, o: &[u8], t: rustls::pki_types::UnixTime) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        use rustls::CertificateError as C;
        match self.inner.verify_server_cert(e, i, n, o, t) {
            Err(rustls::Error::InvalidCertificate(C::NotValidForName | C::NotValidForNameContext { .. })) if !self.check_name => Ok(rustls::client::danger::ServerCertVerified::assertion()),
            // (with verify_hostname true this case still fails: no name check without webpki)
            Err(rustls::Error::InvalidCertificate(C::Other(ref x))) if !self.check_name && format!("{:?}", x).contains("CaUsedAsEndEntity") && self.trusted.iter().any(|d| d.as_slice() == e.as_ref()) => {
                Ok(rustls::client::danger::ServerCertVerified::assertion())
            }
            r => r,
        }
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &rustls::pki_types::CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls12_signature(m, c, d)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &rustls::pki_types::CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls13_signature(m, c, d)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

struct Tls {
    conn: rustls::Connection,
    io: FdIo,
    eof: bool,
}
impl Payload for Tls {}

fn ssl_error(th: &mut Thread, msg: String) -> Exc {
    let o = define_module("OpenSSL");
    let s = const_get_own(o, intern("SSL")).unwrap_or(o);
    let c = const_get_own(s, intern("SSLError")).unwrap_or(vm().c.runtime_error);
    raise_value(th, exc_new(c, &msg))
}
fn tls(th: &mut Thread, v: Value) -> R<&'static mut Tls> {
    typed::<Tls>(v).ok_or_else(|| th.type_error("not a TLS handle"))
}

fn der_list(th: &mut Thread, v: Value) -> R<Vec<Vec<u8>>> {
    if v.is_nil() {
        return Ok(vec![]);
    }
    let mut out = vec![];
    for x in ary_ref(v).iter() {
        if !is_string(*x) {
            return Err(th.type_error("expected an Array of DER Strings"));
        }
        out.push(str_bytes(*x).to_vec());
    }
    Ok(out)
}
fn alpn_list(th: &mut Thread, v: Value) -> R<Vec<Vec<u8>>> {
    der_list(th, v)
}

/// [lo, hi] protocol range (SSLContext#min_version/max_version) -> rustls versions
/// (only TLS 1.2 and 1.3 exist here); nil/absent = both.
fn proto_versions(th: &mut Thread, v: Option<Value>) -> R<Vec<&'static rustls::SupportedProtocolVersion>> {
    let (lo, hi) = match v {
        Some(v) if !v.is_nil() => {
            let r = der_list_ints(th, v)?;
            (r.0, r.1)
        }
        _ => (0, 0xffff),
    };
    let mut out = Vec::new();
    if lo <= 0x304 && hi >= 0x304 {
        out.push(&rustls::version::TLS13);
    }
    if lo <= 0x303 && hi >= 0x303 {
        out.push(&rustls::version::TLS12);
    }
    if out.is_empty() {
        return Err(ssl_error(th, "SSL_CTX_set_max_proto_version: no protocols available".into()));
    }
    Ok(out)
}
fn der_list_ints(th: &mut Thread, v: Value) -> R<(i64, i64)> {
    let a: Vec<Value> = if is_array(v) { ary_ref(v).iter().copied().collect() } else { vec![] };
    if a.len() != 2 {
        return Err(th.arg_error("protocol range must be [min, max]".to_string()));
    }
    Ok((expect_int(th, a[0])?, expect_int(th, a[1])?))
}
/// JDTLS.new(fd, hostname, verify, roots(Array of DER | nil), alpn(Array | nil)) -> handle
/// roots nil: the Mozilla roots of webpki-roots
fn t_new(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 5, 8)?;
    let fd = expect_int(th, a[0])? as i32;
    let host = if a[1].is_nil() { "localhost".to_string() } else { expect_string(th, a[1])? };
    let verify = a[2].truthy();
    let extra = der_list(th, a[3])?;
    let alpn = alpn_list(th, a[4])?;
    let vers = proto_versions(th, a.get(6).copied())?;
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(provider.clone()).with_protocol_versions(&vers).map_err(|e| ssl_error(th, e.to_string()))?;
    let cfg = if verify {
        let mut roots = rustls::RootCertStore::empty();
        if a[3].is_nil() {
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        }
        for d in &extra {
            let _ = roots.add(rustls::pki_types::CertificateDer::from(d.clone()));
        }
        // 6th arg: verify_hostname (default true)
        let check_name = !a.get(5).is_some_and(|v| !v.truthy());
        let inner = rustls::client::WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone()).build().map_err(|e| ssl_error(th, e.to_string()))?;
        builder.dangerous().with_custom_certificate_verifier(Arc::new(OsslVerify { inner, check_name, trusted: extra }))
    } else {
        builder.dangerous().with_custom_certificate_verifier(Arc::new(NoVerify(provider)))
    };
    // 8th arg: [chain DERs, PKCS#8 key DER] from SSLContext#cert/#key = client certificate
    let cfg = match a.get(7).copied().filter(|v| !v.is_nil()) {
        Some(cc) if is_array(cc) && ary_ref(cc).len() == 2 && is_string(ary_ref(cc)[1]) => {
            let (c0, k0) = (ary_ref(cc)[0], ary_ref(cc)[1]);
            let chain: Vec<_> = der_list(th, c0)?.into_iter().map(rustls::pki_types::CertificateDer::from).collect();
            let key = rustls::pki_types::PrivateKeyDer::Pkcs8(rustls::pki_types::PrivatePkcs8KeyDer::from(str_bytes(k0).to_vec()));
            cfg.with_client_auth_cert(chain, key).map_err(|e| ssl_error(th, format!("SSL_CTX_use_PrivateKey: {}", e)))?
        }
        _ => cfg.with_no_client_auth(),
    };
    let mut cfg = cfg;
    cfg.alpn_protocols = alpn;
    let name = ServerName::try_from(host.clone()).map_err(|e| ssl_error(th, format!("invalid hostname {}: {}", host, e)))?;
    let conn = rustls::ClientConnection::new(Arc::new(cfg), name).map_err(|e| ssl_error(th, e.to_string()))?;
    Ok(typed_new(vm().c.object, Kind::Struct, Box::new(Tls { conn: conn.into(), io: FdIo::new(fd), eof: false })))
}
/// JDTLS.server(fd, chain(Array of DER), key(PKCS#8 DER), alpn(Array | nil)) -> handle
fn t_server(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 4, 5)?;
    let fd = expect_int(th, a[0])? as i32;
    let chain: Vec<_> = der_list(th, a[1])?.into_iter().map(rustls::pki_types::CertificateDer::from).collect();
    if chain.is_empty() {
        return Err(ssl_error(th, "SSL_CTX_use_certificate: no certificate set".into()));
    }
    if !is_string(a[2]) {
        return Err(ssl_error(th, "SSL_CTX_use_PrivateKey: no private key set".into()));
    }
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(rustls::pki_types::PrivatePkcs8KeyDer::from(str_bytes(a[2]).to_vec()));
    let alpn = alpn_list(th, a[3])?;
    let vers = proto_versions(th, a.get(4).copied())?;
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut cfg = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&vers)
        .map_err(|e| ssl_error(th, e.to_string()))?
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .map_err(|e| ssl_error(th, format!("SSL_CTX_use_PrivateKey: {}", e)))?;
    cfg.alpn_protocols = alpn;
    let conn = rustls::ServerConnection::new(Arc::new(cfg)).map_err(|e| ssl_error(th, e.to_string()))?;
    Ok(typed_new(vm().c.object, Kind::Struct, Box::new(Tls { conn: conn.into(), io: FdIo::new(fd), eof: false })))
}
/// JDTLS.peer_certs(h) -> Array of DER | nil
fn t_peer_certs(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let t = tls(th, a[0])?;
    Ok(match t.conn.peer_certificates() {
        Some(cs) => {
            let v: Vec<Value> = cs.iter().map(|c| str_from_vec(c.as_ref().to_vec(), ENC_BINARY)).collect();
            ary_from_slice(&v)
        }
        None => Value::NIL,
    })
}
/// pumps TLS records once in the direction the connection wants; Ok(false) = would block
fn pump(th: &mut Thread, t: &mut Tls, block: bool) -> R<bool> {
    if t.conn.wants_write() {
        while t.conn.wants_write() {
            t.conn.write_tls(&mut t.io).map_err(|e| ssl_error(th, format!("SSL_write: {}", e)))?;
        }
        return Ok(true);
    }
    if t.conn.wants_read() {
        if block {
            crate::sys::wait_fd_th(th, t.io.0, libc::POLLIN, -1)?;
        } else if crate::sys::wait_fd(t.io.0, libc::POLLIN, 0) == 0 {
            return Ok(false);
        }
        let n = t.conn.read_tls(&mut t.io).map_err(|e| ssl_error(th, format!("SSL_read: {}", e)))?;
        if n == 0 {
            t.eof = true;
        }
        t.conn.process_new_packets().map_err(|e| ssl_error(th, format!("SSL_connect returned=1 errno=0 state=error: {}", e)))?;
        return Ok(true);
    }
    Ok(true)
}
/// JDTLS.handshake(h, nonblock) -> true | :wait_readable
fn t_handshake(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let t = tls(th, a[0])?;
    let nb = a[1].truthy();
    while t.conn.is_handshaking() {
        if t.eof {
            return Err(ssl_error(th, "SSL_connect SYSCALL returned=5 errno=0 peeraddr=? state=error: unexpected eof while reading".into()));
        }
        if !pump(th, t, !nb)? {
            return Ok(intern("wait_readable"));
        }
    }
    while t.conn.wants_write() {
        t.conn.write_tls(&mut t.io).map_err(|e| ssl_error(th, e.to_string()))?;
    }
    Ok(Value::TRUE)
}
/// JDTLS.read(h, maxlen, nonblock) -> String | :wait_readable | nil (EOF)
fn t_read(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let t = tls(th, a[0])?;
    let n = expect_int(th, a[1])?.max(0) as usize;
    let nb = a[2].truthy();
    let mut buf = vec![0u8; n.max(1)];
    loop {
        match t.conn.reader().read(&mut buf) {
            Ok(0) => return Ok(Value::NIL),
            Ok(k) => {
                buf.truncate(k);
                return Ok(str_from_vec(buf, ENC_BINARY));
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(Value::NIL),
            Err(e) => return Err(ssl_error(th, e.to_string())),
        }
        if t.eof {
            return Ok(Value::NIL);
        }
        if !pump(th, t, !nb)? {
            return Ok(intern("wait_readable"));
        }
    }
}
/// JDTLS.write(h, data) -> bytes written
/// Writes of `write_nonblock`: EAGAIN is returned (no scheduler wait).
struct FdIoNb(i32);
impl Write for FdIoNb {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        loop {
            let n = unsafe { libc::send(self.0, b.as_ptr() as *const _, b.len(), libc::MSG_NOSIGNAL | libc::MSG_DONTWAIT) };
            if n >= 0 {
                return Ok(n as usize);
            }
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
/// JDTLS.write(h, data, nonblock = false) -> bytes written | :wait_writable (nonblock:
/// TLS records still unsent from before: the data is not taken). compat5: a blocking
/// send(2) on a full socket stopped every green thread (nio4r selectable specs).
fn t_write(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 2, 3)?;
    let t = tls(th, a[0])?;
    if a.get(2).is_some_and(|v| v.truthy()) {
        let fd = t.io.0;
        let mut nb = FdIoNb(fd);
        let flush = |t: &mut Tls, nb: &mut FdIoNb| -> Result<bool, std::io::Error> {
            while t.conn.wants_write() {
                match t.conn.write_tls(nb) {
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(false),
                    Err(e) => return Err(e),
                }
            }
            Ok(true)
        };
        if !flush(t, &mut nb).map_err(|e| ssl_error(th, format!("SSL_write: {}", e)))? {
            return Ok(intern("wait_writable"));
        }
        let d = str_bytes(a[1]).to_vec();
        let n = t.conn.writer().write(&d).map_err(|e| ssl_error(th, e.to_string()))?;
        flush(t, &mut nb).map_err(|e| ssl_error(th, format!("SSL_write: {}", e)))?;
        return Ok(usz(n));
    }
    let d = str_bytes(a[1]).to_vec();
    t.conn.writer().write_all(&d).map_err(|e| ssl_error(th, e.to_string()))?;
    while t.conn.wants_write() {
        t.conn.write_tls(&mut t.io).map_err(|e| ssl_error(th, format!("SSL_write: {}", e)))?;
    }
    Ok(usz(d.len()))
}
fn t_close(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let t = tls(th, a[0])?;
    t.conn.send_close_notify();
    while t.conn.wants_write() {
        if t.conn.write_tls(&mut t.io).is_err() {
            break;
        }
    }
    Ok(Value::NIL)
}
fn t_info(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let t = tls(th, a[0])?;
    let v = match t.conn.protocol_version() {
        Some(rustls::ProtocolVersion::TLSv1_3) => "TLSv1.3",
        Some(rustls::ProtocolVersion::TLSv1_2) => "TLSv1.2",
        _ => "unknown",
    };
    let cs = t.conn.negotiated_cipher_suite().map(|c| format!("{:?}", c.suite())).unwrap_or_default();
    let alpn = t.conn.alpn_protocol().map(|p| str_from_vec(p.to_vec(), ENC_BINARY)).unwrap_or(Value::NIL);
    Ok(ary_from_slice(&[str_from(v), str_from(cs), alpn]))
}

pub fn define(_th: &mut Thread) -> R<()> {
    let m = define_module("JDTLS");
    def_s(m, "new", -1, t_new);
    def_s(m, "server", -1, t_server);
    def_s(m, "peer_certs", 1, t_peer_certs);
    def_s(m, "handshake", 2, t_handshake);
    def_s(m, "read", 3, t_read);
    def_s(m, "write", -1, t_write);
    def_s(m, "close", 1, t_close);
    def_s(m, "info", 1, t_info);
    Ok(())
}
