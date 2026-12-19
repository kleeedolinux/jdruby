//! Thin POSIX layer (Linux, x86_64/aarch64) for IO, Process and Socket builtins.
//! Declared by hand so jdruby-core needs no `libc` dependency.
#![allow(non_camel_case_types, dead_code)]
use std::ffi::{CStr, CString};

pub type c_int = i32;
pub type ssize_t = isize;
pub type pid_t = i32;
pub type mode_t = u32;
pub type off_t = i64;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct pollfd {
    pub fd: c_int,
    pub events: i16,
    pub revents: i16,
}
pub const POLLIN: i16 = 1;
pub const POLLPRI: i16 = 2;
pub const POLLOUT: i16 = 4;
pub const POLLERR: i16 = 8;
pub const POLLHUP: i16 = 16;
pub const POLLNVAL: i16 = 32;

#[repr(C)]
pub struct tms {
    pub utime: i64,
    pub stime: i64,
    pub cutime: i64,
    pub cstime: i64,
}

/// `struct stat` for x86_64 Linux (glibc).
#[cfg(target_arch = "x86_64")]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct stat_t {
    pub dev: u64,
    pub ino: u64,
    pub nlink: u64,
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub _pad0: i32,
    pub rdev: u64,
    pub size: i64,
    pub blksize: i64,
    pub blocks: i64,
    pub atime: i64,
    pub atime_ns: i64,
    pub mtime: i64,
    pub mtime_ns: i64,
    pub ctime: i64,
    pub ctime_ns: i64,
    pub _res: [i64; 3],
}
/// `struct stat` for aarch64 Linux (generic layout).
#[cfg(not(target_arch = "x86_64"))]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct stat_t {
    pub dev: u64,
    pub ino: u64,
    pub mode: u32,
    pub nlink: u32,
    pub uid: u32,
    pub gid: u32,
    pub rdev: u64,
    pub _pad1: u64,
    pub size: i64,
    pub blksize: i32,
    pub _pad2: i32,
    pub blocks: i64,
    pub atime: i64,
    pub atime_ns: i64,
    pub mtime: i64,
    pub mtime_ns: i64,
    pub ctime: i64,
    pub ctime_ns: i64,
    pub _res: [i32; 2],
}

extern "C" {
    pub fn read(fd: c_int, buf: *mut u8, n: usize) -> ssize_t;
    pub fn write(fd: c_int, buf: *const u8, n: usize) -> ssize_t;
    pub fn open(path: *const i8, flags: c_int, ...) -> c_int;
    pub fn close(fd: c_int) -> c_int;
    pub fn lseek(fd: c_int, off: off_t, whence: c_int) -> off_t;
    pub fn pipe(fds: *mut c_int) -> c_int;
    pub fn pipe2(fds: *mut c_int, flags: c_int) -> c_int;
    pub fn dup(fd: c_int) -> c_int;
    pub fn dup2(a: c_int, b: c_int) -> c_int;
    pub fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    pub fn isatty(fd: c_int) -> c_int;
    pub fn poll(fds: *mut pollfd, n: u64, timeout: c_int) -> c_int;
    pub fn fsync(fd: c_int) -> c_int;
    pub fn ftruncate(fd: c_int, len: off_t) -> c_int;
    pub fn pwrite(fd: c_int, buf: *const u8, n: usize, off: off_t) -> ssize_t;
    pub fn pread(fd: c_int, buf: *mut u8, n: usize, off: off_t) -> ssize_t;
    pub fn posix_fadvise(fd: c_int, off: off_t, len: off_t, advice: c_int) -> c_int;
    pub fn truncate(path: *const i8, len: off_t) -> c_int;
    pub fn fork() -> pid_t;
    pub fn execvp(file: *const i8, argv: *const *const i8) -> c_int;
    pub fn execv(file: *const i8, argv: *const *const i8) -> c_int;
    pub fn waitpid(pid: pid_t, status: *mut c_int, opts: c_int) -> pid_t;
    pub fn kill(pid: pid_t, sig: c_int) -> c_int;
    pub fn _exit(code: c_int) -> !;
    pub fn getpid() -> pid_t;
    pub fn getppid() -> pid_t;
    pub fn getpgid(pid: pid_t) -> pid_t;
    pub fn setpgid(pid: pid_t, pg: pid_t) -> c_int;
    pub fn getpgrp() -> pid_t;
    pub fn setsid() -> pid_t;
    pub fn getuid() -> u32;
    pub fn geteuid() -> u32;
    pub fn getgid() -> u32;
    pub fn getegid() -> u32;
    pub fn chdir(p: *const i8) -> c_int;
    pub fn fchdir(fd: c_int) -> c_int;
    pub fn umask(m: mode_t) -> mode_t;
    pub fn chmod(p: *const i8, m: mode_t) -> c_int;
    pub fn fchmod(fd: c_int, m: mode_t) -> c_int;
    pub fn chown(p: *const i8, u: u32, g: u32) -> c_int;
    pub fn link(a: *const i8, b: *const i8) -> c_int;
    pub fn mkfifo(p: *const i8, m: mode_t) -> c_int;
    pub fn access(p: *const i8, m: c_int) -> c_int;
    pub fn flock(fd: c_int, op: c_int) -> c_int;
    pub fn times(t: *mut tms) -> i64;
    pub fn sysconf(n: c_int) -> i64;
    pub fn strerror(e: c_int) -> *const i8;
    pub fn __errno_location() -> *mut c_int;
    pub fn stat(p: *const i8, st: *mut stat_t) -> c_int;
    pub fn lstat(p: *const i8, st: *mut stat_t) -> c_int;
    pub fn fstat(fd: c_int, st: *mut stat_t) -> c_int;
    pub fn utimensat(dirfd: c_int, p: *const i8, ts: *const [i64; 4], flags: c_int) -> c_int;
    pub fn ttyname(fd: c_int) -> *const i8;
    pub fn getlogin() -> *const i8;
    pub fn gethostname(buf: *mut u8, n: usize) -> c_int;
    pub fn signal(sig: c_int, h: usize) -> usize;
    // sockets
    pub fn socket(dom: c_int, ty: c_int, proto: c_int) -> c_int;
    pub fn bind(fd: c_int, addr: *const u8, len: u32) -> c_int;
    pub fn listen(fd: c_int, backlog: c_int) -> c_int;
    pub fn accept(fd: c_int, addr: *mut u8, len: *mut u32) -> c_int;
    pub fn connect(fd: c_int, addr: *const u8, len: u32) -> c_int;
    pub fn getsockname(fd: c_int, addr: *mut u8, len: *mut u32) -> c_int;
    pub fn getpeername(fd: c_int, addr: *mut u8, len: *mut u32) -> c_int;
    pub fn setsockopt(fd: c_int, lvl: c_int, name: c_int, v: *const u8, len: u32) -> c_int;
    pub fn getsockopt(fd: c_int, lvl: c_int, name: c_int, v: *mut u8, len: *mut u32) -> c_int;
    pub fn shutdown(fd: c_int, how: c_int) -> c_int;
    pub fn send(fd: c_int, b: *const u8, n: usize, fl: c_int) -> ssize_t;
    pub fn recv(fd: c_int, b: *mut u8, n: usize, fl: c_int) -> ssize_t;
    pub fn recvfrom(fd: c_int, b: *mut u8, n: usize, fl: c_int, addr: *mut u8, len: *mut u32) -> ssize_t;
    pub fn sendto(fd: c_int, b: *const u8, n: usize, fl: c_int, addr: *const u8, len: u32) -> ssize_t;
    pub fn socketpair(d: c_int, t: c_int, p: c_int, sv: *mut c_int) -> c_int;
    pub fn getaddrinfo(node: *const i8, service: *const i8, hints: *const addrinfo, res: *mut *mut addrinfo) -> c_int;
    pub fn freeaddrinfo(a: *mut addrinfo);
    pub fn gai_strerror(e: c_int) -> *const i8;
}

#[repr(C)]
pub struct addrinfo {
    pub ai_flags: c_int,
    pub ai_family: c_int,
    pub ai_socktype: c_int,
    pub ai_protocol: c_int,
    pub ai_addrlen: u32,
    pub ai_addr: *mut u8,
    pub ai_canonname: *mut i8,
    pub ai_next: *mut addrinfo,
}

pub const O_RDONLY: c_int = 0;
pub const O_WRONLY: c_int = 1;
pub const O_RDWR: c_int = 2;
pub const O_ACCMODE: c_int = 3;
pub const O_CREAT: c_int = 0o100;
pub const O_EXCL: c_int = 0o200;
pub const O_NOCTTY: c_int = 0o400;
pub const O_TRUNC: c_int = 0o1000;
pub const O_APPEND: c_int = 0o2000;
pub const O_NONBLOCK: c_int = 0o4000;
pub const O_DSYNC: c_int = 0o10000;
pub const O_SYNC: c_int = 0o4010000;
pub const O_DIRECTORY: c_int = 0o200000;
pub const O_NOFOLLOW: c_int = 0o400000;
pub const O_CLOEXEC: c_int = 0o2000000;
pub const O_TMPFILE: c_int = 0o20200000;
pub const F_GETFD: c_int = 1;
pub const F_SETFD: c_int = 2;
pub const F_GETFL: c_int = 3;
pub const F_SETFL: c_int = 4;
pub const FD_CLOEXEC: c_int = 1;
pub const WNOHANG: c_int = 1;
pub const WUNTRACED: c_int = 2;

pub fn errno() -> i32 {
    unsafe { *__errno_location() }
}
pub fn set_errno(e: i32) {
    unsafe { *__errno_location() = e }
}
pub fn strerror_s(e: i32) -> String {
    unsafe {
        let p = strerror(e);
        if p.is_null() {
            return format!("Unknown error {}", e);
        }
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}
pub fn cstr(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap()
}
pub fn cstr_b(s: &[u8]) -> CString {
    CString::new(s.iter().copied().filter(|&c| c != 0).collect::<Vec<u8>>()).unwrap()
}
/// Retries on EINTR. Returns -1 with errno set on error.
pub fn read_fd(fd: i32, buf: &mut [u8]) -> isize {
    read_fd_timeout(fd, buf, -1)
}

/// A blocking Ruby read must wait even when the descriptor has O_NONBLOCK.
/// IO#read_nonblock instead requests a single syscall through read_once.
pub fn read_fd_timeout(fd: i32, buf: &mut [u8], timeout_ms: i32) -> isize {
    // A socket that can never become readable (listening or unconnected) fails at once
    // with ENOTCONN in CRuby; poll(2) would wait forever (net-ftp's
    // `sock.read rescue nil` on its data-port listener).
    if !buf.is_empty() && wait_fd(fd, POLLIN, 0) == 0 {
        let mut b = 0u8;
        let r = unsafe { recv(fd, &mut b, 1, 0x2 /* MSG_PEEK */ | 0x40 /* MSG_DONTWAIT */) };
        if r < 0 && errno() == 107 {
            return -1;
        }
    }
    let mut wait = !buf.is_empty() && unsafe { fcntl(fd, F_GETFL) } & O_NONBLOCK == 0;
    loop {
        if wait {
            if let Err(e) = wait_io(fd, POLLIN, timeout_ms) {
                set_errno(e);
                return -1;
            }
        }
        let n = read_once(fd, buf);
        if n >= 0 || errno() != libc::EAGAIN {
            return n;
        }
        wait = true;
    }
}
pub fn read_once(fd: i32, buf: &mut [u8]) -> isize {
    loop {
        let n = unsafe { read(fd, buf.as_mut_ptr(), buf.len()) };
        if n < 0 && errno() == 4 {
            continue;
        }
        return n;
    }
}
/// Writes everything (loops on partial writes / EINTR). Err(errno) on failure.
pub fn write_all_fd(fd: i32, b: &[u8]) -> Result<(), i32> {
    write_all_timeout(fd, b, -1)
}
pub fn write_all_timeout(fd: i32, mut b: &[u8], timeout_ms: i32) -> Result<(), i32> {
    write_pending(fd, &mut b, timeout_ms)
}
/// Shrink the remaining slice after each successful write. A failed IO#flush
/// can then resume at the first unwritten byte, even after a scheduler wait.
pub(crate) fn write_pending(fd: i32, b: &mut &[u8], timeout_ms: i32) -> Result<(), i32> {
    // A blocking pipe/socket/tty whose buffer is full would block the OS thread, i.e.
    // every green thread (a writer thread feeding a reader in the main thread deadlocked:
    // rack spec_multipart). Wait for POLLOUT in the scheduler and write at most PIPE_BUF
    // bytes per call (atomic, cannot block once POLLOUT is reported). Regular files
    // go straight through. Only FIFOs: a datagram socket must get the whole
    // message in one call (EMSGSIZE), and regular files never block.
    let blocking = unsafe { fcntl(fd, F_GETFL) } & O_NONBLOCK == 0;
    let stream = blocking && stat_fd(fd).is_ok_and(|s| s.mode & 0o170000 == 0o010000);
    // A blocking SOCK_STREAM socket: send(MSG_DONTWAIT) and wait for POLLOUT in the scheduler
    // when the peer's window is full (CRuby sockets are nonblocking + wait): a writer thread
    // looping `socket.write` blocked the OS thread, i.e. every thread (puma
    // test_shutdown_body_timeout_bounds_many_streamed_chunked_bodies hung).
    if blocking && stream_socket(fd) {
        while !b.is_empty() {
            let n = unsafe { libc::send(fd, b.as_ptr() as *const _, b.len(), libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL) };
            if n < 0 {
                let e = errno();
                if e == 4 {
                    continue;
                }
                if e == 11 {
                    wait_io(fd, POLLOUT, timeout_ms)?;
                    continue;
                }
                return Err(e);
            }
            if n == 0 { return Err(libc::EIO); }
            *b = &b[n as usize..];
        }
        return Ok(());
    }
    while !b.is_empty() {
        let len = if stream {
            wait_io(fd, POLLOUT, timeout_ms)?;
            b.len().min(4096)
        } else {
            b.len()
        };
        let n = unsafe { write(fd, b.as_ptr(), len) };
        if n < 0 {
            let e = errno();
            if e == 4 {
                continue;
            }
            if e == 11 {
                // nonblocking fd: wait until writable
                wait_io(fd, POLLOUT, timeout_ms)?;
                continue;
            }
            return Err(e);
        }
        if n == 0 { return Err(libc::EIO); }
        *b = &b[n as usize..];
    }
    Ok(())
}
/// cpx2: is `fd` a regular file or a character device (a write to it never
/// needs the scheduler: `write_all_fd` would take its plain loop)?
/// `JDRUBY_WRITE_PLAIN=0`: never.
pub fn fd_plain(fd: i32) -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| std::env::var("JDRUBY_WRITE_PLAIN").as_deref() != Ok("0")) {
        return false;
    }
    stat_fd(fd).is_ok_and(|s| matches!(s.mode & 0o170000, 0o100000 | 0o020000))
}
/// The plain loop of [`write_all_fd`] (partial writes, EINTR, EAGAIN on a
/// nonblocking fd) for an fd [`fd_plain`] accepted.
pub fn write_all_plain(fd: i32, mut b: &[u8]) -> Result<(), i32> {
    write_pending_plain(fd, &mut b, -1)
}
pub(crate) fn write_pending_plain(fd: i32, b: &mut &[u8], timeout_ms: i32) -> Result<(), i32> {
    while !b.is_empty() {
        let n = unsafe { write(fd, b.as_ptr(), b.len()) };
        if n < 0 {
            let e = errno();
            if e == 4 {
                continue;
            }
            if e == 11 {
                wait_io(fd, POLLOUT, timeout_ms)?;
                continue;
            }
            return Err(e);
        }
        if n == 0 { return Err(libc::EIO); }
        *b = &b[n as usize..];
    }
    Ok(())
}
/// Is `fd` a connected-stream socket (SOCK_STREAM)? Datagram sockets keep plain write(2).
fn stream_socket(fd: i32) -> bool {
    let mut t: libc::c_int = 0;
    let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
    unsafe { libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_TYPE, &mut t as *mut _ as *mut _, &mut len) == 0 && t == libc::SOCK_STREAM }
}
/// poll() one fd; returns revents (0 on timeout).
pub fn wait_fd(fd: i32, ev: i16, timeout_ms: i32) -> i16 {
    let mut p = pollfd { fd, events: ev, revents: 0 };
    loop {
        let r = unsafe { poll(&mut p, 1, timeout_ms) };
        if r < 0 && errno() == 4 {
            continue;
        }
        return if r > 0 { p.revents } else { 0 };
    }
}
/// Like `wait_fd`, but while the fd is not ready the other green threads run
/// (jdruby_runtime::sched_wait_fd; when every thread is blocked the driver
/// sleeps in poll(2) on all waited fds). Returns revents, 0 on timeout.
/// Err(()) when the waiting thread was interrupted (Thread#raise/#kill,
/// deadlock): the exception is left in `main_thread().head.pending`.
pub fn wait_fd_sched_r(fd: i32, ev: i16, timeout_ms: i32) -> Result<i16, ()> {
    let r = wait_fd(fd, ev, 0);
    if r != 0 || timeout_ms == 0 {
        return Ok(r);
    }
    let dl = if timeout_ms < 0 { None } else { Some(std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms as u64)) };
    jdruby_runtime::sched_wait_fd(jdruby_runtime::main_thread(), fd, ev, dl).map_err(|_| ())
}
/// errno value meaning "interrupted by a pending Ruby exception" (E_SCHED)
pub const E_SCHED: i32 = 0x7fff_0001;
pub const E_READ_TIMEOUT: i32 = 0x7fff_0002;
pub const E_WRITE_TIMEOUT: i32 = 0x7fff_0003;
pub fn wait_io(fd: i32, ev: i16, timeout_ms: i32) -> Result<(), i32> {
    match wait_fd_sched_r(fd, ev, timeout_ms) {
        Err(()) => Err(E_SCHED),
        Ok(0) if timeout_ms < 0 => Err(libc::EAGAIN),
        Ok(0) if ev == POLLIN => Err(E_READ_TIMEOUT),
        Ok(0) => Err(E_WRITE_TIMEOUT),
        Ok(_) => Ok(()),
    }
}
/// Re-raise the exception that interrupted a scheduler wait.
pub fn sched_raise(_th: &mut jdruby_runtime::Thread) -> jdruby_runtime::Exc {
    jdruby_runtime::Exc
}
/// wait_fd_sched_r for builtins: an interruption becomes the Ruby exception.
pub fn wait_fd_th(th: &mut jdruby_runtime::Thread, fd: i32, ev: i16, timeout_ms: i32) -> Result<i16, jdruby_runtime::Exc> {
    wait_fd_sched_r(fd, ev, timeout_ms).map_err(|_| sched_raise(th))
}
pub fn set_nonblock(fd: i32, on: bool) {
    unsafe {
        let fl = fcntl(fd, F_GETFL);
        if fl >= 0 {
            fcntl(fd, F_SETFL, if on { fl | O_NONBLOCK } else { fl & !O_NONBLOCK });
        }
    }
}
pub fn set_cloexec(fd: i32, on: bool) {
    unsafe {
        let fl = fcntl(fd, F_GETFD);
        if fl >= 0 {
            fcntl(fd, F_SETFD, if on { fl | FD_CLOEXEC } else { fl & !FD_CLOEXEC });
        }
    }
}
pub fn stat_path(p: &str, follow: bool) -> Result<stat_t, i32> {
    stat_path_bytes(p.as_bytes(), follow)
}
pub fn stat_path_bytes(p: &[u8], follow: bool) -> Result<stat_t, i32> {
    // embedded files of an AOT executable (jdruby_runtime::vfs, cg18)
    if jdruby_runtime::vfs::active() && p.starts_with(jdruby_runtime::vfs::PREFIX.trim_end_matches('/').as_bytes()) {
        let p = std::str::from_utf8(p).map_err(|_| libc::ENOENT)?;
        let mut st = stat_t::default();
        match jdruby_runtime::vfs::kind(p) {
            Some(true) => st.mode = 0o040555,
            Some(false) => {
                st.mode = 0o100444;
                st.size = jdruby_runtime::vfs::get(p).map_or(0, |d| d.len() as i64);
            }
            None => return Err(2), // ENOENT
        }
        st.nlink = 1;
        st.blksize = 4096;
        return Ok(st);
    }
    let c = cstr_b(p);
    let mut st = stat_t::default();
    let r = unsafe { if follow { stat(c.as_ptr(), &mut st) } else { lstat(c.as_ptr(), &mut st) } };
    if r < 0 { Err(errno()) } else { Ok(st) }
}
pub fn stat_fd(fd: i32) -> Result<stat_t, i32> {
    let mut st = stat_t::default();
    let r = unsafe { fstat(fd, &mut st) };
    if r < 0 { Err(errno()) } else { Ok(st) }
}

/// Linux errno names (x86_64/aarch64 generic numbering).
pub const ERRNO_NAMES: &[(&str, i32)] = &[
    ("EPERM", 1), ("ENOENT", 2), ("ESRCH", 3), ("EINTR", 4), ("EIO", 5), ("ENXIO", 6), ("E2BIG", 7),
    ("ENOEXEC", 8), ("EBADF", 9), ("ECHILD", 10), ("EAGAIN", 11), ("ENOMEM", 12), ("EACCES", 13),
    ("EFAULT", 14), ("ENOTBLK", 15), ("EBUSY", 16), ("EEXIST", 17), ("EXDEV", 18), ("ENODEV", 19),
    ("ENOTDIR", 20), ("EISDIR", 21), ("EINVAL", 22), ("ENFILE", 23), ("EMFILE", 24), ("ENOTTY", 25),
    ("ETXTBSY", 26), ("EFBIG", 27), ("ENOSPC", 28), ("ESPIPE", 29), ("EROFS", 30), ("EMLINK", 31),
    ("EPIPE", 32), ("EDOM", 33), ("ERANGE", 34), ("EDEADLK", 35), ("ENAMETOOLONG", 36), ("ENOLCK", 37),
    ("ENOSYS", 38), ("ENOTEMPTY", 39), ("ELOOP", 40), ("ENOMSG", 42), ("EIDRM", 43), ("ENOSTR", 60),
    ("ENODATA", 61), ("ETIME", 62), ("ENOSR", 63), ("ENOLINK", 67), ("EPROTO", 71), ("EMULTIHOP", 72),
    ("EBADMSG", 74), ("EOVERFLOW", 75), ("EILSEQ", 84), ("EUSERS", 87), ("ENOTSOCK", 88),
    ("EDESTADDRREQ", 89), ("EMSGSIZE", 90), ("EPROTOTYPE", 91), ("ENOPROTOOPT", 92),
    ("EPROTONOSUPPORT", 93), ("ESOCKTNOSUPPORT", 94), ("ENOTSUP", 95), ("EPFNOSUPPORT", 96),
    ("EAFNOSUPPORT", 97), ("EADDRINUSE", 98), ("EADDRNOTAVAIL", 99), ("ENETDOWN", 100),
    ("ENETUNREACH", 101), ("ENETRESET", 102), ("ECONNABORTED", 103), ("ECONNRESET", 104),
    ("ENOBUFS", 105), ("EISCONN", 106), ("ENOTCONN", 107), ("ESHUTDOWN", 108), ("ETOOMANYREFS", 109),
    ("ETIMEDOUT", 110), ("ECONNREFUSED", 111), ("EHOSTDOWN", 112), ("EHOSTUNREACH", 113),
    ("EALREADY", 114), ("EINPROGRESS", 115), ("ESTALE", 116), ("EDQUOT", 122), ("ECANCELED", 125),
    ("EOWNERDEAD", 130), ("ENOTRECOVERABLE", 131),
    // compat12: the rest of Linux's errno set (CRuby defines all of them)
    ("ECHRNG", 44), ("EL2NSYNC", 45), ("EL3HLT", 46), ("EL3RST", 47), ("ELNRNG", 48), ("EUNATCH", 49),
    ("ENOCSI", 50), ("EL2HLT", 51), ("EBADE", 52), ("EBADR", 53), ("EXFULL", 54), ("ENOANO", 55),
    ("EBADRQC", 56), ("EBADSLT", 57), ("EBFONT", 59), ("ENONET", 64), ("ENOPKG", 65), ("EREMOTE", 66),
    ("EADV", 68), ("ESRMNT", 69), ("ECOMM", 70), ("EDOTDOT", 73), ("ENOTUNIQ", 76), ("EBADFD", 77),
    ("EREMCHG", 78), ("ELIBACC", 79), ("ELIBBAD", 80), ("ELIBSCN", 81), ("ELIBMAX", 82), ("ELIBEXEC", 83),
    ("ERESTART", 85), ("ESTRPIPE", 86), ("EUCLEAN", 117), ("ENOTNAM", 118), ("ENAVAIL", 119),
    ("EISNAM", 120), ("EREMOTEIO", 121), ("ENOMEDIUM", 123), ("EMEDIUMTYPE", 124), ("ENOKEY", 126),
    ("EKEYEXPIRED", 127), ("EKEYREVOKED", 128), ("EKEYREJECTED", 129), ("ERFKILL", 132), ("EHWPOISON", 133),
];
/// Errno classes CRuby defines with Errno 0 on Linux (other platforms' codes).
pub const ERRNO_ZERO_NAMES: &[&str] = &[
    "EAUTH", "EBADARCH", "EBADEXEC", "EBADMACHO", "EBADRPC", "ECAPMODE", "EDEVERR", "EDOOFUS", "EFTYPE",
    "EIPSEC", "ELAST", "ENEEDAUTH", "ENOATTR", "ENOPOLICY", "ENOTCAPABLE", "EPROCLIM", "EPROCUNAVAIL",
    "EPROGMISMATCH", "EPROGUNAVAIL", "EPWROFF", "EQFULL", "ERPCMISMATCH", "ESHLIBVERS",
];
pub fn errno_name(code: i32) -> Option<&'static str> {
    ERRNO_NAMES.iter().find(|(_, c)| *c == code).map(|(n, _)| *n)
}

pub const SIGNALS: &[(&str, i32)] = &[
    ("EXIT", 0), ("HUP", 1), ("INT", 2), ("QUIT", 3), ("ILL", 4), ("TRAP", 5), ("ABRT", 6), ("IOT", 6),
    ("BUS", 7), ("FPE", 8), ("KILL", 9), ("USR1", 10), ("SEGV", 11), ("USR2", 12), ("PIPE", 13),
    ("ALRM", 14), ("TERM", 15), ("CHLD", 17), ("CLD", 17), ("CONT", 18), ("STOP", 19),
    ("TSTP", 20), ("TTIN", 21), ("TTOU", 22), ("URG", 23), ("XCPU", 24), ("XFSZ", 25), ("VTALRM", 26),
    ("PROF", 27), ("WINCH", 28), ("IO", 29), ("POLL", 29), ("PWR", 30), ("SYS", 31),
];
pub fn signo(name: &str) -> Option<i32> {
    let n = name.strip_prefix("SIG").unwrap_or(name);
    SIGNALS.iter().find(|(s, _)| *s == n).map(|(_, c)| *c)
}
pub fn signame(no: i32) -> Option<&'static str> {
    SIGNALS.iter().find(|(_, c)| *c == no).map(|(n, _)| *n)
}
