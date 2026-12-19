//! IO, File, File::Stat, Dir on raw file descriptors (see sys.rs), with
//! CRuby-style user-space read/write buffering. STDOUT is buffered and flushed
//! before anything is written to STDERR, before fork/exec and at exit.
use crate::sys;
use crate::util::*;
use jdruby_runtime::*;
use std::cell::UnsafeCell;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
#[path = "io/ownership.rs"]
pub(crate) mod ownership;
use ownership::Owner;

/// RFILE is only needed by extensions that access the legacy IO layout.
/// Each IO gets its own stable view on first use. A dup owns a new view.
/// Keep C's pointer valid across later mutable accesses to the IO. The
/// GVL serializes all access, and the allocation lives until its IO dies.
#[derive(Default)]
struct ExtensionIo(Option<Box<UnsafeCell<RbFile>>>);
impl Clone for ExtensionIo {
    fn clone(&self) -> Self { Self::default() }
}

#[derive(Clone)]
pub struct Io {
    pub fd: i32,
    initialized: bool,
    extension: ExtensionIo,
    owner: Owner,
    /// separate write fd for duplex popen ("r+"), else -1
    pub wfd: i32,
    write_owner: Owner,
    pub duplex: bool,
    timeout_ms: i32,
    waiting_fibers: Vec<Value>,
    pub rbuf: Vec<u8>,
    pub rpos: usize,
    pub wbuf: Vec<u8>,
    pub sync: bool,
    pub can_read: bool,
    pub can_write: bool,
    pub closed: bool,
    pub path: Option<String>,
    original_path: Option<(Vec<u8>, u64)>,
    pub lineno: i64,
    pub binmode: bool,
    pub append: bool,
    pub autoclose: bool,
    /// popen child pid (0: none)
    pub pid: i32,
    pub ext_enc: Option<u64>,
    pub int_enc: Option<u64>,
    /// write newline decorator: 0 none, 1 crlf (newline: :crlf / crlf_newline:), 2 cr
    pub wnl: u8,
    /// cpx2: the write fd number once fstat showed a regular file or character
    /// device (-1: not known): such writes skip the per-write fcntl + getsockopt
    /// of `sys::write_all_fd` (2 of 3 syscalls of every log line).
    pub wplain_fd: i32,
}
impl Drop for Io {
    fn drop(&mut self) {
        // No syscalls, callbacks, allocations or scheduler interaction during
        // a GC sweep. The close records are allocated with the descriptors.
        let buffered = std::mem::take(&mut self.wbuf);
        if self.wfd >= 0 {
            self.write_owner.finish(self.autoclose, buffered);
            self.owner.finish(self.autoclose, Vec::new());
        } else {
            self.owner.finish(self.autoclose, buffered);
        }
    }
}
impl Payload for Io {
    fn trace(&mut self, visitor: &mut jdruby_gc::Visitor) {
        if let Some(view) = self.extension.0.as_deref() {
            // The collector has exclusive access during tracing.
            let info = unsafe { &mut (*view.get()).info };
            visitor.visit_slot(&mut info.self_);
            visitor.visit_slot(&mut info.pathv);
            visitor.visit_slot(&mut info.ecopts);
        }
        for fiber in &mut self.waiting_fibers {
            visitor.visit_slot(fiber);
        }
    }
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        // IO#initialize_copy duplicates the descriptors after flushing. Opening
        // them here as well leaks a pair on every IO#dup.
        Some(Io::blank(-1))
    }
}
impl Io {
    pub fn blank(fd: i32) -> Box<Io> {
        Box::new(Io { fd, initialized: fd >= 0, extension: ExtensionIo::default(), owner: Owner::default(), wfd: -1, write_owner: Owner::default(), duplex: false, timeout_ms: -1, waiting_fibers: Vec::new(), rbuf: Vec::new(), rpos: 0, wbuf: Vec::new(), sync: false, can_read: false, can_write: false, closed: fd < 0, path: None, original_path: None, lineno: 0, binmode: false, append: false, autoclose: true, pid: 0, ext_enc: None, int_enc: None, wnl: 0, wplain_fd: -1 })
    }
    fn native_fd(&self) -> i32 {
        if self.closed || self.owner.revoked() { -1 } else { self.fd }
    }
    fn refresh_extension(&mut self) {
        let Some(view) = self.extension.0.as_deref() else { return };
        // FMODE_* as declared by include/ruby/io.h.
        let mode = self.can_read as i32 | ((self.can_write as i32) << 1)
            | ((self.binmode as i32) << 2) | ((self.sync as i32) << 3)
            | ((self.duplex as i32) << 5) | ((self.append as i32) << 6)
            | (((!self.autoclose) as i32) << 16);
        let view = view.get();
        // The box never moves beyond its initial allocation. No Ruby
        // calls, allocations or scheduler yields while updating the view.
        unsafe {
            (*view).fptr = if self.initialized { &raw mut (*view).info } else { std::ptr::null_mut() };
            (*view).info.fd = self.native_fd();
            (*view).info.mode = mode;
        }
    }
    fn replace_stream(&mut self, mut stream: Io) {
        // C callers may hold a pointer while Ruby invokes IO#reopen.
        stream.extension = std::mem::take(&mut self.extension);
        *self = stream;
        self.refresh_extension();
    }
    pub(crate) fn own_descriptors(&mut self) {
        self.owner = Owner::new(self.fd);
        if self.wfd >= 0 { self.write_owner = Owner::new(self.wfd); }
    }
    pub(crate) fn descriptor_changed(&self, fd: i32, generation: &ownership::Watch) -> bool {
        self.closed || self.fd != fd || generation.changed(&self.owner)
    }
    fn wfd(&self) -> i32 {
        if self.wfd >= 0 { self.wfd } else { self.fd }
    }
    fn descriptor(&self, write: bool) -> (i32, &Owner) {
        if write && self.wfd >= 0 { (self.wfd, &self.write_owner) } else { (self.fd, &self.owner) }
    }
    /// cpx2: write(2) of `b` to the write fd. A regular file or character
    /// device (classified once per fd number by fstat) takes the plain loop;
    /// pipes, sockets and unknown fds take `sys::write_all_fd`, which asks
    /// fcntl and getsockopt on every call. `JDRUBY_WRITE_PLAIN=0`: always that.
    fn write_out(&mut self, mut b: &[u8]) -> Result<(), i32> {
        self.write_pending(&mut b)
    }
    fn write_pending(&mut self, b: &mut &[u8]) -> Result<(), i32> {
        let (fd, owner) = self.descriptor(true);
        if owner.revoked() { return Err(libc::EBADF); }
        if self.wplain_fd != fd {
            if fd < 0 || !sys::fd_plain(fd) {
                return sys::write_pending(fd, b, self.timeout_ms);
            }
            self.wplain_fd = fd;
        }
        sys::write_pending_plain(fd, b, self.timeout_ms)
    }
    fn unread(&self) -> &[u8] {
        &self.rbuf[self.rpos..]
    }
    fn consume(&mut self, n: usize) -> Vec<u8> {
        let v = self.rbuf[self.rpos..self.rpos + n].to_vec();
        self.rpos += n;
        if self.rpos == self.rbuf.len() {
            self.rbuf.clear();
            self.rpos = 0;
        }
        v
    }
    /// Reads more bytes into the buffer; Ok(0) at EOF.
    fn fill(&mut self) -> Result<usize, i32> {
        self.fill_max(65536)
    }
    /// Like fill, but one read(2) of at most `cap` bytes: IO#read(n)/readpartial/read_nonblock
    /// read only what they return, as CRuby (rb_io_read_memory into the result), so the rest
    /// stays in the kernel and select/nio4r still see the fd readable (nio4r tcp_socket_spec).
    fn fill_max(&mut self, cap: usize) -> Result<usize, i32> {
        self.fill_raw(cap, false)
    }
    fn fill_raw(&mut self, cap: usize, nonblock: bool) -> Result<usize, i32> {
        if !self.wbuf.is_empty() {
            self.flush()?;
        }
        if self.rpos > 0 {
            self.rbuf.drain(..self.rpos);
            self.rpos = 0;
        }
        let mut tmp = [0u8; 65536];
        let cap = cap.clamp(1, tmp.len());
        let n = if nonblock && sys::stat_fd(self.fd).is_ok_and(|st| st.mode & S_IFMT == libc::S_IFSOCK) {
            // Linux can perform one nonblocking socket operation without
            // changing the descriptor's flags (BasicSocket#read_nonblock).
            unsafe { libc::recv(self.fd, tmp.as_mut_ptr().cast(), cap, libc::MSG_DONTWAIT) }
        } else if nonblock {
            sys::set_nonblock(self.fd, true);
            sys::read_once(self.fd, &mut tmp[..cap])
        } else {
            sys::read_fd_timeout(self.fd, &mut tmp[..cap], self.timeout_ms)
        };
        if n < 0 {
            return Err(sys::errno());
        }
        self.rbuf.extend_from_slice(&tmp[..n as usize]);
        Ok(n as usize)
    }
    /// IO#read(n): up to `n` bytes, blocking until `n` or EOF, never reading ahead.
    fn read_n_exact(&mut self, n: usize) -> Result<Vec<u8>, i32> {
        while self.unread().len() < n {
            let want = n - self.unread().len();
            if self.fill_max(want)? == 0 {
                break;
            }
        }
        let k = n.min(self.unread().len());
        Ok(self.consume(k))
    }
    pub fn flush(&mut self) -> Result<(), i32> {
        if self.wbuf.is_empty() {
            return Ok(());
        }
        let (fd, owner) = self.descriptor(true);
        let generation = owner.watch();
        let mut b = std::mem::take(&mut self.wbuf);
        let mut pending = b.as_slice();
        let result = self.write_pending(&mut pending);
        // A scheduler callback can reopen this IO in place. Never put the
        // unsent bytes for the old file in the replacement's buffer.
        let (now, owner) = self.descriptor(true);
        if fd != now || !generation.same_generation(owner) {
            return result.and(Err(libc::EBADF));
        }
        if result.is_err() && !self.closed {
            let sent = b.len() - pending.len();
            b.drain(..sent);
            b.append(&mut self.wbuf);
            self.wbuf = b;
        } else if self.wbuf.is_empty() {
            b.clear();
            self.wbuf = b;
        }
        result
    }
    /// Before writing to a seekable fd that has read-ahead, rewind the OS position.
    /// Sockets, pipes and ttys cannot seek: their read-ahead is data that was already
    /// received and must stay buffered (a server reading pipelined requests writes the
    /// first reply while the next request sits in rbuf: redis-client `pipelined`,
    /// tests/gems/repro/socket_buffered_thread.rb).
    fn drop_readahead(&mut self) {
        let n = self.unread().len();
        if self.wfd >= 0 {
            return;
        }
        if n > 0 && unsafe { sys::lseek(self.fd, -(n as i64), 1) } < 0 {
            return;
        }
        self.rbuf.clear();
        self.rpos = 0;
    }
    pub fn write_bytes(&mut self, b: &[u8]) -> Result<(), i32> {
        if !self.rbuf.is_empty() {
            self.drop_readahead();
        }
        // io_binwrite sends the caller's data directly when the write would
        // fill the 8 KiB buffer. Only earlier buffered bytes survive a failure.
        if self.sync || self.wbuf.len().saturating_add(b.len()) >= 8192 {
            self.flush()?;
            return self.write_out(b);
        }
        self.wbuf.extend_from_slice(b);
        Ok(())
    }
    fn read_all(&mut self) -> Result<Vec<u8>, i32> {
        loop {
            if self.fill()? == 0 {
                break;
            }
        }
        let n = self.unread().len();
        Ok(self.consume(n))
    }

    /// Some bytes (at most n): what is buffered, else one read(2).
    fn read_partial(&mut self, n: usize) -> Result<Vec<u8>, i32> {
        if self.unread().is_empty() {
            self.fill_max(n)?;
        }
        let k = n.min(self.unread().len());
        Ok(self.consume(k))
    }
    fn at_eof(&mut self) -> Result<bool, i32> {
        if !self.unread().is_empty() {
            return Ok(false);
        }
        Ok(self.fill()? == 0)
    }
    /// One line. `sep` None = read all; Some(b"") = paragraph mode.
    pub fn read_line(&mut self, sep: Option<&[u8]>, limit: Option<usize>) -> Result<Option<Vec<u8>>, i32> {
        Ok(self.getline(sep, limit)?.map(|(bytes, _)| bytes))
    }
    fn skip_linebreaks(&mut self, newline: &[u8]) -> Result<(), i32> {
        loop {
            let unread = self.unread();
            if unread.len() < newline.len() && newline.starts_with(unread) {
                if self.fill()? == 0 { return Ok(()); }
            } else if unread.starts_with(newline) {
                self.rpos += newline.len();
            } else {
                return Ok(());
            }
        }
    }
    // The boolean marks an actual record end. A fragment returned solely
    // because of a byte limit does not advance lineno (rb_io_getline_0).
    fn getline(&mut self, sep: Option<&[u8]>, limit: Option<usize>) -> Result<Option<(Vec<u8>, bool)>, i32> {
        if limit == Some(0) { return Ok(Some((vec![], false))); }
        if sep.is_none() && limit.is_none() {
            let data = self.read_all()?;
            return Ok((!data.is_empty()).then_some((data, true)));
        }
        let paragraph = sep.is_some_and(|s| s.is_empty());
        let breaks = if paragraph { paragraph_separator(enc_for(self)) } else { b"" };
        let sep = if paragraph { Some(breaks) } else { sep };
        let newline = &breaks[..breaks.len() / 2];
        if paragraph { self.skip_linebreaks(newline)?; }
        let mut scanned: usize = 0;
        let mut end = limit.unwrap_or(usize::MAX);
        let mut extra = 16;
        loop {
            let buf = self.unread();
            let scan_to = end.min(buf.len());
            if let Some(sep) = sep {
                let start = scanned.saturating_sub(sep.len() - 1);
                if let Some(p) = find_sub(&buf[start..scan_to], sep) {
                    let line = self.consume(start + p + sep.len());
                    if paragraph { self.skip_linebreaks(newline)?; }
                    return Ok(Some((line, true)));
                }
            }
            scanned = scan_to;
            if scan_to == end {
                if extra > 0 && incomplete_tail(&buf[..end], enc_for(self)) {
                    // A byte limit may be extended by up to 16 bytes for a
                    // partial character, including across successive reads.
                    extra -= 1;
                    end += 1;
                    continue;
                }
                let line = self.consume(end);
                if paragraph { self.skip_linebreaks(newline)?; }
                return Ok(Some((line, false)));
            }
            if self.fill()? == 0 {
                let n = self.unread().len();
                return Ok((n != 0).then(|| (self.consume(n), true)));
            }
        }
    }
    pub fn close_fds(&mut self) {
        let fd = self.fd;
        let generation = self.owner.watch();
        let _ = self.flush();
        if self.fd == fd && generation.same_generation(&self.owner) {
            drop(generation);
            self.release_fds();
        }
    }
    fn release_fds(&mut self) {
        if self.owner.release(self.fd, self.autoclose) {
            sched_fd_closed(self.fd);
            unsafe { sys::close(self.fd) };
        }
        if self.write_owner.release(self.wfd, self.autoclose) {
            sched_fd_closed(self.wfd);
            unsafe { sys::close(self.wfd) };
        }
        self.fd = -1;
        self.wfd = -1;
        self.closed = true;
        self.can_read = false;
        self.can_write = false;
        self.refresh_extension();
        self.rbuf.clear();
        self.rpos = 0;
        self.wbuf.clear();
    }
}
fn paragraph_separator(enc: u64) -> &'static [u8] {
    use crate::string::{mb_kind, MbKind::*};
    match mb_kind(enc) {
        Utf16Le => b"\n\0\n\0",
        Utf16Be => b"\0\n\0\n",
        Utf32Le => b"\n\0\0\0\n\0\0\0",
        Utf32Be => b"\0\0\0\n\0\0\0\n",
        _ => b"\n\n",
    }
}
fn incomplete_tail(bytes: &[u8], enc: u64) -> bool {
    use crate::string::{char_incomplete, kind_char_len, mb_kind, MbKind::*};
    let kind = mb_kind(enc);
    match kind {
        Single => false,
        Utf8 => {
            for i in (bytes.len().saturating_sub(3)..bytes.len()).rev() {
                if bytes[i] & 0xc0 != 0x80 {
                    return char_incomplete(kind, &bytes[i..]);
                }
            }
            false
        }
        Utf32Le | Utf32Be => bytes.len() % 4 != 0,
        Utf16Le | Utf16Be => bytes.len() % 2 != 0 ||
            bytes.len() >= 2 && char_incomplete(kind, &bytes[bytes.len() - 2..]),
        _ => {
            let mut i = 0;
            while i < bytes.len() {
                if char_incomplete(kind, &bytes[i..]) { return true; }
                i += kind_char_len(kind, bytes, i);
            }
            false
        }
    }
}
fn find_sub(h: &[u8], n: &[u8]) -> Option<usize> {
    if n.len() == 1 {
        return h.iter().position(|&c| c == n[0]);
    }
    if n.is_empty() || h.len() < n.len() {
        return None;
    }
    h.windows(n.len()).position(|w| w == n)
}

pub fn io(v: Value) -> Option<&'static mut Io> {
    typed::<Io>(v)
}
fn closed_stream(th: &mut Thread) -> Exc {
    th.raise(vm().c.io_error, "closed stream")
}
/// The C API needs to distinguish an allocated IO from a closed IO. It
/// must not invoke Ruby's #closed?, #fileno or #to_io on native streams.
fn native_descriptor(obj: Value) -> Option<IoDescriptor> {
    // Native cleanup code can ask whether the stream is closed. Avoid
    // typed::<Io>, whose mutable access can enqueue a GC write barrier.
    if !is_kind(obj, Kind::Io) || inline_tag(obj) != 0 { return None; }
    let payload: &dyn std::any::Any = rtyped(obj).p.as_deref()?;
    let i = payload.downcast_ref::<Io>()?;
    Some(IoDescriptor { initialized: i.initialized, fd: i.native_fd() })
}
fn native_rfile(th: &mut Thread, obj: Value) -> R<*mut RbFile> {
    let i = io(obj).ok_or_else(|| th.type_error("expected IO"))?;
    let view = i.extension.0.get_or_insert_with(Box::default).get();
    // This reference points back to the owning IO and is traced with it.
    unsafe { (*view).info.self_ = obj; }
    i.refresh_extension();
    Ok(view)
}
pub fn io_of(th: &mut Thread, v: Value) -> R<&'static mut Io> {
    match io(v) {
        Some(i) if i.owner.revoked() => Err(sys_err(th, libc::EBADF, "")),
        Some(i) if !i.closed => Ok(i),
        Some(_) => Err(closed_stream(th)),
        None => Err(th.type_error(format!("no implicit conversion of {} into IO", class_name(obj_class(v))))),
    }
}
fn interval_ms(th: &mut Thread, t: Value) -> R<i32> {
    let f = expect_f64(th, t)?;
    if f.is_nan() {
        let desc = inspect_str(th, t)?;
        return Err(th.range_error(format!("{} out of Time range", desc)));
    }
    if f < 0.0 {
        return Err(th.arg_error("time interval must not be negative"));
    }
    if f.is_infinite() {
        return Ok(-1);
    }
    Ok((f * 1000.0).ceil() as i32)
}

fn io_set_timeout(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let ms = if a[0].truthy() { interval_ms(th, a[0])? } else { -1 };
    io_of(th, s)?.timeout_ms = ms;
    ivar_set_raw(s, intern("__timeout"), a[0]);
    Ok(s)
}

/// Preserve the IO object's identity and the original timeout when dispatching
/// to Fiber.scheduler. The scheduler distinguishes nil (no event) from false
/// (a timeout) while a blocking socket operation is pending.
pub(crate) fn wait_for_io(th: &mut Thread, s: Value, events: i64, timeout: Value) -> R {
    let write = events & 4 != 0 && events & 3 == 0;
    let (fd, owner) = io_of(th, s)?.descriptor(write);
    let generation = owner.watch();
    let changed = |i: &Io| {
        let (now, owner) = i.descriptor(write);
        i.closed || now != fd || generation.changed(owner)
    };
    let scheduler = crate::conc::current_scheduler();
    if !scheduler.is_nil() {
        let fiber = crate::conc::fiber_current();
        io_of(th, s)?.waiting_fibers.push(fiber);
        wb(s, fiber);
        let result = call_str(th, scheduler, "io_wait", &[s, fix(events), timeout]);
        let i = io(s).unwrap();
        i.waiting_fibers.retain(|&f| f != fiber);
        if result.is_ok() && changed(i) {
            return Err(th.raise(vm().c.io_error, "stream closed in another thread"));
        }
        return result;
    }
    let ms = if timeout.is_nil() { io_of(th, s)?.timeout_ms } else { interval_ms(th, timeout)? };
    if changed(io_of(th, s)?) {
        return Err(th.raise(vm().c.io_error, "stream closed in another thread"));
    }
    let mut mask = 0;
    if events & 1 != 0 { mask |= sys::POLLIN; }
    if events & 2 != 0 { mask |= sys::POLLPRI; }
    if events & 4 != 0 { mask |= sys::POLLOUT; }
    let r = sys::wait_fd_th(th, fd, mask, ms)?;
    if io(s).is_some_and(|i| changed(i)) {
        return Err(th.raise(vm().c.io_error, "stream closed in another thread"));
    }
    if r == 0 {
        return Ok(Value::FALSE);
    }
    let mut out = 0;
    let all = r & (sys::POLLERR | sys::POLLHUP | sys::POLLNVAL) != 0;
    if events & 1 != 0 && (all || r & sys::POLLIN != 0) { out |= 1; }
    if events & 2 != 0 && r & sys::POLLPRI != 0 { out |= 2; }
    if events & 4 != 0 && (all || r & sys::POLLOUT != 0) { out |= 4; }
    Ok(fix(out))
}

fn wait_result(th: &mut Thread, s: Value, events: i64, timeout: Value, modern: bool) -> R {
    let ready = wait_for_io(th, s, events, timeout)?;
    if !ready.truthy() {
        return Ok(Value::NIL);
    }
    if expect_int(th, ready)? & events == 0 {
        return Ok(Value::FALSE);
    }
    Ok(if modern { ready } else { s })
}

fn wait_event(th: &mut Thread, s: Value, a: &[Value], event: i64) -> R {
    if event == 4 {
        writable(th, s)?;
    } else if !readable(th, s)?.unread().is_empty() {
        return Ok(Value::TRUE);
    }
    check_args(th, a, 0, 1)?;
    wait_result(th, s, event, a.first().copied().unwrap_or(Value::NIL), false)
}

/// IO#wait(events, timeout) returns an event mask. The older symbolic modes
/// return the receiver or true when the input is already buffered.
fn io_wait(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let modern = a.len() == 2 && !a[0].is_static_sym() && !a[1].is_static_sym();
    let (events, timeout) = if modern {
        let events = expect_int(th, a[0])?;
        if events <= 0 {
            return Err(th.arg_error("Events must be positive integer!"));
        }
        (events, a[1])
    } else {
        let mut ev = 0;
        let mut timeout = None;
        for &v in a {
            if v.is_static_sym() {
                ev |= match sym_str(v) {
                    "r" | "read" | "readable" => 1,
                    "w" | "write" | "writable" => 4,
                    "rw" | "read_write" | "readable_writable" => 5,
                    m => return Err(th.arg_error(format!("unsupported mode: {}", m))),
                };
            } else if timeout.is_some() {
                return Err(th.arg_error("timeout given more than once"));
            } else {
                interval_ms(th, v)?;
                timeout = Some(v);
            }
        }
        (if ev == 0 { 1 } else { ev }, timeout.unwrap_or(Value::NIL))
    };
    if events & 1 != 0 && !io_of(th, s)?.unread().is_empty() {
        return Ok(if modern { fix(1) } else { Value::TRUE });
    }
    wait_result(th, s, events, timeout, modern)
}

fn io_nonblock(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    check_args(th, a, 0, 1)?;
    let i = io_of(th, s)?;
    let fd = i.fd;
    let generation = i.owner.watch();
    let was = unsafe { sys::fcntl(fd, sys::F_GETFL) } & sys::O_NONBLOCK != 0;
    let target = a.first().is_none_or(|v| v.truthy());
    if target != was {
        sys::set_nonblock(fd, target);
    }
    let result = yield1(th, b, s);
    if was != target && io(s).is_some_and(|i| i.fd == fd && !generation.changed(&i.owner)) {
        sys::set_nonblock(fd, was);
    }
    result
}
fn readable(th: &mut Thread, v: Value) -> R<&'static mut Io> {
    let i = io_of(th, v)?;
    if !i.can_read {
        return Err(th.raise(vm().c.io_error, "not opened for reading"));
    }
    Ok(i)
}
fn writable(th: &mut Thread, v: Value) -> R<&'static mut Io> {
    let i = io_of(th, v)?;
    if i.wfd >= 0 && i.write_owner.revoked() { return Err(sys_err(th, libc::EBADF, "")); }
    if !i.can_write {
        return Err(th.raise(vm().c.io_error, "not opened for writing"));
    }
    Ok(i)
}
fn sys_err(th: &mut Thread, e: i32, detail: &str) -> Exc {
    if e == sys::E_SCHED {
        return sys::sched_raise(th);
    }
    if matches!(e, sys::E_READ_TIMEOUT | sys::E_WRITE_TIMEOUT) {
        return io_timeout(th, e == sys::E_READ_TIMEOUT);
    }
    crate::exception::raise_errno_at(th, e, "", detail)
}
pub(crate) fn io_timeout(th: &mut Thread, reading: bool) -> Exc {
    let c = const_get_own(vm().c.io, intern("TimeoutError")).unwrap_or(vm().c.io_error);
    let state = if reading { "readable" } else { "writable" };
    th.raise(c, format!("Timed out waiting for IO to become {}!", state))
}
pub fn new_io_fd(cls: Value, fd: i32, r: bool, w: bool, path: Option<String>) -> Value {
    let mut b = Io::blank(fd);
    b.can_read = r;
    b.can_write = w;
    b.path = path;
    b.sync = fd == 2;
    typed_new(cls, Kind::Io, b)
}
/// A scheduler receives an IO even if the calling library owns only a
/// numeric fd. Borrow its generation without claiming a socket in setup.
pub(crate) fn scheduler_io(fd: i32, write: bool) -> (Value, ownership::Watch) {
    let mut i = Io::blank(fd);
    i.can_read = !write;
    i.can_write = write;
    i.autoclose = false;
    i.owner = Owner::borrowed(ownership::Watch::for_fd(fd));
    let generation = i.owner.watch();
    (typed_new(vm().c.io, Kind::Io, i), generation)
}
pub(crate) fn scheduler_io_changed(stream: Value, fd: i32, generation: &ownership::Watch) -> bool {
    io(stream).is_none_or(|i| i.descriptor_changed(fd, generation))
}
fn std_obj(name: &str) -> Value {
    const_get_own(vm().c.object, intern(name)).unwrap_or(Value::NIL)
}
/// CRuby prep_stdio constructs independent wrappers around descriptors
/// 0, 1 and 2. The caller holds a root scope until all three are installed.
pub(crate) fn standard_streams() -> [Value; 3] {
    let cls = vm().c.io;
    std::array::from_fn(|n| {
        let fd = n as i32;
        let path = ["<STDIN>", "<STDOUT>", "<STDERR>"][n];
        let v = root(new_io_fd(cls, fd, n == 0, n != 0, Some(path.into())));
        let stream = io(v).unwrap();
        stream.autoclose = false;
        if crate::process::absent_standard_fd(fd) {
            stream.closed = true;
            stream.fd = -1;
        }
        v
    })
}
pub fn flush_stdout(_th: &mut Thread) {
    if ractor_seen() {
        if let Some(stdout) = crate::conc::ractor_stdio(1) {
            if let Some(i) = io(stdout) { let _ = i.flush(); }
            if let Some(i) = io(gvar_raw("$stderr")) { let _ = i.flush(); }
            return;
        }
    }
    for n in ["STDOUT", "STDERR"] {
        if let Some(i) = io(std_obj(n)) {
            let _ = i.flush();
        }
    }
    if let Some(i) = io(gvar_raw("$stdout")) {
        let _ = i.flush();
    }
}
/// Flushes every buffered IO the program can reach cheaply (std streams).
pub fn flush_all(th: &mut Thread) {
    flush_stdout(th);
}
pub fn io_write_bytes(i: &mut Io, b: &[u8]) {
    let _ = i.write_bytes(b);
}
pub fn io_flush(i: &mut Io) {
    let _ = i.flush();
}
/// `$stdout.write(bytes)` with a fast path for a real IO.
pub fn write_out(th: &mut Thread, b: &[u8]) -> R<()> {
    let out = gvar_raw("$stdout");
    if let Some(i) = io(out) {
        if !i.closed && i.can_write {
            if let Err(e) = i.write_bytes(b) {
                let so = is_stdout_obj(i);
                return Err(epipe_err(th, so, e, "<STDOUT>"));
            }
            return Ok(());
        }
    }
    call_str(th, out, "write", &[str_new(b)])?;
    Ok(())
}
pub fn write_err(th: &mut Thread, b: &[u8]) -> R<()> {
    flush_stdout(th);
    let e = gvar_raw("$stderr");
    if let Some(i) = io(e) {
        if !i.closed {
            let _ = i.write_bytes(b);
            return Ok(());
        }
    }
    call_str(th, e, "write", &[str_new(b)])?;
    Ok(())
}
fn enc_for(i: &Io) -> u64 {
    // no external encoding set: Encoding.default_external at read time (compat5: msgpack
    // specs set it to BINARY and read a Tempfile)
    if i.binmode { i.ext_enc.unwrap_or(ENC_BINARY) } else { i.ext_enc.unwrap_or_else(|| crate::string::DEF_EXT.load(std::sync::atomic::Ordering::Relaxed)) }
}
fn mkstr(i: &Io, b: Vec<u8>) -> Value {
    str_from_vec(b, enc_for(i))
}
/// Character reads of an IO with an internal encoding return strings transcoded from the
/// external one (CRuby io_enc_str / READ_CHAR_PENDING path; ruby/spec core/io/read_spec
/// "with internal encoding"): `IO#read` (no length), gets/each_line/readlines.
fn transcode_in(th: &mut Thread, s: Value, int: Option<u64>, v: Value) -> R {
    match int {
        Some(e) if str_enc(v) != e && str_enc(v) != ENC_BINARY => {
            let opts = ivar_get(s, intern("__transcode_opts"));
            let enc = crate::string::enc_object(e);
            if opts.is_nil() {
                call(th, v, intern("encode"), &[enc])
            } else {
                call_kw(th, v, intern("encode"), &[enc, opts], Value::NIL, true)
            }
        }
        _ => Ok(v),
    }
}

// ---- line-reading arguments -----------------------------------------------------------------
pub(crate) struct LineArgs {
    pub sep: Option<Vec<u8>>,
    pub limit: Option<usize>,
    pub chomp: bool,
    sep_enc: u64,
    default_sep: bool,
}
pub(crate) fn line_args(th: &mut Thread, a: &[Value], stringio: bool) -> R<LineArgs> {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 0, 2)?;
    if let Some(h) = kw.filter(|_| stringio) {
        let mut unknown = Vec::new();
        for (k, _) in hash_pairs(h) {
            if k != intern("chomp") { unknown.push(inspect_str(th, k)?); }
        }
        if !unknown.is_empty() {
            let plural = if unknown.len() > 1 { "s" } else { "" };
            return Err(th.arg_error(format!("unknown keyword{}: {}", plural, unknown.join(", "))));
        }
    }
    let chomp = kw_get(th, kw, "chomp")?.is_some_and(|v| v.truthy())
        && !(stringio && a.first().is_some_and(|v| v.is_nil()));
    let _g = root_scope();
    let mut sep = root(gvar_raw("$/"));
    let mut limit = None;
    match a.as_slice() {
        [] => {}
        [v] if v.is_nil() || is_string(*v) => sep = *v,
        [v] => {
            // rb_check_string_type falls back to #to_int when #to_str
            // returns nil. A different non-string result is a TypeError.
            match call_opt(th, *v, sym::TO_STR, &[])? {
                Some(value) if is_string(value) => sep = root(value),
                Some(value) if !value.is_nil() => {
                    let c = class_name(obj_class(*v));
                    return Err(th.type_error(format!("can't convert {} to String ({}#to_str gives {})", c, c, class_name(obj_class(value)))));
                }
                _ => limit = Some(expect_int(th, *v)?),
            }
        }
        [v, l] => {
            sep = if v.is_nil() { *v } else { root(expect_str(th, *v)?) };
            if !l.is_nil() { limit = Some(expect_int(th, *l)?); }
        }
        _ => unreachable!(),
    }
    Ok(LineArgs {
        sep: (!sep.is_nil()).then(|| str_bytes(sep).to_vec()),
        sep_enc: if sep.is_nil() { ENC_BINARY } else { str_enc(sep) },
        default_sep: sep == gvar_raw(if stringio { "$/" } else { "$%default_rs" }),
        limit: limit.and_then(|n| usize::try_from(n).ok()),
        chomp,
    })
}
fn io_line_args(th: &mut Thread, s: Value, a: &[Value]) -> R<LineArgs> {
    let args = line_args(th, a, false)?;
    let i = io_of(th, s)?;
    let external = enc_for(i);
    let target = i.int_enc.unwrap_or(external);
    prepare_separator(th, args, external, target)
}
pub(crate) fn prepare_separator(th: &mut Thread, mut args: LineArgs, external: u64, target: u64) -> R<LineArgs> {
    let Some(sep) = &mut args.sep else { return Ok(args) };
    let enc = crate::string::enc_info(target);
    let sep_enc = crate::string::enc_info(args.sep_enc);
    let mismatch = args.sep_enc != target
        && (!sep_enc.ascii || !sep.is_ascii() || !sep.is_empty() && !enc.ascii);
    if !args.default_sep && mismatch {
        return Err(th.arg_error(format!("encoding mismatch: {} IO with {} RS", enc.name, sep_enc.name)));
    }
    if args.default_sep && (mismatch || external != target) {
        let breaks = paragraph_separator(external);
        *sep = breaks[..breaks.len() / 2].to_vec();
    } else if !sep.is_empty() && target != external && (!enc.ascii || !crate::string::enc_info(external).ascii || !sep.is_ascii()) {
        let _g = root_scope();
        let str = root(str_from_vec(std::mem::take(sep), args.sep_enc));
        let name = crate::string::enc_object(external);
        let converted = call_str(th, str, "encode", &[name])?;
        *sep = str_bytes(converted).to_vec();
    }
    Ok(args)
}
fn chomp_line(mut line: Vec<u8>, la: &LineArgs, enc: u64) -> Vec<u8> {
    if !la.chomp { return line; }
    if let Some(sep) = &la.sep {
        let breaks = paragraph_separator(enc);
        let sep = if sep.is_empty() { breaks } else { sep.as_slice() };
        if line.ends_with(sep) {
            line.truncate(line.len() - sep.len());
            if sep == b"\n" && line.last() == Some(&b'\r') {
                line.pop();
            }
        }
    }
    line
}
fn next_line(th: &mut Thread, s: Value, la: &LineArgs) -> R<Option<Value>> {
    let i = readable(th, s)?;
    if la.limit == Some(0) {
        return Ok(Some(str_from_vec(vec![], i.int_enc.unwrap_or_else(|| enc_for(i)))));
    }
    match i.getline(la.sep.as_deref(), la.limit) {
        Ok(Some((l, complete))) => {
            if complete {
                i.lineno += 1;
                gvar_set_lineno(i.lineno);
            }
            let l = chomp_line(l, la, enc_for(i));
            let v = mkstr(i, l);
            let int = i.int_enc;
            Ok(Some(transcode_in(th, s, int, v)?))
        }
        Ok(None) => Ok(None),
        Err(e) => Err(sys_err(th, e, "")),
    }
}
fn gvar_set_lineno(n: i64) {
    if let Some(g) = vm().globals.get_mut(&intern("$.").0) {
        g.val = fix(n);
    }
}
pub fn stdin_gets(th: &mut Thread) -> R {
    let inp = gvar_raw("$stdin");
    if io(inp).is_some() {
        let la = io_line_args(th, inp, &[])?;
        let v = next_line(th, inp, &la)?.unwrap_or(Value::NIL);
        return Ok(v);
    }
    call_str(th, inp, "gets", &[])
}

// ---- instance methods ---------------------------------------------------------------------
fn io_write(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    // CRuby io_binwrite returns before the writable check for nothing to write
    if a.iter().all(|&v| is_string(v) && str_bytes(v).is_empty()) && !io_of(th, s)?.closed {
        return Ok(fix(0));
    }
    writable(th, s)?;
    let mut n = 0;
    for &v in a {
        let mut st = to_s(th, v)?;
        // CRuby do_writeconv: an IO with an external encoding writes Strings of another
        // (non-binary) encoding transcoded into it (compat7: core/io/write_spec)
        let ext = writable(th, s)?.ext_enc;
        if let Some(e) = ext {
            let se = str_enc(st);
            if e != ENC_BINARY && se != e {
                st = call_str(th, st, "encode", &[crate::string::enc_object(e)])?;
            }
        }
        let mut b = str_bytes(st).to_vec();
        let wnl = writable(th, s)?.wnl;
        if wnl != 0 && b.contains(&b'\n') {
            let mut o = Vec::with_capacity(b.len() + 8);
            for &c in &b {
                if c == b'\n' {
                    o.push(b'\r');
                    if wnl == 2 {
                        continue;
                    }
                }
                o.push(c);
            }
            b = o;
        }
        n += b.len();
        let i = writable(th, s)?;
        if let Err(e) = i.write_bytes(&b) {
            let p = i.path.clone().unwrap_or_default();
            return Err(epipe_err(th, is_stdout_obj(i), e, &p));
        }
    }
    Ok(usz(n))
}
fn io_syswrite(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let st = to_s(th, a[0])?;
    let b = str_bytes(st).to_vec();
    if !writable(th, s)?.wbuf.is_empty() {
        crate::kernel::warn_at_caller(th, "syswrite for buffered IO", false)?;
    }
    // Warning.warn can close this IO or a second wrapper around its fd.
    let i = writable(th, s)?;
    let n = unsafe { sys::write(i.wfd(), b.as_ptr(), b.len()) };
    if n < 0 {
        return Err(sys_err(th, sys::errno(), i.path.as_deref().unwrap_or("")));
    }
    Ok(fix(n as i64))
}

/// Allocate a buffer for one read(2), pread(2) or recvfrom(2). The request
/// may be much larger than the available data. Allocate zeroed memory so a
/// short read does not touch all of it and MSG_TRUNC cannot expose stale data.
pub(crate) fn read_buffer(th: &mut Thread, size: i64) -> R<Vec<u8>> {
    if size < 0 { return Err(th.arg_error("negative string size (or size too big)")); }
    if size == 0 { return Ok(vec![]); }
    // A Ruby String's storage has u32 capacity, including its terminator.
    if size >= u32::MAX as i64 {
        return Err(th.raise(vm().c.no_memory_error, "failed to allocate memory"));
    }
    let n = size as usize;
    let layout = std::alloc::Layout::array::<u8>(n).map_err(|_| th.arg_error("string size too big"))?;
    // SAFETY: the nonempty layout matches Vec<u8> exactly. The global
    // allocator initializes all bytes to zero. Vec takes sole ownership.
    let ptr = unsafe { std::alloc::alloc_zeroed(layout) };
    if ptr.is_null() { return Err(th.raise(vm().c.no_memory_error, "failed to allocate memory")); }
    Ok(unsafe { Vec::from_raw_parts(ptr, n, n) })
}
fn io_sysread(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 2)?;
    let n = expect_int(th, a[0])?;
    if n < 0 {
        return Err(th.arg_error(format!("negative length {} given", n)));
    }
    let _g = root_scope();
    let out = match a.get(1).copied().filter(|v| !v.is_nil()) {
        Some(o) => {
            let o = root(expect_str(th, o)?);
            crate::string::modify(th, o)?;
            Some(o)
        }
        None => None,
    };
    if n == 0 {
        return Ok(out.unwrap_or_else(|| str_from_vec(Vec::new(), ENC_BINARY)));
    }
    let i = readable(th, s)?;
    if !i.unread().is_empty() {
        return Err(th.raise(vm().c.io_error, "sysread for buffered IO"));
    }
    let mut b = read_buffer(th, n)?;
    let k = sys::read_fd_timeout(i.fd, &mut b, i.timeout_ms);
    if k < 0 {
        return Err(sys_err(th, sys::errno(), i.path.as_deref().unwrap_or("")));
    }
    b.truncate(k as usize);
    if let Some(o) = out {
        crate::string::modify(th, o)?;
        str_replace_bytes(o, &b);
    }
    if k == 0 {
        return Err(th.raise(vm().c.eof_error, "end of file reached"));
    }
    Ok(out.unwrap_or_else(|| str_from_vec(b, ENC_BINARY)))
}

fn io_ioctl(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 2)?;
    let cmd = expect_int(th, a[0])? as libc::c_ulong;
    // Linux _IOC_SIZE. Old ioctl numbers do not encode a size.
    let needed = ((cmd >> 16) & 0x3fff).max(256) as usize;
    io_control(th, s, arg(a, 1), needed, |fd, value| unsafe { libc::ioctl(fd, cmd as _, value) })
}
fn io_fcntl(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 2)?;
    let cmd = io_int(th, a[0])?;
    let needed = match cmd {
        libc::F_GETFD | libc::F_GETFL | libc::F_GETOWN => 1,
        libc::F_DUPFD | libc::F_DUPFD_CLOEXEC | libc::F_SETFD | libc::F_SETFL | libc::F_SETOWN => std::mem::size_of::<libc::c_long>(),
        libc::F_GETLK | libc::F_SETLK | libc::F_SETLKW => std::mem::size_of::<libc::flock>(),
        _ => 256,
    };
    // MRI creates new descriptors close-on-exec, also for F_DUPFD.
    let cmd = if cmd == libc::F_DUPFD { libc::F_DUPFD_CLOEXEC } else { cmd };
    io_control(th, s, arg(a, 1), needed, |fd, value| {
        let result = unsafe { libc::fcntl(fd, cmd, value) };
        if cmd == libc::F_DUPFD_CLOEXEC && result >= 0 { ownership::forget(result); }
        result
    })
}
fn io_control(th: &mut Thread, s: Value, arg: Value, needed: usize, operation: impl FnOnce(i32, libc::c_ulong) -> i32) -> R {
    let _g = root_scope();
    let string = if is_string(arg) { Some(arg) }
        else if is_integer(arg) || !arg.truthy() || arg == Value::TRUE { None }
        else { call_opt(th, arg, sym::TO_STR, &[])?.filter(|v| !v.is_nil()) };
    let result = if let Some(str_arg) = string {
        if !is_string(str_arg) {
            let name = class_name(obj_class(arg));
            return Err(th.type_error(format!("can't convert {name} to String ({name}#to_str gives {})", class_name(obj_class(str_arg)))));
        }
        root(str_arg);
        crate::string::modify(th, str_arg)?;
        let fd = io_of(th, s)?.fd;
        // Keep the syscall buffer separate from Ruby's String storage, with
        // one extra byte for CRuby's overflow sentinel.
        let mut data = str_bytes(str_arg).to_vec();
        let len = data.len().max(needed + 1);
        data.resize(len.max(1 << 14), 0);
        data[len - 1] = 17;
        let result = operation(fd, data.as_mut_ptr() as libc::c_ulong);
        if result < 0 {
            return Err(sys_err(th, sys::errno(), io(s).and_then(|i| i.path.as_deref()).unwrap_or("")));
        }
        if data[len - 1] != 17 {
            return Err(th.arg_error("return value overflowed string"));
        }
        data[len - 1] = 0;
        str_replace_bytes(str_arg, &data[..len]);
        result
    } else {
        let val = if !arg.truthy() { 0 } else if arg == Value::TRUE { 1 } else { expect_int(th, arg)? };
        operation(io_of(th, s)?.fd, val as libc::c_ulong)
    };
    if result < 0 {
        return Err(sys_err(th, sys::errno(), io(s).and_then(|i| i.path.as_deref()).unwrap_or("")));
    }
    Ok(fix(result as i64))
}

/// IO#pwrite(string, offset): pwrite(2), the file position is unchanged
fn io_pwrite(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let _g = root_scope();
    let st = if is_string(a[0]) { a[0] } else { call(th, a[0], intern("to_s"), &[])? };
    let st = root(if is_string(st) { st } else { to_s(th, st)? });
    let off = expect_int(th, a[1])?;
    let i = writable(th, s)?;
    i.flush().map_err(|e| sys_err(th, e, ""))?;
    let fd = i.wfd();
    let b = str_bytes(st).to_vec();
    let n = unsafe { sys::pwrite(fd, b.as_ptr(), b.len(), off as _) };
    if n < 0 {
        let p = i.path.clone().unwrap_or_default();
        return Err(sys_err(th, sys::errno(), &p));
    }
    Ok(fix(n as i64))
}
/// IO#pread(maxlen, offset [, outbuf]): pread(2), the file position is unchanged;
/// EOFError at end of file, binary result (CRuby rb_io_pread)
fn io_pread(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let _g = root_scope();
    check_args(th, a, 2, 3)?;
    let n = expect_int(th, a[0])?;
    let off = expect_int(th, a[1])?;
    let buf = match a.get(2).copied().filter(|v| !v.is_nil()) {
        Some(v) => { let v = root(expect_str(th, v)?); crate::string::modify(th, v)?; Some(v) }
        None => None,
    };
    if n < 0 {
        return Err(th.arg_error("negative string size (or size too big)"));
    }
    let i = readable(th, s)?;
    i.flush().map_err(|e| sys_err(th, e, ""))?;
    if let Some(v) = buf { crate::string::modify(th, v)?; }
    let fd = i.fd;
    let out = |b: Vec<u8>| -> Value {
        match buf {
            Some(v) => {
                str_replace_bytes(v, &b);
                v
            }
            None => str_from_vec(b, ENC_BINARY),
        }
    };
    if n == 0 {
        // maxlen 0: the buffer comes back untouched
        return Ok(buf.unwrap_or_else(|| str_from_vec(Vec::new(), ENC_BINARY)));
    }
    let mut b = read_buffer(th, n)?;
    let r = unsafe { sys::pread(fd, b.as_mut_ptr(), b.len(), off as _) };
    if r < 0 {
        return Err(sys_err(th, sys::errno(), ""));
    }
    if r == 0 {
        if let Some(v) = buf {
            str_replace_bytes(v, b"");
        }
        return Err(th.raise(vm().c.eof_error, "end of file reached"));
    }
    b.truncate(r as usize);
    Ok(out(b))
}
/// IO#set_encoding_by_bom (binmode only): consume a Unicode BOM and take its encoding
fn io_set_encoding_by_bom(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let i = io_of(th, s)?;
    if !i.binmode {
        return Err(th.arg_error("ASCII incompatible encoding needs binmode"));
    }
    if i.int_enc.is_some() {
        return Err(th.arg_error("encoding conversion is set"));
    }
    if let Some(e) = i.ext_enc.filter(|&e| e != ENC_BINARY) {
        let n = crate::string::enc_info(e).name;
        return Err(th.arg_error(format!("encoding is set to {} already", n)));
    }
    if !i.can_read {
        return Ok(Value::NIL);
    }
    while i.unread().len() < 4 {
        if i.fill().map_err(|e| sys_err(th, e, ""))? == 0 {
            break;
        }
    }
    let u = i.unread();
    let (name, n) = if u.starts_with(&[0xEF, 0xBB, 0xBF]) {
        ("UTF-8", 3)
    } else if u.starts_with(&[0xFF, 0xFE, 0, 0]) {
        ("UTF-32LE", 4)
    } else if u.starts_with(&[0xFF, 0xFE]) {
        ("UTF-16LE", 2)
    } else if u.starts_with(&[0, 0, 0xFE, 0xFF]) {
        ("UTF-32BE", 4)
    } else if u.starts_with(&[0xFE, 0xFF]) {
        ("UTF-16BE", 2)
    } else {
        return Ok(Value::NIL);
    };
    i.consume(n);
    let e = enc_by_name(th, name)?;
    io_of(th, s)?.ext_enc = Some(e);
    Ok(crate::string::enc_object(e))
}
/// IO#advise(advice, offset = 0, len = 0): posix_fadvise(2)
fn io_advise(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 3)?;
    let adv = a[0];
    if !is_symbol(adv) {
        return Err(th.type_error("advice must be a Symbol"));
    }
    let off = match a.get(1) { Some(&v) => expect_int(th, v)?, None => 0 };
    let len = match a.get(2) { Some(&v) => expect_int(th, v)?, None => 0 };
    let code = match sym_str(adv) {
        "normal" => 0,
        "random" => 1,
        "sequential" => 2,
        "willneed" => 3,
        "dontneed" => 4,
        "noreuse" => 5,
        _ => {
            let i = inspect_str(th, adv)?;
            let nie = const_get_own(vm().c.object, intern("NotImplementedError")).unwrap_or(vm().c.runtime_error);
            return Err(th.raise(nie, format!("Unsupported advice: {}", i)));
        }
    };
    let fd = io_of(th, s)?.fd;
    let r = unsafe { sys::posix_fadvise(fd, off as _, len as _, code) };
    if r != 0 {
        return Err(sys_err(th, r, ""));
    }
    Ok(Value::NIL)
}
/// CRuby rb_sys_fail_on_write: EPIPE on the STDOUT object (FMODE_SIGNAL_ON_EPIPE) is an
/// Errno::EPIPE carrying signo SIGPIPE: rescuable, and when uncaught the process ends by
/// SIGPIPE (entry.rs handle_toplevel reads the same "__signo" as for SignalException)
pub fn epipe_err(th: &mut Thread, stdout: bool, e: i32, p: &str) -> Exc {
    let x = sys_err(th, e, p);
    if e == 32 && stdout {
        let v = th.pending();
        if v.is_heap() {
            ivar_set_raw(v, intern("__signo"), fix(13));
        }
    }
    x
}
fn is_stdout_obj(i: &Io) -> bool {
    i.fd == 1 && i.path.as_deref() == Some("<STDOUT>")
}
fn io_puts(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let out = crate::kernel::puts_bytes(th, a)?;
    // CRuby rb_io_puts goes through #write: a redefined write (singleton, subclass) sees
    // the output (ruby/spec core/io/puts_spec ScratchPad writers; compat7)
    let w = intern("write");
    let mine = find_method(class_of(s), w);
    if mine.is_some() && mine != find_method(vm().c.io, w) {
        if !out.is_empty() {
            call(th, s, w, &[str_from_vec(out, ENC_UTF8)])?;
        }
        return Ok(Value::NIL);
    }
    let i = writable(th, s)?;
    // a converting IO (external encoding other than UTF-8/binary, crlf newline): the
    // write conversion applies to puts too
    if i.wnl != 0 || i.ext_enc.is_some_and(|e| e != ENC_BINARY && e != ENC_UTF8) {
        if !out.is_empty() {
            io_write(th, s, &[str_from_vec(out, ENC_UTF8)], Value::NIL)?;
        }
        return Ok(Value::NIL);
    }
    if let Err(e) = i.write_bytes(&out) {
        let so = is_stdout_obj(i);
        return Err(epipe_err(th, so, e, ""));
    }
    Ok(Value::NIL)
}
fn io_print(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let line;
    let a = if a.is_empty() {
        // no arguments: $_ (and $\ after it, as with arguments)
        line = [last_line(th)];
        &line[..]
    } else {
        a
    };
    let ofs = gvar_raw("$,");
    let mut parts = vec![];
    for (k, &x) in a.iter().enumerate() {
        if k > 0 && !ofs.is_nil() {
            parts.push(ofs);
        }
        parts.push(x);
    }
    let ors = gvar_raw("$\\");
    if !ors.is_nil() {
        parts.push(ors);
    }
    let w = intern("write");
    let mine = find_method(class_of(s), w);
    if mine.is_some() && mine != find_method(vm().c.io, w) {
        for p in parts {
            call(th, s, w, &[p])?;
        }
        return Ok(Value::NIL);
    }
    io_write(th, s, &parts, Value::NIL)?;
    Ok(Value::NIL)
}
fn io_gets(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let la = io_line_args(th, s, a)?;
    let v = next_line(th, s, &la)?.unwrap_or(Value::NIL);
    set_last_line(th, v);
    Ok(v)
}
/// The scheduler can fill an IO::Buffer directly. Consume any read-ahead
/// first, then ask for at most the remaining bytes on each iteration.
fn scheduler_read(th: &mut Thread, scheduler: Value, s: Value, len: Option<usize>) -> R<Vec<u8>> {
    let _g = root_scope();
    let buffer = root(call_str(th, vm().c.io, "const_get", &[intern("Buffer")])?);
    let i = readable(th, s)?;
    let avail = i.unread().len();
    let mut out = i.consume(len.unwrap_or(usize::MAX).min(avail));
    loop {
        let size = len.map_or(65536, |n| (n - out.len()).min(65536));
        if size == 0 {
            break;
        }
        let chunk = call_str(th, buffer, "__scheduler_read", &[scheduler, s, usz(size)])?;
        if is_integer(chunk) {
            let result = expect_int(th, chunk)?;
            if result == 0 {
                break;
            }
            if result == -(libc::EAGAIN as i64) {
                if wait_for_io(th, s, 1, Value::NIL)?.truthy() {
                    continue;
                }
                return Err(io_timeout(th, true));
            }
            return Err(sys_err(th, result.saturating_neg() as i32, ""));
        }
        let bytes = str_bytes(expect_str(th, chunk)?);
        if bytes.is_empty() {
            break;
        }
        out.extend_from_slice(&bytes[..size.min(bytes.len())]);
    }
    Ok(out)
}
fn io_read(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let _g = root_scope();
    check_args(th, a, 0, 2)?;
    let len = match a.first() {
        Some(&v) if !v.is_nil() => {
            let n = expect_int(th, v)?;
            if n < 0 {
                return Err(th.arg_error(format!("negative length {} given", n)));
            }
            Some(n as usize)
        }
        _ => None,
    };
    let outbuf = a.get(1).copied().filter(|v| !v.is_nil());
    // CRuby io_setstrbuf: the buffer is converted (to_str) and checked for frozen before
    // anything is read, also at EOF and for length 0 (puma test_null_io conformance)
    let outbuf = match outbuf {
        Some(o) => {
            let o = root(expect_str(th, o)?);
            crate::string::modify(th, o)?;
            Some(o)
        }
        None => None,
    };
    readable(th, s)?;
    let scheduler = crate::conc::current_scheduler();
    let b = if !scheduler.is_nil() && respond_to(scheduler, intern("io_read"), true) {
        scheduler_read(th, scheduler, s, len)?
    } else {
        let i = readable(th, s)?;
        let r = match len {
            Some(n) => i.read_n_exact(n),
            None => i.read_all(),
        };
        // An IO closed by another thread while waiting raises IOError.
        r.map_err(|e| if i.closed { th.raise(vm().c.io_error, "stream closed in another thread") } else { sys_err(th, e, "") })?
    };
    if let Some(o) = outbuf { crate::string::modify(th, o)?; }
    if let Some(n) = len {
        if b.is_empty() && n > 0 {
            if let Some(o) = outbuf {
                str_replace_bytes(o, b"");
            }
            return Ok(Value::NIL);
        }
    }
    if len.is_none() {
        // read-all is a character read: transcoded to the internal encoding if there is
        // one, and an out buffer takes the result's encoding (CRuby io_read / read_all)
        let i = readable(th, s)?;
        let (int, enc) = (i.int_enc, enc_for(i));
        let v = transcode_in(th, s, int, str_from_vec(b, enc))?;
        if let Some(o) = outbuf {
            crate::string::modify(th, o)?;
            let bytes = rstr(v).s.to_vec();
            str_replace_bytes(o, &bytes);
            set_kbits(o, str_enc(v));
            return Ok(o);
        }
        return Ok(v);
    }
    if let Some(o) = outbuf {
        str_replace_bytes(o, &b);
        return Ok(o);
    }
    Ok(str_from_vec(b, ENC_BINARY))
}
fn io_readpartial(th: &mut Thread, s: Value, a: &[Value], _b: Value, nonblock: bool) -> R {
    let _g = root_scope();
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 1, 2)?;
    let exc = crate::kernel::exception_kw(th, kw)?;
    let n = expect_int(th, a[0])?;
    if n < 0 {
        return Err(th.arg_error(format!("negative length {} given", n)));
    }
    let outbuf = a.get(1).copied().filter(|v| !v.is_nil()).map(|v| expect_str(th, v).map(root)).transpose()?;
    if let Some(o) = outbuf {
        crate::string::modify(th, o)?;
    }
    let i = readable(th, s)?;
    if n == 0 {
        // (a given buffer is cleared and returned)
        if let Some(o) = outbuf {
            let o = expect_str(th, o)?;
            str_replace_bytes(o, b"");
            return Ok(o);
        }
        return Ok(str_from_vec(vec![], ENC_BINARY));
    }
    let r = if nonblock && i.unread().is_empty() {
        match i.fill_raw(n as usize, true) {
            Err(11) => {
                if !exc {
                    return Ok(intern("wait_readable"));
                }
                return Err(raise_wait(th, "EAGAINWaitReadable", "Resource temporarily unavailable - read would block"));
            }
            Err(e) => Err(e),
            Ok(_) => {
                let k = (n as usize).min(i.unread().len());
                Ok(i.consume(k))
            }
        }
    } else {
        i.read_partial(n as usize)
    };
    let b = r.map_err(|e| sys_err(th, e, ""))?;
    if let Some(o) = outbuf { crate::string::modify(th, o)?; }
    if b.is_empty() {
        // EOF empties a given buffer (io_getpartial)
        if let Some(o) = outbuf {
            let o = expect_str(th, o)?;
            str_replace_bytes(o, b"");
        }
        if nonblock && !exc {
            return Ok(Value::NIL);
        }
        return Err(th.raise(vm().c.eof_error, "end of file reached"));
    }
    if let Some(o) = outbuf {
        let o = expect_str(th, o)?;
        str_replace_bytes(o, &b);
        return Ok(o);
    }
    Ok(str_from_vec(b, ENC_BINARY))
}
pub fn raise_wait(th: &mut Thread, cls: &str, msg: &str) -> Exc {
    let c = const_get_own(vm().c.io, intern(cls)).unwrap_or(vm().c.io_error);
    let e = exc_new(c, msg);
    ivar_set_raw(e, sym::IV_ERRNO, fix(11));
    raise_value(th, e)
}
fn io_write_nonblock(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 1, 1)?;
    let exc = crate::kernel::exception_kw(th, kw)?;
    let st = to_s(th, a[0])?;
    let b = str_bytes(st).to_vec();
    let i = writable(th, s)?;
    i.flush().map_err(|e| sys_err(th, e, ""))?;
    let fd = i.wfd();
    let n = if sys::stat_fd(fd).is_ok_and(|st| st.mode & S_IFMT == libc::S_IFSOCK) {
        unsafe { libc::send(fd, b.as_ptr().cast(), b.len(), libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL) }
    } else {
        sys::set_nonblock(fd, true);
        unsafe { sys::write(fd, b.as_ptr(), b.len()) }
    };
    let e = sys::errno();
    if n < 0 {
        if e == 11 {
            if !exc {
                return Ok(intern("wait_writable"));
            }
            return Err(raise_wait(th, "EAGAINWaitWritable", "Resource temporarily unavailable - write would block"));
        }
        return Err(sys_err(th, e, ""));
    }
    Ok(fix(n as i64))
}
fn io_each_line(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    if b.is_nil() {
        return enum_for(th, s, "each_line", a);
    }
    let la = io_line_args(th, s, a)?;
    if la.limit == Some(0) {
        return Err(th.arg_error("invalid limit: 0 for each_line"));
    }
    while let Some(l) = next_line(th, s, &la)? {
        yield1(th, b, l)?;
    }
    Ok(s)
}
fn io_readlines(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let la = io_line_args(th, s, a)?;
    if la.limit == Some(0) {
        return Err(th.arg_error("invalid limit: 0 for readlines"));
    }
    let _g = root_scope();
    let out = root(ary_new(vec![]));
    while let Some(l) = next_line(th, s, &la)? {
        ary_push(out, l);
    }
    Ok(out)
}
fn io_getc(th: &mut Thread, s: Value) -> R {
    let i = readable(th, s)?;
    if i.at_eof().map_err(|e| sys_err(th, e, ""))? {
        return Ok(Value::NIL);
    }
    let enc = enc_for(i);
    let kind = crate::string::mb_kind(enc);
    let k = if crate::string::char_incomplete(kind, i.unread()) {
        // rb_io_getc collects an incomplete prefix one byte at a time.
        // At EOF the entire truncated prefix is returned in a single string.
        let mut n = i.unread().len();
        while crate::string::char_incomplete(kind, &i.unread()[..n]) {
            if n == i.unread().len() && i.fill().map_err(|e| sys_err(th, e, ""))? == 0 { break; }
            n += 1;
        }
        n
    } else {
        crate::string::kind_char_len(kind, i.unread(), 0)
    };
    let b = i.consume(k);
    let int = i.int_enc;
    let v = mkstr(i, b);
    transcode_in(th, s, int, v)
}
fn io_getbyte(th: &mut Thread, s: Value) -> R {
    let i = readable(th, s)?;
    if i.at_eof().map_err(|e| sys_err(th, e, ""))? {
        return Ok(Value::NIL);
    }
    let b = i.consume(1);
    Ok(fix(b[0] as i64))
}
fn io_ungetbytes(th: &mut Thread, s: Value, v: Value, byte: bool) -> R {
    let i = readable(th, s)?;
    let bytes: Vec<u8> = if byte && v.is_nil() {
        return Ok(Value::NIL);
    } else if is_integer(v) {
        if byte {
            vec![if v.is_fixnum() { v.as_fixnum() as u8 } else { big_of(v).to_signed_bytes_le()[0] }]
        } else {
            let enc = crate::string::enc_object(enc_for(i));
            str_bytes(call_str(th, v, "chr", &[enc])?).to_vec()
        }
    } else {
        let st = expect_str(th, v)?;
        str_bytes(st).to_vec()
    };
    let i2 = i;
    let mut nb = bytes;
    nb.extend_from_slice(i2.unread());
    i2.rbuf = nb;
    i2.rpos = 0;
    Ok(Value::NIL)
}
fn io_close(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let Some(i) = io(s).filter(|i| !i.closed) else { return Ok(Value::NIL) };
    let fd = i.fd;
    let generation = i.owner.watch();
    let replaced = |i: &Io| i.fd != fd || !generation.same_generation(&i.owner);
    if !i.waiting_fibers.is_empty() {
        let scheduler = crate::conc::current_scheduler();
        if !scheduler.is_nil() && respond_to(scheduler, intern("fiber_interrupt"), true) {
            let _g = root_scope();
            let fibers = root(ary_new(io(s).unwrap().waiting_fibers.clone()));
            for n in 0..ary(fibers).len() {
                let ex = exc_new(vm().c.io_error, "stream closed in another thread");
                call_str(th, scheduler, "fiber_interrupt", &[ary(fibers)[n], ex])?;
                if io(s).is_none_or(|i| i.closed || replaced(i)) { return Ok(Value::NIL); }
            }
            // Let the interrupted fibers leave io_wait before the descriptor
            // number can be reused by the next open.
            if !io(s).unwrap().waiting_fibers.is_empty() {
                let i = io(s).unwrap();
                i.closed = true;
                i.refresh_extension();
                let result = call_str(th, scheduler, "kernel_sleep", &[fix(0)]);
                if let Some(i) = io(s).filter(|i| !replaced(i)) {
                    i.closed = false;
                    i.refresh_extension();
                }
                result?;
            }
        }
    }
    if let Some(i) = io(s) {
        if i.closed || replaced(i) {
            return Ok(Value::NIL);
        }
        let pid = i.pid;
        let result = i.flush();
        if replaced(i) { return result.map(|_| Value::NIL).map_err(|e| sys_err(th, e, "")); }
        drop(generation);
        i.release_fds();
        if pid > 0 {
            // the child may already be reaped (Process.wait(io.pid) inside IO.popen's block):
            // CRuby's close does not raise ECHILD then
            if let Err(e) = crate::process::wait_child(th, pid, 0) {
                if is_a(th.head.pending, crate::exception::errno_class(libc::ECHILD)) {
                    th.clear_pending();
                } else {
                    return Err(e);
                }
            }
        }
        result.map_err(|e| sys_err(th, e, ""))?;
    }
    Ok(Value::NIL)
}
fn io_close_read(th: &mut Thread, s: Value) -> R {
    if io(s).is_some_and(|i| i.closed || i.duplex && !i.can_read) {
        return Ok(Value::NIL);
    }
    let i = io_of(th, s)?;
    if i.wfd >= 0 {
        if i.owner.release(i.fd, i.autoclose) {
            sched_fd_closed(i.fd);
            unsafe { sys::close(i.fd) };
        }
        i.fd = i.wfd;
        i.owner = std::mem::take(&mut i.write_owner);
        i.wfd = -1;
        i.can_read = false;
        i.refresh_extension();
        return Ok(Value::NIL);
    }
    if !i.can_write {
        return io_close(th, s, &[], Value::NIL);
    }
    if !i.duplex && !sys::stat_fd(i.fd).is_ok_and(|st| st.mode & 0o170000 == 0o140000) {
        return Err(th.raise(vm().c.io_error, "closing non-duplex IO for reading"));
    }
    unsafe { sys::shutdown(i.fd, 0) };
    i.can_read = false;
    i.refresh_extension();
    Ok(Value::NIL)
}
fn io_close_write(th: &mut Thread, s: Value) -> R {
    if io(s).is_some_and(|i| i.closed || i.duplex && !i.can_write) {
        return Ok(Value::NIL);
    }
    let i = io_of(th, s)?;
    if i.wfd >= 0 {
        let fd = i.wfd;
        let generation = i.write_owner.watch();
        let result = i.flush();
        if i.wfd != fd || !generation.same_generation(&i.write_owner) {
            return result.map(|_| Value::NIL).map_err(|e| sys_err(th, e, ""));
        }
        drop(generation);
        if i.write_owner.release(i.wfd, i.autoclose) {
            sched_fd_closed(i.wfd);
            unsafe { sys::close(i.wfd) };
        }
        i.wfd = -1;
        i.can_write = false;
        i.refresh_extension();
        i.wbuf.clear();
        result.map_err(|e| sys_err(th, e, ""))?;
        return Ok(Value::NIL);
    }
    if !i.can_read {
        return io_close(th, s, &[], Value::NIL);
    }
    if !i.duplex && !sys::stat_fd(i.fd).is_ok_and(|st| st.mode & 0o170000 == 0o140000) {
        return Err(th.raise(vm().c.io_error, "closing non-duplex IO for writing"));
    }
    i.flush().map_err(|e| sys_err(th, e, ""))?;
    if unsafe { sys::shutdown(i.fd, 1) } < 0 {
        return Err(sys_err(th, sys::errno(), ""));
    }
    i.can_write = false;
    i.refresh_extension();
    Ok(Value::NIL)
}
fn io_seek(th: &mut Thread, s: Value, a: &[Value]) -> R {
    seek_impl(th, s, a, false)
}
/// NUM2INT/NUM2UINT for system calls. A truncated number can silently
/// designate a different file descriptor, process group or owner.
pub(crate) fn io_int(th: &mut Thread, v: Value) -> R<i32> {
    let n = expect_int(th, v)?;
    i32::try_from(n).map_err(|_| th.range_error(format!("integer {} too {} to convert to 'int'", n, if n < 0 { "small" } else { "big" })))
}
pub(crate) fn io_uint(th: &mut Thread, v: Value) -> R<u32> {
    let n = expect_int(th, v)?;
    if !(i32::MIN as i64..=u32::MAX as i64).contains(&n) {
        return Err(th.range_error(format!("integer {} too {} to convert to 'unsigned int'", n, if n < 0 { "small" } else { "big" })));
    }
    Ok(n as u32)
}
fn seek_impl(th: &mut Thread, s: Value, a: &[Value], raw: bool) -> R {
    check_args(th, a, 1, 2)?;
    let wh = match a.get(1) {
        None => libc::SEEK_SET,
        Some(&v) if is_symbol(v) => match sym_str(v) {
            "CUR" => libc::SEEK_CUR,
            "END" => libc::SEEK_END,
            "SET" => libc::SEEK_SET,
            "DATA" => libc::SEEK_DATA,
            "HOLE" => libc::SEEK_HOLE,
            _ => io_int(th, v)?,
        },
        Some(&v) => io_int(th, v)?,
    };
    let off = expect_int(th, a[0])?;
    let i = io_of(th, s)?;
    if raw {
        if !i.unread().is_empty() {
            return Err(th.raise(vm().c.io_error, "sysseek for buffered IO"));
        }
        if !i.wbuf.is_empty() {
            crate::kernel::warn_at_caller(th, "sysseek for buffered IO", false)?;
        }
    } else {
        i.flush().map_err(|e| sys_err(th, e, ""))?;
        i.drop_readahead();
    }
    let i = io_of(th, s)?;
    let r = unsafe { sys::lseek(i.fd, off, wh) };
    if r < 0 {
        let p = i.path.clone().unwrap_or_default();
        return Err(sys_err(th, sys::errno(), &p));
    }
    if !raw { i.rbuf.clear(); i.rpos = 0; }
    Ok(fix(if raw { r } else { 0 }))
}
fn io_tell(th: &mut Thread, s: Value) -> R {
    let i = io_of(th, s)?;
    i.flush().map_err(|e| sys_err(th, e, ""))?;
    i.drop_readahead();
    let p = unsafe { sys::lseek(i.fd, 0, 1) };
    if p < 0 {
        return Err(sys_err(th, sys::errno(), ""));
    }
    Ok(fix(p - i.unread().len() as i64))
}

// ---- open modes -----------------------------------------------------------------------------
pub struct Mode {
    pub flags: i32,
    pub r: bool,
    pub w: bool,
    pub bin: bool,
    pub ext: Option<u64>,
    pub int_: Option<u64>,
    /// "BOM|" prefix on the external encoding: strip a Unicode BOM at open (compat5)
    pub bom: bool,
    /// newline: :crlf / crlf_newline: true (write side)
    pub wnl: u8,
}
/// "BOM|utf-8" (prefix case-insensitive, CRuby io_encname_bom_p) -> (true, "utf-8")
fn split_bom(n: &str) -> (bool, &str) {
    if n.len() > 4 && n.is_char_boundary(4) && n[..4].eq_ignore_ascii_case("bom|") { (true, &n[4..]) } else { (false, n) }
}
/// CRuby io_strip_bom: consume a UTF-8/16/32 BOM at the current position of a
/// seekable fd and return the encoding it names; without a BOM the position is
/// restored (compat5)
fn strip_bom(fd: i32) -> Option<u64> {
    let start = unsafe { sys::lseek(fd, 0, 1) };
    if start < 0 {
        return None;
    }
    let mut b = [0u8; 4];
    let n = unsafe { sys::read(fd, b.as_mut_ptr(), 4) };
    let (len, enc) = detect_bom(&b[..n.max(0) as usize]);
    unsafe { sys::lseek(fd, start + len as sys::off_t, 0) };
    enc
}
pub(crate) fn detect_bom(b: &[u8]) -> (usize, Option<u64>) {
    let (len, name) = if b.starts_with(&[0xEF, 0xBB, 0xBF]) { (3, "UTF-8") }
        else if b.starts_with(&[0xFF, 0xFE, 0, 0]) { (4, "UTF-32LE") }
        else if b.starts_with(&[0, 0, 0xFE, 0xFF]) { (4, "UTF-32BE") }
        else if b.starts_with(&[0xFE, 0xFF]) { (2, "UTF-16BE") }
        else if b.starts_with(&[0xFF, 0xFE]) { (2, "UTF-16LE") }
        else { (0, "") };
    (len, if len == 0 { None } else { crate::string::enc_index_by_name(name) })
}
fn parse_mode_str(th: &mut Thread, m: &str) -> R<Mode> {
    let (main, encs) = match m.find(':') {
        Some(p) => (&m[..p], Some(&m[p + 1..])),
        None => (m, None),
    };
    let mut chars = main.chars();
    let base = chars.next().unwrap_or('r');
    let rest: String = chars.collect();
    let plus = rest.contains('+');
    let mut md = Mode { flags: 0, r: false, w: false, bin: rest.contains('b'), ext: None, int_: None, bom: false, wnl: 0 };
    match base {
        'r' => {
            md.r = true;
            md.w = plus;
            md.flags = if plus { sys::O_RDWR } else { sys::O_RDONLY };
        }
        'w' => {
            md.w = true;
            md.r = plus;
            md.flags = (if plus { sys::O_RDWR } else { sys::O_WRONLY }) | sys::O_CREAT | sys::O_TRUNC;
        }
        'a' => {
            md.w = true;
            md.r = plus;
            md.flags = (if plus { sys::O_RDWR } else { sys::O_WRONLY }) | sys::O_CREAT | sys::O_APPEND;
        }
        _ => return Err(th.arg_error(format!("invalid access mode {}", m))),
    }
    for c in rest.chars() {
        if !"+btx".contains(c) {
            return Err(th.arg_error(format!("invalid access mode {}", m)));
        }
    }
    if rest.contains('x') {
        if base != 'w' {
            return Err(th.arg_error(format!("invalid access mode {}", m)));
        }
        md.flags |= sys::O_EXCL;
    }
    if rest.contains('b') && rest.contains('t') {
        return Err(th.arg_error("both binmode and textmode are specified"));
    }
    if let Some(e) = encs {
        let mut it = e.split(':');
        if let Some(x) = it.next().filter(|x| !x.is_empty()) {
            let (bom, x) = split_bom(x);
            md.bom = bom;
            md.ext = Some(enc_by_name(th, x)?);
        }
        if let Some(x) = it.next().filter(|x| !x.is_empty() && *x != "-") {
            md.int_ = Some(enc_by_name(th, x)?);
        }
    }
    if md.bin && md.ext.is_none() {
        md.ext = Some(ENC_BINARY);
    }
    Ok(md)
}
/// CRuby rb_io_ext_int_to_encs: (external, internal) to store for the requested pair
/// (None = not given): a default external is not recorded unless an internal one applies;
/// the internal one defaults to Encoding.default_internal and is dropped when it equals
/// the external one or the external one is binary. compat4
pub(crate) fn ext_int_to_encs(ext: Option<u64>, int: Option<u64>) -> (Option<u64>, Option<u64>) {
    use std::sync::atomic::Ordering::Relaxed;
    let default_ext = ext.is_none();
    let e = ext.unwrap_or_else(|| crate::string::DEF_EXT.load(Relaxed));
    let di = crate::string::DEF_INT.load(Relaxed);
    let intern = if e == ENC_BINARY { None } else { int.or((di != u64::MAX).then_some(di)) };
    match intern {
        Some(x) if x != e => (Some(e), Some(x)),
        _ => (if default_ext && intern != Some(e) { None } else { Some(e) }, None),
    }
}
/// IO#set_encoding(ext [, int] [, **opts]), ext also "ext:int" or an Encoding.
fn io_set_encoding(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let (a, _kw) = kwargs(th, a);
    if a.is_empty() || a.len() > 2 {
        return Err(th.arg_error(format!("wrong number of arguments (given {}, expected 1..2)", a.len())));
    }
    io_of(th, s)?;
    let name = |th: &mut Thread, v: Value| -> R<String> { Ok(if is_string(v) { str_lossy(v) } else { let x = expect_str(th, v)?; str_lossy(x) }) };
    let (ext, int) = match a[0] {
        e if e.is_nil() => (None, None),
        e => {
            let is_enc = crate::string::enc_obj_index(e).is_some();
            let n = if is_enc { String::new() } else { name(th, e)? };
            let (e1, rest) = if is_enc { (crate::string::enc_from_value(th, e)?, None) } else {
                let mut it = n.splitn(2, ':');
                let x = it.next().unwrap_or("").to_string();
                (enc_by_name(th, split_bom(&x).1)?, it.next().map(|r| r.to_string()))
            };
            let e2 = match a.get(1).copied().filter(|v| !v.is_nil()) {
                Some(v) if crate::string::enc_obj_index(v).is_some() => Some(crate::string::enc_from_value(th, v)?),
                Some(v) => {
                    let n2 = name(th, v)?;
                    if n2 == "-" { None } else { Some(enc_by_name(th, &n2)?) }
                }
                None => match rest {
                    Some(r) if r != "-" && !r.is_empty() => Some(enc_by_name(th, &r)?),
                    _ => None,
                },
            };
            (Some(e1), e2)
        }
    };
    if a[0].is_nil() && a.get(1).is_some_and(|v| !v.is_nil()) {
        return Err(th.type_error("no implicit conversion of nil into String"));
    }
    // an explicit "-" internal encoding means none (no default_internal)
    let dash = a.get(1).is_some_and(|&v| is_string(v) && str_bytes(v) == b"-")
        || (a.len() == 1 && is_string(a[0]) && str_bytes(a[0]).ends_with(b":-"));
    let (x, y) = if dash { let (x, _) = ext_int_to_encs(ext, None); (x.or(ext), None) } else { ext_int_to_encs(ext, int) };
    // newline: option checks (CRuby rb_io_extract_modeenc / validate_enc_binmode)
    if let Some(nl) = kw_get(th, _kw, "newline")?.filter(|v| !v.is_nil()) {
        let name = if is_symbol(nl) { Some(to_s_string(th, nl)?) } else { None };
        let ok = name.as_deref().is_some_and(|n| matches!(n, "universal" | "crlf" | "cr" | "lf"));
        if !ok {
            // a Symbol is named in the message, other values are not (CRuby)
            let m = match name { Some(n) => format!("unexpected value for newline option: {}", n), None => "unexpected value for newline option".to_string() };
            return Err(th.arg_error(m));
        }
        if io_of(th, s)?.binmode {
            return Err(th.arg_error("newline decorator with binary mode"));
        }
    }
    for k in ["universal_newline", "crlf_newline", "cr_newline", "lf_newline"] {
        if kw_get(th, _kw, k)?.is_some_and(|v| v.truthy()) && io_of(th, s)?.binmode {
            return Err(th.arg_error("newline decorator with binary mode"));
        }
    }
    let i = io_of(th, s)?;
    let eff = x.unwrap_or_else(|| crate::string::DEF_EXT.load(std::sync::atomic::Ordering::Relaxed));
    if i.can_read && !i.binmode && y.is_none() && !crate::string::enc_info(eff).ascii && !crate::string::enc_info(eff).dummy {
        return Err(th.arg_error("ASCII incompatible encoding needs binmode"));
    }
    i.ext_enc = x;
    i.int_enc = y;
    let opts = _kw.unwrap_or(Value::NIL);
    if !opts.is_nil() || !ivar_get(s, intern("__transcode_opts")).is_nil() {
        ivar_set_raw(s, intern("__transcode_opts"), opts);
    }
    Ok(s)
}
fn enc_by_name(th: &mut Thread, n: &str) -> R<u64> {
    let v = str_from(n);
    crate::string::enc_from_value(th, v)
}
fn mode_from_flags(f: i32) -> Mode {
    let acc = f & sys::O_ACCMODE;
    Mode { flags: f, r: acc == sys::O_RDONLY || acc == sys::O_RDWR, w: acc == sys::O_WRONLY || acc == sys::O_RDWR, bin: false, ext: None, int_: None, bom: false, wnl: 0 }
}
/// Mode from the positional mode arg plus `mode:`/`flags:`/`binmode:`/`encoding:` keywords.
/// CRuby rb_io_extract_modeenc: the positional mode and `mode:` exclude each other; the
/// mode is an Integer (or #to_int) or a String (#to_str, not empty); `b`/`t` in the mode vs
/// `binmode:`/`textmode:`, and `:enc` in the mode vs the encoding keywords, are errors when
/// given twice; `encoding:` is ignored (with a warning) next to `external_encoding:` /
/// `internal_encoding:` (ruby/spec core/io/new_spec, open_spec).
pub(crate) fn mode_arg(th: &mut Thread, m: Option<Value>, kw: Option<Value>, default: &str) -> R<Mode> {
    let pos = m.filter(|v| !v.is_nil());
    let kwm = kw_get(th, kw, "mode")?.filter(|v| !v.is_nil());
    if pos.is_some() && kwm.is_some() {
        return Err(th.arg_error("mode specified twice"));
    }
    let m = pos.or(kwm);
    let (mut mode_b, mut mode_t, mut mode_enc) = (false, false, false);
    let mut md = match m {
        None => parse_mode_str(th, default)?,
        Some(v) if is_integer(v) => mode_from_flags(io_int(th, v)?),
        Some(v) if !is_string(v) && respond_to(v, intern("to_int"), true) && !respond_to(v, sym::TO_STR, true) => {
            let n = call(th, v, intern("to_int"), &[])?;
            mode_from_flags(io_int(th, n)?)
        }
        Some(v) => {
            let s = expect_string(th, v)?;
            if s.is_empty() {
                return Err(th.arg_error("invalid access mode "));
            }
            let head = s.split(':').next().unwrap_or("");
            mode_b = head.contains('b');
            mode_t = head.contains('t');
            mode_enc = s.contains(':');
            parse_mode_str(th, &s)?
        }
    };
    if let Some(f) = kw_get(th, kw, "flags")? {
        md.flags |= io_int(th, f)?;
    }
    // a given textmode:/binmode: (even false) conflicts with t/b in the mode (CRuby order:
    // textmode first, then binmode)
    let (mut fl_t, mut fl_b) = (mode_t, mode_b);
    if let Some(v) = kw_get(th, kw, "textmode")?.filter(|v| !v.is_nil()) {
        if fl_t {
            return Err(th.arg_error("textmode specified twice"));
        }
        if fl_b {
            return Err(th.arg_error("both textmode and binmode specified"));
        }
        fl_t = v.truthy();
    }
    let mut kb = false;
    if let Some(v) = kw_get(th, kw, "binmode")?.filter(|v| !v.is_nil()) {
        if fl_b {
            return Err(th.arg_error("binmode specified twice"));
        }
        if fl_t {
            return Err(th.arg_error("both textmode and binmode specified"));
        }
        kb = v.truthy();
        fl_b = kb;
    }
    let _ = fl_b;
    if kb {
        md.bin = true;
        if md.ext.is_none() {
            md.ext = Some(ENC_BINARY);
        }
    }
    let enc_kw = kw_get(th, kw, "encoding")?.filter(|v| !v.is_nil());
    let ext_kw = kw_get(th, kw, "external_encoding")?.filter(|v| !v.is_nil());
    let int_kw = kw_get(th, kw, "internal_encoding")?.filter(|v| !v.is_nil());
    if mode_enc && (enc_kw.is_some() || ext_kw.is_some() || int_kw.is_some()) {
        return Err(th.arg_error("encoding specified twice"));
    }
    // an Encoding, a String or anything with #to_str
    let enc_name = |th: &mut Thread, e: Value| -> R<String> {
        if crate::string::enc_obj_index(e).is_some() {
            let x = to_s(th, e)?;
            return Ok(str_lossy(x));
        }
        let s = expect_str(th, e)?;
        Ok(str_lossy(s))
    };
    if let Some(e) = enc_kw {
        let s = enc_name(th, e)?;
        if ext_kw.is_some() || int_kw.is_some() {
            let which = if ext_kw.is_some() { "external" } else { "internal" };
            let msg = format!("{}warning: Ignoring encoding parameter '{}': {}_encoding is used\n", warn_site(th), s, which);
            call(th, vm().c.warning, intern("warn"), &[str_from(msg)])?;
        } else {
            let mut it = s.split(':');
            let (bom, first) = split_bom(it.next().unwrap_or(""));
            md.bom = bom;
            md.ext = Some(enc_by_name(th, first)?);
            if let Some(x) = it.next().filter(|x| !x.is_empty() && *x != "-") {
                md.int_ = Some(enc_by_name(th, x)?);
            }
        }
    }
    if let Some(e) = ext_kw {
        let s = enc_name(th, e)?;
        let (bom, first) = split_bom(&s);
        md.bom = bom;
        md.ext = Some(enc_by_name(th, first)?);
    }
    if let Some(e) = int_kw {
        let s = enc_name(th, e)?;
        if s != "-" {
            md.int_ = Some(enc_by_name(th, &s)?);
            // "wb" + internal_encoding: the binary external of "b" alone does not apply
            if md.bin && enc_kw.is_none() && ext_kw.is_none() && !mode_enc && md.ext == Some(ENC_BINARY) {
                md.ext = None;
            }
        }
    }
    // CRuby: newline: decorators make no sense on a binary stream
    if md.bin && kw_get(th, kw, "newline")?.is_some_and(|v| !v.is_nil()) {
        return Err(th.arg_error("newline decorator with binary mode"));
    }
    if !md.bin {
        let nl = kw_get(th, kw, "newline")?;
        let cr = kw_get(th, kw, "crlf_newline")?;
        let cr_only = kw_get(th, kw, "cr_newline")?;
        md.wnl = if nl.is_some_and(|v| v == intern("crlf")) || cr.is_some_and(|v| v.truthy()) {
            1
        } else if nl.is_some_and(|v| v == intern("cr")) || cr_only.is_some_and(|v| v.truthy()) {
            2
        } else {
            0
        };
    }
    Ok(md)
}
pub fn sys_open(th: &mut Thread, path: &str, md: &Mode, perm: u32) -> R<i32> {
    sys_open_bytes(th, path.as_bytes(), ENC_UTF8, md, perm)
}
fn sys_open_bytes(th: &mut Thread, path: &[u8], enc: u64, md: &Mode, perm: u32) -> R<i32> {
    ownership::drain();
    // embedded files of an AOT executable (jdruby_runtime::vfs, cg18): a
    // read-only memfd copy; writes fail with EROFS
    if jdruby_runtime::vfs::active() {
        if let Ok(name) = std::str::from_utf8(path) {
            if md.w {
                // Reject writes before open_fd allocates a memfd.
                if jdruby_runtime::vfs::get(name).is_some() {
                    return Err(path_error(th, libc::EROFS, "rb_sysopen", path, enc));
                }
            } else if let Some(r) = jdruby_runtime::vfs::open_fd(name) {
                return r.map_err(|e| path_error(th, e, "rb_sysopen", path, enc));
            }
        }
    }
    open_path_bytes(th, path, enc, md, perm, "rb_sysopen")
}
pub(crate) fn redirect_fd(th: &mut Thread, path: &[u8], flags: i32, perm: u32) -> R<i32> {
    open_path_bytes(th, path, ENC_BINARY, &mode_from_flags(flags), perm, "")
}
pub(crate) fn path_error(th: &mut Thread, code: i32, func: &str, bytes: &[u8], enc: u64) -> Exc {
    if let Ok(path) = std::str::from_utf8(bytes) {
        return crate::exception::raise_errno_at(th, code, func, path);
    }
    let _guard = root_scope();
    let mut msg = crate::exception::errno_message(code).into_bytes();
    if !func.is_empty() { msg.extend_from_slice(format!(" @ {func}").as_bytes()); }
    msg.extend_from_slice(b" - ");
    msg.extend_from_slice(bytes);
    let e = root(exc_new(crate::exception::errno_class(code), ""));
    ivar_set_raw(e, sym::IV_ERRNO, fix(code as i64));
    ivar_set_raw(e, sym::IV_MESG, str_from_vec(msg, enc));
    raise_value(th, e)
}
fn open_path_bytes(th: &mut Thread, path: &[u8], enc: u64, md: &Mode, perm: u32, func: &str) -> R<i32> {
    let c = sys::cstr_b(path);
    // open(2) of a FIFO blocks the OS thread until the other end opens, which would
    // freeze every green thread: open it non-blocking (a writer retries on ENXIO
    // while the scheduler runs the other threads), then restore blocking mode.
    let acc = md.flags & sys::O_ACCMODE;
    if md.flags & sys::O_NONBLOCK == 0 && acc != 2 && sys::stat_path_bytes(path, true).is_ok_and(|s| s.mode & 0o170000 == 0o010000) {
        loop {
            let fd = unsafe { sys::open(c.as_ptr(), md.flags | sys::O_CLOEXEC | sys::O_NONBLOCK, perm) };
            if fd >= 0 {
                sys::set_nonblock(fd, false);
                return Ok(fd);
            }
            let e = sys::errno();
            if e == libc::EINTR { continue; }
            if e != libc::ENXIO || acc != sys::O_WRONLY {
                return Err(path_error(th, e, func, path, enc));
            }
            jdruby_runtime::sched_sleep(th, std::time::Duration::from_millis(2))?;
        }
    }
    loop {
        let fd = unsafe { sys::open(c.as_ptr(), md.flags | sys::O_CLOEXEC, perm) };
        if fd >= 0 { return Ok(fd); }
        let e = sys::errno();
        if e != libc::EINTR { return Err(path_error(th, e, func, path, enc)); }
    }
}
fn init_io_from(s: Value, fd: i32, md: &Mode, path: Option<String>) {
    let i = io(s).unwrap();
    i.replace_stream(*Io::blank(fd));
    i.can_read = md.r;
    i.can_write = md.w;
    i.append = md.flags & sys::O_APPEND != 0;
    i.binmode = md.bin;
    (i.ext_enc, i.int_enc) = ext_int_to_encs(md.ext, md.int_);
    i.wnl = if md.w { md.wnl } else { 0 };
    if md.bom && md.r {
        if let Some(e) = strip_bom(fd) {
            (i.ext_enc, i.int_enc) = ext_int_to_encs(Some(e), md.int_);
        }
    }
    i.path = path;
    i.sync = fd == 2;
    i.refresh_extension();
}
fn io_alloc(_th: &mut Thread, c: Value) -> R {
    Ok(typed_new(c, Kind::Io, Io::blank(-1)))
}
/// "file:line: " of the Ruby caller, the prefix of rb_warn messages.
pub(crate) fn warn_site(th: &Thread) -> String {
    backtrace(th, 0).first().map(|l| format!("{}: ", l.split(":in ").next().unwrap_or(l))).unwrap_or_default()
}
/// CRuby rb_io_s_new: `IO.new { }` / `File.new { }` ignore the block, with a warning.
pub(crate) fn new_block_warning(th: &mut Thread, s: Value, b: Value) -> R<()> {
    if !b.is_nil() {
        let c = class_name(obj_class(s));
        let msg = format!("{}warning: {}::new() does not take block; use {}::open() instead\n", warn_site(th), c, c);
        call(th, vm().c.warning, intern("warn"), &[str_from(msg)])?;
    }
    Ok(())
}
fn io_initialize(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 1, 2)?;
    new_block_warning(th, s, b)?;
    let fd = io_int(th, a[0])?;
    let fl = unsafe { sys::fcntl(fd, sys::F_GETFL) };
    if fl < 0 {
        return Err(sys_err(th, sys::errno(), ""));
    }
    // the requested access must be a subset of the descriptor's (CRuby: EINVAL)
    let have = mode_from_flags(fl);
    // no mode given (only path:/autoclose:/encoding: keywords): the descriptor's own access
    // mode (CRuby rb_io_initialize: fmode from fcntl F_GETFL; compat7 core/io/path_spec)
    let dflt = if have.r && have.w { "r+" } else if have.w { "w" } else { "r" };
    let md = if a.get(1).is_some() || kw.is_some() { mode_arg(th, a.get(1).copied(), kw, dflt)? } else { mode_from_flags(fl) };
    if (md.r && !have.r) || (md.w && !have.w) {
        return Err(sys_err(th, 22, ""));
    }
    let autoclose = kw_get(th, kw, "autoclose")?.is_none_or(|v| v != Value::FALSE);
    let path = kw_get(th, kw, "path")?.filter(|v| !v.is_nil()).map(|v| expect_string(th, v)).transpose()?;
    let stream = io(s).unwrap();
    let owner = if !stream.closed && stream.fd == fd && !stream.owner.revoked() {
        // Keep the existing generation. Dropping it and trying to claim the
        // same fd would enqueue a close of the newly initialized stream.
        stream.flush().map_err(|e| sys_err(th, e, ""))?;
        std::mem::take(&mut stream.owner)
    } else {
        if !stream.closed { io_close(th, s, &[], Value::NIL)?; }
        Owner::claim(fd)
    };
    init_io_from(s, fd, &md, path);
    let stream = io(s).unwrap();
    stream.owner = owner;
    stream.autoclose = autoclose;
    stream.refresh_extension();
    Ok(Value::NIL)
}
fn file_initialize(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    if io(s).is_some_and(|i| i.initialized) {
        return Err(th.runtime_error("reinitializing File"));
    }
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 1, 3)?;
    if is_integer(a[0]) {
        new_block_warning(th, s, b)?;
        let mut a2 = a.clone();
        if let Some(k) = kw {
            a2.push(k);
            th.kw = true;
        }
        return io_initialize(th, s, &a2, Value::NIL);
    }
    new_block_warning(th, s, b)?;
    let path = FilePath::get(th, a[0])?;
    let md = mode_arg(th, a.get(1).copied(), kw, "r")?;
    let perm = match a.get(2).copied().or(kw_get(th, kw, "perm")?) {
        Some(v) if !v.is_nil() => io_uint(th, v)?,
        _ => 0o666,
    };
    path.open_into(th, s, &md, perm)?;
    Ok(Value::NIL)
}
/// FilePathValue: String or #to_path, no NUL byte (CRuby rb_get_path)
pub fn path_arg(th: &mut Thread, v: Value) -> R<String> {
    let p = path_arg_raw(th, v)?;
    if p.contains('\0') {
        return Err(th.arg_error("path name contains null byte"));
    }
    Ok(p)
}
fn path_value(th: &mut Thread, v: Value) -> R {
    let v = if is_string(v) {
        v
    } else if let Some(p) = call_opt(th, v, intern("to_path"), &[])? {
        p
    } else {
        v
    };
    // Check the String returned by #to_str as well as #to_path.
    let v = expect_str(th, v)?;
    if !crate::string::enc_info(str_enc(v)).ascii {
        let e = crate::string::enc_info(str_enc(v)).name;
        let i = inspect_str(th, v)?;
        return Err(th.raise(crate::string::compat_error_class(), format!("path name must be ASCII-compatible ({}): {}", e, i)));
    }
    Ok(v)
}
pub(crate) fn path_string(th: &mut Thread, v: Value) -> R {
    let v = path_value(th, v)?;
    if str_bytes(v).contains(&0) {
        return Err(th.arg_error("path name contains null byte"));
    }
    Ok(v)
}
fn path_arg_raw(th: &mut Thread, v: Value) -> R<String> {
    Ok(str_lossy(path_value(th, v)?))
}
/// POSIX pathnames are bytes. Keep a snapshot across argument coercions and
/// scheduling, including names which have no UTF-8 representation.
pub(crate) struct FilePath {
    bytes: Vec<u8>,
    enc: u64,
}
impl FilePath {
    pub(crate) fn get(th: &mut Thread, v: Value) -> R<Self> {
        let s = path_string(th, v)?;
        Ok(Self { bytes: str_bytes(s).to_vec(), enc: str_enc(s) })
    }
    pub(crate) fn as_path(&self) -> &std::path::Path {
        std::path::Path::new(std::ffi::OsStr::from_bytes(&self.bytes))
    }
    pub(crate) fn error(&self, th: &mut Thread, code: i32, func: &str) -> Exc {
        path_error(th, code, func, &self.bytes, self.enc)
    }
    fn string(self) -> Value {
        str_from_vec(self.bytes, self.enc)
    }
    fn into_names(self) -> (String, Option<(Vec<u8>, u64)>) {
        if self.enc == ENC_UTF8 {
            return match String::from_utf8(self.bytes) {
                Ok(name) => (name, None),
                Err(e) => (String::from_utf8_lossy(e.as_bytes()).into_owned(), Some((e.into_bytes(), self.enc))),
            };
        }
        (String::from_utf8_lossy(&self.bytes).into_owned(), Some((self.bytes, self.enc)))
    }
    fn open_into(self, th: &mut Thread, file: Value, md: &Mode, perm: u32) -> R<()> {
        let fd = sys_open_bytes(th, &self.bytes, self.enc, md, perm)?;
        let (display, original) = self.into_names();
        let owner = Owner::new(fd);
        init_io_from(file, fd, md, Some(display));
        io(file).unwrap().owner = owner;
        io(file).unwrap().original_path = original;
        Ok(())
    }
}
fn open_with_block(th: &mut Thread, c: Value, a: &[Value], b: Value) -> R {
    let kw = th.take_kw();
    let f = call_kw(th, c, sym::NEW, a, Value::NIL, kw)?;
    if b.is_nil() {
        return Ok(f);
    }
    let _g = root_scope();
    root(f);
    let r = yield1(th, b, f);
    // CRuby rb_io_s_open: ensure { io.close } through method dispatch (a user #close runs);
    // only an IOError "closed stream" from it is ignored; an exception from close replaces
    // the block's (ruby/spec core/io/open_spec, core/file/open_spec)
    let saved = if r.is_err() { Some(th.clear_pending()) } else { None };
    if let Err(e) = call(th, f, intern("close"), &[]) {
        let p = th.pending();
        let closed_stream = is_exception(p) && is_a(p, vm().c.io_error) && {
            let m = call(th, p, intern("message"), &[]).ok();
            th.clear_pending();
            m.is_some_and(|m| is_string(m) && str_lossy(m) == "closed stream")
        };
        if !closed_stream {
            if p.is_heap() {
                th.head.pending = p;
            }
            return Err(e);
        }
    }
    match saved {
        Some(p) => {
            th.head.pending = p;
            Err(Exc)
        }
        None => r,
    }
}
/// Opens a path for the IO.read/write family.
fn open_for(th: &mut Thread, a0: Value, mode: &str, kw: Option<Value>) -> R<Value> {
    // Ruby 4.0: IO.read/readlines/foreach/binread no longer run "|cmd" (a plain path:
    // ENOENT, ruby/spec core/io/read_spec "raises Errno::ENOENT when path starts with a pipe")
    let path = FilePath::get(th, a0)?;
    let md = mode_arg(th, None, kw, mode)?;
    let _g = root_scope();
    let f = root(io_alloc(th, vm().c.file)?);
    path.open_into(th, f, &md, 0o666)?;
    Ok(f)
}
fn s_read(th: &mut Thread, _c: Value, a: &[Value], _b: Value, bin: bool) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 1, 3)?;
    // offset: nil = 0, negative = ArgumentError (CRuby rb_io_s_read)
    let off = match a.get(2).copied().filter(|v| !v.is_nil()) {
        Some(v) => {
            let o = expect_int(th, v)?;
            if o < 0 && !bin {
                return Err(th.arg_error(format!("negative offset {} given", o)));
            }
            Some(o)
        }
        None => None,
    };
    // open_args: replaces every other option (File.open(path, *open_args))
    let oa = match kw {
        Some(k) => kw_get(th, Some(k), "open_args")?.filter(|v| !v.is_nil()),
        None => None,
    };
    let f = if let Some(oa) = oa {
        let _g = root_scope();
        let mut v = vec![root(FilePath::get(th, a[0])?.string())];
        let oa = call(th, oa, intern("to_ary"), &[])?;
        if !is_array(oa) {
            return Err(th.type_error("no implicit conversion into Array"));
        }
        v.extend(ary(oa).to_vec());
        let haskw = v.len() > 1 && is_hash(*v.last().unwrap());
        call_kw(th, vm().c.file, intern("open"), &v, Value::NIL, haskw)?
    } else {
        open_for(th, a[0], if bin { "rb" } else { "r" }, kw)?
    };
    let _g = root_scope();
    root(f);
    if let Some(o) = off {
        if let Err(e) = io_seek(th, f, &[fix(o)]) {
            let _ = io_close(th, f, &[], Value::NIL);
            return Err(e);
        }
    }
    let len = a.get(1).copied().unwrap_or(Value::NIL);
    let r = io_read(th, f, &[len], Value::NIL);
    io_close(th, f, &[], Value::NIL)?;
    let r = r?;
    if bin && is_string(r) {
        set_str_enc(r, ENC_BINARY);
    }
    Ok(r)
}
fn set_str_enc(s: Value, e: u64) {
    crate::string::force_enc(s, e);
}
fn s_write(th: &mut Thread, _c: Value, a: &[Value], _b: Value, bin: bool) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 2, 3)?;
    let offset = a.get(2).copied().filter(|v| !v.is_nil());
    let flags = sys::O_WRONLY | sys::O_CREAT | if offset.is_none() { sys::O_TRUNC } else { 0 };
    // Ruby 4.0: "|cmd" is a file name here too (no subprocess)
    let path = FilePath::get(th, a[0])?;
    // keyword options (encoding:, open_args:, newline: ...): open through File.open like
    // CRuby rb_io_s_write (open_args replaces every other option; without it the default
    // mode is WRONLY|CREAT (+TRUNC without an offset), binmode for binwrite)
    let _g = root_scope();
    let options = kw.filter(|&k| hash_len(k) > 0);
    let f = if let Some(k) = options {
        let file = vm().c.file;
        let pv = root(path.string());
        let oa = kw_get(th, Some(k), "open_args")?.filter(|v| !v.is_nil());
        let (args, kwh) = if let Some(oa) = oa {
            let oa = call(th, oa, intern("to_ary"), &[])?;
            let mut v = vec![pv];
            if !is_array(oa) {
                return Err(th.type_error("no implicit conversion into Array"));
            }
            v.extend(ary(oa).to_vec());
            let kwh = match v.last() {
                Some(&h) if v.len() > 1 && is_hash(h) => {
                    v.pop();
                    Some(h)
                }
                _ => None,
            };
            (v, kwh)
        } else {
            let h = root(call(th, k, intern("dup"), &[])?);
            if kw_get(th, Some(h), "mode")?.is_none_or(|m| m.is_nil()) {
                hash_set(th, h, intern("mode"), fix(flags as i64))?;
            }
            if bin {
                hash_set(th, h, intern("binmode"), Value::TRUE)?;
            }
            (vec![pv], Some(h))
        };
        let mut args = args;
        let haskw = kwh.is_some();
        if let Some(h) = kwh {
            args.push(h);
        }
        root(call_kw(th, file, intern("open"), &args, Value::NIL, haskw)?)
    } else {
        let mut md = mode_from_flags(flags);
        if bin {
            md.bin = true;
            md.ext = Some(ENC_BINARY);
        }
        let f = root(io_alloc(th, vm().c.file)?);
        path.open_into(th, f, &md, 0o666)?;
        f
    };
    // Close even when #to_int or the seek itself raises.
    let r = (|| {
        if let Some(off) = offset { io_seek(th, f, &[off])?; }
        if options.is_some() { call(th, f, intern("write"), &[a[1]]) }
        else { io_write(th, f, &[a[1]], Value::NIL) }
    })();
    io_close(th, f, &[], Value::NIL)?;
    r
}
fn s_readlines(th: &mut Thread, _c: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 1, 3)?;
    let f = open_for(th, a[0], "r", kw)?;
    let _g = root_scope();
    root(f);
    let mut rest: Vec<Value> = a[1..].to_vec();
    if let Some(k) = kw {
        rest.push(k);
        th.kw = true;
    }
    let r = io_readlines(th, f, &rest, Value::NIL);
    io_close(th, f, &[], Value::NIL)?;
    r
}
fn s_foreach(th: &mut Thread, c: Value, a: &[Value], b: Value) -> R {
    if b.is_nil() {
        return enum_for(th, c, "foreach", a);
    }
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 1, 3)?;
    let f = open_for(th, a[0], "r", kw)?;
    let _g = root_scope();
    root(f);
    let mut rest: Vec<Value> = a[1..].to_vec();
    if let Some(k) = kw {
        rest.push(k);
        th.kw = true;
    }
    let la = match io_line_args(th, f, &rest) {
        Ok(la) => la,
        Err(e) => {
            io_close(th, f, &[], Value::NIL)?;
            return Err(e);
        }
    };
    if la.limit == Some(0) {
        io_close(th, f, &[], Value::NIL)?;
        return Err(th.arg_error("invalid limit: 0 for foreach"));
    }
    let mut r = Ok(Value::NIL);
    loop {
        match next_line(th, f, &la) {
            Ok(Some(l)) => {
                if let Err(e) = yield1(th, b, l) {
                    r = Err(e);
                    break;
                }
            }
            Ok(None) => break,
            Err(e) => {
                r = Err(e);
                break;
            }
        }
    }
    io_close(th, f, &[], Value::NIL)?;
    if r.is_ok() {
        set_last_line(th, Value::NIL);
    }
    r
}
fn s_pipe(th: &mut Thread, c: Value, a: &[Value], b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 0, 2)?;
    ownership::drain();
    let mut fds = [0i32; 2];
    if unsafe { sys::pipe2(fds.as_mut_ptr(), sys::O_CLOEXEC | sys::O_NONBLOCK) } < 0 {
        return Err(sys_err(th, sys::errno(), ""));
    }
    let read = ownership::reserve(fds[0]);
    let write = ownership::reserve(fds[1]);
    let _g = root_scope();
    let r = root(io_alloc(th, c)?);
    let w = root(io_alloc(th, c)?);
    for (obj, fd, mode) in [(r, fds[0], sys::O_RDONLY), (w, fds[1], sys::O_WRONLY)] {
        if let Err(err) = call(th, obj, intern("initialize"), &[fix(fd as i64), fix(mode as i64)]) {
            for (end, reservation) in [(r, &read), (w, &write)] {
                if io(end).is_some_and(|i| reservation.claimed_by(&i.owner)) {
                    io(end).unwrap().close_fds();
                } else {
                    reservation.cancel();
                }
            }
            return Err(err);
        }
    }
    let writer = io(w).unwrap();
    writer.sync = true;
    writer.refresh_extension();
    // IO.pipe(ext_enc = nil, int_enc = nil, **opts): the read end's encodings, as
    // r.set_encoding(...) (CRuby rb_io_s_pipe -> io_encoding_set); no arguments: the
    // default internal encoding applies
    // binmode:/textmode: apply to both ends (IO.pipe(binmode: true), puma), the other
    // options go to set_encoding with the encodings
    let mut opts = kw.filter(|&k| hash_len(k) > 0);
    if let Some(k) = opts {
        let bm = kw_get(th, Some(k), "binmode")?;
        if bm.is_some() || kw_get(th, Some(k), "textmode")?.is_some() {
            let h = root(call(th, k, intern("dup"), &[])?);
            call(th, h, intern("delete"), &[intern("binmode")])?;
            call(th, h, intern("delete"), &[intern("textmode")])?;
            if bm.is_some_and(|v| v.truthy()) {
                for x in [r, w] {
                    call(th, x, intern("binmode"), &[])?;
                }
            }
            opts = if hash_len(h) > 0 { Some(h) } else { None };
        }
    }
    if !a.is_empty() {
        let mut args = a.clone();
        if let Some(k) = opts {
            args.push(k);
        }
        if let Err(e) = call_kw(th, r, intern("set_encoding"), &args, Value::NIL, opts.is_some()) {
            let _ = io_close(th, r, &[], Value::NIL);
            let _ = io_close(th, w, &[], Value::NIL);
            return Err(e);
        }
    } else {
        let enc = vm().c.encoding;
        let di = call(th, enc, intern("default_internal"), &[])?;
        if !di.is_nil() && !io(r).is_some_and(|i| i.binmode) {
            let de = call(th, enc, intern("default_external"), &[])?;
            call(th, r, intern("set_encoding"), &[de, di])?;
        }
    }
    let pair = root(ary_new(vec![r, w]));
    if b.is_nil() {
        return Ok(pair);
    }
    let res = yield_(th, b, &[r, w]);
    for x in [r, w] {
        if io(x).is_some_and(|i| !i.closed) {
            io_close(th, x, &[], Value::NIL)?;
        }
    }
    res
}
fn to_io(th: &mut Thread, v: Value) -> R<Value> {
    if io(v).is_some() {
        return Ok(v);
    }
    match call_opt(th, v, intern("to_io"), &[])? {
        Some(x) if io(x).is_some() => Ok(x),
        _ => Err(th.type_error(format!("no implicit conversion of {} into IO", class_name(obj_class(v))))),
    }
}
/// IO.select(reads, writes = nil, errs = nil, timeout = nil)
fn s_select(th: &mut Thread, _c: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 4)?;
    let timeout_ms = match a.get(3) {
        Some(&t) if !t.is_nil() => interval_ms(th, t)?,
        _ => -1,
    };
    let _g = root_scope();
    let mut ready: [Vec<Value>; 3] = [vec![], vec![], vec![]];
    let mut pfds = vec![];
    let mut owners = vec![];
    let mut buffered = std::collections::HashSet::new();
    for (k, events) in [sys::POLLIN, sys::POLLOUT, sys::POLLPRI].into_iter().enumerate() {
        let Some(&set) = a.get(k).filter(|v| !v.is_nil()) else { continue };
        if !is_array(set) { return Err(raise_conv(th, set, "Array")); }
        let items = ary(set).to_vec();
        root_all(&items);
        for x in items {
            // A proxy can construct a temporary IO in #to_io. Keep the
            // returned stream alive until poll and any scheduler waits end.
            let stream = root(to_io(th, x)?);
            let i = io_of(th, stream)?;
            let (fd, owner) = i.descriptor(k == 1);
            if k == 0 && !i.unread().is_empty() { buffered.insert(fd); }
            pfds.push(sys::pollfd { fd, events, revents: 0 });
            owners.push((k, x, stream, fd, owner.watch()));
        }
    }
    let changed = || owners.iter().any(|(k, _, stream, fd, generation)| {
        io(*stream).is_none_or(|i| {
            let (now, owner) = i.descriptor(*k == 1);
            i.closed || now != *fd || generation.changed(owner)
        })
    });
    // Buffered input makes select nonblocking. It must still report other
    // ready descriptors, and checking writability must never flush output.
    if buffered.is_empty() && timeout_ms != 0 {
        let timeout = if timeout_ms < 0 { 86400 * 365 * 1000 } else { timeout_ms as u64 };
        let dl = std::time::Instant::now() + std::time::Duration::from_millis(timeout);
        sched_wait(th, &mut || {
            changed() || unsafe { sys::poll(pfds.as_mut_ptr(), pfds.len() as u64, 0) } != 0
        }, Some(dl))?;
    }
    if changed() {
        return Err(th.raise(vm().c.io_error, "stream closed in another thread"));
    }
    loop {
        let n = unsafe { sys::poll(pfds.as_mut_ptr(), pfds.len() as u64, 0) };
        if n >= 0 { break; }
        let e = sys::errno();
        if e != libc::EINTR { return Err(sys_err(th, e, "")); }
    }
    for (p, (k, x, _, fd, _)) in pfds.iter().zip(owners) {
        if p.revents & sys::POLLNVAL != 0 {
            return Err(sys_err(th, libc::EBADF, ""));
        }
        let selected = match k {
            0 => buffered.contains(&fd) || p.revents & (sys::POLLIN | sys::POLLERR | sys::POLLHUP) != 0,
            1 => p.revents & (sys::POLLOUT | sys::POLLERR) != 0,
            _ => p.revents & sys::POLLPRI != 0,
        };
        if selected { ready[k].push(x); }
    }
    if ready.iter().all(Vec::is_empty) { return Ok(Value::NIL); }
    let out = root(ary_new(vec![]));
    for r in ready {
        let x = ary_new(r);
        ary_push(out, x);
    }
    Ok(out)
}
/// respond_to? as Ruby sees it (also respond_to_missing?, e.g. delegators such as
/// Rack::Test::UploadedFile)
fn responds(th: &mut Thread, v: Value, name: &str) -> R<bool> {
    if respond_to(v, intern(name), true) {
        return Ok(true);
    }
    Ok(call(th, v, intern("respond_to?"), &[intern(name), Value::TRUE])?.truthy())
}
/// IO.copy_stream first tries #to_io for path-like delegates such as Tempfile.
/// Only descriptors opened here are closed at the end of the copy.
fn copy_endpoint(th: &mut Thread, v: Value, src: bool) -> R<(Value, bool)> {
    if io(v).is_some() || !is_string(v) && !responds(th, v, "to_path")? {
        return Ok((v, false));
    }
    if !is_string(v) && responds(th, v, "to_io")? {
        let converted = call_str(th, v, "to_io", &[])?;
        if !converted.is_nil() {
            if io(converted).is_none() {
                return Err(th.type_error("to_io did not return IO"));
            }
            return Ok((root(converted), false));
        }
    }
    let path = FilePath::get(th, v)?;
    let mode = parse_mode_str(th, if src { "rb" } else { "wb" })?;
    let file = root(io_alloc(th, vm().c.file)?);
    path.open_into(th, file, &mode, 0o666)?;
    Ok((file, true))
}

fn copy_bytes(th: &mut Thread, src: Value, dst: Value, limit: Option<usize>, mut offset: Option<i64>) -> R {
    let source = io(src).is_some();
    let target = io(dst).is_some();
    if !source && offset.is_some() {
        return Err(th.arg_error("cannot specify src_offset for non-IO"));
    }
    if target {
        let i = writable(th, dst)?;
        i.flush().map_err(|e| sys_err(th, e, ""))?;
        i.drop_readahead();
        i.binmode = true;
        i.refresh_extension();
        i.ext_enc = Some(ENC_BINARY);
        i.int_enc = None;
        i.wnl = 0;
    }
    let method = if !source && responds(th, src, "readpartial")? { "readpartial" } else { "read" };
    let maxlen = if source && target { 65536 } else { 16384 };
    let buffer = root(str_from_vec(Vec::with_capacity(maxlen), ENC_BINARY));
    let mut total = 0usize;
    loop {
        let want = match limit {
            Some(l) if total >= l => break,
            Some(l) => (l - total).min(maxlen),
            None => maxlen,
        };
        let bytes = if source {
            let i = readable(th, src)?;
            if let Some(off) = offset {
                // pread preserves both the kernel offset and IO's read-ahead.
                let mut b = vec![0u8; want];
                let n = loop {
                    let n = unsafe { sys::pread(i.fd, b.as_mut_ptr(), want, off) };
                    if n >= 0 {
                        break n as usize;
                    }
                    if sys::errno() != libc::EINTR {
                        return Err(sys_err(th, sys::errno(), "pread"));
                    }
                };
                b.truncate(n);
                offset = Some(off.saturating_add(n as i64));
                b
            } else {
                i.read_partial(want).map_err(|e| sys_err(th, e, ""))?
            }
        } else {
            match call_str(th, src, method, &[usz(want), buffer]) {
                Ok(v) if v.is_nil() => break,
                Ok(_) => str_bytes(buffer).to_vec(),
                Err(_) if is_a(th.pending(), vm().c.eof_error) => {
                    th.clear_pending();
                    break;
                }
                Err(e) => return Err(e),
            }
        };
        if bytes.is_empty() {
            break;
        }
        if target {
            // Send the unconverted bytes immediately, even for buffered IO.
            let i = writable(th, dst)?;
            i.write_out(&bytes).map_err(|e| sys_err(th, e, ""))?;
            total += bytes.len();
        } else {
            if source {
                str_replace_bytes(buffer, &bytes);
            }
            let n = call_str(th, dst, "write", &[buffer])?;
            total += expect_int(th, n)?.max(0) as usize;
        }
    }
    Ok(usz(total))
}

fn s_copy_stream(th: &mut Thread, _c: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 2, 4)?;
    let _g = root_scope();
    let num = |th: &mut Thread, i: usize| -> R<Option<i64>> {
        let n = a.get(i).copied().filter(|v| !v.is_nil()).map(|v| expect_int(th, v)).transpose()?;
        Ok(n.filter(|&v| v >= 0))
    };
    let limit = num(th, 2)?.map(|n| n as usize);
    let offset = num(th, 3)?;
    let (src, close_src) = copy_endpoint(th, a[0], true)?;
    let result = (|| {
        if io(src).is_some() {
            readable(th, src)?;
        }
        let (dst, close_dst) = copy_endpoint(th, a[1], false)?;
        let copied = copy_bytes(th, src, dst, limit, offset);
        if close_dst {
            io_close(th, dst, &[], Value::NIL)?;
        }
        copied
    })();
    if close_src {
        io_close(th, src, &[], Value::NIL)?;
    }
    result
}

// ---- File helpers ---------------------------------------------------------------------------
fn trim_slashes(mut bytes: &[u8]) -> &[u8] {
    while let Some(rest) = bytes.strip_suffix(b"/") { bytes = rest; }
    bytes
}
fn basename(p: &[u8]) -> &[u8] {
    let t = trim_slashes(p);
    if t.is_empty() && !p.is_empty() { return b"/"; }
    t.rsplit(|&c| c == b'/').next().unwrap_or(t)
}
fn dirname_n(mut p: &[u8], n: usize) -> &[u8] {
    // Collapse repeated leading separators. All internal separators remain.
    let lead = p.iter().take_while(|&&c| c == b'/').count();
    p = &p[lead.saturating_sub(1)..];
    for _ in 0..n {
        let t = trim_slashes(p);
        if t.is_empty() && !p.is_empty() { return b"/"; }
        let Some(sep) = t.iter().rposition(|&c| c == b'/') else { return b"."; };
        p = trim_slashes(&t[..sep]);
        if p.is_empty() { return b"/"; }
    }
    if p.is_empty() { b"." } else { p }
}
fn extname(p: &[u8]) -> &[u8] {
    let b = basename(p);
    let start = b.iter().take_while(|&&c| c == b'.').count();
    let tail = &b[start..];
    match tail.iter().rposition(|&c| c == b'.') {
        Some(i) => &tail[i..],
        None => b"",
    }
}
fn remove_extension<'a>(name: &'a [u8], enc: u64, suffix: &[u8]) -> &'a [u8] {
    if suffix == b".*" { return &name[..name.len() - extname(name).len()]; }
    if suffix.is_empty() { return name; }
    let width = crate::string::enc_char_len(enc, suffix, 0);
    let wildcard = suffix.get(width..) == Some(b"*");
    if !wildcard && !name.ends_with(suffix) { return name; }
    let mut i = 0;
    let mut cut = name.len();
    while i < name.len() {
        let n = crate::string::enc_char_len(enc, name, i);
        if wildcard {
            if name[i..i + n] == suffix[..width] { cut = i; }
        } else if i + suffix.len() == name.len() {
            cut = i;
            break;
        }
        i += n;
    }
    if cut == 0 { name } else { &name[..cut] }
}
fn home_of(th: &mut Thread, user: &str) -> R<String> {
    if user.is_empty() {
        if let Ok(h) = std::env::var("HOME") {
            return Ok(h);
        }
    }
    let name = sys::cstr(user);
    let mut buf = vec![0i8; 16384];
    let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
    let mut found = std::ptr::null_mut();
    loop {
        let rc = unsafe {
            if user.is_empty() {
                libc::getpwuid_r(libc::getuid(), &mut pw, buf.as_mut_ptr(), buf.len(), &mut found)
            } else {
                libc::getpwnam_r(name.as_ptr(), &mut pw, buf.as_mut_ptr(), buf.len(), &mut found)
            }
        };
        if rc == libc::ERANGE && buf.len() < 1 << 20 {
            buf.resize(buf.len() * 2, 0);
            continue;
        }
        if rc == 0 && !found.is_null() && !pw.pw_dir.is_null() {
            return Ok(unsafe { std::ffi::CStr::from_ptr(pw.pw_dir) }.to_string_lossy().into_owned());
        }
        break;
    }
    if user.is_empty() {
        return Err(th.arg_error("couldn't find login name -- expanding '~'"));
    }
    Err(th.arg_error(format!("user {} doesn't exist", user)))
}
fn normalize_abs_bytes(full: &[u8]) -> Vec<u8> {
    let mut parts: Vec<&[u8]> = Vec::new();
    let mut up = false;
    for seg in full.split(|&c| c == b'/') {
        match seg {
            b"" | b"." => {}
            b".." => {
                up = true;
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    let lead = full.iter().take_while(|&&c| c == b'/').count();
    let mut out = vec![b'/'; if up { 1 } else { lead.max(1) }];
    for (i, segment) in parts.into_iter().enumerate() {
        if i > 0 { out.push(b'/'); }
        out.extend_from_slice(segment);
    }
    out
}
pub fn expand_path(p: &str, base: Option<&str>) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    let p = if p == "~" { home.clone() } else if let Some(r) = p.strip_prefix("~/") { format!("{}/{}", home, r) } else { p.to_string() };
    absolute(&p, base)
}
fn absolute(p: &str, base: Option<&str>) -> String {
    let full = if p.starts_with('/') {
        p.to_string()
    } else {
        let b = match base {
            Some(b) => expand_path(b, None),
            None => std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
        };
        if b.ends_with('/') { format!("{}{}", b, p) } else { format!("{}/{}", b, p) }
    };
    // A UTF-8 input can only lose complete path segments.
    String::from_utf8(normalize_abs_bytes(full.as_bytes())).unwrap()
}
fn absolute_bytes(th: &mut Thread, path: Value, base: Option<Value>, tilde: bool) -> R<(Vec<u8>, u64)> {
    use std::os::unix::ffi::OsStringExt;
    let bytes = str_bytes(path).as_slice();
    let enc = str_enc(path);
    if bytes.starts_with(b"/") {
        return Ok((normalize_abs_bytes(bytes), enc));
    }
    let ext = crate::string::DEF_EXT.load(std::sync::atomic::Ordering::Relaxed);
    let (mut prefix, prefix_enc, tail): (Vec<u8>, u64, &[u8]) = if tilde && bytes.starts_with(b"~") {
        let end = bytes.iter().position(|&c| c == b'/').unwrap_or(bytes.len());
        let home = home_of(th, &String::from_utf8_lossy(&bytes[1..end]))?;
        if !home.starts_with('/') {
            return Err(th.arg_error("non-absolute home"));
        }
        (home.into_bytes(), ext, &bytes[(end + 1).min(bytes.len())..])
    } else if let Some(dir) = base {
        let (dir, e) = absolute_bytes(th, dir, None, tilde)?;
        (dir, e, bytes)
    } else {
        let cwd = std::env::current_dir().map_err(|e| sys_err(th, errno_of(&e), "getcwd"))?;
        (cwd.into_os_string().into_vec(), ext, bytes)
    };
    let result_enc = crate::string::enc_compat_bytes(enc, bytes, prefix_enc, &prefix)
        .ok_or_else(|| crate::string::compat_error(th, enc, prefix_enc))?;
    if !prefix.ends_with(b"/") { prefix.push(b'/'); }
    prefix.extend_from_slice(tail);
    Ok((normalize_abs_bytes(&prefix), result_enc))
}
fn absolute_path(th: &mut Thread, a: &[Value], tilde: bool) -> R {
    check_args(th, a, 1, 2)?;
    let _guard = root_scope();
    let path = root(path_string(th, a[0])?);
    let dir = match a.get(1).copied().filter(|v| !v.is_nil()) {
        Some(d) => Some(root(path_string(th, d)?)),
        None => None,
    };
    let (bytes, enc) = absolute_bytes(th, path, dir, tilde)?;
    Ok(str_from_vec(bytes, enc))
}

// glibc rejects file/.., and realdirpath allows the last name to be
// absent. Walk these paths one component at a time, resolving each link
// relative to its own directory before interpreting a later "..".
fn resolve_components(mut base: std::path::PathBuf, path: &std::path::Path, allow_missing: bool, depth: usize) -> std::io::Result<std::path::PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    use std::path::Component;
    if depth > 40 {
        return Err(std::io::Error::from_raw_os_error(libc::ELOOP));
    }
    let mut components = path.components().peekable();
    while let Some(c) = components.next() {
        match c {
            Component::Prefix(_) | Component::RootDir => base = std::path::PathBuf::from("/"),
            Component::CurDir => (),
            Component::ParentDir => { base.pop(); }
            Component::Normal(name) => {
                let candidate = base.join(name);
                let may_miss = allow_missing && components.peek().is_none()
                    && path.as_os_str().as_bytes().ends_with(name.as_bytes());
                match std::fs::symlink_metadata(&candidate) {
                    Ok(st) if st.is_symlink() => {
                        let target = std::fs::read_link(&candidate)?;
                        base = resolve_components(base, &target, may_miss, depth + 1)?;
                    }
                    Ok(_) => base = candidate,
                    Err(e) if may_miss && e.raw_os_error() == Some(libc::ENOENT) => base = candidate,
                    Err(e) => return Err(e),
                }
            }
        }
    }
    Ok(base)
}
fn real_path(th: &mut Thread, a: &[Value], strict: bool) -> R {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::path::PathBuf;
    check_args(th, a, 1, 2)?;
    let _guard = root_scope();
    let path = root(path_string(th, a[0])?);
    let orig = str_enc(path);
    let mut full = PathBuf::new();
    if !str_bytes(path).starts_with(b"/") {
        if let Some(&d) = a.get(1).filter(|v| !v.is_nil()) {
            let dir = path_string(th, d)?;
            full.push(std::ffi::OsStr::from_bytes(str_bytes(dir)));
        }
    }
    full.push(std::ffi::OsStr::from_bytes(str_bytes(path)));
    let resolved = match full.to_str() {
        Some(p) => jdruby_runtime::vfs::canonicalize(p),
        None => std::fs::canonicalize(&full),
    }.or_else(|error| {
        if error.raw_os_error() == Some(libc::ENOTDIR) || (!strict && error.raw_os_error() == Some(libc::ENOENT)) {
            let start = if full.is_absolute() { PathBuf::from("/") } else { std::env::current_dir()? };
            resolve_components(start, &full, !strict, 0)
        } else {
            Err(error)
        }
    }).map_err(|e| path_error(th, errno_of(&e), "rb_check_realpath_internal", full.as_os_str().as_bytes(), orig))?;
    let bytes = resolved.into_os_string().into_vec();
    let fs_enc = crate::string::DEF_EXT.load(std::sync::atomic::Ordering::Relaxed);
    if orig == fs_enc || bytes.is_ascii() {
        return Ok(str_from_vec(bytes, orig));
    }
    let v = root(str_from_vec(bytes, fs_enc));
    match call_str(th, v, "encode", &[crate::string::enc_object(orig)]) {
        Ok(s) => Ok(s),
        Err(_) if is_a(th.pending(), vm().c.encoding_error) => {
            th.clear_pending();
            if strict {
                let bytes = str_bytes(v);
                let enc = if crate::string::enc_valid(bytes, orig) { orig }
                    else if crate::string::enc_valid(bytes, fs_enc) { fs_enc }
                    else { ENC_BINARY };
                return Ok(str_from_vec(bytes.to_vec(), enc));
            }
            Ok(v)
        }
        Err(e) => Err(e),
    }
}
/// File.fnmatch with CRuby flag semantics.
pub const FNM_NOESCAPE: i64 = 1;
pub const FNM_PATHNAME: i64 = 2;
pub const FNM_DOTMATCH: i64 = 4;
pub const FNM_CASEFOLD: i64 = 8;
pub const FNM_EXTGLOB: i64 = 16;
fn pattern_char(bytes: &[u8], pos: usize, enc: u64) -> &[u8] {
    let n = if bytes[pos] < 0x80 { 1 } else { crate::string::enc_char_len(enc, bytes, pos) };
    &bytes[pos..pos + n]
}
fn pattern_code(bytes: &[u8], fold: bool) -> u32 {
    if bytes.len() == 1 && fold { return bytes[0].to_ascii_uppercase() as u32; }
    // Lexicographic order of encoded values is codepoint order for UTF-8
    // and the byte-packed values used by Ruby's legacy multibyte codecs.
    bytes.iter().fold(0u32, |n, &c| (n << 8) | c as u32)
}
/// Length of the matching bracket expression. An unterminated range fails.
fn bracket(p: &[u8], ch: &[u8], flags: i64, enc: u64) -> Option<usize> {
    let fold = flags & FNM_CASEFOLD != 0;
    let neg = matches!(p.get(1), Some(b'!' | b'^'));
    let mut i = if neg { 2 } else { 1 };
    let target = pattern_code(ch, fold);
    let mut ok = false;
    let next = |i: &mut usize| -> Option<u32> {
        if p.get(*i) == Some(&b'\\') && flags & FNM_NOESCAPE == 0 { *i += 1; }
        if *i >= p.len() { return None; }
        let bytes = pattern_char(p, *i, enc);
        *i += bytes.len();
        Some(pattern_code(bytes, fold))
    };
    while i < p.len() && p[i] != b']' {
        let lo = next(&mut i)?;
        if p.get(i) == Some(&b'-') && p.get(i + 1) != Some(&b']') {
            i += 1;
            let hi = next(&mut i)?;
            ok |= target == lo || target == hi || (lo..=hi).contains(&target);
        } else {
            ok |= target == lo;
        }
    }
    (i < p.len() && ok != neg).then_some(i + 1)
}
/// Remember only the latest '*' and retry it one complete character later,
/// as dir.c does. This avoids recursion for literal names and star runs.
fn fnmatch_seg(p: &[u8], s: &[u8], flags: i64, enc: u64) -> bool {
    let escape = flags & FNM_NOESCAPE == 0;
    let fold = flags & FNM_CASEFOLD != 0;
    if flags & FNM_DOTMATCH == 0 && s.starts_with(b".") && !p.starts_with(b".") && !(escape && p.starts_with(b"\\.")) {
        return false;
    }
    let (mut pi, mut si) = (0, 0);
    let mut retry = None;
    loop {
        if p.get(pi) == Some(&b'*') {
            while p.get(pi) == Some(&b'*') { pi += 1; }
            if pi == p.len() || (escape && &p[pi..] == b"\\") { return true; }
            retry = Some((pi, si));
            continue;
        }
        if pi == p.len() && si == s.len() { return true; }
        if pi < p.len() && si < s.len() {
            let ch = pattern_char(s, si, enc);
            let n = match p[pi] {
                b'?' => Some(1),
                b'[' => bracket(&p[pi..], ch, flags, enc),
                c => {
                    let offset = usize::from(c == b'\\' && escape);
                    if pi + offset == p.len() { return false; }
                    let atom = pattern_char(p, pi + offset, enc);
                    let valid = atom[0] < 0x80 || (enc != ENC_ASCII &&
                        !(enc == ENC_UTF8 && atom.len() == 1));
                    (valid && (atom == ch || fold && atom.eq_ignore_ascii_case(ch))).then_some(offset + atom.len())
                }
            };
            if let Some(width) = n {
                pi += width;
                si += ch.len();
                continue;
            }
        } else if si == s.len() && escape && &p[pi..] == b"\\" {
            return true;
        }
        let Some((next, previous)) = retry else { return false; };
        if previous >= s.len() { return false; }
        pi = next;
        si = previous + pattern_char(s, previous, enc).len();
        retry = Some((pi, si));
    }
}
/// Visit brace alternatives left to right. Keep pending work on the heap,
/// permit an early match, and skip multibyte trail bytes such as Shift_JIS
/// 0x5c, which must not be interpreted as a backslash.
fn brace_each(pattern: &[u8], flags: i64, enc: u64, mut visit: impl FnMut(&[u8]) -> bool) -> bool {
    if !pattern.contains(&b'{') { return visit(pattern); }
    let escape = flags & FNM_NOESCAPE == 0;
    let mut stack = vec![pattern.to_vec()];
    while let Some(p) = stack.pop() {
        let mut i = 0;
        let mut level = 0;
        let mut start = None;
        let mut cuts = Vec::new();
        while i < p.len() {
            match p[i] {
                b'\\' if escape => {
                    i += 1;
                    if i >= p.len() { break; }
                }
                b'{' => {
                    if level == 0 {
                        start = Some(i);
                        cuts.push(i);
                    }
                    level += 1;
                }
                b',' if level == 1 => cuts.push(i),
                b'}' if level > 0 => {
                    level -= 1;
                    if level == 0 {
                        cuts.push(i);
                        break;
                    }
                }
                _ => {}
            }
            i += pattern_char(&p, i, enc).len();
        }
        if let Some(begin) = start {
            // An unmatched opening brace has no alternatives (dir.c).
            if level != 0 { continue; }
            for pair in cuts.windows(2).rev() {
                let alt = &p[pair[0] + 1..pair[1]];
                stack.push([&p[..begin], alt, &p[i + 1..]].concat());
            }
        } else if visit(&p) {
            return true;
        }
    }
    false
}
/// cpx2: a Rails request expands the same watcher patterns repeatedly.
pub fn expand_braces(p: &[u8]) -> Vec<Vec<u8>> {
    brace_patterns(p, 0, ENC_BINARY)
}
fn brace_patterns(p: &[u8], flags: i64, enc: u64) -> Vec<Vec<u8>> {
    if !p.contains(&b'{') { return vec![p.to_vec()]; }
    let escape = flags & FNM_NOESCAPE == 0;
    let memo = glob_literal_run() && p.len() <= 4096;
    thread_local! {
        static MEMO: std::cell::RefCell<Vec<(Vec<u8>, u64, bool, Vec<Vec<u8>>)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    if memo {
        if let Some(r) = MEMO.with(|m| m.borrow().iter().find(|e| e.0 == p && e.1 == enc && e.2 == escape).map(|e| e.3.clone())) {
            return r;
        }
    }
    let mut r = vec![];
    brace_each(p, flags, enc, |q| { r.push(q.to_vec()); false });
    if memo && r.len() <= 256 && r.iter().map(Vec::len).sum::<usize>() <= 65536 {
        MEMO.with(|m| {
            let mut m = m.borrow_mut();
            if m.len() >= 32 { m.remove(0); }
            m.push((p.to_vec(), enc, escape, r.clone()));
        });
    }
    r
}
pub fn fnmatch(p: &[u8], s: &[u8], flags: i64) -> bool {
    fnmatch_encoded(p, s, flags, ENC_BINARY)
}
fn fnmatch_encoded(p: &[u8], s: &[u8], flags: i64, enc: u64) -> bool {
    if flags & FNM_EXTGLOB != 0 {
        return brace_each(p, flags, enc, |q| fnmatch1(q, s, flags, enc));
    }
    fnmatch1(p, s, flags, enc)
}
fn fnmatch1(p: &[u8], s: &[u8], flags: i64, enc: u64) -> bool {
    if flags & FNM_PATHNAME == 0 { return fnmatch_seg(p, s, flags, enc); }
    let ps: Vec<&[u8]> = p.split(|&c| c == b'/').collect();
    let ss: Vec<&[u8]> = s.split(|&c| c == b'/').collect();
    let (mut pi, mut si) = (0, 0);
    let mut retry = None;
    loop {
        if pi + 1 < ps.len() && ps[pi] == b"**" {
            pi += 1;
            retry = Some((pi, si));
            continue;
        }
        if pi == ps.len() && si == ss.len() { return true; }
        if pi < ps.len() && si < ss.len() && fnmatch_seg(ps[pi], ss[si], flags, enc) {
            pi += 1;
            si += 1;
            continue;
        }
        let Some((next, previous)) = retry else { return false; };
        if previous >= ss.len() || (ss[previous].starts_with(b".") && flags & FNM_DOTMATCH == 0) {
            return false;
        }
        pi = next;
        si = previous + 1;
        retry = Some((pi, si));
    }
}
fn has_magic(seg: &[u8]) -> bool {
    seg.iter().any(|&c| matches!(c, b'*' | b'?' | b'[' | b'{'))
}
fn unescape_glob(seg: &[u8], flags: i64, enc: u64) -> Vec<u8> {
    if flags & FNM_NOESCAPE != 0 || !seg.contains(&b'\\') { return seg.to_vec(); }
    let mut out = Vec::with_capacity(seg.len());
    let mut i = 0;
    while i < seg.len() {
        if seg[i] == b'\\' {
            i += 1;
            if i >= seg.len() { break; }
        }
        let ch = pattern_char(seg, i, enc);
        out.extend_from_slice(ch);
        i += ch.len();
    }
    out
}
// ---- cpx3: Dir.glob memo ----------------------------------------------------------------
// Rails' file watcher (ActiveSupport::FileUpdateChecker#watched) globs the same
// absolute patterns over the app tree on every request in development: 3.6% of a
// request's user instructions and ~5 syscalls per directory. A glob's result is a
// function of the directories it lists and of the few stat answers it asks for, so
// the scan records them (`GlobDep`) and the next glob of the same pattern returns
// the remembered result when every one of them still answers the same: a listed
// directory by (dev, ino, mode, mtime, ctime) (creating, removing or renaming an
// entry changes the directory's mtime; chmod its ctime), a stat question by its
// answer. A result is remembered only when every listed directory was last changed
// at least 2 s before the scan (file-system timestamps are coarse: a change in the
// same tick as the scan would be invisible) and every recorded path is absolute
// (no dependence on the working directory); embedded (vfs) paths are never
// remembered. Per OS thread, the last 32 patterns. `JDRUBY_GLOB_MEMO=0`: off.
#[derive(Clone, PartialEq)]
enum GlobDep {
    /// A directory that was listed: its signature (None: stat failed).
    List(Vec<u8>, Option<[i64; 7]>),
    IsDir(Vec<u8>, bool),
    IsRealDir(Vec<u8>, bool),
    Exists(Vec<u8>, bool),
}
struct GlobMemo {
    pat: Vec<u8>,
    flags: i64,
    base: Option<Vec<u8>>,
    deps: Vec<GlobDep>,
    out: Vec<Vec<u8>>,
}
fn os_path(bytes: &[u8]) -> &std::path::Path {
    std::path::Path::new(std::ffi::OsStr::from_bytes(bytes))
}
thread_local! {
    static GLOB_REC: std::cell::RefCell<Option<Vec<GlobDep>>> = const { std::cell::RefCell::new(None) };
    static GLOB_MEMO: std::cell::RefCell<Vec<GlobMemo>> = const { std::cell::RefCell::new(Vec::new()) };
}
fn glob_memo_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GLOB_MEMO").as_deref() != Ok("0"))
}
fn dir_sig(p: &[u8]) -> Option<[i64; 7]> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(os_path(p)).ok()?;
    Some([m.dev() as i64, m.ino() as i64, m.mode() as i64, m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec()])
}
#[inline]
fn glob_recording() -> bool {
    GLOB_REC.with(|r| r.borrow().is_some())
}
fn glob_note(d: GlobDep) {
    GLOB_REC.with(|r| {
        if let Some(v) = r.borrow_mut().as_mut() {
            v.push(d);
        }
    });
}
/// Something the memo cannot describe was met (an embedded path): drop the recording.
fn glob_poison() {
    GLOB_REC.with(|r| *r.borrow_mut() = None);
}
fn glob_dep_holds(d: &GlobDep) -> bool {
    match d {
        GlobDep::List(p, s) => dir_sig(p) == *s,
        GlobDep::IsDir(p, b) => os_path(p).is_dir() == *b,
        GlobDep::IsRealDir(p, b) => std::fs::symlink_metadata(os_path(p)).is_ok_and(|m| m.is_dir()) == *b,
        GlobDep::Exists(p, b) => std::fs::symlink_metadata(os_path(p)).is_ok() == *b,
    }
}
fn glob_dep_path(d: &GlobDep) -> &[u8] {
    match d {
        GlobDep::List(p, _) | GlobDep::IsDir(p, _) | GlobDep::IsRealDir(p, _) | GlobDep::Exists(p, _) => p,
    }
}
fn glob_memo_get(pat: &[u8], flags: i64, base: Option<&[u8]>) -> Option<Vec<Vec<u8>>> {
    GLOB_MEMO.with(|m| {
        let m = m.borrow();
        let e = m.iter().find(|e| e.flags == flags && e.pat == pat && e.base.as_deref() == base)?;
        e.deps.iter().all(glob_dep_holds).then(|| e.out.clone())
    })
}
fn glob_memo_put(pat: &[u8], flags: i64, base: Option<&[u8]>, deps: Vec<GlobDep>, out: &[Vec<u8>]) {
    if deps.len() > 4096 || out.len() > 65536 || deps.iter().any(|d| !glob_dep_path(d).starts_with(b"/")) {
        return;
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let settled = deps.iter().all(|d| match d {
        GlobDep::List(_, Some(s)) => s[3].max(s[5]) + 2 <= now,
        _ => true,
    });
    GLOB_MEMO.with(|m| {
        let mut m = m.borrow_mut();
        m.retain(|e| !(e.flags == flags && e.pat == pat && e.base.as_deref() == base));
        if !settled {
            return;
        }
        if m.len() >= 32 {
            m.remove(0);
        }
        m.push(GlobMemo { pat: pat.to_vec(), flags, base: base.map(<[u8]>::to_vec), deps, out: out.to_vec() });
    });
}
fn glob_exists(fp: &[u8]) -> bool {
    if std::str::from_utf8(fp).ok().and_then(jdruby_runtime::vfs::kind).is_some() {
        glob_poison();
        return true;
    }
    let r = std::fs::symlink_metadata(os_path(fp)).is_ok();
    if glob_recording() {
        glob_note(GlobDep::Exists(fp.to_vec(), r));
    }
    r
}
fn is_dir(p: &[u8]) -> bool {
    if let Some(k) = std::str::from_utf8(p).ok().and_then(jdruby_runtime::vfs::kind) {
        glob_poison();
        return k;
    }
    let pp = if p.is_empty() { b"." } else { p };
    let r = os_path(pp).is_dir();
    if glob_recording() {
        glob_note(GlobDep::IsDir(pp.to_vec(), r));
    }
    r
}
/// Directory entry kind from readdir's d_type (no stat; DT_UNKNOWN -> Unknown).
#[derive(Clone, Copy, PartialEq)]
enum Ent {
    Dir,
    Link,
    Other,
    Unknown,
}
/// Sorted entries with their d_type kinds (CRuby glob uses d_type and stats only when it
/// must: Rails' file watcher globs the app tree on every request in development).
fn list_dir_typed(d: &[u8], flags: i64) -> Vec<(Vec<u8>, Ent)> {
    let dd = if d.is_empty() { b"." } else { d };
    if let Some(v) = std::str::from_utf8(dd).ok().and_then(jdruby_runtime::vfs::read_dir) {
        glob_poison();
        return v.into_iter().map(|n| (n.into_bytes(), Ent::Unknown)).collect();
    }
    if glob_recording() {
        // the signature is taken before the listing: a change in between shows
        // as a different signature at the next check
        glob_note(GlobDep::List(dd.to_vec(), dir_sig(dd)));
    }
    let mut v: Vec<(Vec<u8>, Ent)> = match std::fs::read_dir(os_path(dd)) {
        Ok(rd) => rd
            .flatten()
            .map(|e| {
                // DirEntry::file_type is d_type on Linux (it falls back to lstat itself
                // only for DT_UNKNOWN)
                let k = match e.file_type() {
                    Ok(t) if t.is_dir() => Ent::Dir,
                    Ok(t) if t.is_symlink() => Ent::Link,
                    Ok(_) => Ent::Other,
                    Err(_) => Ent::Unknown,
                };
                (e.file_name().into_vec(), k)
            })
            .collect(),
        Err(_) => vec![],
    };
    if flags & GLOB_NOSORT == 0 { v.sort_by(|a, b| a.0.cmp(&b.0)); }
    v
}
/// `p` is a directory (following symlinks), using the readdir kind when it decides it.
fn ent_is_dir(p: &[u8], k: Ent) -> bool {
    match k {
        Ent::Dir => true,
        Ent::Other => false,
        Ent::Link | Ent::Unknown => is_dir(p),
    }
}
/// `p` is a directory, not following symlinks (`**` does not descend into links).
fn ent_is_real_dir(p: &[u8], k: Ent) -> bool {
    match k {
        Ent::Dir => true,
        Ent::Other | Ent::Link => false,
        Ent::Unknown => match std::str::from_utf8(p).ok().and_then(jdruby_runtime::vfs::kind) {
            Some(k) => {
                glob_poison();
                k
            }
            None => {
                let r = std::fs::symlink_metadata(os_path(p)).is_ok_and(|m| m.is_dir());
                if glob_recording() {
                    glob_note(GlobDep::IsRealDir(p.to_vec(), r));
                }
                r
            }
        },
    }
}
/// cpx2 `JDRUBY_GLOB_RUN=0`: glob stats every literal path component again.
fn glob_literal_run() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GLOB_RUN").as_deref() != Ok("0"))
}
fn glob_rec(base: &[u8], prefix: &[u8], segs: &[&[u8]], flags: i64, enc: u64, out: &mut Vec<Vec<u8>>) {
    let join = |pre: &[u8], n: &[u8]| {
        if pre.is_empty() || pre.ends_with(b"/") { [pre, n].concat() }
        else { [pre, b"/", n].concat() }
    };
    let full = |rel: &[u8]| {
        if base.is_empty() { rel.to_vec() } else if rel.is_empty() { base.to_vec() }
        else { [trim_slashes(base), b"/", rel].concat() }
    };
    if segs.is_empty() {
        out.push(prefix.to_vec());
        return;
    }
    let seg = segs[0];
    let last = segs.len() == 1;
    if seg == b"**" && !last {
        // zero dirs, then each subdirectory; merged per entry in name order like CRuby's
        // glob_helper (a/b, a/b/2.rb, a/c.rb rather than a/b, a/c.rb, a/b/2.rb)
        let mut here = vec![];
        // With DOTMATCH the starting directory's "." is eligible, but
        // descendants reached via a wildcard never include it.
        let here_flags = if flags & FNM_DOTMATCH == 0 { flags | GLOB_MAGIC_SEEN } else { flags };
        glob_rec(base, prefix, &segs[1..], here_flags, enc, &mut here);
        let plen = if prefix.is_empty() { 0 } else if prefix.ends_with(b"/") { prefix.len() } else { prefix.len() + 1 };
        fn component(r: &[u8], start: usize) -> &[u8] {
            r.get(start..).unwrap_or_default().split(|&c| c == b'/').next().unwrap_or_default()
        }
        let mut hi = 0;
        for (n, k) in list_dir_typed(&full(prefix), flags) {
            while hi < here.len() && (component(&here[hi], plen) == n || (flags & GLOB_NOSORT == 0 && component(&here[hi], plen) < n.as_slice())) {
                out.push(std::mem::take(&mut here[hi]));
                hi += 1;
            }
            if n == b"." || n == b".." || (n.starts_with(b".") && flags & FNM_DOTMATCH == 0) {
                continue;
            }
            if k == Ent::Other || k == Ent::Link {
                continue;
            }
            let p = join(prefix, &n);
            if ent_is_real_dir(&full(&p), k) {
                glob_rec(base, &p, segs, flags | GLOB_MAGIC_SEEN, enc, out);
            }
        }
        out.extend(here.drain(hi..));
        return;
    }
    if seg.is_empty() {
        if !last {
            let suffix: &[u8] = if prefix.ends_with(b"/") { b"/" } else { b"//" };
            glob_rec(base, &[prefix, suffix].concat(), &segs[1..], flags, enc, out);
        } else if (!prefix.is_empty() || !base.is_empty()) && is_dir(&full(prefix)) {
            out.push(if prefix.ends_with(b"/") { prefix.to_vec() } else { [prefix, b"/"].concat() });
        }
        return;
    }
    if !has_magic(seg) {
        let name = unescape_glob(seg, flags, enc);
        let p = join(prefix, &name);
        let fp = full(&p);
        if last {
            if glob_exists(&fp) {
                out.push(p);
            }
        } else {
            // cpx2: a run of literal segments is one path: one stat for the
            // run, not one per component (a Rails request globbed its watched
            // directories with ~160 statx calls on "/home", "/home/x", ...).
            // The last segment stays for the recursion (its own rules).
            let (mut p, mut fp, mut k) = (p, fp, 1);
            if glob_literal_run() {
                while k + 1 < segs.len() && !segs[k].is_empty() && !has_magic(segs[k]) {
                    let name = unescape_glob(segs[k], flags, enc);
                    p = join(&p, &name);
                    fp = full(&p);
                    k += 1;
                }
            }
            if is_dir(&fp) {
                glob_rec(base, &p, &segs[k..], flags, enc, out);
            }
        }
        return;
    }
    let mut names = list_dir_typed(&full(prefix), flags);
    // CRuby 3.1+: a magic segment starting with "." matches "." (never "..") in a directory
    // reached through literal segments only (".*" -> ".", "sub/.*" -> "sub/.", but not
    // "*/.*" or "**/.*"; ruby/spec core/dir/element_reference, compat7)
    let dot_pattern = |p: &[u8]| p.starts_with(b".") || flags & FNM_NOESCAPE == 0 && p.starts_with(b"\\.");
    let explicit_dot = flags & GLOB_MAGIC_SEEN == 0 && dot_pattern(seg);
    if flags & GLOB_MAGIC_SEEN == 0 && (flags & FNM_DOTMATCH != 0 || explicit_dot) {
        names.insert(0, (b".".to_vec(), Ent::Dir));
    }
    let mflags = flags & !GLOB_MAGIC_SEEN;
    // a braced last segment kept by `glob` (after a `**`): its alternatives, matched per entry
    let alts: Vec<Vec<u8>> = if last && seg.contains(&b'{') { brace_patterns(seg, flags, enc) } else { vec![seg.to_vec()] };
    for (n, k) in names {
        let ok = alts.iter().any(|seg| {
            let seg = seg.as_slice();
            if n == b".." || (n == b"." && (flags & FNM_DOTMATCH == 0 || !last)) {
                if !(n == b"." && (seg == b"." || (explicit_dot && dot_pattern(seg)))) {
                    return false;
                }
            }
            if n.starts_with(b".") && !dot_pattern(seg) && flags & FNM_DOTMATCH == 0 {
                return false;
            }
            fnmatch_seg(seg, &n, (mflags | FNM_DOTMATCH) & !FNM_PATHNAME, enc)
        });
        if !ok {
            continue;
        }
        let p = join(prefix, &n);
        if last {
            out.push(p);
        } else if ent_is_dir(&full(&p), k) {
            glob_rec(base, &p, &segs[1..], flags | GLOB_MAGIC_SEEN, enc, out);
        }
    }
}
/// Internal glob_rec flag: a magic segment or `**` was matched above this directory.
const GLOB_MAGIC_SEEN: i64 = 1 << 40;
const GLOB_NOSORT: i64 = 1 << 41;
pub fn glob(pattern: &str, flags: i64, base: Option<&str>) -> Vec<String> {
    glob_bytes(pattern.as_bytes(), flags, base.map(str::as_bytes), ENC_UTF8)
        .into_iter().filter_map(|bytes| String::from_utf8(bytes).ok()).collect()
}
fn glob_bytes(pattern: &[u8], flags: i64, base: Option<&[u8]>, enc: u64) -> Vec<Vec<u8>> {
    // cpx3: the memo (see GlobDep); a scan already recording (never nested today) scans plainly
    if !glob_memo_on() || glob_recording() || enc != ENC_UTF8 {
        return glob_scan(pattern, flags, base, enc);
    }
    if let Some(r) = glob_memo_get(pattern, flags, base) {
        return r;
    }
    GLOB_REC.with(|r| *r.borrow_mut() = Some(Vec::new()));
    let out = glob_scan(pattern, flags, base, enc);
    if let Some(deps) = GLOB_REC.with(|r| r.borrow_mut().take()) {
        glob_memo_put(pattern, flags, base, deps, &out);
    }
    out
}
fn glob_scan(pattern: &[u8], flags: i64, base: Option<&[u8]>, enc: u64) -> Vec<Vec<u8>> {
    let mut out = vec![];
    // CRuby expands braces where it meets them: a braced last segment after `**` is matched
    // per directory entry (a/**/*.{rb,erb} lists a/b/c/3.erb before a/d.rb); elsewhere the
    // pattern is expanded up front (results per alternative, duplicates kept)
    let pb = pattern;
    let cut = pb.iter().rposition(|&c| c == b'/');
    let (head, tail) = match cut { Some(i) => (&pb[..=i], &pb[i + 1..]), None => (&pb[..0], pb) };
    let keep_tail = tail.contains(&b'{') && head.split(|&c| c == b'/').any(|s| s == b"**")
        && !tail.contains(&b'\\') && brace_patterns(tail, flags, enc).len() > 1;
    let pats: Vec<Vec<u8>> = if keep_tail {
        brace_patterns(head, flags, enc).into_iter().map(|mut h| { h.extend_from_slice(tail); h }).collect()
    } else {
        brace_patterns(pb, flags, enc)
    };
    for pat in pats {
        if pat.is_empty() {
            continue;
        }
        let (prefix, rest): (&[u8], &[u8]) = if pat.starts_with(b"/") { (b"/", &pat[1..]) } else { (b"", &pat) };
        let segs: Vec<&[u8]> = rest.split(|&c| c == b'/').collect();
        let mut segs2: Vec<&[u8]> = vec![];
        for (k, s) in segs.iter().enumerate() {
            // Consecutive **/ components are one recursive search. A final
            // ** (no following slash) is a separate, non-recursive "*".
            if k + 1 < segs.len() && *s == b"**" && segs2.last().is_some_and(|l: &&[u8]| *l == b"**") {
                continue;
            }
            segs2.push(s);
        }
        if segs2.last() == Some(&&b"**"[..]) {
            segs2.pop();
            segs2.push(b"*");
        }
        let mut res = vec![];
        let root = if prefix.is_empty() { base.unwrap_or_default() } else { b"" };
        glob_rec(root, prefix, &segs2, flags, enc, &mut res);
        // duplicates across brace alternatives stay (CRuby: Dir.glob("{a,a}") == ["a", "a"]);
        // one alternative never yields a path twice
        let mut mine: std::collections::HashSet<&[u8]> = std::collections::HashSet::new();
        for r in &res {
            if mine.insert(r) {
                out.push(r.clone());
            }
        }
    }
    out
}

// ---- File::Stat -----------------------------------------------------------------------------
#[derive(Clone, Copy, Default)]
pub struct Stat(pub sys::stat_t, Option<(i64, i64)>);
impl Payload for Stat {
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        Some(Box::new(*self))
    }
}
impl Stat {
    fn birthtime(self, th: &mut Thread) -> R {
        let (sec, ns) = self.1.ok_or_else(|| th.raise(vm().c.not_implemented_error, "birthtime is unimplemented on this filesystem"))?;
        Ok(time_of(sec, ns))
    }
}
fn stat_new(st: Stat) -> Value {
    let c = const_get_own(vm().c.file, intern("Stat")).unwrap();
    typed_new(c, Kind::Struct, Box::new(st))
}
fn st(v: Value) -> sys::stat_t {
    typed::<Stat>(v).map(|s| s.0).unwrap_or_default()
}
/// Collect birth time together with the other attributes. In particular,
/// ctime is the last metadata change and cannot substitute for creation time.
fn full_stat(fd: Option<i32>, path: &[u8], follow: bool) -> Result<Stat, i32> {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    if fd.is_some() || !jdruby_runtime::vfs::active() || !path.starts_with(jdruby_runtime::vfs::PREFIX.trim_end_matches('/').as_bytes()) {
        let name = sys::cstr_b(if fd.is_some() { b"" } else { path });
        let flags = if fd.is_some() { libc::AT_EMPTY_PATH } else if follow { 0 } else { libc::AT_SYMLINK_NOFOLLOW };
        let mut sx: libc::statx = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::statx(fd.unwrap_or(libc::AT_FDCWD), name.as_ptr(), flags, libc::STATX_BASIC_STATS | libc::STATX_BTIME, &mut sx) };
        if rc == 0 {
            let st = sys::stat_t {
                dev: libc::makedev(sx.stx_dev_major, sx.stx_dev_minor) as _,
                ino: sx.stx_ino,
                mode: sx.stx_mode as _,
                nlink: sx.stx_nlink as _,
                uid: sx.stx_uid,
                gid: sx.stx_gid,
                rdev: libc::makedev(sx.stx_rdev_major, sx.stx_rdev_minor) as _,
                size: sx.stx_size as _,
                blksize: sx.stx_blksize as _,
                blocks: sx.stx_blocks as _,
                atime: sx.stx_atime.tv_sec,
                atime_ns: sx.stx_atime.tv_nsec as _,
                mtime: sx.stx_mtime.tv_sec,
                mtime_ns: sx.stx_mtime.tv_nsec as _,
                ctime: sx.stx_ctime.tv_sec,
                ctime_ns: sx.stx_ctime.tv_nsec as _,
                ..Default::default()
            };
            let birth = (sx.stx_mask & libc::STATX_BTIME != 0).then_some((sx.stx_btime.tv_sec, sx.stx_btime.tv_nsec as _));
            return Ok(Stat(st, birth));
        }
        let e = sys::errno();
        if !matches!(e, libc::ENOSYS | libc::EINVAL | libc::EOPNOTSUPP) {
            return Err(e);
        }
    }
    let st = match fd {
        Some(fd) => sys::stat_fd(fd)?,
        None => sys::stat_path_bytes(path, follow)?,
    };
    Ok(Stat(st, None))
}
fn full_stat_of(th: &mut Thread, v: Value, follow: bool) -> R<Stat> {
    if let Some(i) = io(v) {
        if i.closed {
            return Err(closed_stream(th));
        }
        let (name, enc) = match &i.original_path {
            Some((name, enc)) => (name.as_slice(), *enc),
            None => (i.path.as_deref().unwrap_or_default().as_bytes(), ENC_UTF8),
        };
        return full_stat(follow.then_some(i.fd), name, follow).map_err(|e| path_error(th, e, "rb_io_stat", name, enc));
    }
    let path = path_string(th, v)?;
    let func = if follow { "rb_file_s_stat" } else { "rb_file_s_lstat" };
    full_stat(None, str_bytes(path), follow).map_err(|e| path_error(th, e, func, str_bytes(path), str_enc(path)))
}
fn stat_of(th: &mut Thread, v: Value, follow: bool) -> R<Result<sys::stat_t, i32>> {
    if let Some(i) = io(v) {
        if i.closed {
            return Err(closed_stream(th));
        }
        return Ok(sys::stat_fd(i.fd));
    }
    let p = path_string(th, v)?;
    Ok(sys::stat_path_bytes(str_bytes(p), follow))
}
fn stat_or_raise(th: &mut Thread, v: Value, follow: bool, func: &str) -> R<sys::stat_t> {
    if io(v).is_none() {
        let p = path_string(th, v)?;
        return sys::stat_path_bytes(str_bytes(p), follow).map_err(|e| path_error(th, e, func, str_bytes(p), str_enc(p)));
    }
    match stat_of(th, v, follow)? {
        Ok(s) => Ok(s),
        Err(e) => {
            let p = io(v).unwrap().path.clone().unwrap_or_default();
            Err(crate::exception::raise_errno_at(th, e, func, &p))
        }
    }
}
const S_IFMT: u32 = 0o170000;
fn ftype(m: u32) -> &'static str {
    match m & S_IFMT {
        0o100000 => "file",
        0o040000 => "directory",
        0o120000 => "link",
        0o020000 => "characterSpecial",
        0o060000 => "blockSpecial",
        0o010000 => "fifo",
        0o140000 => "socket",
        _ => "unknown",
    }
}
fn time_of(sec: i64, ns: i64) -> Value {
    crate::misc::time_at_ns(sec, ns)
}
fn access_ok(p: &[u8], m: i32) -> bool {
    let c = sys::cstr_b(p);
    unsafe { sys::access(c.as_ptr(), m) == 0 }
}
type StatPred = fn(&sys::stat_t) -> bool;
fn stat_access(st: sys::stat_t, real: bool, bit: u32) -> bool {
    let uid = unsafe { if real { sys::getuid() } else { sys::geteuid() } };
    if uid == 0 {
        return bit != 1 || st.mode & 0o111 != 0;
    }
    let shift = if st.uid == uid { 6 } else if crate::process::group_member(st.gid) { 3 } else { 0 };
    st.mode & (bit << shift) != 0
}
const PREDS: &[(&str, StatPred)] = &[
    ("file?", |s| s.mode & S_IFMT == 0o100000),
    ("directory?", |s| s.mode & S_IFMT == 0o040000),
    ("symlink?", |s| s.mode & S_IFMT == 0o120000),
    ("pipe?", |s| s.mode & S_IFMT == 0o010000),
    ("socket?", |s| s.mode & S_IFMT == 0o140000),
    ("chardev?", |s| s.mode & S_IFMT == 0o020000),
    ("blockdev?", |s| s.mode & S_IFMT == 0o060000),
    ("zero?", |s| s.size == 0),
    ("empty?", |s| s.size == 0),
    ("setuid?", |s| s.mode & 0o4000 != 0),
    ("setgid?", |s| s.mode & 0o2000 != 0),
    ("sticky?", |s| s.mode & 0o1000 != 0),
    ("owned?", |s| s.uid == unsafe { sys::geteuid() }),
    ("grpowned?", |s| crate::process::group_member(s.gid)),
];

// ---- Dir ------------------------------------------------------------------------------------
/// The native stream owns its descriptor, including when supplied to
/// Dir.for_fd. Embedded library paths live in the VM's virtual filesystem.
struct Directory {
    stream: *mut libc::DIR,
    embedded: Option<(Vec<String>, usize)>,
    path: Option<Vec<u8>>,
    path_enc: u64,
    encoding: u64,
}
impl Payload for Directory {}
impl Drop for Directory {
    fn drop(&mut self) {
        if !self.stream.is_null() {
            unsafe { libc::closedir(self.stream) };
        }
    }
}
impl Directory {
    fn closed() -> Self {
        Self {
            stream: std::ptr::null_mut(),
            embedded: None,
            path: None,
            path_enc: ENC_UTF8,
            encoding: crate::string::DEF_EXT.load(std::sync::atomic::Ordering::Relaxed),
        }
    }
    fn pos(&self) -> i64 {
        if let Some((_, pos)) = &self.embedded {
            *pos as i64
        } else {
            unsafe { libc::telldir(self.stream) as i64 }
        }
    }
    fn seek(&mut self, n: i64) {
        if let Some((_, pos)) = &mut self.embedded {
            *pos = n.max(0) as usize;
        } else if n == 0 {
            unsafe { libc::rewinddir(self.stream) };
        } else {
            unsafe { libc::seekdir(self.stream, n as _) };
        }
    }
    fn read(&mut self, th: &mut Thread) -> R<Option<Vec<u8>>> {
        if let Some((entries, pos)) = &mut self.embedded {
            return Ok(entries.get(*pos).map(|name| {
                *pos += 1;
                name.as_bytes().to_vec()
            }));
        }
        sys::set_errno(0);
        let next = unsafe { libc::readdir(self.stream) };
        if next.is_null() {
            let error = sys::errno();
            return if error == 0 { Ok(None) } else { Err(sys_err(th, error, "readdir")) };
        }
        let name = unsafe { std::ffi::CStr::from_ptr((*next).d_name.as_ptr()) };
        Ok(Some(name.to_bytes().to_vec()))
    }
}
fn dir_alloc(_th: &mut Thread, c: Value) -> R {
    Ok(typed_new(c, Kind::Io, Box::new(Directory::closed())))
}
fn dir_state(th: &mut Thread, s: Value) -> R<&'static mut Directory> {
    match typed::<Directory>(s) {
        Some(d) if d.stream.is_null() && d.embedded.is_none() => Err(th.raise(vm().c.io_error, "closed directory")),
        Some(d) => Ok(d),
        _ => Err(th.type_error("not a Dir")),
    }
}
fn dir_open(th: &mut Thread, c: Value, a: &[Value]) -> R {
    let _g = root_scope();
    let dir = root(dir_alloc(th, c)?);
    dir_initialize(th, dir, a, Value::NIL)
}
fn dir_initialize(th: &mut Thread, dir: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 1, 1)?;
    let mut opened = Directory::closed();
    if let Some(enc) = kw_get(th, kw, "encoding")?.filter(|v| !v.is_nil()) {
        opened.encoding = crate::string::enc_from_value(th, enc)?;
    }
    let path = path_string(th, a[0])?;
    opened.path_enc = str_enc(path);
    let bytes = str_bytes(path).to_vec();
    let d = typed::<Directory>(dir).ok_or_else(|| th.type_error("not a Dir"))?;
    // Reinitializing an allocated Dir closes its previous native stream.
    *d = opened;
    if let Some(mut names) = std::str::from_utf8(&bytes).ok().and_then(jdruby_runtime::vfs::read_dir) {
        names.insert(0, "..".into());
        names.insert(0, ".".into());
        d.embedded = Some((names, 0));
    } else {
        let cs = sys::cstr_b(&bytes);
        d.stream = unsafe { libc::opendir(cs.as_ptr()) };
        if d.stream.is_null() {
            return Err(path_error(th, sys::errno(), "dir_initialize", &bytes, d.path_enc));
        }
    }
    d.path = Some(bytes);
    Ok(dir)
}
fn dir_for_fd(th: &mut Thread, c: Value, a: &[Value], _b: Value) -> R {
    let fd = io_int(th, a[0])?;
    let mut d = Directory::closed();
    d.stream = unsafe { libc::fdopendir(fd) };
    if d.stream.is_null() {
        return Err(sys_err(th, sys::errno(), "fdopendir"));
    }
    Ok(typed_new(c, Kind::Io, Box::new(d)))
}
fn dir_close(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    if let Some(d) = typed::<Directory>(s) {
        d.embedded = None;
        let stream = std::mem::replace(&mut d.stream, std::ptr::null_mut());
        if !stream.is_null() && unsafe { libc::closedir(stream) } < 0 {
            return Err(sys_err(th, sys::errno(), "closedir"));
        }
    }
    Ok(Value::NIL)
}
fn dir_fileno(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let d = dir_state(th, s)?;
    if d.stream.is_null() {
        return Err(sys_err(th, libc::EBADF, "dir_fileno"));
    }
    let fd = unsafe { libc::dirfd(d.stream) };
    if fd < 0 {
        return Err(sys_err(th, sys::errno(), "dir_fileno"));
    }
    Ok(fix(fd as i64))
}
pub(crate) fn external_name(th: &mut Thread, name: Vec<u8>, enc: u64) -> R {
    let encoding = if enc == ENC_ASCII && !name.is_ascii() { ENC_BINARY } else { enc };
    let v = str_from_vec(name, encoding);
    let internal = crate::string::DEF_INT.load(std::sync::atomic::Ordering::Relaxed);
    if internal == u64::MAX || encoding == internal || encoding == ENC_BINARY {
        return Ok(v);
    }
    let _g = root_scope();
    root(v);
    let encoded = call_str(th, v, "encode", &[crate::string::enc_object(internal)]);
    match encoded {
        // rb_external_str_new_with_enc preserves unconvertible names.
        Err(_) if is_a(th.pending(), vm().c.encoding_error) => {
            th.clear_pending();
            Ok(v)
        }
        other => other,
    }
}
fn dir_read(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let d = dir_state(th, s)?;
    match d.read(th)? {
        Some(name) => external_name(th, name, d.encoding),
        None => Ok(Value::NIL),
    }
}
fn dir_list(th: &mut Thread, s: Value, b: Value, children: bool) -> R {
    let _g = root_scope();
    let dest = if b.is_nil() { root(ary_new(Vec::new())) } else { s };
    dir_state(th, s)?.seek(0);
    loop {
        let d = dir_state(th, s)?;
        let Some(name) = d.read(th)? else { break };
        if children && (name == b"." || name == b"..") {
            continue;
        }
        let entry = external_name(th, name, d.encoding)?;
        if b.is_nil() {
            ary_push(dest, entry);
        } else {
            yield1(th, b, entry)?;
        }
    }
    Ok(dest)
}
fn dir_each_class(th: &mut Thread, c: Value, a: &[Value], b: Value, children: bool, iter: bool) -> R {
    if iter && b.is_nil() {
        return enum_for(th, c, if children { "each_child" } else { "foreach" }, a);
    }
    let _g = root_scope();
    let d = root(dir_open(th, c, a)?);
    let result = dir_list(th, d, if iter { b } else { Value::NIL }, children);
    dir_close(th, d, &[], Value::NIL)?;
    result.map(|v| if iter { Value::NIL } else { v })
}
fn dir_fchdir(th: &mut Thread, _c: Value, a: &[Value], b: Value) -> R {
    use std::os::fd::AsRawFd;
    let fd = io_int(th, a[0])?;
    let previous = if b.truthy() {
        Some(std::fs::File::open(".").map_err(|e| sys_err(th, errno_of(&e), "open"))?)
    } else {
        None
    };
    if unsafe { sys::fchdir(fd) } < 0 {
        return Err(sys_err(th, sys::errno(), "fchdir"));
    }
    if let Some(old) = previous {
        let result = yield_(th, b, &[]);
        if unsafe { sys::fchdir(old.as_raw_fd()) } < 0 {
            return Err(sys_err(th, sys::errno(), "fchdir"));
        }
        return result;
    }
    Ok(fix(0))
}
fn bool_path(th: &mut Thread, a: &[Value], f: fn(&std::path::Path) -> bool) -> R {
    let p = FilePath::get(th, a[0])?;
    Ok(bool_v(f(p.as_path())))
}
fn errno_of(e: &std::io::Error) -> i32 {
    e.raw_os_error().unwrap_or(0)
}
fn f_join(th: &mut Thread, a: &[Value], parents: &mut Vec<Value>) -> R<FilePath> {
    let mut out = Vec::new();
    let mut enc = ENC_BINARY;
    // rb_file_join checks every direct string's encoding before coercion.
    for &x in a {
        if is_string(x) { path_value(th, x)?; }
    }
    for (index, &x) in a.iter().enumerate() {
        let path = if is_array(x) {
            if parents.contains(&x) || parents.len() > 100 {
                return Err(th.arg_error("recursive array"));
            }
            parents.push(x);
            let path = f_join(th, &ary(x).to_vec(), parents)?;
            parents.pop();
            path
        } else {
            if is_string(x) && str_bytes(x).contains(&0) {
                return Err(th.arg_error("string contains null byte"));
            }
            FilePath::get(th, x)?
        };
        if index == 0 {
            enc = path.enc;
            out = path.bytes;
            continue;
        }
        if path.bytes.starts_with(b"/") {
            out.truncate(trim_slashes(&out).len());
        } else if !out.ends_with(b"/") {
            out.push(b'/');
        }
        // CRuby fs_enc_check treats US-ASCII as neutral.
        let compatible = crate::string::enc_compat_bytes(enc, &out, path.enc, &path.bytes)
            .ok_or_else(|| crate::string::compat_error(th, enc, path.enc))?;
        enc = if compatible != ENC_ASCII { compatible } else if enc == ENC_ASCII { path.enc } else { enc };
        out.extend_from_slice(&path.bytes);
    }
    Ok(FilePath { bytes: out, enc })
}
fn two_paths(th: &mut Thread, a: &[Value], func: &str, op: impl FnOnce(&std::path::Path, &std::path::Path) -> std::io::Result<()>) -> R {
    let from = FilePath::get(th, a[0])?;
    let to = FilePath::get(th, a[1])?;
    if let Err(e) = op(from.as_path(), to.as_path()) {
        let detail = [b"(".as_slice(), &from.bytes, b", ", &to.bytes, b")"].concat();
        let enc = crate::string::enc_compat_bytes(from.enc, &from.bytes, to.enc, &to.bytes).unwrap_or(ENC_BINARY);
        return Err(path_error(th, errno_of(&e), func, &detail, enc));
    }
    Ok(fix(0))
}
fn apply_to_files(th: &mut Thread, a: &[Value], op: impl Fn(*const libc::c_char) -> i32) -> R {
    for &arg in a {
        let path = FilePath::get(th, arg)?;
        if op(sys::cstr_b(&path.bytes).as_ptr()) < 0 {
            return Err(path.error(th, sys::errno(), "apply2files"));
        }
    }
    Ok(usz(a.len()))
}
fn f_chown(th: &mut Thread, a: &[Value], follow: bool) -> R {
    check_args(th, a, 2, -1)?;
    let u = if a[0].is_nil() { u32::MAX } else { io_uint(th, a[0])? };
    let g = if a[1].is_nil() { u32::MAX } else { io_uint(th, a[1])? };
    apply_to_files(th, &a[2..], |p| unsafe {
        if follow { sys::chown(p, u, g) } else { libc::lchown(p, u, g) }
    })
}

pub fn init() {
    vm().hooks.io_descriptor = Some(native_descriptor);
    vm().hooks.io_rfile = Some(native_rfile);
    let c = &vm().c;
    let (ioc, fc, dc) = (c.io, c.file, c.dir);
    include_module(main_thread(), ioc, c.enumerable).ok();
    include_module(main_thread(), dc, c.enumerable).ok();
    cdata(ioc).alloc = Some(io_alloc);
    cdata(dc).alloc = Some(dir_alloc);
    cdata(fc).alloc = Some(io_alloc);
    let io_singleton = singleton_class_of(ioc).unwrap();
    // The public gets/readline entry points must update the caller's $_.
    // A Ruby wrapper would assign to its own frame instead.
    def_private(io_singleton, "__install_argf", 1, |th, _, a, _| {
        let klass = a[0];
        if !is_class(klass) {
            return Err(th.type_error("expected a Class"));
        }
        def(klass, "gets", -1, |th, s, a, b| {
            let kw = th.take_kw();
            let line = call_kw(th, s, intern("read_next_line"), a, b, kw)?;
            set_last_line(th, line);
            Ok(line)
        });
        def(klass, "readline", -1, |th, s, a, b| {
            let kw = th.take_kw();
            let line = call_kw(th, s, intern("read_required_line"), a, b, kw)?;
            set_last_line(th, line);
            if line.is_nil() { return Err(th.raise(vm().c.eof_error, "end of file reached")); }
            Ok(line)
        });
        Ok(Value::NIL)
    });
    // IO::Buffer.for borrows mutable strings for the block. Normal String
    // mutators reject this temporary lock, while the buffer can change bytes
    // within the original size. Never transfer the lock to a duplicate.
    def_private(io_singleton, "__buffer_for", 1, |th, _, a, b| {
        let st = expect_str(th, a[0])?;
        let key = intern("__io_buffer_lock");
        if ivar_get(st, key) == st {
            return Err(th.runtime_error("string already locked"));
        }
        ivar_set_raw(st, key, st);
        let result = yield_(th, b, &[]);
        ivar_remove(st, key);
        result
    });
    def_private(io_singleton, "__buffer_write", 3, |th, _, a, _| {
        let st = expect_str(th, a[0])?;
        let off = expect_int(th, a[1])? as usize;
        let data = str_bytes(expect_str(th, a[2])?).to_vec();
        check_frozen(th, st)?;
        if ivar_get(st, intern("__io_buffer_lock")) != st {
            return Err(th.runtime_error("string is not locked"));
        }
        let dst = str_bytes(st).get_mut(off..off.saturating_add(data.len()))
            .ok_or_else(|| th.arg_error("offset and length out of bounds"))?;
        dst.copy_from_slice(&data);
        Ok(Value::NIL)
    });
    // Kernel#open: to_open, "|cmd" (popen), else File.open
    // (a module function: Kernel.open answers Kernel.respond_to?, which AR's DelegateCache uses)
    def_mf(c.kernel, "open", -1, |th, _, a, b| {
        let kw = th.take_kw();
        if a.is_empty() {
            return Err(th.arg_error("wrong number of arguments (given 0, expected 1..3)"));
        }
        let p = a[0];
        if !is_string(p) && respond_to(p, intern("to_open"), true) {
            let r = call_kw(th, p, intern("to_open"), &a[1..], Value::NIL, kw)?;
            if b.is_nil() {
                return Ok(r);
            }
            return yield1(th, b, r);
        }
        // compat12: Ruby 4.0 removed "|cmd" from Kernel#open (it names a file now), and
        // a path that is not String-like is a TypeError (FilePathValue), not an fd
        if !is_string(p) && !respond_to(p, intern("to_path"), true) && !respond_to(p, intern("to_str"), true) {
            return Err(raise_conv(th, p, "String"));
        }
        // rb_f_open calls rb_io_s_open(rb_cFile) directly, not a redefinable File.open
        // (thor's specs mock File.open and expect Kernel#open to bypass it)
        th.kw = kw;
        open_with_block(th, vm().c.file, a, b)
    });
    // Kernel#test(cmd, file1 [, file2])
    def_mf(c.kernel, "test", -1, |th, _, a, _| {
        check_args(th, a, 2, 3)?;
        let cmd = if is_integer(a[0]) { expect_int(th, a[0])? as u8 } else { let s = expect_string(th, a[0])?; *s.as_bytes().first().unwrap_or(&0) };
        let f = vm().c.file;
        let unary = |th: &mut Thread, m: &str| call(th, f, intern(m), &[a[1]]);
        match cmd {
            b'b' => unary(th, "blockdev?"),
            b'c' => unary(th, "chardev?"),
            b'd' => unary(th, "directory?"),
            b'e' => unary(th, "exist?"),
            b'f' => unary(th, "file?"),
            b'g' => unary(th, "setgid?"),
            b'G' => unary(th, "grpowned?"),
            b'k' => unary(th, "sticky?"),
            b'l' => unary(th, "symlink?"),
            b'o' | b'O' => unary(th, "owned?"),
            b'p' => unary(th, "pipe?"),
            b'r' | b'R' => unary(th, "readable?"),
            b's' => unary(th, "size?"),
            b'S' => unary(th, "socket?"),
            b'u' => unary(th, "setuid?"),
            b'w' | b'W' => unary(th, "writable?"),
            b'x' | b'X' => unary(th, "executable?"),
            b'z' => unary(th, "zero?"),
            b'A' => unary(th, "atime"),
            b'C' => unary(th, "ctime"),
            b'M' => unary(th, "mtime"),
            b'=' | b'<' | b'>' | b'-' => {
                if a.len() < 3 {
                    return Err(th.arg_error("wrong number of arguments (given 2, expected 3)"));
                }
                if cmd == b'-' {
                    return call(th, f, intern("identical?"), &[a[1], a[2]]);
                }
                let x = call(th, f, intern("mtime"), &[a[1]])?;
                let y = call(th, f, intern("mtime"), &[a[2]])?;
                let o = call(th, x, intern("<=>"), &[y])?;
                let o = if o.is_nil() { 0 } else { o.as_fixnum() };
                Ok(bool_v(match cmd { b'=' => o == 0, b'<' => o < 0, _ => o > 0 }))
            }
            _ => Err(th.arg_error(format!("unknown command '{}'", cmd as char))),
        }
    });
    // IO#wait event bits (io.c RUBY_IO_READABLE / PRIORITY / WRITABLE)
    for (n, v) in [("READABLE", 1i64), ("PRIORITY", 2), ("WRITABLE", 4)] {
        const_set(ioc, intern(n), Value::fixnum(v));
    }
    for (n, v) in [("SEEK_SET", 0), ("SEEK_CUR", 1), ("SEEK_END", 2), ("SEEK_DATA", 3), ("SEEK_HOLE", 4)] {
        const_set(ioc, intern(n), Value::fixnum(v));
    }
    // File::Constants (included into IO, so IO::RDONLY / File::RDONLY both work)
    let consts = define_module_under(fc, "Constants");
    for (n, v) in [
        ("RDONLY", sys::O_RDONLY as i64), ("WRONLY", sys::O_WRONLY as i64), ("RDWR", sys::O_RDWR as i64), ("CREAT", sys::O_CREAT as i64),
        ("EXCL", sys::O_EXCL as i64), ("NOCTTY", sys::O_NOCTTY as i64), ("TRUNC", sys::O_TRUNC as i64), ("APPEND", sys::O_APPEND as i64),
        ("NONBLOCK", sys::O_NONBLOCK as i64), ("NDELAY", sys::O_NONBLOCK as i64), ("SYNC", sys::O_SYNC as i64), ("DSYNC", sys::O_DSYNC as i64),
        ("RSYNC", sys::O_SYNC as i64), ("NOFOLLOW", sys::O_NOFOLLOW as i64), ("DIRECTORY", sys::O_DIRECTORY as i64), ("TMPFILE", sys::O_TMPFILE as i64),
        ("NOATIME", 0o1000000), ("DIRECT", 0o40000), ("SHARE_DELETE", 0), ("BINARY", 0),
        ("LOCK_SH", 1), ("LOCK_EX", 2), ("LOCK_NB", 4), ("LOCK_UN", 8),
        ("FNM_NOESCAPE", FNM_NOESCAPE), ("FNM_PATHNAME", FNM_PATHNAME), ("FNM_DOTMATCH", FNM_DOTMATCH), ("FNM_CASEFOLD", FNM_CASEFOLD),
        ("FNM_EXTGLOB", FNM_EXTGLOB), ("FNM_SYSCASE", 0), ("FNM_SHORTNAME", 0),
    ] {
        const_set(consts, intern(n), fix(v));
    }
    const_set(consts, intern("NULL"), freeze(str_from("/dev/null")));
    include_module(main_thread(), ioc, consts).ok();
    const_set(fc, intern("SEPARATOR"), freeze(str_from("/")));
    const_set(fc, intern("Separator"), freeze(str_from("/")));
    const_set(fc, intern("ALT_SEPARATOR"), Value::NIL);
    const_set(fc, intern("PATH_SEPARATOR"), freeze(str_from(":")));
    // IO::WaitReadable / WaitWritable and the EAGAIN/EINPROGRESS wait classes
    let wr = define_module_under(ioc, "WaitReadable");
    let ww = define_module_under(ioc, "WaitWritable");
    for (n, base, m) in [("EAGAINWaitReadable", "EAGAIN", wr), ("EAGAINWaitWritable", "EAGAIN", ww), ("EINPROGRESSWaitReadable", "EINPROGRESS", wr), ("EINPROGRESSWaitWritable", "EINPROGRESS", ww)] {
        let b = const_get_own(c.errno, intern(base)).unwrap();
        let k = define_class_under(ioc, n, b);
        include_module(main_thread(), k, m).ok();
    }
    for (n, base) in [("EWOULDBLOCKWaitReadable", "EAGAINWaitReadable"), ("EWOULDBLOCKWaitWritable", "EAGAINWaitWritable")] {
        let b = const_get_own(ioc, intern(base)).unwrap();
        const_set(ioc, intern(n), b);
    }
    // IO::TimeoutError < IOError (CRuby 3.2+; raised by IO#timeout and
    // TCPSocket.new(open_timeout:), referenced by library/socket specs)
    define_class_under(ioc, "TimeoutError", vm().c.io_error);
    let _streams = root_scope();
    let [stdin, stdout, stderr] = standard_streams();
    for (n, v) in [("STDOUT", stdout), ("STDERR", stderr), ("STDIN", stdin)] {
        const_set(c.object, intern(n), v);
    }
    fn std_setter(th: &mut Thread, v: Value, index: usize) -> R<()> {
        let name = ["$stdin", "$stdout", "$stderr"][index];
        if index != 0 {
            if !respond_to(v, intern("write"), false) {
                let cn = class_name(obj_class(v));
                return Err(th.type_error(format!("{} must have write method, {} given", name, cn)));
            }
            flush_stdout(th);
        }
        set_standard_stream(index, v);
        Ok(())
    }
    vm().hooks.ractor_stdio = Some(crate::conc::ractor_stdio);
    vm().hooks.ractor_set_stdio = Some(crate::conc::ractor_set_stdio);
    gvar_define("$stdout", stdout, Some(|_| Ok(gvar_raw("$stdout"))), Some(|th, v| std_setter(th, v, 1)));
    gvar_define("$stderr", stderr, Some(|_| Ok(gvar_raw("$stderr"))), Some(|th, v| std_setter(th, v, 2)));
    gvar_define("$stdin", stdin, Some(|_| Ok(gvar_raw("$stdin"))), Some(|th, v| std_setter(th, v, 0)));
    gvar_alias(intern("$>"), intern("$stdout"));
    // $< is ARGF (read-only), not $stdin
    gvar_readonly("$<", |th| jdruby_runtime::entry::const_get_in(th, vm().c.object, intern("ARGF"), false));
    gvar_define("$.", fix(0), None, Some(|th, v| {
        let n = if is_integer(v) { v } else if v.is_heap() && respond_to(v, intern("to_int"), true) || is_float(v) { call(th, v, intern("to_int"), &[])? } else { return Err(th.type_error(format!("no implicit conversion of {} into Integer", class_name(obj_class(v))))) };
        if !is_integer(n) {
            return Err(th.type_error(format!("can't convert {} to Integer", class_name(obj_class(v)))));
        }
        if let Some(g) = vm().globals.get_mut(&intern("$.").0) {
            g.val = n;
        }
        Ok(())
    }));
    gvar_define("$\\", Value::NIL, None, Some(|th, v| {
        if !v.is_nil() && !is_string(v) {
            return Err(th.type_error("value of $\\ must be String"));
        }
        if !v.is_nil() {
            crate::kernel::warn_deprecated(th, "'$\\' is deprecated")?;
        }
        if let Some(g) = vm().globals.get_mut(&intern("$\\").0) {
            g.val = v;
        }
        Ok(())
    }));
    vm().hooks.drain_io = Some(ownership::drain);
    vm().shutdown_hooks.push(|th| {
        ownership::drain();
        flush_stdout(th);
    });
    vm().hooks.write_stderr = Some(|b| {
        if let Some(i) = io(std_obj("STDOUT")) {
            let _ = i.flush();
        }
        let _ = sys::write_all_fd(2, b);
    });
    def_private(ioc, "initialize", -1, io_initialize);
    for (n, ar, f) in [
        ("write", -1, io_write as RFn),
        ("syswrite", 1, io_syswrite),
        ("sysread", -1, io_sysread),
        ("sysseek", -1, |th, s, a, _| seek_impl(th, s, a, true)),
        ("pread", -1, io_pread),
        ("puts", -1, io_puts),
        ("print", -1, io_print),
        ("<<", 1, |th, s, a, b| { io_write(th, s, a, b)?; Ok(s) }),
        ("printf", -1, |th, s, a, b| { if a.is_empty() { return Ok(Value::NIL); } let k = vm().c.kernel; let st = call_blk(th, k, intern("format"), a, b)?; io_write(th, s, &[st], Value::NIL)?; Ok(Value::NIL) }),
        // rb_io_putc: a String gives its first character, anything else NUM2CHR (#to_int);
        // written through a dynamic #write
        ("putc", 1, |th, s, a, _| {
            let st = if is_string(a[0]) {
                let enc = str_enc(a[0]);
                let b = str_bytes(a[0]);
                let n = if b.is_empty() { 0 } else { crate::string::enc_char_len(enc, b, 0) };
                str_from_vec(b[..n].to_vec(), enc)
            } else {
                str_from_vec(vec![expect_int(th, a[0])? as u8], ENC_BINARY)
            };
            call_str(th, s, "write", &[st])?;
            Ok(a[0])
        }),
        ("flush", 0, |th, s, _, _| {
            let i = io_of(th, s)?;
            i.flush().map_err(|e| epipe_err(th, is_stdout_obj(i), e, i.path.as_deref().unwrap_or("")))?;
            if i.can_read { i.drop_readahead(); }
            Ok(s)
        }),
        ("fsync", 0, |th, s, _, _| {
            let i = io_of(th, s)?;
            i.flush().map_err(|e| sys_err(th, e, ""))?;
            if unsafe { sys::fsync(i.fd) } < 0 { return Err(sys_err(th, sys::errno(), "")); }
            Ok(fix(0))
        }),
        ("fdatasync", 0, |th, s, _, _| {
            let i = io_of(th, s)?;
            i.flush().map_err(|e| sys_err(th, e, ""))?;
            if unsafe { libc::fdatasync(i.fd) } < 0 { return Err(sys_err(th, sys::errno(), "")); }
            Ok(fix(0))
        }),
        ("seek", -1, |th, s, a, _| io_seek(th, s, a)),
        ("pos=", 1, |th, s, a, _| { let pos = expect_int(th, a[0])?; io_seek(th, s, &[fix(pos)])?; Ok(fix(pos)) }),
        ("rewind", 0, |th, s, _, _| { io_seek(th, s, &[fix(0)])?; io_of(th, s)?.lineno = 0; Ok(fix(0)) }),
        ("pos", 0, |th, s, _, _| io_tell(th, s)),
        ("tell", 0, |th, s, _, _| io_tell(th, s)),
        ("sync", 0, |th, s, _, _| Ok(bool_v(io_of(th, s)?.sync))),
        ("sync=", 1, |th, s, a, _| { let i = io_of(th, s)?; i.sync = a[0].truthy(); i.refresh_extension(); Ok(a[0]) }),
        ("fileno", 0, |th, s, _, _| Ok(fix(io_of(th, s)?.fd as i64))),
        ("to_i", 0, |th, s, _, _| Ok(fix(io_of(th, s)?.fd as i64))),
        ("to_io", 0, |_, s, _, _| Ok(s)),
        ("tty?", 0, |th, s, _, _| Ok(bool_v(unsafe { sys::isatty(io_of(th, s)?.fd) } == 1))),
        ("pid", 0, |th, s, _, _| { let p = io_of(th, s)?.pid; Ok(if p > 0 { fix(p as i64) } else { Value::NIL }) }),
        ("gets", -1, io_gets),
        ("readline", -1, |th, s, a, b| { let l = io_gets(th, s, a, b)?; if l.is_nil() { return Err(th.raise(vm().c.eof_error, "end of file reached")); } Ok(l) }),
        ("read", -1, io_read),
        ("readpartial", -1, |th, s, a, b| io_readpartial(th, s, a, b, false)),
        ("read_nonblock", -1, |th, s, a, b| io_readpartial(th, s, a, b, true)),
        ("write_nonblock", -1, io_write_nonblock),
        ("each_line", -1, io_each_line),
        ("each", -1, io_each_line),
        ("readlines", -1, io_readlines),
        ("to_a", -1, io_readlines),
        ("getc", 0, |th, s, _, _| io_getc(th, s)),
        ("readchar", 0, |th, s, _, _| { let c = io_getc(th, s)?; if c.is_nil() { return Err(th.raise(vm().c.eof_error, "end of file reached")); } Ok(c) }),
        ("getbyte", 0, |th, s, _, _| io_getbyte(th, s)),
        ("readbyte", 0, |th, s, _, _| { let c = io_getbyte(th, s)?; if c.is_nil() { return Err(th.raise(vm().c.eof_error, "end of file reached")); } Ok(c) }),
        ("ungetc", 1, |th, s, a, _| io_ungetbytes(th, s, a[0], false)),
        ("ungetbyte", 1, |th, s, a, _| io_ungetbytes(th, s, a[0], true)),
        ("each_char", 0, |th, s, _, b| { need_block!(th, b, s, "each_char", &[]); loop { let c = io_getc(th, s)?; if c.is_nil() { break; } yield1(th, b, c)?; } Ok(s) }),
        ("each_codepoint", 0, |th, s, _, b| { need_block!(th, b, s, "each_codepoint", &[]); loop { let c = io_getc(th, s)?; if c.is_nil() { break; } let o = call(th, c, intern("ord"), &[])?; yield1(th, b, o)?; } Ok(s) }),
        ("each_byte", 0, |th, s, _, b| { need_block!(th, b, s, "each_byte", &[]); loop { let c = io_getbyte(th, s)?; if c.is_nil() { break; } yield1(th, b, c)?; } Ok(s) }),
        ("close", 0, io_close),
        ("close_read", 0, |th, s, _, _| io_close_read(th, s)),
        ("close_write", 0, |th, s, _, _| io_close_write(th, s)),
        ("closed?", 0, |_, s, _, _| Ok(bool_v(io(s).is_none_or(|i| i.closed)))),
        ("eof?", 0, |th, s, _, _| { let i = readable(th, s)?; Ok(bool_v(i.at_eof().map_err(|e| sys_err(th, e, ""))?)) }),
        ("eof", 0, |th, s, _, _| { let i = readable(th, s)?; Ok(bool_v(i.at_eof().map_err(|e| sys_err(th, e, ""))?)) }),
        ("lineno", 0, |th, s, _, _| Ok(fix(readable(th, s)?.lineno))),
        ("lineno=", 1, |th, s, a, _| { let n = expect_int(th, a[0])?; if n > i32::MAX as i64 || n < i32::MIN as i64 { return Err(th.raise(vm().c.range_error, format!("integer {} too {} to convert to 'int'", n, if n < 0 { "small" } else { "big" }))); } readable(th, s)?.lineno = n; Ok(a[0]) }),
        ("binmode", 0, |th, s, _, _| { let i = io_of(th, s)?; i.binmode = true; i.ext_enc = Some(ENC_BINARY); i.int_enc = None; i.wnl = 0; i.refresh_extension(); Ok(s) }),
        ("binmode?", 0, |th, s, _, _| Ok(bool_v(io_of(th, s)?.binmode))),
        ("autoclose?", 0, |th, s, _, _| Ok(bool_v(io_of(th, s)?.autoclose))),
        ("autoclose=", 1, |th, s, a, _| { let i = io_of(th, s)?; i.autoclose = a[0].truthy(); i.refresh_extension(); Ok(a[0]) }),
        ("close_on_exec?", 0, |th, s, _, _| { let fd = io_of(th, s)?.fd; Ok(bool_v(unsafe { sys::fcntl(fd, sys::F_GETFD) } & sys::FD_CLOEXEC != 0)) }),
        ("close_on_exec=", 1, |th, s, a, _| { let fd = io_of(th, s)?.fd; sys::set_cloexec(fd, a[0].truthy()); Ok(a[0]) }),
        // CRuby rb_io_external_encoding: the set one; else nil for a writable IO, else
        // Encoding.default_external
        ("external_encoding", 0, |th, s, _, _| { let i = match io(s) { Some(i) => i, None => io_of(th, s)? }; Ok(match i.ext_enc { Some(e) => crate::string::enc_object(e), None if i.can_write => Value::NIL, None => crate::string::enc_object(crate::string::DEF_EXT.load(std::sync::atomic::Ordering::Relaxed)) }) }),
        ("internal_encoding", 0, |th, s, _, _| { let i = match io(s) { Some(i) => i, None => io_of(th, s)? }; Ok(i.int_enc.map_or(Value::NIL, crate::string::enc_object)) }),
        ("set_encoding", -1, io_set_encoding),
        ("set_encoding_by_bom", 0, io_set_encoding_by_bom),
        ("stat", 0, |th, s, _, _| Ok(stat_new(full_stat_of(th, s, true)?))),
        ("fcntl", -1, io_fcntl),
        ("ioctl", -1, io_ioctl),
        ("wait_readable", -1, |th, s, a, _| wait_event(th, s, a, 1)),
        ("wait_priority", -1, |th, s, a, _| wait_event(th, s, a, 2)),
        ("wait_writable", -1, |th, s, a, _| wait_event(th, s, a, 4)),
        ("wait", -1, io_wait),
        ("timeout", 0, |_, s, _, _| Ok(ivar_get(s, intern("__timeout")))),
        ("timeout=", 1, io_set_timeout),
        ("nonblock=", 1, |th, s, a, _| { let fd = io_of(th, s)?.fd; sys::set_nonblock(fd, a[0].truthy()); Ok(a[0]) }),
        ("nonblock?", 0, |th, s, _, _| { let fd = io_of(th, s)?.fd; Ok(bool_v(unsafe { sys::fcntl(fd, sys::F_GETFL) } & sys::O_NONBLOCK != 0)) }),
        ("nonblock", -1, io_nonblock),
        ("reopen", -1, |th, s, a, _| {
            let (a, kw) = kwargs(th, a);
            check_args(th, &a, 1, 2)?;
            let _guard = root_scope();
            // CRuby io_reopen(io, nfile): the receiver also takes nfile's class (its own
            // singleton class is dropped: rspec-mocks partial_double "reopened file
            // object") and its sync mode
            let mut a = a;
            // an object with #to_io (not a path) is reopened as that IO
            if io(a[0]).is_none() && !is_string(a[0]) && a[0].is_heap() && !respond_to(a[0], intern("to_path"), true) && respond_to(a[0], intern("to_io"), true) {
                let x = call(th, a[0], intern("to_io"), &[])?;
                if io(x).is_none() {
                    let cn = class_name(obj_class(a[0]));
                    return Err(th.type_error(format!("can't convert {} to IO ({}#to_io gives {})", cn, cn, class_name(obj_class(x)))));
                }
                a[0] = root(x);
            }
            if io(s).is_some_and(|i| i.owner.revoked()) {
                return Err(sys_err(th, libc::EBADF, ""));
            }
            if let Some(o) = io(a[0]) {
                if o.owner.revoked() { return Err(sys_err(th, libc::EBADF, "")); }
                if o.closed || io(s).is_some_and(|i| i.closed) {
                    return Err(closed_stream(th));
                }
                if s == a[0] { return Ok(s); }
            }
            let other = io(a[0]).map(|o| (o.sync, obj_class(a[0])));
            let autoclose = match io(a[0]) {
                Some(o) => o.autoclose && io(s).unwrap().autoclose,
                None if a.get(1).is_some_and(|v| !v.is_nil()) || kw.is_some() => true,
                None => io(s).unwrap().autoclose,
            };
            // the other IO's logical read position (its read-ahead discarded): both share
            // the file offset after dup2 (CRuby io_reopen seeks both to io_tell(orig))
            let mut pos = -1i64;
            if let Some(o) = io(a[0]) {
                if o.can_read {
                    let cur = unsafe { sys::lseek(o.fd, 0, 1) } as i64;
                    if cur >= 0 {
                        pos = cur - o.unread().len() as i64;
                        o.rbuf.clear();
                        o.rpos = 0;
                    }
                }
            }
            let (nfd, md, path, original) = if let Some(o) = io(a[0]) {
                o.flush().map_err(|e| sys_err(th, e, ""))?;
                let fd = unsafe { sys::dup(o.fd) };
                if fd < 0 { return Err(sys_err(th, sys::errno(), "dup")); }
                let md = Mode { flags: 0, r: o.can_read, w: o.can_write, bin: o.binmode, ext: o.ext_enc, int_: o.int_enc, bom: false, wnl: o.wnl };
                (fd, md, o.path.clone(), o.original_path.clone())
            } else {
                let p = FilePath::get(th, a[0])?;
                let cur = io(s).map(|i| if i.append { if i.can_read { "a+" } else { "a" } } else if i.can_write && i.can_read { "r+" } else if i.can_write { "w" } else { "r" }).unwrap_or("r");
                let md = mode_arg(th, a.get(1).copied(), kw, cur)?;
                let fd = sys_open_bytes(th, &p.bytes, p.enc, &md, 0o666)?;
                let (name, original) = p.into_names();
                (fd, md, Some(name), original)
            };
            let i = io(s).unwrap();
            if i.owner.revoked() {
                unsafe { sys::close(nfd) };
                return Err(sys_err(th, libc::EBADF, ""));
            }
            if let Err(e) = i.flush() {
                unsafe { sys::close(nfd) };
                return Err(sys_err(th, e, ""));
            }
            if i.fd >= 0 && !i.closed {
                if unsafe { sys::dup2(nfd, i.fd) } < 0 {
                    let code = sys::errno();
                    unsafe { sys::close(nfd) };
                    return Err(sys_err(th, code, "dup2"));
                }
                ownership::forget(i.fd);
                sched_fd_closed(i.fd);
                if nfd != i.fd { unsafe { sys::close(nfd) }; }
                let fd = i.fd;
                init_io_from(s, fd, &md, path);
            } else {
                init_io_from(s, nfd, &md, path);
            }
            if let Some(i) = io(s) {
                i.own_descriptors();
                i.autoclose = autoclose;
                i.original_path = original;
                if pos >= 0 {
                    unsafe { sys::lseek(i.fd, pos as _, 0) };
                }
                // reopen resets close-on-exec to true except on the standard streams
                if i.fd > 2 {
                    sys::set_cloexec(i.fd, true);
                }
            }
            if let Some((sync, cls)) = other {
                if let Some(i) = io(s) {
                    i.sync = sync;
                }
                if hdr(s).class != cls {
                    hdr(s).class = cls;
                    wb(s, cls);
                    jdruby_gc::fl_clear(s, FL_SINGLETON);
                    vm().hier_serial += 1;
                    vm().method_serial += 1;
                }
            }
            io(s).unwrap().refresh_extension();
            Ok(s)
        }),
        ("inspect", 0, |_, s, _, _| { let i = io(s).unwrap(); let cn = class_name(obj_class(s)); let s = match (&i.path, i.closed) { (Some(p), true) => format!("{} (closed)", p), (Some(p), false) => p.clone(), (None, true) => "(closed)".to_string(), (None, false) => format!("fd {}", i.fd) }; Ok(str_from(format!("#<{}:{}>", cn, s))) }),
        ("path", 0, |_, s, _, _| {
            if let Some((name, enc)) = io(s).and_then(|i| i.original_path.as_ref()) {
                return Ok(str_from_vec(name.clone(), *enc));
            }
            Ok(io(s).and_then(|i| i.path.clone()).filter(|p| !p.starts_with('<') || matches!(p.as_str(), "<STDIN>" | "<STDOUT>" | "<STDERR>")).map_or(Value::NIL, str_from))
        }),
    ] {
        def(ioc, n, ar, f);
    }
    // CRuby: IO#to_path is an alias of IO#path (ruby/spec core/file/path_spec)
    def_alias(ioc, "to_path", "path");
    def_alias(ioc, "isatty", "tty?");
    def(ioc, "pwrite", 2, io_pwrite);
    def(ioc, "advise", -1, io_advise);
    def(ioc, "initialize_copy", 1, |th, s, a, _| {
        if s == a[0] {
            return Ok(s);
        }
        let o = io_of(th, a[0])?;
        o.flush().map_err(|e| sys_err(th, e, ""))?;
        o.drop_readahead();
        ownership::drain();
        let fd = unsafe { sys::fcntl(o.fd, libc::F_DUPFD_CLOEXEC, 3) };
        if fd < 0 {
            return Err(sys_err(th, sys::errno(), ""));
        }
        let mut wfd = -1;
        if o.wfd >= 0 {
            wfd = unsafe { sys::fcntl(o.wfd, libc::F_DUPFD_CLOEXEC, 3) };
            if wfd < 0 {
                let e = sys::errno();
                unsafe { sys::close(fd) };
                return Err(sys_err(th, e, ""));
            }
        }
        let mut copy = o.clone();
        copy.fd = fd;
        copy.wfd = wfd;
        copy.wplain_fd = -1;
        copy.waiting_fibers.clear();
        copy.autoclose = true;
        copy.pid = 0;
        copy.own_descriptors();
        let i = io(s).unwrap();
        if !i.closed {
            i.close_fds();
        }
        i.replace_stream(copy);
        Ok(s)
    });
    def_s(ioc, "open", -1, open_with_block);
    def_s(ioc, "for_fd", -1, |th, c, a, _| { let kw = th.take_kw(); call_kw(th, c, sym::NEW, a, Value::NIL, kw) });
    def_s(ioc, "read", -1, |th, c, a, b| s_read(th, c, a, b, false));
    def_s(ioc, "binread", -1, |th, c, a, b| s_read(th, c, a, b, true));
    def_s(ioc, "write", -1, |th, c, a, b| s_write(th, c, a, b, false));
    def_s(ioc, "binwrite", -1, |th, c, a, b| s_write(th, c, a, b, true));
    def_s(ioc, "readlines", -1, s_readlines);
    def_s(ioc, "foreach", -1, s_foreach);
    def_s(ioc, "pipe", -1, s_pipe);
    def_s(ioc, "select", -1, s_select);
    // Kernel#select (private; rb-inotify's Notifier#readpartial calls it bare).
    def_private(vm().c.kernel, "select", -1, s_select);
    def_s(vm().c.kernel, "select", -1, s_select);
    def_s(ioc, "copy_stream", -1, s_copy_stream);
    def_s(ioc, "sysopen", -1, |th, _, a, _| {
        check_args(th, a, 1, 3)?;
        let p = FilePath::get(th, a[0])?;
        let md = mode_arg(th, a.get(1).copied(), None, "r")?;
        let perm = if a.len() > 2 && !a[2].is_nil() { io_uint(th, a[2])? } else { 0o666 };
        let fd = sys_open_bytes(th, &p.bytes, p.enc, &md, perm)?;
        ownership::forget(fd);
        sys::set_cloexec(fd, false);
        Ok(fix(fd as i64))
    });
    def_s(ioc, "try_convert", 1, |th, _, a, _| {
        if io(a[0]).is_some() {
            return Ok(a[0]);
        }
        let r = call_opt(th, a[0], intern("to_io"), &[])?.unwrap_or(Value::NIL);
        // compat11: rb_check_convert_type: a non-IO result is a TypeError
        if !r.is_nil() && io(r).is_none() {
            let (c, rc) = (class_name(obj_class(a[0])), class_name(obj_class(r)));
            return Err(th.type_error(format!("can't convert {} to IO ({}#to_io gives {})", c, c, rc)));
        }
        Ok(r)
    });
    def_s(ioc, "popen", -1, crate::process::popen);
    // File
    def_private(fc, "initialize", -1, file_initialize);
    def_s(fc, "open", -1, open_with_block);
    def(fc, "size", 0, |th, s, _, _| { let i = io_of(th, s)?; let _ = i.flush(); match sys::stat_fd(i.fd) { Ok(x) => Ok(fix(x.size)), Err(e) => Err(sys_err(th, e, "")) } });
    def(fc, "truncate", 1, |th, s, a, _| { let n = expect_int(th, a[0])?; let i = writable(th, s)?; i.flush().map_err(|e| sys_err(th, e, ""))?; if unsafe { sys::ftruncate(i.fd, n) } < 0 { return Err(sys_err(th, sys::errno(), "")); } Ok(fix(0)) });
    def(fc, "flock", 1, |th, s, a, _| {
        let op = io_int(th, a[0])?;
        let fd = io_of(th, s)?.fd;
        // a blocking lock would stop every green thread: try LOCK_NB and let the
        // others run between tries (ruby/spec core/file/flock "blocks if ...")
        let mut wait = 1u64;
        loop {
            if unsafe { sys::flock(fd, op | 4) } == 0 {
                return Ok(fix(0));
            }
            let e = sys::errno();
            if e == 4 {
                continue;
            }
            if e != 11 {
                return Err(sys_err(th, e, ""));
            }
            if op & 4 != 0 {
                return Ok(Value::FALSE);
            }
            jdruby_runtime::sched_sleep(th, std::time::Duration::from_millis(wait))?;
            wait = (wait * 2).min(20);
        }
    });
    // File#chown(owner, group) (nil/-1 = unchanged): fchown(2) (FileUtils.remove_entry_secure)
    def(fc, "chown", 2, |th, s, a, _| {
        extern "C" {
            fn fchown(fd: i32, u: u32, g: u32) -> i32;
        }
        let id = |th: &mut Thread, v: Value| -> R<u32> { if v.is_nil() { Ok(u32::MAX) } else { io_uint(th, v) } };
        let (u, g) = (id(th, a[0])?, id(th, a[1])?);
        let fd = io_of(th, s)?.fd;
        if unsafe { fchown(fd, u, g) } < 0 {
            return Err(sys_err(th, sys::errno(), ""));
        }
        Ok(fix(0))
    });
    def(fc, "chmod", 1, |th, s, a, _| {
        let mode = io_uint(th, a[0])?;
        if unsafe { sys::fchmod(io_of(th, s)?.fd, mode) } < 0 {
            return Err(sys_err(th, sys::errno(), ""));
        }
        Ok(fix(0))
    });
    def(fc, "lstat", 0, |th, s, _, _| Ok(stat_new(full_stat_of(th, s, false)?)));
    def(fc, "birthtime", 0, |th, s, _, _| full_stat_of(th, s, true)?.birthtime(th));
    for (n, which) in [("mtime", 0), ("atime", 1), ("ctime", 2)] {
        let f: RFn = match which {
            0 => |th, s, _, _| { let x = stat_or_raise(th, s, true, "rb_file_mtime")?; Ok(time_of(x.mtime, x.mtime_ns)) },
            1 => |th, s, _, _| { let x = stat_or_raise(th, s, true, "rb_file_atime")?; Ok(time_of(x.atime, x.atime_ns)) },
            _ => |th, s, _, _| { let x = stat_or_raise(th, s, true, "rb_file_ctime")?; Ok(time_of(x.ctime, x.ctime_ns)) },
        };
        def(fc, n, 0, f);
    }
    let fs = singleton_class_of(fc).unwrap();
    let _ = fs;

    def_s(fc, "empty?", 1, |th, _, a, _| { Ok(bool_v(stat_of(th, a[0], true)?.is_ok_and(|s| s.size == 0))) });
    def_alias(fs, "zero?", "empty?");
    // File.size / size?: an object with #to_io (and no #to_path) is stat'ed as that IO
    fn io_like(th: &mut Thread, v: Value) -> R {
        if !is_string(v) && io(v).is_none() && !respond_to(v, intern("to_path"), true) && respond_to(v, intern("to_io"), true) {
            return call(th, v, intern("to_io"), &[]);
        }
        Ok(v)
    }
    def_s(fc, "size?", 1, |th, _, a, _| { let v = io_like(th, a[0])?; Ok(match stat_of(th, v, true)? { Ok(s) if s.size > 0 => fix(s.size), _ => Value::NIL }) });
    def_s(fc, "size", 1, |th, _, a, _| { let v = io_like(th, a[0])?; let x = stat_or_raise(th, v, true, "rb_file_s_size")?; Ok(fix(x.size)) });
    def_s(fc, "exist?", 1, |th, _, a, _| { Ok(bool_v(stat_of(th, a[0], true)?.is_ok())) });
    def_s(fc, "readable?", 1, |th, _, a, _| { let p = path_string(th, a[0])?; Ok(bool_v(access_ok(str_bytes(p), 4))) });
    def_s(fc, "writable?", 1, |th, _, a, _| { let p = path_string(th, a[0])?; Ok(bool_v(access_ok(str_bytes(p), 2))) });
    def_s(fc, "executable?", 1, |th, _, a, _| { let p = path_string(th, a[0])?; Ok(bool_v(access_ok(str_bytes(p), 1))) });
    def_s(fc, "readable_real?", 1, |th, _, a, _| { let p = path_string(th, a[0])?; Ok(bool_v(access_ok(str_bytes(p), 4))) });
    def_s(fc, "writable_real?", 1, |th, _, a, _| { let p = path_string(th, a[0])?; Ok(bool_v(access_ok(str_bytes(p), 2))) });
    def_s(fc, "executable_real?", 1, |th, _, a, _| { let p = path_string(th, a[0])?; Ok(bool_v(access_ok(str_bytes(p), 1))) });
    def_s(fc, "world_readable?", 1, |th, _, a, _| { Ok(match stat_of(th, a[0], true)? { Ok(s) if s.mode & 0o004 != 0 => fix((s.mode & 0o777) as i64), _ => Value::NIL }) });
    def_s(fc, "world_writable?", 1, |th, _, a, _| { Ok(match stat_of(th, a[0], true)? { Ok(s) if s.mode & 0o002 != 0 => fix((s.mode & 0o777) as i64), _ => Value::NIL }) });
    macro_rules! pred_fns {
        ($($i:literal),*) => { [$( ((|th, _, a, _| { let (n, p) = PREDS[$i]; let v = if n == "directory?" { io_like(th, a[0])? } else { a[0] }; Ok(bool_v(stat_of(th, v, n != "symlink?")?.is_ok_and(|s| p(&s)))) }) as RFn, (|_, s, _, _| Ok(bool_v((PREDS[$i].1)(&st(s))))) as RFn) ),*] };
    }
    let pfns = pred_fns!(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13);
    let stc = define_class_under(fc, "Stat", c.object);
    for (k, &(n, _)) in PREDS.iter().enumerate() {
        if n != "zero?" && n != "empty?" {
            def_s(fc, n, 1, pfns[k].0);
        }
        def(stc, n, 0, pfns[k].1);
    }
    def_s(fc, "ftype", 1, |th, _, a, _| { let x = stat_or_raise(th, a[0], false, "rb_file_s_ftype")?; Ok(str_from(ftype(x.mode))) });
    def_s(fc, "stat", 1, |th, _, a, _| Ok(stat_new(full_stat_of(th, a[0], true)?)));
    def_s(fc, "lstat", 1, |th, _, a, _| Ok(stat_new(full_stat_of(th, a[0], false)?)));
    def_s(fc, "mtime", 1, |th, _, a, _| { let x = stat_or_raise(th, a[0], true, "rb_file_s_mtime")?; Ok(time_of(x.mtime, x.mtime_ns)) });
    def_s(fc, "atime", 1, |th, _, a, _| { let x = stat_or_raise(th, a[0], true, "rb_file_s_atime")?; Ok(time_of(x.atime, x.atime_ns)) });
    def_s(fc, "ctime", 1, |th, _, a, _| { let x = stat_or_raise(th, a[0], true, "rb_file_s_ctime")?; Ok(time_of(x.ctime, x.ctime_ns)) });
    def_s(fc, "birthtime", 1, |th, _, a, _| full_stat_of(th, a[0], true)?.birthtime(th));
    def_s(fc, "identical?", 2, |th, _, a, _| { let x = stat_of(th, a[0], true)?; let y = stat_of(th, a[1], true)?; Ok(bool_v(matches!((x, y), (Ok(x), Ok(y)) if x.dev == y.dev && x.ino == y.ino))) });
    def_s(fc, "split", 1, |th, _, a, _| {
        let path = FilePath::get(th, a[0])?;
        let dir = str_from_vec(dirname_n(&path.bytes, 1).to_vec(), path.enc);
        let base = str_from_vec(basename(&path.bytes).to_vec(), path.enc);
        Ok(ary_new(vec![dir, base]))
    });
    def_s(fc, "realpath", -1, |th, _, a, _| real_path(th, a, true));
    def_s(fc, "realdirpath", -1, |th, _, a, _| real_path(th, a, false));
    def_s(fc, "symlink", 2, |th, _, a, _| two_paths(th, a, "rb_file_s_symlink", |x, y| std::os::unix::fs::symlink(x, y)));
    def_s(fc, "link", 2, |th, _, a, _| two_paths(th, a, "rb_file_s_link", |x, y| std::fs::hard_link(x, y)));
    def_s(fc, "readlink", 1, |th, _, a, _| {
        let path = FilePath::get(th, a[0])?;
        let target = std::fs::read_link(path.as_path()).map_err(|e| path.error(th, errno_of(&e), "rb_readlink"))?;
        let enc = crate::string::DEF_EXT.load(std::sync::atomic::Ordering::Relaxed);
        Ok(str_from_vec(target.into_os_string().into_vec(), enc))
    });
    def_s(fc, "chmod", -1, |th, _, a, _| {
        check_args(th, a, 1, -1)?;
        let mode = io_uint(th, a[0])?;
        apply_to_files(th, &a[1..], |p| unsafe { sys::chmod(p, mode) })
    });
    def_s(fc, "lchmod", -1, |th, _, a, _| {
        check_args(th, a, 1, -1)?;
        let mode = io_uint(th, a[0])?;
        apply_to_files(th, &a[1..], |p| unsafe { libc::fchmodat(libc::AT_FDCWD, p, mode, libc::AT_SYMLINK_NOFOLLOW) })
    });
    def_s(fc, "chown", -1, |th, _, a, _| f_chown(th, a, true));
    def_s(fc, "lchown", -1, |th, _, a, _| f_chown(th, a, false));
    fn f_utime(th: &mut Thread, a: &[Value], flags: i32) -> R {
        check_args(th, a, 2, -1)?;
        // a Time keeps its nanoseconds (tv_sec/tv_nsec); nil is UTIME_NOW
        let tsec = |th: &mut Thread, v: Value| -> R<[i64; 2]> {
            if v.is_nil() { return Ok([0, (1 << 30) - 1]); }
            if !is_integer(v) && !is_float(v) && respond_to(v, intern("tv_nsec"), true) {
                let s = call_str(th, v, "to_i", &[])?;
                let n = call_str(th, v, "tv_nsec", &[])?;
                return Ok([expect_int(th, s)?, expect_int(th, n)?]);
            }
            let f = if is_integer(v) || is_float(v) { expect_f64(th, v)? } else { let x = call_str(th, v, "to_f", &[])?; expect_f64(th, x)? };
            Ok([f.floor() as i64, ((f - f.floor()) * 1e9) as i64])
        };
        let at = tsec(th, a[0])?;
        let mt = tsec(th, a[1])?;
        let ts = [at[0], at[1], mt[0], mt[1]];
        apply_to_files(th, &a[2..], |p| unsafe { sys::utimensat(libc::AT_FDCWD, p, &ts, flags) })
    }
    def_s(fc, "utime", -1, |th, _, a, _| f_utime(th, a, 0));
    def_s(fc, "lutime", -1, |th, _, a, _| f_utime(th, a, libc::AT_SYMLINK_NOFOLLOW));
    def_s(fc, "truncate", 2, |th, _, a, _| {
        let path = FilePath::get(th, a[0])?;
        let n = expect_int(th, a[1])?;
        if unsafe { sys::truncate(sys::cstr_b(&path.bytes).as_ptr(), n) } < 0 {
            return Err(path.error(th, sys::errno(), "rb_file_s_truncate"));
        }
        Ok(fix(0))
    });
    def_s(fc, "umask", -1, |th, _, a, _| { check_args(th, a, 0, 1)?; if a.is_empty() { let m = unsafe { sys::umask(0o022) }; unsafe { sys::umask(m) }; return Ok(fix(m as i64)); } let m = io_uint(th, a[0])?; Ok(fix(unsafe { sys::umask(m) } as i64)) });
    def_s(fc, "mkfifo", -1, |th, _, a, _| {
        check_args(th, a, 1, 2)?;
        let path = FilePath::get(th, a[0])?;
        let mode = if a.len() > 1 { io_uint(th, a[1])? } else { 0o666 };
        if unsafe { sys::mkfifo(sys::cstr_b(&path.bytes).as_ptr(), mode) } < 0 {
            return Err(path.error(th, sys::errno(), "rb_file_s_mkfifo"));
        }
        Ok(fix(0))
    });
    def_s(fc, "fnmatch", -1, |th, _, a, _| {
        check_args(th, a, 2, 3)?;
        let flags = if a.len() > 2 { expect_int(th, a[2])? } else { 0 };
        let p = expect_str(th, a[0])?;
        let enc = str_enc(p);
        let pattern = str_bytes(p).to_vec();
        if pattern.contains(&0) { return Err(th.arg_error("string contains null byte")); }
        let path = FilePath::get(th, a[1])?;
        if flags & FNM_EXTGLOB != 0 {
            // Unlike ordinary fnmatch, the brace callback checks each
            // expansion against the path and retains the pattern encoding.
            let compatible = |p: &[u8]| enc == path.enc ||
                crate::string::enc_info(enc).ascii && (path.bytes.is_ascii() || p.is_ascii());
            return Ok(bool_v(brace_each(&pattern, flags, enc, |p| {
                compatible(p) && fnmatch1(p, &path.bytes, flags, enc)
            })));
        }
        let Some(enc) = crate::string::enc_compat_bytes(enc, &pattern, path.enc, &path.bytes) else {
            return Ok(Value::FALSE);
        };
        Ok(bool_v(fnmatch_encoded(&pattern, &path.bytes, flags, enc)))
    });
    def_alias(fs, "fnmatch?", "fnmatch");
    def_s(fc, "basename", -1, |th, _, a, _| {
        check_args(th, a, 1, 2)?;
        let path = FilePath::get(th, a[0])?;
        let mut name = basename(&path.bytes);
        if a.len() > 1 {
            let suffix = expect_str(th, a[1])?;
            let value = path_value(th, suffix)?;
            if let Some(enc) = crate::string::enc_compat_bytes(path.enc, &path.bytes, str_enc(value), str_bytes(value)) {
                let suf = str_bytes(value);
                if suf.contains(&0) { return Err(th.arg_error("string contains null byte")); }
                name = remove_extension(name, enc, suf);
            }
        }
        Ok(str_from_vec(name.to_vec(), path.enc))
    });
    def_s(fc, "dirname", -1, |th, _, a, _| {
        check_args(th, a, 1, 2)?;
        let level = if a.len() > 1 { expect_int(th, a[1])? } else { 1 };
        if level < 0 { return Err(th.arg_error(format!("negative level: {level}"))); }
        if level > i32::MAX as i64 { return Err(th.range_error(format!("integer {level} too big to convert to `int'"))); }
        let path = FilePath::get(th, a[0])?;
        Ok(str_from_vec(dirname_n(&path.bytes, level as usize).to_vec(), path.enc))
    });
    def_s(fc, "extname", 1, |th, _, a, _| {
        let path = FilePath::get(th, a[0])?;
        Ok(str_from_vec(extname(&path.bytes).to_vec(), path.enc))
    });
    def_s(fc, "join", -1, |th, _, a, _| Ok(f_join(th, a, &mut vec![])?.string()));
    def_s(fc, "expand_path", -1, |th, _, a, _| absolute_path(th, a, true));
    def_s(fc, "absolute_path", -1, |th, _, a, _| absolute_path(th, a, false));
    def_s(fc, "absolute_path?", 1, |th, _, a, _| Ok(bool_v(str_bytes(path_string(th, a[0])?).starts_with(b"/"))));
    def_s(fc, "path", 1, |th, _, a, _| {
        let path = path_string(th, a[0])?;
        if is_frozen(path) && obj_class(path) == vm().c.string { return Ok(path); }
        Ok(freeze(str_from_vec(str_bytes(path).to_vec(), str_enc(path))))
    });
    def_s(fc, "delete", -1, |th, _, a, _| apply_to_files(th, a, |p| unsafe { libc::unlink(p) }));
    def_alias(fs, "unlink", "delete");
    def_s(fc, "rename", 2, |th, _, a, _| two_paths(th, a, "rb_file_s_rename", |x, y| std::fs::rename(x, y)));
    // File::Stat
    include_module(main_thread(), stc, c.comparable).ok();
    def_private(stc, "initialize", 1, |th, s, a, _| { let x = full_stat_of(th, a[0], true)?; if let Some(p) = typed::<Stat>(s) { *p = x; } Ok(Value::NIL) });
    cdata(stc).alloc = Some(|_, c| Ok(typed_new(c, Kind::Struct, Box::new(Stat::default()))));
    for (n, f) in [
        ("size", (|_, s, _, _| Ok(fix(st(s).size))) as RFn),
        ("size?", |_, s, _, _| Ok(if st(s).size == 0 { Value::NIL } else { fix(st(s).size) })),
        ("mode", |_, s, _, _| Ok(fix(st(s).mode as i64))),
        ("uid", |_, s, _, _| Ok(fix(st(s).uid as i64))),
        ("gid", |_, s, _, _| Ok(fix(st(s).gid as i64))),
        ("ino", |_, s, _, _| Ok(int_from_i128(st(s).ino as i128))),
        ("dev", |_, s, _, _| Ok(int_from_i128(st(s).dev as i128))),
        ("rdev", |_, s, _, _| Ok(int_from_i128(st(s).rdev as i128))),
        ("dev_major", |_, s, _, _| Ok(fix(((st(s).dev >> 8) & 0xfff) as i64))),
        ("dev_minor", |_, s, _, _| Ok(fix((st(s).dev & 0xff) as i64))),
        ("nlink", |_, s, _, _| Ok(fix(st(s).nlink as i64))),
        ("blksize", |_, s, _, _| Ok(fix(st(s).blksize as i64))),
        ("blocks", |_, s, _, _| Ok(fix(st(s).blocks))),
        ("mtime", |_, s, _, _| { let x = st(s); Ok(time_of(x.mtime, x.mtime_ns)) }),
        ("atime", |_, s, _, _| { let x = st(s); Ok(time_of(x.atime, x.atime_ns)) }),
        ("ctime", |_, s, _, _| { let x = st(s); Ok(time_of(x.ctime, x.ctime_ns)) }),
        ("birthtime", |th, s, _, _| typed::<Stat>(s).unwrap().birthtime(th)),
        ("ftype", |_, s, _, _| Ok(str_from(ftype(st(s).mode)))),
        ("readable?", |_, s, _, _| Ok(bool_v(stat_access(st(s), false, 4)))),
        ("writable?", |_, s, _, _| Ok(bool_v(stat_access(st(s), false, 2)))),
        ("executable?", |_, s, _, _| Ok(bool_v(stat_access(st(s), false, 1)))),
        ("readable_real?", |_, s, _, _| Ok(bool_v(stat_access(st(s), true, 4)))),
        ("writable_real?", |_, s, _, _| Ok(bool_v(stat_access(st(s), true, 2)))),
        ("executable_real?", |_, s, _, _| Ok(bool_v(stat_access(st(s), true, 1)))),
        // glibc gnu_dev_major / gnu_dev_minor
        ("rdev_major", |_, s, _, _| { let d = st(s).rdev as u64; Ok(int_from_i128((((d >> 32) & 0xffff_f000) | ((d >> 8) & 0xfff)) as i128)) }),
        ("rdev_minor", |_, s, _, _| { let d = st(s).rdev as u64; Ok(int_from_i128((((d >> 12) & 0xffff_ff00) | (d & 0xff)) as i128)) }),
        ("world_readable?", |_, s, _, _| { let x = st(s); Ok(if x.mode & 0o004 != 0 { fix((x.mode & 0o777) as i64) } else { Value::NIL }) }),
        ("world_writable?", |_, s, _, _| { let x = st(s); Ok(if x.mode & 0o002 != 0 { fix((x.mode & 0o777) as i64) } else { Value::NIL }) }),
        ("<=>", |_, s, a, _| { if typed::<Stat>(a[0]).is_none() { return Ok(Value::NIL); } let (x, y) = (st(s), st(a[0])); Ok(fix(((x.mtime, x.mtime_ns).cmp(&(y.mtime, y.mtime_ns))) as i64)) }),
        ("inspect", |th, s, _, _| {
            let x = st(s);
            let atime = inspect_str(th, time_of(x.atime, x.atime_ns))?;
            let mtime = inspect_str(th, time_of(x.mtime, x.mtime_ns))?;
            let ctime = inspect_str(th, time_of(x.ctime, x.ctime_ns))?;
            Ok(str_from(format!(
                "#<File::Stat dev=0x{:x}, ino={}, mode={:07o}, nlink={}, uid={}, gid={}, rdev=0x{:x}, size={}, blksize={}, blocks={}, atime={}, mtime={}, ctime={}>",
                x.dev, x.ino, x.mode, x.nlink, x.uid, x.gid, x.rdev, x.size, x.blksize, x.blocks, atime, mtime, ctime
            )))
        }),
    ] {
        def(stc, n, 0.max(if n == "<=>" { 1 } else { 0 }), f);
    }
    // Dir
    def_private(dc, "initialize", -1, dir_initialize);
    def_s(dc, "open", -1, |th, c, a, b| {
        let _g = root_scope();
        let d = root(dir_open(th, c, a)?);
        if b.is_nil() {
            return Ok(d);
        }
        let result = yield1(th, b, d);
        dir_close(th, d, &[], Value::NIL)?;
        result
    });
    def_s(dc, "for_fd", 1, dir_for_fd);
    def(dc, "read", 0, dir_read);
    def(dc, "each", 0, |th, s, _, b| {
        need_block!(th, b, s, "each", &[]);
        dir_list(th, s, b, false)
    });
    def(dc, "each_child", 0, |th, s, _, b| {
        need_block!(th, b, s, "each_child", &[]);
        dir_list(th, s, b, true)
    });
    def(dc, "children", 0, |th, s, _, _| dir_list(th, s, Value::NIL, true));
    def(dc, "entries", 0, |th, s, _, _| dir_list(th, s, Value::NIL, false));
    def(dc, "pos", 0, |th, s, _, _| Ok(fix(dir_state(th, s)?.pos())));
    def_alias(dc, "tell", "pos");
    def(dc, "seek", 1, |th, s, a, _| {
        let pos = expect_int(th, a[0])?;
        dir_state(th, s)?.seek(pos);
        Ok(s)
    });
    def(dc, "pos=", 1, |th, s, a, _| {
        let pos = expect_int(th, a[0])?;
        dir_state(th, s)?.seek(pos);
        Ok(a[0])
    });
    def(dc, "rewind", 0, |th, s, _, _| { dir_state(th, s)?.seek(0); Ok(s) });
    def(dc, "close", 0, dir_close);
    def(dc, "to_path", 0, |_, s, _, _| {
        let d = typed::<Directory>(s).unwrap();
        Ok(d.path.clone().map_or(Value::NIL, |p| str_from_vec(p, d.path_enc)))
    });
    def_alias(dc, "path", "to_path");
    def(dc, "fileno", 0, dir_fileno);
    def(dc, "inspect", 0, |_, s, _, _| {
        let d = typed::<Directory>(s).unwrap();
        let name = class_name(obj_class(s));
        let path = d.path.as_ref().map(|p| String::from_utf8_lossy(p)).unwrap_or_default();
        Ok(str_from(format!("#<{}:{}>", name, path)))
    });
    def(dc, "chdir", 0, |th, s, _, b| {
        let fd = dir_fileno(th, s, &[], Value::NIL)?;
        dir_fchdir(th, vm().c.dir, &[fd], b)
    });
    fn current_directory(th: &mut Thread, _c: Value, _a: &[Value], _b: Value) -> R {
        let cwd = std::env::current_dir().map_err(|e| sys_err(th, errno_of(&e), "getcwd"))?;
        let fs = crate::string::DEF_EXT.load(std::sync::atomic::Ordering::Relaxed);
        Ok(str_from_vec(cwd.into_os_string().into_vec(), if fs == ENC_ASCII { ENC_BINARY } else { fs }))
    }
    def_s(dc, "pwd", 0, current_directory);
    def_s(dc, "getwd", 0, current_directory);
    def_s(dc, "exist?", 1, |th, _, a, _| bool_path(th, a, |p| p.to_str().and_then(jdruby_runtime::vfs::kind).unwrap_or_else(|| p.is_dir())));
    def_s(dc, "empty?", 1, |th, _, a, _| {
        let p = FilePath::get(th, a[0])?;
        if let Some(entries) = p.as_path().to_str().and_then(jdruby_runtime::vfs::read_dir) {
            return Ok(bool_v(entries.is_empty()));
        }
        match std::fs::read_dir(p.as_path()) {
            Ok(mut d) => Ok(bool_v(d.next().is_none())),
            Err(e) if errno_of(&e) == libc::ENOTDIR => Ok(Value::FALSE),
            Err(e) => Err(p.error(th, errno_of(&e), "dir_initialize")),
        }
    });
    for n in ["delete", "unlink", "rmdir"] {
        def_s(dc, n, 1, |th, _, a, _| {
            let p = FilePath::get(th, a[0])?;
            std::fs::remove_dir(p.as_path()).map_err(|e| p.error(th, errno_of(&e), "dir_s_rmdir"))?;
            Ok(fix(0))
        });
    }
    def_s(dc, "home", -1, |th, _, a, _| {
        check_args(th, a, 0, 1)?;
        let u = if a.is_empty() || a[0].is_nil() { String::new() } else { expect_string(th, a[0])? };
        Ok(str_from(home_of(th, &u)?))
    });
    def_s(dc, "mkdir", -1, |th, _, a, _| {
        use std::os::unix::fs::DirBuilderExt;
        check_args(th, a, 1, 2)?;
        let path = FilePath::get(th, a[0])?;
        let mode = if a.len() > 1 { io_uint(th, a[1])? } else { 0o777 };
        std::fs::DirBuilder::new().mode(mode).create(path.as_path()).map_err(|e| path.error(th, errno_of(&e), "dir_s_mkdir"))?;
        Ok(fix(0))
    });
    def_s(dc, "fchdir", 1, dir_fchdir);
    def_s(dc, "chdir", -1, |th, _, a, b| {
        check_args(th, a, 0, 1)?;
        let path = if a.is_empty() {
            let home = std::env::var_os("HOME").or_else(|| std::env::var_os("LOGDIR"))
                .ok_or_else(|| th.arg_error("HOME/LOGDIR not set"))?;
            FilePath { bytes: home.into_vec(), enc: ENC_BINARY }
        } else {
            FilePath::get(th, a[0])?
        };
        let old = if b.truthy() {
            Some(std::env::current_dir().map_err(|e| sys_err(th, errno_of(&e), "getcwd"))?)
        } else {
            None
        };
        std::env::set_current_dir(path.as_path()).map_err(|e| path.error(th, errno_of(&e), "dir_s_chdir"))?;
        if let Some(old) = old {
            let result = yield1(th, b, freeze(path.string()));
            std::env::set_current_dir(&old).map_err(|e| {
                path_error(th, errno_of(&e), "chdir", old.as_os_str().as_bytes(), ENC_BINARY)
            })?;
            return result;
        }
        Ok(fix(0))
    });
    def_s(dc, "chroot", 1, |th, _, a, _| {
        let path = FilePath::get(th, a[0])?;
        if unsafe { libc::chroot(sys::cstr_b(&path.bytes).as_ptr()) } < 0 {
            return Err(path.error(th, sys::errno(), "dir_s_chroot"));
        }
        Ok(fix(0))
    });
    def_s(dc, "children", -1, |th, c, a, b| dir_each_class(th, c, a, b, true, false));
    def_s(dc, "entries", -1, |th, c, a, b| dir_each_class(th, c, a, b, false, false));
    def_s(dc, "each_child", -1, |th, c, a, b| dir_each_class(th, c, a, b, true, true));
    def_s(dc, "foreach", -1, |th, c, a, b| dir_each_class(th, c, a, b, false, true));
    def_s(dc, "glob", -1, |th, _, a, b| {
        let (a, kw) = kwargs(th, a);
        check_args(th, &a, 1, 2)?;
        // CRuby dir_s_glob: flags: wins over the positional flags (which is then ignored)
        let flags = match kw_get(th, kw, "flags")? {
            Some(f) => expect_int(th, f)?,
            None => if a.len() > 1 { expect_int(th, a[1])? } else { 0 },
        };
        let _g = root_scope();
        let pats = if let Some(array) = check_ary(th, a[0])? { ary(root(array)).to_vec() } else { vec![a[0]] };
        dir_glob(th, pats, flags, kw, b, false)
    });
    def_s(dc, "[]", -1, |th, _, a, _| {
        let (a, kw) = kwargs(th, a);
        dir_glob(th, a.to_vec(), 0, kw, Value::NIL, true)
    });
    fn dir_glob(th: &mut Thread, pats: Vec<Value>, flags: i64, kw: Option<Value>, b: Value, aref: bool) -> R {
        if let Some(h) = kw {
            let mut unknown = Vec::new();
            for (k, _) in hash_pairs(h) {
                if k != intern("base") && k != intern("sort") && (aref || k != intern("flags")) {
                    unknown.push(inspect_str(th, k)?);
                }
            }
            if !unknown.is_empty() {
                let plural = if unknown.len() > 1 { "s" } else { "" };
                return Err(th.arg_error(format!("unknown keyword{}: {}", plural, unknown.join(", "))));
            }
        }
        let base = match kw_get(th, kw, "base")? {
            Some(v) if typed::<Directory>(v).is_some() => {
                let d = dir_state(th, v)?;
                let bytes = if d.stream.is_null() { d.path.clone().unwrap_or_default() }
                    else { format!("/proc/self/fd/{}", unsafe { libc::dirfd(d.stream) }).into_bytes() };
                Some(FilePath { bytes, enc: d.path_enc })
            }
            Some(v) if !v.is_nil() => Some(FilePath::get(th, v)?),
            _ => None,
        };
        // CRuby dir_glob_option_sort: only true or false
        let sort = match kw_get(th, kw, "sort")? {
            None => true,
            Some(v) if v == Value::TRUE => true,
            Some(v) if v == Value::FALSE => false,
            Some(v) => {
                let i = call_str(th, v, "inspect", &[])?;
                return Err(th.arg_error(format!("expected true or false as sort: {}", str_lossy(i))));
            }
        };
        let _g0 = root_scope();
        let out = root(ary_new(vec![]));
        for p in pats {
            // CRuby GlobPathValue: an ASCII-incompatible pattern encoding is an error
            if is_string(p) && !crate::string::enc_info(str_enc(p)).ascii {
                return Err(crate::string::compat_error(th, str_enc(p), ENC_ASCII));
            }
            // the results carry the pattern's encoding (core/dir/shared/glob "preserves the
            // encoding of the path")
            let pattern = path_value(th, p)?;
            let bytes = str_bytes(pattern);
            if bytes.contains(&0) {
                return Err(th.arg_error("nul-separated glob pattern is deprecated"));
            }
            let mut enc = str_enc(pattern);
            if let Some(dir) = &base {
                if crate::string::enc_compat_bytes(enc, bytes, dir.enc, &dir.bytes).is_none() {
                    return Err(crate::string::compat_error(th, enc, dir.enc));
                }
            }
            if enc == ENC_ASCII { enc = crate::string::DEF_EXT.load(std::sync::atomic::Ordering::Relaxed); }
            if enc == ENC_ASCII { enc = ENC_BINARY; }
            let flags = (flags & !FNM_CASEFOLD) | if sort { 0 } else { GLOB_NOSORT };
            for name in glob_bytes(bytes, flags, base.as_ref().map(|d| d.bytes.as_slice()), enc) {
                ary_push(out, external_name(th, name, enc)?);
            }
        }
        if b.truthy() {
            let _g = root_scope();
            root(out);
            for x in ary(out).to_vec() {
                yield1(th, b, x)?;
            }
            return Ok(Value::NIL);
        }
        Ok(out)
    }
}
