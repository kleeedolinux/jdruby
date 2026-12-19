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
            let n = unsafe { libc::recv(self.0, b.as_mut_ptr() as *mut _, want, libc::MSG_DONTWAIT) };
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
    socket: Value,
    generation: crate::io::ownership::Watch,
    eof: bool,
    closed: bool,
}
impl Payload for Tls {
    fn trace(&mut self, visitor: &mut jdruby_gc::Visitor) {
        visitor.visit_slot(&mut self.socket);
    }
}
impl Tls {
    fn detached(&self) -> bool {
        match crate::io::io(self.socket) {
            Some(io) => io.descriptor_changed(self.io.0, &self.generation),
            None => self.generation.revoked(),
        }
    }
}

fn ssl_error(th: &mut Thread, msg: String) -> Exc {
    let o = define_module("OpenSSL");
    let s = const_get_own(o, intern("SSL")).unwrap_or(o);
    let c = const_get_own(s, intern("SSLError")).unwrap_or(vm().c.runtime_error);
    raise_value(th, exc_new(c, &msg))
}
fn tls(th: &mut Thread, v: Value) -> R<&'static mut Tls> {
    typed::<Tls>(v).ok_or_else(|| th.type_error("not a TLS handle"))
}
fn open_tls(th: &mut Thread, v: Value) -> R<&'static mut Tls> {
    let t = tls(th, v)?;
    if t.closed || t.detached() {
        return Err(th.raise(vm().c.io_error, "closed stream"));
    }
    Ok(t)
}

// Resolve the IO after evaluating all SSLContext arguments. A callback
// building the chain or loading the key can close and replace an earlier fd.
fn socket_fd(th: &mut Thread, v: Value) -> R<i32> {
    let fd = if crate::io::io(v).is_some() {
        crate::io::io_of(th, v)?.fd
    } else {
        let fd = if is_integer(v) { v } else { call(th, v, intern("fileno"), &[])? };
        crate::io::io_int(th, fd)?
    };
    if fd < 0 { return Err(th.raise(vm().c.io_error, "closed stream")); }
    Ok(fd)
}

fn der_list(th: &mut Thread, v: Value) -> R<Vec<Vec<u8>>> {
    if v.is_nil() {
        return Ok(vec![]);
    }
    if !is_array(v) { return Err(th.type_error("expected an Array of DER Strings")); }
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
    let _g = root_scope();
    root_all(&a);
    Ok((expect_int(th, a[0])?, expect_int(th, a[1])?))
}
/// JDTLS.new(io, hostname, verify, roots(Array of DER | nil), alpn(Array | nil)) -> handle
/// roots nil: the Mozilla roots of webpki-roots
fn t_new(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 5, 8)?;
    let fd = socket_fd(th, a[0])?;
    let generation = crate::io::ownership::Watch::for_fd(fd);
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
    Ok(typed_new(vm().c.object, Kind::Struct, Box::new(Tls { conn: conn.into(), io: FdIo::new(fd), socket: a[0], generation, eof: false, closed: false })))
}
/// JDTLS.server(io, chain(Array of DER), key(PKCS#8 DER), alpn(Array | nil)) -> handle
fn t_server(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 4, 5)?;
    let fd = socket_fd(th, a[0])?;
    let generation = crate::io::ownership::Watch::for_fd(fd);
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
    Ok(typed_new(vm().c.object, Kind::Struct, Box::new(Tls { conn: conn.into(), io: FdIo::new(fd), socket: a[0], generation, eof: false, closed: false })))
}
/// JDTLS.peer_certs(h) -> Array of DER | nil
fn t_peer_certs(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let t = tls(th, a[0])?;
    Ok(match t.conn.peer_certificates() {
        Some(cs) => {
            let _g = root_scope();
            let v: Vec<Value> = cs.iter().map(|c| root(str_from_vec(c.as_ref().to_vec(), ENC_BINARY))).collect();
            ary_from_slice(&v)
        }
        None => Value::NIL,
    })
}
/// Let the scheduler run only after write_tls has released its internal
/// output slices. A wait can run arbitrary Ruby including a close, reopen
/// or another operation on this SSLSocket. Reacquire the handle on retry.
fn flush_tls(th: &mut Thread, h: Value, block: bool, closing: bool) -> R<bool> {
    loop {
        let t = if closing {
            let t = tls(th, h)?;
            if t.detached() { return Ok(false); }
            t
        } else {
            open_tls(th, h)?
        };
        if !t.conn.wants_write() { return Ok(true); }
        let fd = t.io.0;
        match t.conn.write_tls(&mut t.io) {
            Ok(0) if closing => return Ok(false),
            Ok(0) => return Err(ssl_error(th, "SSL_write: write returned zero".into())),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if !block { return Ok(false); }
                if crate::sys::wait_fd_th(th, fd, libc::POLLOUT, -1)? == 0 {
                    return Err(ssl_error(th, "SSL_write: write would block".into()));
                }
            }
            Err(_) if closing => return Ok(false),
            Err(e) => return Err(ssl_error(th, format!("SSL_write: {}", e))),
        }
    }
}

/// Read part of a TLS record or indicate which readiness event is needed next.
fn pump(th: &mut Thread, h: Value, block: bool) -> R<Option<Value>> {
    let t = open_tls(th, h)?;
    if t.conn.wants_write() {
        return Ok(if flush_tls(th, h, block, false)? { None } else { Some(intern("wait_writable")) });
    }
    if t.conn.wants_read() {
        let fd = t.io.0;
        if crate::sys::wait_fd_th(th, fd, libc::POLLIN, if block { -1 } else { 0 })? == 0 {
            if block { return Err(ssl_error(th, "SSL_read: read would block".into())); }
            return Ok(Some(intern("wait_readable")));
        }
        let t = open_tls(th, h)?;
        if t.eof || !t.conn.wants_read() { return Ok(None); }
        match t.conn.read_tls(&mut t.io) {
            Ok(0) => t.eof = true,
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                return Ok((!block).then(|| intern("wait_readable")));
            }
            Err(e) => return Err(ssl_error(th, format!("SSL_read: {}", e))),
        }
        t.conn.process_new_packets().map_err(|e| ssl_error(th, format!("SSL_connect returned=1 errno=0 state=error: {}", e)))?;
    }
    Ok(None)
}
/// JDTLS.handshake(h, nonblock) -> true | :wait_readable | :wait_writable
fn t_handshake(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let nb = a[1].truthy();
    loop {
        let t = open_tls(th, a[0])?;
        if !t.conn.is_handshaking() { break; }
        if t.eof || !(t.conn.wants_read() || t.conn.wants_write()) {
            return Err(ssl_error(th, "SSL_connect SYSCALL returned=5 errno=0 peeraddr=? state=error: unexpected eof while reading".into()));
        }
        if let Some(event) = pump(th, a[0], !nb)? { return Ok(event); }
    }
    if !flush_tls(th, a[0], !nb, false)? { return Ok(intern("wait_writable")); }
    Ok(Value::TRUE)
}
/// JDTLS.read(h, maxlen, nonblock) -> String | :wait_readable | :wait_writable | nil (EOF)
fn t_read(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let n = expect_int(th, a[1])?;
    if n < 0 { return Err(th.arg_error("negative string size (or size too big)")); }
    let nb = a[2].truthy();
    // Only one available slice is returned, regardless of the requested
    // upper bound. Avoid allocation proportional to untrusted read sizes.
    let mut buf = vec![0u8; n.min(65536) as usize];
    loop {
        let t = open_tls(th, a[0])?;
        if n == 0 { return Ok(str_from_vec(buf, ENC_BINARY)); }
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
        if t.eof { return Ok(Value::NIL); }
        if let Some(event) = pump(th, a[0], !nb)? { return Ok(event); }
    }
}
/// A nonblocking write must drain previous TLS records before accepting
/// new data. Once consumed, the plaintext count is returned even if
/// encrypted output remains queued inside rustls.
fn t_write(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 2, 3)?;
    let data = expect_str(th, a[1])?;
    let d = str_bytes(data).to_vec();
    let nb = a.get(2).is_some_and(|v| v.truthy());
    if !flush_tls(th, a[0], !nb, false)? { return Ok(intern("wait_writable")); }
    let mut written = 0;
    while written < d.len() {
        let t = open_tls(th, a[0])?;
        let n = t.conn.writer().write(&d[written..]).map_err(|e| ssl_error(th, e.to_string()))?;
        if n == 0 { return Err(ssl_error(th, "SSL_write: write returned zero".into())); }
        written += n;
        flush_tls(th, a[0], !nb, false)?;
        if nb { break; }
    }
    Ok(usz(written))
}
fn t_close(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let t = tls(th, a[0])?;
    if t.closed { return Ok(Value::NIL); }
    t.closed = true;
    if !t.detached() && !t.conn.is_handshaking() {
        // Finish previously accepted application data. Do not suspend
        // another thread solely to write a best-effort close_notify.
        if flush_tls(th, a[0], true, true)? {
            tls(th, a[0])?.conn.send_close_notify();
            flush_tls(th, a[0], false, true)?;
        }
    }
    Ok(Value::NIL)
}
fn t_attached(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let t = tls(th, a[0])?;
    Ok(bool_v(a[1] == t.socket && !t.detached()))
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
    def_s(m, "attached?", 2, t_attached);
    def_s(m, "info", 1, t_info);
    Ok(())
}
