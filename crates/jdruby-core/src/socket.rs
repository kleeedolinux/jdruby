//! Native half of "socket.so": thin syscall primitives on module `JDSock`
//! (fds and packed sockaddr strings). The socket classes of CRuby's
//! ext/socket (BasicSocket, Socket, TCPSocket, Addrinfo, ...) are Ruby in
//! lib/jdruby/socket_so.rb; the reference's socket.rb is loaded on top.
//! Blocking calls wait through `sys::wait_fd_th`, so other green threads run.
use crate::io::io_int;
use crate::sys::wait_fd_th;
use crate::util::*;
use jdruby_runtime::*;
use std::ffi::{CStr, CString};
use std::os::fd::{FromRawFd, IntoRawFd, OwnedFd};

fn errno() -> i32 {
    crate::sys::errno()
}
fn err(th: &mut Thread, e: i32, detail: &str) -> Exc {
    crate::exception::raise_errno_at(th, e, "", detail)
}
fn bytes(th: &mut Thread, v: Value) -> R<Vec<u8>> {
    if !is_string(v) {
        return Err(th.type_error(format!("no implicit conversion of {} into String", class_name(obj_class(v)))));
    }
    Ok(str_bytes(v).to_vec())
}
fn bin(b: &[u8]) -> Value {
    str_from_vec(b.to_vec(), ENC_BINARY)
}
fn int(th: &mut Thread, a: &[Value], i: usize) -> R<i32> {
    io_int(th, a[i])
}
fn socket_fd(th: &mut Thread, socket: Value) -> R<i32> {
    if is_integer(socket) {
        return io_int(th, socket);
    }
    Ok(crate::io::io_of(th, socket)?.fd)
}

/// Call the scheduler only when a syscall would block. A socket object carries
/// the timeout and must reach Fiber.scheduler unchanged.
fn wait_socket(th: &mut Thread, socket: Value, events: i64, timeout: Value, detail: &str) -> R<()> {
    let fd = socket_fd(th, socket)?;
    if is_integer(socket) {
        wait_fd_th(th, fd, events as i16, -1)?;
        return Ok(());
    }
    let ready = crate::io::wait_for_io(th, socket, events, timeout)?;
    if ready == Value::FALSE {
        return Err(crate::io::io_timeout(th, events == 1));
    }
    if ready.is_nil() || expect_int(th, ready)? & events == 0 {
        return Err(err(th, libc::EAGAIN, detail));
    }
    // Even coercing a scheduler result may run Ruby and close the socket.
    if socket_fd(th, socket)? != fd {
        return Err(th.raise(vm().c.io_error, "stream closed in another thread"));
    }
    Ok(())
}
fn sa_store(b: &[u8]) -> (libc::sockaddr_storage, libc::socklen_t) {
    let mut ss: libc::sockaddr_storage = unsafe { std::mem::zeroed() };
    let n = b.len().min(std::mem::size_of::<libc::sockaddr_storage>());
    unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), &mut ss as *mut _ as *mut u8, n) };
    (ss, n as libc::socklen_t)
}
fn sa_bytes(ss: &libc::sockaddr_storage, len: libc::socklen_t) -> Value {
    let n = (len as usize).min(std::mem::size_of::<libc::sockaddr_storage>());
    bin(unsafe { std::slice::from_raw_parts(ss as *const _ as *const u8, n) })
}
fn wait_sym(r: bool) -> Value {
    intern(if r { "wait_readable" } else { "wait_writable" })
}
fn socket_error(th: &mut Thread, msg: String, code: i32) -> Exc {
    let sc = const_get_own(vm().c.object, intern("Socket")).unwrap_or(vm().c.object);
    let c = const_get_own(sc, intern("ResolutionError"))
        .or_else(|| const_get_own(vm().c.object, intern("SocketError")))
        .unwrap_or(vm().c.runtime_error);
    let e = exc_new(c, &msg);
    ivar_set_raw(e, intern("@error_code"), fix(code as i64));
    raise_value(th, e)
}
fn opt_cstr(th: &mut Thread, v: Value) -> R<Option<CString>> {
    if v.is_nil() {
        return Ok(None);
    }
    let s = if is_integer(v) { expect_int(th, v)?.to_string().into_bytes() } else { bytes(th, v)? };
    Ok(Some(CString::new(s.into_iter().filter(|&c| c != 0).collect::<Vec<u8>>()).unwrap()))
}

fn s_socket(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let (d, t, p) = (int(th, a, 0)?, int(th, a, 1)?, int(th, a, 2)?);
    crate::io::ownership::drain();
    let fd = unsafe { libc::socket(d, t | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK, p) };
    if fd < 0 {
        return Err(err(th, errno(), "socket(2)"));
    }
    crate::io::ownership::reserve(fd);
    Ok(fix(fd as i64))
}
fn s_socketpair(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let (d, t, p) = (int(th, a, 0)?, int(th, a, 1)?, int(th, a, 2)?);
    crate::io::ownership::drain();
    let mut sv = [0i32; 2];
    if unsafe { libc::socketpair(d, t | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK, p, sv.as_mut_ptr()) } < 0 {
        return Err(err(th, errno(), "socketpair(2)"));
    }
    crate::io::ownership::reserve(sv[0]);
    crate::io::ownership::reserve(sv[1]);
    Ok(ary_new(vec![fix(sv[0] as i64), fix(sv[1] as i64)]))
}
fn s_bind(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let fd = int(th, a, 0)?;
    let b = bytes(th, a[1])?;
    let (ss, n) = sa_store(&b);
    if unsafe { libc::bind(fd, &ss as *const _ as *const libc::sockaddr, n) } < 0 {
        let d = if is_string(a[2]) { String::from_utf8_lossy(str_bytes(a[2])).into_owned() } else { "bind(2)".into() };
        return Err(err(th, errno(), &d));
    }
    Ok(fix(0))
}
fn s_listen(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let (fd, n) = (int(th, a, 0)?, int(th, a, 1)?);
    if unsafe { libc::listen(fd, n) } < 0 {
        return Err(err(th, errno(), "listen(2)"));
    }
    Ok(fix(0))
}
/// connect(socket, sockaddr, nonblock, detail, timeout = nil)
fn s_connect(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 4, 5)?;
    let fd = socket_fd(th, a[0])?;
    let b = bytes(th, a[1])?;
    let nb = a[2].truthy();
    let detail = if is_string(a[3]) { String::from_utf8_lossy(str_bytes(a[3])).into_owned() } else { "connect(2)".into() };
    let (ss, n) = sa_store(&b);
    let fl = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if fl < 0 || (fl & libc::O_NONBLOCK == 0 && unsafe { libc::fcntl(fd, libc::F_SETFL, fl | libc::O_NONBLOCK) } < 0) {
        return Err(err(th, errno(), &detail));
    }
    let r = loop {
        let r = unsafe { libc::connect(fd, &ss as *const _ as *const libc::sockaddr, n) };
        if r < 0 && errno() == libc::EINTR {
            continue;
        }
        break if r < 0 { errno() } else { 0 };
    };
    if nb {
        return match r {
            0 => Ok(fix(0)),
            libc::EINPROGRESS => Ok(wait_sym(false)),
            libc::EISCONN => Err(err(th, r, &detail)),
            e => Err(err(th, e, &detail)),
        };
    }
    // Restore before calling a scheduler which could time out, close or
    // re-open the descriptor. The pending connect continues asynchronously.
    if fl & libc::O_NONBLOCK == 0 { unsafe { libc::fcntl(fd, libc::F_SETFL, fl) }; }
    let mut e = r;
    if r == libc::EINPROGRESS {
        let timeout = a.get(4).copied().unwrap_or(Value::NIL);
        wait_socket(th, a[0], 5, timeout, &detail)?;
        let mut so: i32 = 0;
        let mut l = 4 as libc::socklen_t;
        let status = unsafe { libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_ERROR, &mut so as *mut _ as *mut _, &mut l) };
        e = if status < 0 { errno() } else { so };
    }
    if e != 0 {
        return Err(err(th, e, &detail));
    }
    Ok(fix(0))
}
/// Accept into a managed socket, or give the caller a raw fd for sysaccept.
fn accept_fd(th: &mut Thread, socket: Value, nb: bool, managed: bool) -> R {
    crate::io::ownership::drain();
    let fd = socket_fd(th, socket)?;
    loop {
        let mut ss: libc::sockaddr_storage = unsafe { std::mem::zeroed() };
        let mut l = std::mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t;
        let fl = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if fl < 0 || (fl & libc::O_NONBLOCK == 0 && unsafe { libc::fcntl(fd, libc::F_SETFL, fl | libc::O_NONBLOCK) } < 0) {
            return Err(err(th, errno(), "accept(2)"));
        }
        let flags = libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK;
        let c = unsafe { libc::accept4(fd, &mut ss as *mut _ as *mut libc::sockaddr, &mut l, flags) };
        let e = errno();
        if fl & libc::O_NONBLOCK == 0 && !nb {
            unsafe { libc::fcntl(fd, libc::F_SETFL, fl) };
        }
        if c < 0 {
            if e == libc::EINTR || !nb && e == libc::ECONNABORTED {
                continue;
            }
            if e == libc::EAGAIN {
                if nb {
                    return Ok(wait_sym(true));
                }
                wait_socket(th, socket, 1, Value::NIL, "accept(2)")?;
                continue;
            }
            return Err(err(th, e, "accept(2)"));
        }
        if managed { crate::io::ownership::reserve(c); }
        else { crate::io::ownership::forget(c); }
        let _g = root_scope();
        let out = root(ary_new(vec![fix(c as i64)]));
        ary_push(out, sa_bytes(&ss, l));
        return Ok(out);
    }
}
fn s_name(th: &mut Thread, _s: Value, a: &[Value], _b: Value, peer: bool) -> R {
    let fd = int(th, a, 0)?;
    let mut ss: libc::sockaddr_storage = unsafe { std::mem::zeroed() };
    let mut l = std::mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t;
    let p = &mut ss as *mut _ as *mut libc::sockaddr;
    let r = unsafe { if peer { libc::getpeername(fd, p, &mut l) } else { libc::getsockname(fd, p, &mut l) } };
    if r < 0 {
        return Err(err(th, errno(), if peer { "getpeername(2)" } else { "getsockname(2)" }));
    }
    Ok(sa_bytes(&ss, l))
}
fn s_setsockopt(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let (fd, l, o) = (int(th, a, 0)?, int(th, a, 1)?, int(th, a, 2)?);
    let d = bytes(th, a[3])?;
    if unsafe { libc::setsockopt(fd, l, o, d.as_ptr() as *const _, d.len() as libc::socklen_t) } < 0 {
        return Err(err(th, errno(), "setsockopt(2)"));
    }
    Ok(fix(0))
}
fn s_getsockopt(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let (fd, l, o) = (int(th, a, 0)?, int(th, a, 1)?, int(th, a, 2)?);
    let mut buf = vec![0u8; 256];
    let mut n = buf.len() as libc::socklen_t;
    if unsafe { libc::getsockopt(fd, l, o, buf.as_mut_ptr() as *mut _, &mut n) } < 0 {
        return Err(err(th, errno(), "getsockopt(2)"));
    }
    buf.truncate(n as usize);
    Ok(bin(&buf))
}
fn gai_msg(e: i32) -> String {
    if e == libc::EAI_SYSTEM {
        return crate::exception::errno_message(errno());
    }
    unsafe { CStr::from_ptr(libc::gai_strerror(e)).to_string_lossy().into_owned() }
}
/// getaddrinfo(host, serv, family, socktype, protocol, flags)
///   -> [[family, socktype, protocol, sockaddr, canonname], ...]
fn s_getaddrinfo(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let host = opt_cstr(th, a[0])?;
    let serv = opt_cstr(th, a[1])?;
    let mut hints: libc::addrinfo = unsafe { std::mem::zeroed() };
    hints.ai_family = int(th, a, 2)?;
    hints.ai_socktype = int(th, a, 3)?;
    hints.ai_protocol = int(th, a, 4)?;
    hints.ai_flags = int(th, a, 5)?;
    let mut res: *mut libc::addrinfo = std::ptr::null_mut();
    let r = unsafe {
        libc::getaddrinfo(host.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()), serv.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()), &hints, &mut res)
    };
    if r != 0 {
        return Err(socket_error(th, format!("getaddrinfo: {}", gai_msg(r)), r));
    }
    let _g = root_scope();
    let out = root(ary_new(vec![]));
    let mut p = res;
    while !p.is_null() {
        let ai = unsafe { &*p };
        let e = ary_new(vec![fix(ai.ai_family as i64), fix(ai.ai_socktype as i64), fix(ai.ai_protocol as i64)]);
        ary_push(out, e);
        let sa = if ai.ai_addr.is_null() { bin(&[]) } else {
            bin(unsafe { std::slice::from_raw_parts(ai.ai_addr as *const u8, ai.ai_addrlen as usize) })
        };
        ary_push(e, sa);
        let cn = if ai.ai_canonname.is_null() { Value::NIL } else { str_from(unsafe { CStr::from_ptr(ai.ai_canonname) }.to_string_lossy().into_owned()) };
        ary_push(e, cn);
        p = ai.ai_next;
    }
    unsafe { libc::freeaddrinfo(res) };
    Ok(out)
}
/// getnameinfo(sockaddr, flags) -> [host, service]
fn s_getnameinfo(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let b = bytes(th, a[0])?;
    let fl = int(th, a, 1)?;
    let (ss, n) = sa_store(&b);
    let mut h = [0 as libc::c_char; 1025];
    let mut s = [0 as libc::c_char; 32];
    let r = unsafe { libc::getnameinfo(&ss as *const _ as *const libc::sockaddr, n, h.as_mut_ptr(), h.len() as u32, s.as_mut_ptr(), s.len() as u32, fl) };
    if r != 0 {
        return Err(socket_error(th, format!("getnameinfo: {}", gai_msg(r)), r));
    }
    let hs = str_from(unsafe { CStr::from_ptr(h.as_ptr()) }.to_string_lossy().into_owned());
    let out = ary_new(vec![hs]);
    ary_push(out, str_from(unsafe { CStr::from_ptr(s.as_ptr()) }.to_string_lossy().into_owned()));
    Ok(out)
}
fn s_gethostname(th: &mut Thread, _s: Value, _a: &[Value], _b: Value) -> R {
    let mut h = [0 as libc::c_char; 256];
    if unsafe { libc::gethostname(h.as_mut_ptr(), h.len() - 1) } < 0 {
        return Err(err(th, errno(), "gethostname(2)"));
    }
    Ok(str_from(unsafe { CStr::from_ptr(h.as_ptr()) }.to_string_lossy().into_owned()))
}
fn s_shutdown(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let (fd, how) = (int(th, a, 0)?, int(th, a, 1)?);
    if unsafe { libc::shutdown(fd, how) } < 0 {
        return Err(err(th, errno(), "shutdown(2)"));
    }
    Ok(fix(0))
}
/// send(fd, data, flags, sockaddr|nil, nonblock) -> bytes sent or :wait_writable
fn s_send(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let d = bytes(th, a[1])?;
    let fl = int(th, a, 2)? | libc::MSG_NOSIGNAL | libc::MSG_DONTWAIT;
    let fd = socket_fd(th, a[0])?;
    let to = if a[3].is_nil() { None } else { Some(sa_store(&bytes(th, a[3])?)) };
    let nb = a[4].truthy();
    loop {
        let r = unsafe {
            match &to {
                Some((ss, n)) => libc::sendto(fd, d.as_ptr() as *const _, d.len(), fl, ss as *const _ as *const libc::sockaddr, *n),
                None => libc::send(fd, d.as_ptr() as *const _, d.len(), fl),
            }
        };
        if r < 0 {
            let e = errno();
            if e == libc::EINTR {
                continue;
            }
            if e == libc::EAGAIN {
                if nb {
                    return Ok(wait_sym(false));
                }
                wait_socket(th, a[0], 4, Value::NIL, "send(2)")?;
                continue;
            }
            return Err(err(th, e, if to.is_some() { "sendto(2)" } else { "send(2)" }));
        }
        return Ok(fix(r as i64));
    }
}
/// recv(fd, maxlen, flags, nonblock) -> [data, sockaddr] or :wait_readable
fn s_recv(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let count = expect_int(th, a[1])?;
    let fl = int(th, a, 2)?;
    let fd = socket_fd(th, a[0])?;
    let nb = a[3].truthy();
    let mut buf = crate::io::read_buffer(th, count)?;
    let n = buf.len();
    loop {
        let mut ss: libc::sockaddr_storage = unsafe { std::mem::zeroed() };
        let mut l = std::mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t;
        let r = unsafe { libc::recvfrom(fd, buf.as_mut_ptr() as *mut _, n, fl | libc::MSG_DONTWAIT, &mut ss as *mut _ as *mut libc::sockaddr, &mut l) };
        if r < 0 {
            let e = errno();
            if e == libc::EINTR {
                continue;
            }
            if e == libc::EAGAIN {
                if nb {
                    return Ok(wait_sym(true));
                }
                wait_socket(th, a[0], 1, Value::NIL, "recvfrom(2)")?;
                continue;
            }
            return Err(err(th, e, "recvfrom(2)"));
        }
        buf.truncate(r as usize);
        let _g = root_scope();
        let out = root(ary_new(vec![str_from_vec(buf, ENC_BINARY)]));
        ary_push(out, if l == 0 { Value::NIL } else { sa_bytes(&ss, l) });
        return Ok(out);
    }
}
/// wait(fd, writable?, timeout_seconds|nil) -> true when ready, false on timeout
/// UNIXSocket passes an open descriptor over an AF_UNIX socket in an
/// SCM_RIGHTS control message. Stream sockets also require a data byte.
fn send_io(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let fd = socket_fd(th, a[0])?;
    let sent = socket_fd(th, a[1])?;
    let mut byte = 0u8;
    let mut iov = libc::iovec { iov_base: (&mut byte as *mut u8).cast(), iov_len: 1 };
    // cmsghdr alignment and enough space for one descriptor, with padding.
    let mut control = [0usize; 4];
    let len = std::mem::size_of::<libc::c_int>() as libc::c_uint;
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = control.as_mut_ptr().cast();
    unsafe {
        msg.msg_controllen = libc::CMSG_SPACE(len) as _;
        let cmsg = libc::CMSG_FIRSTHDR(&msg);
        (*cmsg).cmsg_level = libc::SOL_SOCKET;
        (*cmsg).cmsg_type = libc::SCM_RIGHTS;
        (*cmsg).cmsg_len = libc::CMSG_LEN(len) as _;
        libc::CMSG_DATA(cmsg).cast::<libc::c_int>().write_unaligned(sent);
    }
    loop {
        let n = unsafe { libc::sendmsg(fd, &msg, libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL) };
        if n >= 0 {
            return Ok(Value::NIL);
        }
        match errno() {
            libc::EINTR => continue,
            libc::EAGAIN => wait_socket(th, a[0], 4, Value::NIL, "sendmsg(2)")?,
            e => return Err(err(th, e, "sendmsg(2)")),
        }
    }
}

fn recv_io(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    crate::io::ownership::drain();
    let fd = socket_fd(th, a[0])?;
    let mut byte = 0u8;
    let mut iov = libc::iovec { iov_base: (&mut byte as *mut u8).cast(), iov_len: 1 };
    let mut control = [0usize; 4];
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = control.as_mut_ptr().cast();
    loop {
        msg.msg_controllen = std::mem::size_of_val(&control) as _;
        let n = unsafe { libc::recvmsg(fd, &mut msg, libc::MSG_DONTWAIT | libc::MSG_CMSG_CLOEXEC) };
        if n >= 0 {
            break;
        }
        match errno() {
            libc::EINTR => continue,
            libc::EAGAIN => wait_socket(th, a[0], 1, Value::NIL, "recvmsg(2)")?,
            e => return Err(err(th, e, "recvmsg(2)")),
        }
    }
    // Even a truncated ancillary message may contain installed descriptors.
    // Own all of them until the single expected one is handed to Ruby.
    let mut received = Vec::new();
    unsafe {
        let mut cmsg = libc::CMSG_FIRSTHDR(&msg);
        while !cmsg.is_null() {
            if (*cmsg).cmsg_level == libc::SOL_SOCKET && (*cmsg).cmsg_type == libc::SCM_RIGHTS {
                let bytes = ((*cmsg).cmsg_len as usize).saturating_sub(libc::CMSG_LEN(0) as usize);
                let data = libc::CMSG_DATA(cmsg).cast::<libc::c_int>();
                for i in 0..bytes / std::mem::size_of::<libc::c_int>() {
                    received.push(OwnedFd::from_raw_fd(data.add(i).read_unaligned()));
                }
            }
            cmsg = libc::CMSG_NXTHDR(&msg, cmsg);
        }
    }
    if received.len() != 1 || msg.msg_flags & libc::MSG_CTRUNC != 0 {
        let c = const_get_own(vm().c.object, intern("SocketError")).unwrap_or(vm().c.io_error);
        return Err(th.raise(c, "file descriptor was not passed"));
    }
    let fd = received.pop().unwrap().into_raw_fd();
    let fdnum = fix(fd as i64);
    if a[1].is_nil() {
        crate::io::ownership::forget(fd);
        return Ok(fdnum);
    }
    let reservation = crate::io::ownership::reserve(fd);
    let args = [fdnum, a[2]];
    let argc = if a[2].is_nil() { 1 } else { 2 };
    let wrapped = call(th, a[1], intern("for_fd"), &args[..argc]);
    if wrapped.is_err() { reservation.cancel(); }
    wrapped
}
fn s_wait(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let fd = int(th, a, 0)?;
    let ev = if a[1].truthy() { libc::POLLOUT } else { libc::POLLIN };
    let t = if a[2].is_nil() { -1 } else { (expect_f64(th, a[2])? * 1000.0).ceil() as i32 };
    Ok(bool_v(wait_fd_th(th, fd, ev, t)? != 0))
}
fn s_ifaddrs(_th: &mut Thread, _s: Value, _a: &[Value], _b: Value) -> R {
    // [[name, sockaddr, flags, netmask sockaddr or nil, ifindex], ...] per interface address
    let _g = root_scope();
    let out = root(ary_new(vec![]));
    let mut ifa: *mut libc::ifaddrs = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut ifa) } != 0 {
        return Ok(out);
    }
    let sa_len = |sa: *const libc::sockaddr| -> usize {
        if sa.is_null() {
            return 0;
        }
        match unsafe { (*sa).sa_family } as i32 {
            libc::AF_INET => std::mem::size_of::<libc::sockaddr_in>(),
            libc::AF_INET6 => std::mem::size_of::<libc::sockaddr_in6>(),
            _ => 0,
        }
    };
    let mut p = ifa;
    while !p.is_null() {
        let i = unsafe { &*p };
        let len = sa_len(i.ifa_addr);
        if len > 0 {
            let e = ary_new(vec![str_from(unsafe { CStr::from_ptr(i.ifa_name) }.to_string_lossy().into_owned())]);
            ary_push(out, e);
            ary_push(e, bin(unsafe { std::slice::from_raw_parts(i.ifa_addr as *const u8, len) }));
            ary_push(e, Value::fixnum(i.ifa_flags as i64));
            let ml = sa_len(i.ifa_netmask);
            let nm = if ml > 0 { bin(unsafe { std::slice::from_raw_parts(i.ifa_netmask as *const u8, ml) }) } else { Value::NIL };
            ary_push(e, nm);
            ary_push(e, Value::fixnum(unsafe { libc::if_nametoindex(i.ifa_name) } as i64));
        }
        p = i.ifa_next;
    }
    unsafe { libc::freeifaddrs(ifa) };
    Ok(out)
}

fn define(th: &mut Thread) -> R<()> {
    let m = define_module("JDSock");
    def_s(m, "socket", 3, s_socket);
    def_s(m, "socketpair", 3, s_socketpair);
    def_s(m, "bind", 3, s_bind);
    def_s(m, "listen", 2, s_listen);
    def_s(m, "connect", -1, s_connect);
    def_s(m, "accept", 2, |th, _, a, _| accept_fd(th, a[0], a[1].truthy(), true));
    def_s(m, "sysaccept", 1, |th, _, a, _| accept_fd(th, a[0], false, false));
    def_s(m, "getsockname", 1, |th, s, a, b| s_name(th, s, a, b, false));
    def_s(m, "getpeername", 1, |th, s, a, b| s_name(th, s, a, b, true));
    def_s(m, "setsockopt", 4, s_setsockopt);
    def_s(m, "getsockopt", 3, s_getsockopt);
    def_s(m, "getaddrinfo", 6, s_getaddrinfo);
    def_s(m, "getnameinfo", 2, s_getnameinfo);
    def_s(m, "gethostname", 0, s_gethostname);
    def_s(m, "shutdown", 2, s_shutdown);
    def_s(m, "send", 5, s_send);
    def_s(m, "recv", 4, s_recv);
    def_s(m, "send_io", 2, send_io);
    def_s(m, "recv_io", 3, recv_io);
    def_s(m, "wait", 3, s_wait);
    def_s(m, "ifaddrs", 0, s_ifaddrs);
    def_s(m, "raise_errno", 2, |th, _, a, _| { let e = io_int(th, a[0])?; let d = expect_string(th, a[1])?; Err(err(th, e, &d)) });
    let consts: &[(&str, i64)] = &[
        ("AF_UNSPEC", libc::AF_UNSPEC as i64), ("AF_INET", libc::AF_INET as i64), ("AF_INET6", libc::AF_INET6 as i64), ("AF_UNIX", libc::AF_UNIX as i64),
        ("SOCK_STREAM", libc::SOCK_STREAM as i64), ("SOCK_DGRAM", libc::SOCK_DGRAM as i64), ("SOCK_RAW", libc::SOCK_RAW as i64), ("SOCK_SEQPACKET", libc::SOCK_SEQPACKET as i64),
        ("SOCK_NONBLOCK", libc::SOCK_NONBLOCK as i64), ("SOCK_CLOEXEC", libc::SOCK_CLOEXEC as i64),
        ("IPPROTO_IP", libc::IPPROTO_IP as i64), ("IPPROTO_TCP", libc::IPPROTO_TCP as i64), ("IPPROTO_UDP", libc::IPPROTO_UDP as i64), ("IPPROTO_IPV6", libc::IPPROTO_IPV6 as i64),
        ("IPPROTO_ICMP", libc::IPPROTO_ICMP as i64), ("IPPROTO_RAW", libc::IPPROTO_RAW as i64),
        // Linux values, as CRuby 4.0's Socket::Constants on x86_64-linux (ruby/spec addrinfo)
        ("SOCK_RDM", 4), ("SOCK_PACKET", 10),
        ("IPPROTO_HOPOPTS", 0), ("IPPROTO_IGMP", 2), ("IPPROTO_EGP", 8), ("IPPROTO_PUP", 12), ("IPPROTO_IDP", 22),
        ("IPPROTO_TP", 29), ("IPPROTO_ROUTING", 43), ("IPPROTO_FRAGMENT", 44), ("IPPROTO_ESP", 50), ("IPPROTO_AH", 51),
        ("IPPROTO_ICMPV6", 58), ("IPPROTO_NONE", 59), ("IPPROTO_DSTOPTS", 60),
        ("SOL_SOCKET", libc::SOL_SOCKET as i64), ("SO_REUSEADDR", libc::SO_REUSEADDR as i64), ("SO_REUSEPORT", libc::SO_REUSEPORT as i64), ("SO_KEEPALIVE", libc::SO_KEEPALIVE as i64),
        ("SO_BROADCAST", libc::SO_BROADCAST as i64), ("SO_LINGER", libc::SO_LINGER as i64), ("SO_RCVBUF", libc::SO_RCVBUF as i64), ("SO_SNDBUF", libc::SO_SNDBUF as i64),
        ("SO_ERROR", libc::SO_ERROR as i64), ("SO_TYPE", libc::SO_TYPE as i64), ("SO_RCVTIMEO", libc::SO_RCVTIMEO as i64), ("SO_SNDTIMEO", libc::SO_SNDTIMEO as i64),
        ("SO_OOBINLINE", libc::SO_OOBINLINE as i64), ("SO_DEBUG", libc::SO_DEBUG as i64), ("SO_DONTROUTE", libc::SO_DONTROUTE as i64), ("SO_ACCEPTCONN", libc::SO_ACCEPTCONN as i64),
        ("SO_RCVLOWAT", libc::SO_RCVLOWAT as i64), ("SO_SNDLOWAT", libc::SO_SNDLOWAT as i64), ("SO_PEERCRED", libc::SO_PEERCRED as i64), ("SO_PASSCRED", libc::SO_PASSCRED as i64),
        ("TCP_NODELAY", libc::TCP_NODELAY as i64), ("TCP_MAXSEG", libc::TCP_MAXSEG as i64), ("TCP_KEEPIDLE", libc::TCP_KEEPIDLE as i64), ("TCP_KEEPINTVL", libc::TCP_KEEPINTVL as i64),
        ("TCP_KEEPCNT", libc::TCP_KEEPCNT as i64), ("TCP_CORK", libc::TCP_CORK as i64), ("TCP_FASTOPEN", libc::TCP_FASTOPEN as i64), ("TCP_QUICKACK", libc::TCP_QUICKACK as i64),
        ("IPV6_V6ONLY", libc::IPV6_V6ONLY as i64), ("IP_TTL", libc::IP_TTL as i64), ("IP_MULTICAST_TTL", libc::IP_MULTICAST_TTL as i64), ("IP_MULTICAST_LOOP", libc::IP_MULTICAST_LOOP as i64),
        ("IP_ADD_MEMBERSHIP", libc::IP_ADD_MEMBERSHIP as i64), ("IP_TOS", libc::IP_TOS as i64),
        ("MSG_OOB", libc::MSG_OOB as i64), ("MSG_PEEK", libc::MSG_PEEK as i64), ("MSG_DONTROUTE", libc::MSG_DONTROUTE as i64), ("MSG_WAITALL", libc::MSG_WAITALL as i64),
        ("MSG_DONTWAIT", libc::MSG_DONTWAIT as i64), ("MSG_NOSIGNAL", libc::MSG_NOSIGNAL as i64), ("MSG_TRUNC", libc::MSG_TRUNC as i64), ("MSG_EOR", libc::MSG_EOR as i64),
        ("SHUT_RD", 0), ("SHUT_WR", 1), ("SHUT_RDWR", 2), ("SOMAXCONN", libc::SOMAXCONN as i64),
        ("AI_PASSIVE", libc::AI_PASSIVE as i64), ("AI_CANONNAME", libc::AI_CANONNAME as i64), ("AI_NUMERICHOST", libc::AI_NUMERICHOST as i64), ("AI_NUMERICSERV", libc::AI_NUMERICSERV as i64),
        ("AI_V4MAPPED", libc::AI_V4MAPPED as i64), ("AI_ALL", libc::AI_ALL as i64), ("AI_ADDRCONFIG", libc::AI_ADDRCONFIG as i64),
        ("NI_NUMERICHOST", libc::NI_NUMERICHOST as i64), ("NI_NUMERICSERV", libc::NI_NUMERICSERV as i64), ("NI_NAMEREQD", libc::NI_NAMEREQD as i64), ("NI_DGRAM", libc::NI_DGRAM as i64),
        ("NI_NOFQDN", libc::NI_NOFQDN as i64), ("NI_MAXHOST", 1025), ("NI_MAXSERV", 32),
        ("EAI_ADDRFAMILY", -9), ("EAI_AGAIN", libc::EAI_AGAIN as i64), ("EAI_BADFLAGS", libc::EAI_BADFLAGS as i64), ("EAI_FAIL", libc::EAI_FAIL as i64),
        ("EAI_FAMILY", libc::EAI_FAMILY as i64), ("EAI_MEMORY", libc::EAI_MEMORY as i64), ("EAI_NODATA", -5), ("EAI_NONAME", libc::EAI_NONAME as i64),
        ("EAI_SERVICE", libc::EAI_SERVICE as i64), ("EAI_SOCKTYPE", libc::EAI_SOCKTYPE as i64), ("EAI_SYSTEM", libc::EAI_SYSTEM as i64),
        ("INADDR_ANY", 0), ("INADDR_LOOPBACK", 0x7f000001), ("INADDR_BROADCAST", 0xffffffff), ("INADDR_NONE", 0xffffffff),
        // the rest of CRuby 4.0.9's Socket::Constants on x86_64-linux (ancillary data, IPv6 and
        // multicast options, interface flags, address families; ruby/spec library/socket)
        ("AF_ALG", 38), ("AF_APPLETALK", 5), ("AF_AX25", 3), ("AF_BLUETOOTH", 31), ("AF_CAN", 29), ("AF_DECnet", 12),
        ("AF_IB", 27), ("AF_IPX", 4), ("AF_ISDN", 34), ("AF_KCM", 41), ("AF_KEY", 15), ("AF_LLC", 26),
        ("AF_MAX", 46), ("AF_MPLS", 28), ("AF_NETLINK", 16), ("AF_PACKET", 17), ("AF_PPPOX", 24), ("AF_RDS", 21),
        ("AF_ROUTE", 16), ("AF_SNA", 22), ("AF_TIPC", 30), ("AF_VSOCK", 40), ("AF_XDP", 44), ("EAI_OVERFLOW", -12),
        ("IFF_ALLMULTI", 512), ("IFF_AUTOMEDIA", 16384), ("IFF_BROADCAST", 2), ("IFF_DEBUG", 4), ("IFF_DYNAMIC", 32768), ("IFF_LOOPBACK", 8),
        ("IFF_MASTER", 1024), ("IFF_MULTICAST", 4096), ("IFF_NOARP", 128), ("IFF_NOTRAILERS", 32), ("IFF_POINTOPOINT", 16), ("IFF_PORTSEL", 8192),
        ("IFF_PROMISC", 256), ("IFF_RUNNING", 64), ("IFF_SLAVE", 2048), ("IFF_UP", 1), ("IFNAMSIZ", 16), ("IF_NAMESIZE", 16),
        ("INADDR_ALLHOSTS_GROUP", 3758096385), ("INADDR_MAX_LOCAL_GROUP", 3758096639), ("INADDR_UNSPEC_GROUP", 3758096384), ("INET6_ADDRSTRLEN", 46), ("INET_ADDRSTRLEN", 16), ("IPPORT_RESERVED", 1024),
        ("IPPORT_USERRESERVED", 5000), ("IPV6_CHECKSUM", 7), ("IPV6_DONTFRAG", 62), ("IPV6_DSTOPTS", 59), ("IPV6_HOPLIMIT", 52), ("IPV6_HOPOPTS", 54),
        ("IPV6_JOIN_GROUP", 20), ("IPV6_LEAVE_GROUP", 21), ("IPV6_MTU_DISCOVER", 23), ("IPV6_MULTICAST_HOPS", 18), ("IPV6_MULTICAST_IF", 17), ("IPV6_MULTICAST_LOOP", 19),
        ("IPV6_NEXTHOP", 9), ("IPV6_PATHMTU", 61), ("IPV6_PKTINFO", 50), ("IPV6_RECVDSTOPTS", 58), ("IPV6_RECVERR", 25), ("IPV6_RECVHOPLIMIT", 51),
        ("IPV6_RECVHOPOPTS", 53), ("IPV6_RECVPATHMTU", 60), ("IPV6_RECVPKTINFO", 49), ("IPV6_RECVRTHDR", 56), ("IPV6_RECVTCLASS", 66), ("IPV6_RTHDR", 57),
        ("IPV6_RTHDRDSTOPTS", 55), ("IPV6_RTHDR_TYPE_0", 0), ("IPV6_TCLASS", 67), ("IPV6_UNICAST_HOPS", 16), ("IP_ADD_SOURCE_MEMBERSHIP", 39), ("IP_BLOCK_SOURCE", 38),
        ("IP_DEFAULT_MULTICAST_LOOP", 1), ("IP_DEFAULT_MULTICAST_TTL", 1), ("IP_DROP_MEMBERSHIP", 36), ("IP_DROP_SOURCE_MEMBERSHIP", 40), ("IP_FREEBIND", 15), ("IP_HDRINCL", 3),
        ("IP_IPSEC_POLICY", 16), ("IP_MAX_MEMBERSHIPS", 20), ("IP_MINTTL", 21), ("IP_MSFILTER", 41), ("IP_MTU", 14), ("IP_MTU_DISCOVER", 10),
        ("IP_MULTICAST_IF", 32), ("IP_OPTIONS", 4), ("IP_PASSSEC", 18), ("IP_PKTINFO", 8), ("IP_PKTOPTIONS", 9), ("IP_PMTUDISC_DO", 2),
        ("IP_PMTUDISC_DONT", 0), ("IP_PMTUDISC_WANT", 1), ("IP_RECVERR", 11), ("IP_RECVOPTS", 6), ("IP_RECVRETOPTS", 7), ("IP_RECVTOS", 13),
        ("IP_RECVTTL", 12), ("IP_RETOPTS", 7), ("IP_ROUTER_ALERT", 5), ("IP_TRANSPARENT", 19), ("IP_UNBLOCK_SOURCE", 37), ("IP_XFRM_POLICY", 17),
        ("MCAST_BLOCK_SOURCE", 43), ("MCAST_EXCLUDE", 0), ("MCAST_INCLUDE", 1), ("MCAST_JOIN_GROUP", 42), ("MCAST_JOIN_SOURCE_GROUP", 46), ("MCAST_LEAVE_GROUP", 45),
        ("MCAST_LEAVE_SOURCE_GROUP", 47), ("MCAST_MSFILTER", 48), ("MCAST_UNBLOCK_SOURCE", 44), ("MSG_CONFIRM", 2048), ("MSG_CTRUNC", 8), ("MSG_ERRQUEUE", 8192),
        ("MSG_FASTOPEN", 536870912), ("MSG_FIN", 512), ("MSG_MORE", 32768), ("MSG_PROXY", 16), ("MSG_RST", 4096), ("MSG_SYN", 1024),
        ("PF_ALG", 38), ("PF_APPLETALK", 5), ("PF_AX25", 3), ("PF_BLUETOOTH", 31), ("PF_CAN", 29), ("PF_DECnet", 12),
        ("PF_IB", 27), ("PF_IPX", 4), ("PF_ISDN", 34), ("PF_KCM", 41), ("PF_KEY", 15), ("PF_LLC", 26),
        ("PF_MAX", 46), ("PF_MPLS", 28), ("PF_NETLINK", 16), ("PF_PACKET", 17), ("PF_PPPOX", 24), ("PF_RDS", 21),
        ("PF_ROUTE", 16), ("PF_SNA", 22), ("PF_TIPC", 30), ("PF_VSOCK", 40), ("PF_XDP", 44), ("SCM_CREDENTIALS", 2),
        ("SCM_RIGHTS", 1), ("SCM_TIMESTAMP", 29), ("SCM_TIMESTAMPING", 37), ("SCM_TIMESTAMPNS", 35), ("SCM_WIFI_STATUS", 41), ("SOL_IP", 0),
        ("SOL_TCP", 6), ("SOL_UDP", 17), ("SO_ATTACH_FILTER", 26), ("SO_BINDTODEVICE", 25), ("SO_BPF_EXTENSIONS", 48), ("SO_BUSY_POLL", 46),
        ("SO_DETACH_FILTER", 27), ("SO_DOMAIN", 39), ("SO_GET_FILTER", 26), ("SO_INCOMING_CPU", 49), ("SO_INCOMING_NAPI_ID", 56), ("SO_LOCK_FILTER", 44),
        ("SO_MARK", 36), ("SO_MAX_PACING_RATE", 47), ("SO_NOFCS", 43), ("SO_NO_CHECK", 11), ("SO_PASSSEC", 34), ("SO_PEEK_OFF", 42),
        ("SO_PEERNAME", 28), ("SO_PEERSEC", 31), ("SO_PRIORITY", 12), ("SO_PROTOCOL", 38), ("SO_RCVBUFFORCE", 33), ("SO_RXQ_OVFL", 40),
        ("SO_SECURITY_AUTHENTICATION", 22), ("SO_SECURITY_ENCRYPTION_NETWORK", 24), ("SO_SECURITY_ENCRYPTION_TRANSPORT", 23), ("SO_SELECT_ERR_QUEUE", 45), ("SO_SNDBUFFORCE", 32), ("SO_TIMESTAMP", 29),
        ("SO_TIMESTAMPING", 37), ("SO_TIMESTAMPNS", 35), ("SO_WIFI_STATUS", 41), ("TCP_CONGESTION", 13), ("TCP_COOKIE_TRANSACTIONS", 15), ("TCP_DEFER_ACCEPT", 9),
        ("TCP_INFO", 11), ("TCP_LINGER2", 8), ("TCP_MD5SIG", 14), ("TCP_QUEUE_SEQ", 21), ("TCP_REPAIR", 19), ("TCP_REPAIR_OPTIONS", 22),
        ("TCP_REPAIR_QUEUE", 20), ("TCP_SYNCNT", 7), ("TCP_THIN_DUPACK", 17), ("TCP_THIN_LINEAR_TIMEOUTS", 16), ("TCP_TIMESTAMP", 24), ("TCP_USER_TIMEOUT", 18),
        ("TCP_WINDOW_CLAMP", 10), ("UDP_CORK", 1),
    ];
    let cm = define_module_under(m, "Constants");
    for (n, v) in consts {
        const_set(cm, intern(n), fix(*v));
    }
    require(th, "jdruby/socket_so")?;
    Ok(())
}

pub fn init() {
    vm().builtin_features.insert("socket.so".into(), define);
    vm().builtin_features.insert("io/wait.so".into(), |_| Ok(()));
    vm().builtin_features.insert("io/nonblock.so".into(), |_| Ok(()));
}
