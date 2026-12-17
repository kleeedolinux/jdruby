//! IO, File, File::Stat, Dir on raw file descriptors (see sys.rs), with
//! CRuby-style user-space read/write buffering. STDOUT is buffered and flushed
//! before anything is written to STDERR, before fork/exec and at exit.
use crate::sys;
use crate::util::*;
use jdruby_runtime::*;

pub struct Io {
    pub fd: i32,
    /// separate write fd for duplex popen ("r+"), else -1
    pub wfd: i32,
    pub rbuf: Vec<u8>,
    pub rpos: usize,
    pub wbuf: Vec<u8>,
    pub sync: bool,
    pub can_read: bool,
    pub can_write: bool,
    pub closed: bool,
    pub path: Option<String>,
    pub lineno: i64,
    pub binmode: bool,
    pub append: bool,
    pub autoclose: bool,
    /// popen child pid (0: none)
    pub pid: i32,
    pub ext_enc: Option<u64>,
    pub int_enc: Option<u64>,
    /// Dir handle state when this payload backs a Dir (entries + position)
    pub dir: Option<(Vec<String>, usize)>,
    /// write newline decorator: 0 none, 1 crlf (newline: :crlf / crlf_newline:), 2 cr
    pub wnl: u8,
    /// cpx2: the write fd number once fstat showed a regular file or character
    /// device (-1: not known): such writes skip the per-write fcntl + getsockopt
    /// of `sys::write_all_fd` (2 of 3 syscalls of every log line).
    pub wplain_fd: i32,
}
impl Payload for Io {
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        let fd = if self.fd >= 0 { unsafe { sys::dup(self.fd) } } else { -1 };
        let wfd = if self.wfd >= 0 { unsafe { sys::dup(self.wfd) } } else { -1 };
        if fd >= 0 {
            sys::set_cloexec(fd, true);
        }
        Some(Box::new(Io { fd, wfd, rbuf: self.rbuf[self.rpos..].to_vec(), rpos: 0, wbuf: Vec::new(), pid: 0, dir: self.dir.clone(), path: self.path.clone(), ..*Io::blank(-1) }))
    }
}
impl Io {
    pub fn blank(fd: i32) -> Box<Io> {
        Box::new(Io { fd, wfd: -1, rbuf: Vec::new(), rpos: 0, wbuf: Vec::new(), sync: false, can_read: false, can_write: false, closed: fd < 0, path: None, lineno: 0, binmode: false, append: false, autoclose: true, pid: 0, ext_enc: None, int_enc: None, dir: None, wnl: 0, wplain_fd: -1 })
    }
    fn wfd(&self) -> i32 {
        if self.wfd >= 0 { self.wfd } else { self.fd }
    }
    /// cpx2: write(2) of `b` to the write fd. A regular file or character
    /// device (classified once per fd number by fstat) takes the plain loop;
    /// pipes, sockets and unknown fds take `sys::write_all_fd`, which asks
    /// fcntl and getsockopt on every call. `JDRUBY_WRITE_PLAIN=0`: always that.
    fn write_out(&mut self, b: &[u8]) -> Result<(), i32> {
        let fd = self.wfd();
        if self.wplain_fd != fd {
            if fd < 0 || !sys::fd_plain(fd) {
                return sys::write_all_fd(fd, b);
            }
            self.wplain_fd = fd;
        }
        sys::write_all_plain(fd, b)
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
        if !self.wbuf.is_empty() {
            let _ = self.flush();
        }
        if self.rpos > 0 {
            self.rbuf.drain(..self.rpos);
            self.rpos = 0;
        }
        let mut tmp = [0u8; 65536];
        let cap = cap.clamp(1, tmp.len());
        let n = sys::read_fd(self.fd, &mut tmp[..cap]);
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
        let b = std::mem::take(&mut self.wbuf);
        self.write_out(&b)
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
        if self.sync || self.fd == 2 {
            self.flush()?;
            return self.write_out(b);
        }
        self.wbuf.extend_from_slice(b);
        if self.wbuf.len() >= 1 << 16 {
            self.flush()?;
        }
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
    /// Up to `n` bytes, blocking until `n` or EOF.
    fn read_n(&mut self, n: usize) -> Result<Vec<u8>, i32> {
        while self.unread().len() < n {
            if self.fill()? == 0 {
                break;
            }
        }
        let k = n.min(self.unread().len());
        Ok(self.consume(k))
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
        let sep = match sep {
            None => {
                let v = match limit {
                    Some(l) => self.read_n(l)?,
                    None => self.read_all()?,
                };
                return Ok(if v.is_empty() && limit != Some(0) { None } else { Some(v) });
            }
            Some(s) => s,
        };
        let para = sep.is_empty();
        let sep: &[u8] = if para { b"\n\n" } else { sep };
        if para {
            // skip leading newlines
            loop {
                if self.unread().is_empty() && self.fill()? == 0 {
                    return Ok(None);
                }
                if self.unread()[0] == b'\n' {
                    self.rpos += 1;
                } else {
                    break;
                }
            }
        }
        let mut scanned: usize = 0;
        loop {
            let buf = self.unread();
            if let Some(l) = limit {
                if buf.len() >= l {
                    let cut = find_sub(&buf[..l], sep).map(|p| p + sep.len()).unwrap_or(l);
                    // do not split a UTF-8 character
                    let mut cut = cut;
                    if cut == l && !self.binmode {
                        while cut < buf.len() && (buf[cut] & 0xC0) == 0x80 {
                            cut += 1;
                        }
                    }
                    return Ok(Some(self.consume(cut)));
                }
            }
            let start = scanned.saturating_sub(sep.len());
            if let Some(p) = find_sub(&buf[start..], sep) {
                let end = start + p + sep.len();
                let line = self.consume(end);
                if para {
                    loop {
                        if self.unread().is_empty() && self.fill()? == 0 {
                            break;
                        }
                        if self.unread()[0] == b'\n' {
                            self.rpos += 1;
                        } else {
                            break;
                        }
                    }
                }
                return Ok(Some(line));
            }
            scanned = buf.len();
            if self.fill()? == 0 {
                let n = self.unread().len();
                return Ok(if n == 0 { None } else { Some(self.consume(n)) });
            }
        }
    }
    pub fn close_fds(&mut self) {
        let _ = self.flush();
        if self.autoclose && self.fd > 2 {
            unsafe { sys::close(self.fd) };
        }
        if self.wfd > 2 {
            unsafe { sys::close(self.wfd) };
        }
        self.fd = -1;
        self.wfd = -1;
        self.closed = true;
        self.can_read = false;
        self.can_write = false;
        self.rbuf.clear();
        self.rpos = 0;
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
pub fn io_of(th: &mut Thread, v: Value) -> R<&'static mut Io> {
    match io(v) {
        Some(i) if !i.closed => Ok(i),
        Some(_) => Err(closed_stream(th)),
        None => Err(th.type_error(format!("no implicit conversion of {} into IO", class_name(obj_class(v))))),
    }
}
/// IO#wait (io/wait, Ruby 3): `wait(events, timeout)` with IO::READABLE (1) / PRIORITY (2) /
/// WRITABLE (4) returns the ready events (nil on timeout); the older forms `wait(timeout =
/// nil, *modes)` with :read/:write/:rw symbols return self (nil on timeout).
fn io_wait(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let i = io_of(th, s)?;
    let modern = a.len() == 2 && !a[0].is_static_sym() && !a[1].is_static_sym() && is_integer(a[0]);
    let (events, timeout) = if modern {
        (expect_int(th, a[0])?, a[1])
    } else {
        let mut ev = 0;
        let mut t = Value::NIL;
        for &v in a {
            if v.is_static_sym() {
                ev |= match sym_str(v) {
                    "r" | "read" | "readable" => 1,
                    "w" | "write" | "writable" => 4,
                    "rw" | "read_write" | "readable_writable" => 5,
                    m => return Err(th.arg_error(format!("unsupported mode: {}", m))),
                };
            } else {
                t = v;
            }
        }
        (if ev == 0 { 1 } else { ev }, t)
    };
    let tms = if timeout.is_nil() { -1 } else { (expect_f64(th, timeout)? * 1000.0).max(0.0) as i32 };
    // buffered input is ready at once
    if events & 1 != 0 && !i.unread().is_empty() {
        return Ok(if modern { Value::fixnum(1) } else { s });
    }
    let fd = if events & 4 != 0 && events & 3 == 0 { i.wfd() } else { i.fd };
    let mut pev: i16 = 0;
    if events & 1 != 0 {
        pev |= sys::POLLIN;
    }
    if events & 2 != 0 {
        pev |= sys::POLLPRI;
    }
    if events & 4 != 0 {
        pev |= sys::POLLOUT;
    }
    let r = sys::wait_fd_th(th, fd, pev, tms)?;
    if r == 0 {
        return Ok(Value::NIL);
    }
    if !modern {
        return Ok(s);
    }
    // error/hangup wake every requested event, as poll(2) reports them to CRuby too
    let all = r & (sys::POLLERR | sys::POLLHUP | sys::POLLNVAL) != 0;
    let mut out = 0;
    if events & 1 != 0 && (all || r & sys::POLLIN != 0) {
        out |= 1;
    }
    if events & 2 != 0 && r & sys::POLLPRI != 0 {
        out |= 2;
    }
    if events & 4 != 0 && (all || r & sys::POLLOUT != 0) {
        out |= 4;
    }
    Ok(Value::fixnum(if out == 0 { events } else { out }))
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
    if !i.can_write {
        return Err(th.raise(vm().c.io_error, "not opened for writing"));
    }
    Ok(i)
}
fn sys_err(th: &mut Thread, e: i32, detail: &str) -> Exc {
    if e == sys::E_SCHED {
        return sys::sched_raise(th);
    }
    crate::exception::raise_errno_at(th, e, "", detail)
}
pub fn new_io_fd(cls: Value, fd: i32, r: bool, w: bool, path: Option<String>) -> Value {
    let mut b = Io::blank(fd);
    b.can_read = r;
    b.can_write = w;
    b.path = path;
    b.sync = fd == 2;
    typed_new(cls, Kind::Io, b)
}
fn std_obj(name: &str) -> Value {
    const_get_own(vm().c.object, intern(name)).unwrap_or(Value::NIL)
}
pub fn flush_stdout(_th: &mut Thread) {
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
fn transcode_in(th: &mut Thread, int: Option<u64>, v: Value) -> R {
    match int {
        Some(e) if str_enc(v) != e && str_enc(v) != ENC_BINARY => call(th, v, intern("encode"), &[crate::string::enc_object(e)]),
        _ => Ok(v),
    }
}

// ---- line-reading arguments -----------------------------------------------------------------
struct LineArgs {
    sep: Option<Vec<u8>>,
    limit: Option<usize>,
    chomp: bool,
}
fn line_args(th: &mut Thread, a: &[Value]) -> R<LineArgs> {
    let (a, kw) = kwargs(th, a);
    let chomp = kw_get(th, kw, "chomp")?.is_some_and(|v| v.truthy());
    let rs = gvar_raw("$/");
    let mut la = LineArgs { sep: if rs.is_nil() { None } else { Some(str_bytes(rs).to_vec()) }, limit: None, chomp };
    // rb_io_getline_0 / prepare_getline_args: at most (sep, limit); one argument that is
    // neither a String nor #to_str is a limit (#to_int)
    if a.len() > 2 {
        return Err(th.arg_error(format!("wrong number of arguments (given {}, expected 0..2)", a.len())));
    }
    match a.len() {
        0 => {}
        1 => {
            if a[0].is_nil() {
                la.sep = None;
            } else if is_integer(a[0]) || (!is_string(a[0]) && !respond_to(a[0], intern("to_str"), true)) {
                let l = expect_int(th, a[0])?;
                la.limit = if l < 0 { None } else { Some(l as usize) };
            } else {
                let s = expect_str(th, a[0])?;
                la.sep = Some(str_bytes(s).to_vec());
            }
        }
        _ => {
            la.sep = if a[0].is_nil() { None } else { let s = expect_str(th, a[0])?; Some(str_bytes(s).to_vec()) };
            if !a[1].is_nil() {
                let l = expect_int(th, a[1])?;
                la.limit = if l < 0 { None } else { Some(l as usize) };
            }
        }
    }
    Ok(la)
}
fn chomp_line(mut l: Vec<u8>, la: &LineArgs) -> Vec<u8> {
    if !la.chomp {
        return l;
    }
    match &la.sep {
        Some(s) if s.is_empty() => {
            while l.last() == Some(&b'\n') {
                l.pop();
                if l.last() == Some(&b'\r') {
                    l.pop();
                }
            }
        }
        Some(s) if s.as_slice() == b"\n" => {
            if l.last() == Some(&b'\n') {
                l.pop();
                if l.last() == Some(&b'\r') {
                    l.pop();
                }
            }
        }
        Some(s) => {
            if l.ends_with(s) {
                l.truncate(l.len() - s.len());
            }
        }
        None => {}
    }
    l
}
fn next_line(th: &mut Thread, s: Value, la: &LineArgs) -> R<Option<Value>> {
    let i = readable(th, s)?;
    if la.limit == Some(0) {
        return Ok(Some(mkstr(i, vec![])));
    }
    match i.read_line(la.sep.as_deref(), la.limit) {
        Ok(Some(l)) => {
            i.lineno += 1;
            let l = chomp_line(l, la);
            let v = mkstr(i, l);
            gvar_set_lineno(i.lineno);
            let int = i.int_enc;
            Ok(Some(transcode_in(th, int, v)?))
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
        let la = line_args(th, &[])?;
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
/// IO#pwrite(string, offset): pwrite(2), the file position is unchanged
fn io_pwrite(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let st = if is_string(a[0]) { a[0] } else { call(th, a[0], intern("to_s"), &[])? };
    let st = if is_string(st) { st } else { to_s(th, st)? };
    let off = expect_int(th, a[1])?;
    let i = writable(th, s)?;
    let _ = i.flush();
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
    check_args(th, a, 2, 3)?;
    let n = expect_int(th, a[0])?;
    let off = expect_int(th, a[1])?;
    let buf = match a.get(2).copied().filter(|v| !v.is_nil()) {
        Some(v) => { let v = expect_str(th, v)?; check_frozen(th, v)?; Some(v) }
        None => None,
    };
    if n < 0 {
        return Err(th.arg_error("negative string size (or size too big)"));
    }
    let i = readable(th, s)?;
    let _ = i.flush();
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
    let mut b = vec![0u8; n as usize];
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
    let i = readable(th, s)?;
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
    let la = line_args(th, a)?;
    let v = next_line(th, s, &la)?.unwrap_or(Value::NIL);
    set_last_line(th, v);
    Ok(v)
}
fn io_read(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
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
            let o = expect_str(th, o)?;
            check_frozen(th, o)?;
            Some(o)
        }
        None => None,
    };
    let i = readable(th, s)?;
    let r = match len {
        Some(n) => i.read_n_exact(n),
        None => i.read_all(),
    };
    // closed by another thread while this one waited: IOError, as CRuby (not EBADF)
    let b = r.map_err(|e| if i.closed { th.raise(vm().c.io_error, "stream closed in another thread") } else { sys_err(th, e, "") })?;
    if let Some(n) = len {
        if b.is_empty() && n > 0 {
            if let Some(o) = outbuf {
                str_replace_bytes(o, b"");
            }
            return Ok(Value::NIL);
        }
    }
    let enc = if len.is_some() { ENC_BINARY } else { enc_for(i) };
    if len.is_none() {
        // read-all is a character read: transcoded to the internal encoding if there is
        // one, and an out buffer takes the result's encoding (CRuby io_read / read_all)
        let int = i.int_enc;
        let v = transcode_in(th, int, str_from_vec(b, enc))?;
        if let Some(o) = outbuf {
            let o = expect_str(th, o)?;
            let bytes = rstr(v).s.to_vec();
            str_replace_bytes(o, &bytes);
            set_kbits(o, str_enc(v));
            return Ok(o);
        }
        return Ok(v);
    }
    if let Some(o) = outbuf {
        let o = expect_str(th, o)?;
        str_replace_bytes(o, &b);
        return Ok(o);
    }
    Ok(str_from_vec(b, enc))
}
fn io_readpartial(th: &mut Thread, s: Value, a: &[Value], _b: Value, nonblock: bool) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 1, 2)?;
    let exc = kw_get(th, kw, "exception")?.is_none_or(|v| v.truthy());
    let n = expect_int(th, a[0])?;
    if n < 0 {
        return Err(th.arg_error(format!("negative length {} given", n)));
    }
    let outbuf = a.get(1).copied().filter(|v| !v.is_nil());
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
        let fd = i.fd;
        // keep O_NONBLOCK if the IO was already nonblocking (IO#nonblock = true)
        let was = unsafe { sys::fcntl(fd, sys::F_GETFL) } & sys::O_NONBLOCK != 0;
        sys::set_nonblock(fd, true);
        let r = i.fill_max(n as usize);
        if !was {
            sys::set_nonblock(fd, false);
        }
        match r {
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
    let exc = kw_get(th, kw, "exception")?.is_none_or(|v| v.truthy());
    let st = to_s(th, a[0])?;
    let b = str_bytes(st).to_vec();
    let i = writable(th, s)?;
    i.flush().map_err(|e| sys_err(th, e, ""))?;
    let fd = i.wfd();
    let was = unsafe { sys::fcntl(fd, sys::F_GETFL) } & sys::O_NONBLOCK != 0;
    sys::set_nonblock(fd, true);
    let n = unsafe { sys::write(fd, b.as_ptr(), b.len()) };
    let e = sys::errno();
    if !was {
        sys::set_nonblock(fd, false);
    }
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
    let la = line_args(th, a)?;
    if la.limit == Some(0) {
        return Err(th.arg_error("invalid limit: 0 for each_line"));
    }
    while let Some(l) = next_line(th, s, &la)? {
        yield1(th, b, l)?;
    }
    Ok(s)
}
fn io_readlines(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let la = line_args(th, a)?;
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
    let first = i.unread()[0];
    let enc = enc_for(i);
    let utf8 = enc == ENC_UTF8 || i.ext_enc.is_none();
    let wide = !utf8 && !crate::string::enc_info(enc).ascii;
    let k = if i.binmode && i.int_enc.is_none() {
        1
    } else if utf8 || (first < 0x80 && !wide) {
        let want = if first < 0x80 { 1 } else { utf8_len(first) };
        while i.unread().len() < want {
            if i.fill().map_err(|e| sys_err(th, e, ""))? == 0 {
                break;
            }
        }
        want.min(i.unread().len()).max(1)
    } else {
        // a multibyte character of the external encoding (EUC-JP, Shift_JIS, UTF-16...):
        // read until it is complete (CRuby io_getc by rb_enc_precise_mbclen)
        loop {
            let n = crate::string::enc_char_len(enc, i.unread(), 0);
            if n < i.unread().len() || i.unread().len() >= 4 {
                break n.max(1);
            }
            if i.fill().map_err(|e| sys_err(th, e, ""))? == 0 {
                break n.max(1);
            }
        }
    };
    let b = i.consume(k);
    let int = i.int_enc;
    let v = mkstr(i, b);
    transcode_in(th, int, v)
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
    let bytes: Vec<u8> = if v.is_nil() {
        return Ok(Value::NIL);
    } else if is_integer(v) {
        let n = expect_int(th, v)?;
        if byte {
            vec![n as u8]
        } else {
            char::from_u32(n as u32).map(|c| c.to_string().into_bytes()).unwrap_or_default()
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
    if let Some(i) = io(s) {
        if i.closed {
            return Ok(Value::NIL);
        }
        let pid = i.pid;
        if let Err(e) = i.flush() {
            i.close_fds();
            return Err(sys_err(th, e, ""));
        }
        i.close_fds();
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
    }
    Ok(Value::NIL)
}
fn io_close_read(th: &mut Thread, s: Value) -> R {
    let i = io_of(th, s)?;
    if i.wfd >= 0 {
        unsafe { sys::close(i.fd) };
        i.fd = i.wfd;
        i.wfd = -1;
        i.can_read = false;
        return Ok(Value::NIL);
    }
    if !i.can_write || !i.can_read {
        if !i.can_read {
            return Err(th.raise(vm().c.io_error, "closing non-duplex IO for reading"));
        }
        return io_close(th, s, &[], Value::NIL);
    }
    i.can_read = false;
    Ok(Value::NIL)
}
fn io_close_write(th: &mut Thread, s: Value) -> R {
    let i = io_of(th, s)?;
    if i.wfd >= 0 {
        let _ = i.flush();
        unsafe { sys::close(i.wfd) };
        i.wfd = -1;
        i.can_write = false;
        return Ok(Value::NIL);
    }
    if !i.can_read || !i.can_write {
        if !i.can_write {
            return Err(th.raise(vm().c.io_error, "closing non-duplex IO for writing"));
        }
        return io_close(th, s, &[], Value::NIL);
    }
    let _ = i.flush();
    unsafe { sys::shutdown(i.fd, 1) };
    i.can_write = false;
    Ok(Value::NIL)
}
fn io_seek(th: &mut Thread, s: Value, a: &[Value]) -> R {
    check_args(th, a, 1, 2)?;
    let off = expect_int(th, a[0])?;
    let wh = match a.get(1) {
        None => 0,
        Some(&v) if v.is_fixnum() => v.as_fixnum() as i32,
        Some(&v) if v.is_static_sym() => match sym_str(v) {
            "CUR" => 1,
            "END" => 2,
            "SET" => 0,
            o => return Err(th.arg_error(format!("unknown whence: {}", o))),
        },
        Some(_) => 0,
    };
    let i = io_of(th, s)?;
    i.flush().map_err(|e| sys_err(th, e, ""))?;
    let unread = i.unread().len() as i64;
    let off = if wh == 1 { off - unread } else { off };
    i.rbuf.clear();
    i.rpos = 0;
    let r = unsafe { sys::lseek(i.fd, off, wh) };
    if r < 0 {
        let p = i.path.clone().unwrap_or_default();
        return Err(sys_err(th, sys::errno(), &p));
    }
    Ok(fix(0))
}
fn io_tell(th: &mut Thread, s: Value) -> R {
    let i = io_of(th, s)?;
    let p = unsafe { sys::lseek(i.fd, 0, 1) };
    if p < 0 {
        return Err(sys_err(th, sys::errno(), ""));
    }
    Ok(fix(p - i.unread().len() as i64 + i.wbuf.len() as i64))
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
    let b = &b[..n.max(0) as usize];
    let (len, name) = if b.starts_with(&[0xEF, 0xBB, 0xBF]) { (3, "UTF-8") }
        else if b.starts_with(&[0xFF, 0xFE, 0, 0]) { (4, "UTF-32LE") }
        else if b.starts_with(&[0, 0, 0xFE, 0xFF]) { (4, "UTF-32BE") }
        else if b.starts_with(&[0xFE, 0xFF]) { (2, "UTF-16BE") }
        else if b.starts_with(&[0xFF, 0xFE]) { (2, "UTF-16LE") }
        else { (0, "") };
    unsafe { sys::lseek(fd, start + len as sys::off_t, 0) };
    if len == 0 { None } else { crate::string::enc_index_by_name(name) }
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
        Some(v) if is_integer(v) => mode_from_flags(expect_int(th, v)? as i32),
        Some(v) if !is_string(v) && respond_to(v, intern("to_int"), true) && !respond_to(v, sym::TO_STR, true) => {
            let n = call(th, v, intern("to_int"), &[])?;
            mode_from_flags(expect_int(th, n)? as i32)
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
        md.flags |= expect_int(th, f)? as i32;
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
    // embedded files of an AOT executable (jdruby_runtime::vfs, cg18): a
    // read-only memfd copy; writes fail with EROFS
    if jdruby_runtime::vfs::active() {
        if let Some(r) = jdruby_runtime::vfs::open_fd(path) {
            let e = if md.w { Err(30) } else { r };
            return e.map_err(|e| crate::exception::raise_errno_at(th, e, "rb_sysopen", path));
        }
    }
    let c = sys::cstr(path);
    // open(2) of a FIFO blocks the OS thread until the other end opens, which would
    // freeze every green thread: open it non-blocking (a writer retries on ENXIO
    // while the scheduler runs the other threads), then restore blocking mode.
    let acc = md.flags & sys::O_ACCMODE;
    if md.flags & sys::O_NONBLOCK == 0 && acc != 2 && sys::stat_path(path, true).is_ok_and(|s| s.mode & 0o170000 == 0o010000) {
        loop {
            let fd = unsafe { sys::open(c.as_ptr(), md.flags | sys::O_CLOEXEC | sys::O_NONBLOCK, perm) };
            if fd >= 0 {
                sys::set_nonblock(fd, false);
                return Ok(fd);
            }
            let e = sys::errno();
            if e != 6 || acc != sys::O_WRONLY {
                return Err(crate::exception::raise_errno_at(th, e, "rb_sysopen", path));
            }
            jdruby_runtime::sched_sleep(th, std::time::Duration::from_millis(2))?;
        }
    }
    let fd = unsafe { sys::open(c.as_ptr(), md.flags | sys::O_CLOEXEC, perm) };
    if fd < 0 {
        return Err(crate::exception::raise_errno_at(th, sys::errno(), "rb_sysopen", path));
    }
    Ok(fd)
}
fn init_io_from(s: Value, fd: i32, md: &Mode, path: Option<String>) {
    let i = io(s).unwrap();
    *i = *Io::blank(fd);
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
}
fn io_alloc(_th: &mut Thread, c: Value) -> R {
    Ok(typed_new(c, Kind::Io, Io::blank(-1)))
}
/// "file:line: " of the Ruby caller, the prefix of rb_warn messages.
fn warn_site(th: &Thread) -> String {
    backtrace(th, 0).first().map(|l| format!("{}: ", l.split(":in ").next().unwrap_or(l))).unwrap_or_default()
}
/// CRuby rb_io_s_new: `IO.new { }` / `File.new { }` ignore the block, with a warning.
fn new_block_warning(th: &mut Thread, s: Value, b: Value) -> R<()> {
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
    let fd = expect_int(th, a[0])? as i32;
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
    init_io_from(s, fd, &md, None);
    if let Some(ac) = kw_get(th, kw, "autoclose")? {
        io(s).unwrap().autoclose = ac.truthy();
    }
    if let Some(p) = kw_get(th, kw, "path")?.filter(|v| !v.is_nil()) {
        io(s).unwrap().path = Some(expect_string(th, p)?);
    }
    Ok(Value::NIL)
}
fn file_initialize(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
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
    let p = path_arg(th, a[0])?;
    let md = mode_arg(th, a.get(1).copied(), kw, "r")?;
    let perm = match a.get(2).copied().or(kw_get(th, kw, "perm")?) {
        Some(v) if !v.is_nil() => expect_int(th, v)? as u32,
        _ => 0o666,
    };
    let fd = sys_open(th, &p, &md, perm)?;
    init_io_from(s, fd, &md, Some(p));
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
fn path_arg_raw(th: &mut Thread, v: Value) -> R<String> {
    let v = if is_string(v) {
        v
    } else if let Some(p) = call_opt(th, v, intern("to_path"), &[])? {
        p
    } else {
        v
    };
    // CRuby rb_get_path: the path must be in an ASCII-compatible encoding
    if is_string(v) && !crate::string::enc_info(str_enc(v)).ascii {
        let e = crate::string::enc_info(str_enc(v)).name;
        let i = inspect_str(th, v)?;
        return Err(th.raise(crate::string::compat_error_class(), format!("path name must be ASCII-compatible ({}): {}", e, i)));
    }
    if is_string(v) {
        return Ok(str_lossy(v));
    }
    expect_string(th, v)
}
/// Result of a File path function in the encoding of its (ASCII-compatible) argument
/// (CRuby keeps the path's encoding: File.dirname / join / basename of an EUC-JP path)
fn path_ret(src: Value, s: String) -> Value {
    let e = if is_string(src) { str_enc(src) } else { ENC_UTF8 };
    if e != ENC_UTF8 && crate::string::enc_info(e).ascii && s.is_ascii() {
        return str_from_vec(s.into_bytes(), e);
    }
    str_from(s)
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
/// Opens `path` (or "|cmd") for the IO.read/write family.
fn open_for(th: &mut Thread, a0: Value, mode: &str, kw: Option<Value>) -> R<Value> {
    // Ruby 4.0: IO.read/readlines/foreach/binread no longer run "|cmd" (a plain path:
    // ENOENT, ruby/spec core/io/read_spec "raises Errno::ENOENT when path starts with a pipe")
    let p = path_arg(th, a0)?;
    let md = mode_arg(th, None, kw, mode)?;
    let fd = sys_open(th, &p, &md, 0o666)?;
    let f = new_io_fd(vm().c.file, fd, md.r, md.w, Some(p));
    let i = io(f).unwrap();
    i.binmode = md.bin;
    i.ext_enc = md.ext;
    if md.bom && md.r {
        if let Some(e) = strip_bom(fd) {
            i.ext_enc = Some(e);
        }
    }
    i.append = md.flags & sys::O_APPEND != 0;
    Ok(f)
}
fn s_read(th: &mut Thread, _c: Value, a: &[Value], _b: Value, bin: bool) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 1, 3)?;
    // offset: nil = 0, negative = ArgumentError (CRuby rb_io_s_read)
    let off = match a.get(2).copied().filter(|v| !v.is_nil()) {
        Some(v) => {
            let o = expect_int(th, v)?;
            if o < 0 {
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
        let p = path_arg(th, a[0])?;
        let _g = root_scope();
        let mut v = vec![root(str_from(&p))];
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
        io_seek(th, f, &[fix(o)])?;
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
    let mode = match (a.get(2), bin) {
        (Some(_), true) => "r+b",
        (Some(_), false) => "r+",
        (None, true) => "wb",
        (None, false) => "w",
    };
    // Ruby 4.0: "|cmd" is a file name here too (no subprocess)
    let p = path_arg(th, a[0])?;
    // keyword options (encoding:, open_args:, newline: ...): open through File.open like
    // CRuby rb_io_s_write (open_args replaces every other option; without it the default
    // mode is WRONLY|CREAT (+TRUNC without an offset), binmode for binwrite)
    let f = if let Some(k) = kw.filter(|&k| hash_len(k) > 0) {
        let _g = root_scope();
        let file = vm().c.file;
        let pv = root(str_from(&p));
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
                let m = sys::O_WRONLY | sys::O_CREAT | if a.get(2).is_none() { sys::O_TRUNC } else { 0 };
                hash_set(th, h, intern("mode"), fix(m as i64))?;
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
        let f = root(call_kw(th, file, intern("open"), &args, Value::NIL, haskw)?);
        if let Some(&off) = a.get(2) {
            let o = expect_int(th, off)?;
            io_seek(th, f, &[fix(o)])?;
        }
        let r = call(th, f, intern("write"), &[a[1]]);
        io_close(th, f, &[], Value::NIL)?;
        return r;
    } else {
        let mut md = mode_arg(th, None, kw, mode)?;
        if a.get(2).is_some() {
            md.flags |= sys::O_CREAT;
        }
        // perm: for a new file, as File.open (puma state_file: perm: 0640)
        let perm = match kw {
            Some(k) => match kw_get(th, Some(k), "perm")? {
                Some(v) if !v.is_nil() => expect_int(th, v)? as u32,
                _ => 0o666,
            },
            None => 0o666,
        };
        let fd = sys_open(th, &p, &md, perm)?;
        new_io_fd(vm().c.file, fd, md.r, md.w, Some(p))
    };
    let _g = root_scope();
    root(f);
    if let Some(&off) = a.get(2) {
        let o = expect_int(th, off)?;
        io_seek(th, f, &[fix(o)])?;
    }
    let r = io_write(th, f, &[a[1]], Value::NIL);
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
    let la = line_args(th, &rest)?;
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
    r
}
fn s_pipe(th: &mut Thread, c: Value, a: &[Value], b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 0, 2)?;
    let mut fds = [0i32; 2];
    if unsafe { sys::pipe2(fds.as_mut_ptr(), sys::O_CLOEXEC) } < 0 {
        return Err(sys_err(th, sys::errno(), ""));
    }
    let _g = root_scope();
    let r = root(new_io_fd(c, fds[0], true, false, None));
    let w = root(new_io_fd(c, fds[1], false, true, None));
    io(w).unwrap().sync = true;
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
        Some(&t) if !t.is_nil() => {
            let f = expect_f64(th, t)?;
            if f < 0.0 {
                return Err(th.arg_error("time interval must not be negative"));
            }
            (f * 1000.0).ceil() as i32
        }
        _ => -1,
    };
    let _g = root_scope();
    let mut sets: Vec<Vec<Value>> = vec![];
    for k in 0..3 {
        let v = a.get(k).copied().unwrap_or(Value::NIL);
        let items = if v.is_nil() { vec![] } else { let ar = expect_ary(th, v)?; ary(ar).to_vec() };
        root_all(&items);
        sets.push(items);
    }
    let mut ready: [Vec<Value>; 3] = [vec![], vec![], vec![]];
    // buffered input is ready immediately
    for &x in &sets[0] {
        let io_v = to_io(th, x)?;
        if io(io_v).is_some_and(|i| !i.unread().is_empty()) {
            ready[0].push(x);
        }
    }
    if ready[0].is_empty() {
        let mut pfds = vec![];
        let mut owners = vec![];
        for (k, set) in sets.iter().enumerate() {
            for &x in set {
                let io_v = to_io(th, x)?;
                let i = io_of(th, io_v)?;
                let fd = if k == 1 { i.wfd() } else { i.fd };
                let ev = match k {
                    0 => sys::POLLIN,
                    1 => sys::POLLOUT,
                    _ => sys::POLLPRI,
                };
                if k == 1 {
                    let _ = i.flush();
                }
                pfds.push(sys::pollfd { fd, events: ev, revents: 0 });
                owners.push((k, x));
            }
        }
        // let other green threads run until some fd is ready (or the timeout)
        if timeout_ms != 0 {
            let dl = std::time::Instant::now() + std::time::Duration::from_millis(if timeout_ms < 0 { 86400 * 365 * 1000 } else { timeout_ms as u64 });
            let p2 = &mut pfds;
            sched_wait(th, &mut || unsafe { sys::poll(p2.as_mut_ptr(), p2.len() as u64, 0) } != 0, Some(dl))?;
        }
        let n = loop {
            let n = unsafe { sys::poll(pfds.as_mut_ptr(), pfds.len() as u64, 0) };
            if n < 0 && sys::errno() == 4 {
                continue;
            }
            break n;
        };
        if n < 0 {
            return Err(sys_err(th, sys::errno(), ""));
        }
        if n == 0 {
            return Ok(Value::NIL);
        }
        for (p, (k, x)) in pfds.iter().zip(owners) {
            if p.revents != 0 && (k != 2 || p.revents & sys::POLLPRI != 0) {
                ready[k].push(x);
            }
        }
    }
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
fn s_copy_stream(th: &mut Thread, _c: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 2, 4)?;
    let _g = root_scope();
    let (src, dst) = (a[0], a[1]);
    let src_io = if is_string(src) || (io(src).is_none() && !responds(th, src, "read")? && !responds(th, src, "readpartial")?) { root(open_for(th, src, "rb", None)?) } else { src };
    let dst_io = if is_string(dst) || (io(dst).is_none() && !responds(th, dst, "write")? && respond_to(dst, intern("to_path"), true)) {
        let p = path_arg(th, dst)?;
        let md = parse_mode_str(th, "wb")?;
        let fd = sys_open(th, &p, &md, 0o666)?;
        root(new_io_fd(vm().c.file, fd, false, true, Some(p)))
    } else {
        dst
    };
    let limit = match a.get(2) {
        Some(&v) if !v.is_nil() => Some(expect_int(th, v)? as usize),
        _ => None,
    };
    if let Some(&off) = a.get(3) {
        if !off.is_nil() {
            io_seek(th, src_io, &[off])?;
        }
    }
    let mut total = 0usize;
    loop {
        let want = match limit {
            Some(l) if total >= l => break,
            Some(l) => (l - total).min(65536),
            None => 65536,
        };
        let chunk = if io(src_io).is_some() {
            let i = readable(th, src_io)?;
            let b = i.read_partial(want).map_err(|e| sys_err(th, e, ""))?;
            if b.is_empty() {
                break;
            }
            str_from_vec(b, ENC_BINARY)
        } else {
            let r = if respond_to(src_io, intern("readpartial"), true) { call_str(th, src_io, "readpartial", &[usz(want)]) } else { call_str(th, src_io, "read", &[usz(want)]) };
            match r {
                Ok(v) if v.is_nil() => break,
                Ok(v) => v,
                Err(e) => {
                    if is_a(th.pending(), vm().c.eof_error) {
                        th.clear_pending();
                        break;
                    }
                    return Err(e);
                }
            }
        };
        let n = str_bytes(chunk).len();
        if n == 0 {
            break;
        }
        total += n;
        if io(dst_io).is_some() {
            io_write(th, dst_io, &[chunk], Value::NIL)?;
            // CRuby writes copy_stream output unbuffered (pipes to STDOUT see each chunk)
            if let Some(i) = io(dst_io) {
                io_flush(i);
            }
        } else {
            call_str(th, dst_io, "write", &[chunk])?;
        }
    }
    if src_io != src {
        io_close(th, src_io, &[], Value::NIL)?;
    }
    if dst_io != dst {
        io_close(th, dst_io, &[], Value::NIL)?;
    }
    Ok(usz(total))
}

// ---- File helpers ---------------------------------------------------------------------------
fn basename(p: &str) -> String {
    let t = p.trim_end_matches('/');
    if t.is_empty() {
        return if p.starts_with('/') { "/".into() } else { String::new() };
    }
    t.rsplit('/').next().unwrap_or(t).to_string()
}
fn dirname_n(p: &str, n: usize) -> String {
    let mut s = p.to_string();
    for _ in 0..n {
        s = dirname(&s);
    }
    s
}
fn dirname(p: &str) -> String {
    if p.is_empty() {
        return ".".into();
    }
    let lead = p.len() - p.trim_start_matches('/').len();
    let t = p.trim_end_matches('/');
    if t.is_empty() {
        return "/".into();
    }
    match t.rfind('/') {
        None => ".".into(),
        Some(i) => {
            let d = t[..i].trim_end_matches('/');
            if d.is_empty() {
                if lead >= 2 && lead == i + 1 && false { "//".into() } else { "/".into() }
            } else if d.starts_with("//") {
                // repeated leading separators count as one ("/////foo/bar" -> "/foo")
                format!("/{}", d.trim_start_matches('/'))
            } else {
                d.to_string()
            }
        }
    }
}
fn extname(p: &str) -> String {
    let b = basename(p);
    let b = b.trim_start_matches('.');
    match b.rfind('.') {
        None => String::new(),
        Some(i) if i + 1 == b.len() => ".".into(),
        Some(i) => b[i..].to_string(),
    }
}
fn home_of(th: &mut Thread, user: &str) -> R<String> {
    if user.is_empty() {
        return match std::env::var("HOME") {
            Ok(h) if !h.is_empty() => Ok(h),
            _ => Err(th.arg_error("couldn't find login name -- expanding '~'")),
        };
    }
    if let Ok(pw) = std::fs::read_to_string("/etc/passwd") {
        for l in pw.lines() {
            let f: Vec<&str> = l.split(':').collect();
            if f.len() > 5 && f[0] == user {
                return Ok(f[5].to_string());
            }
        }
    }
    Err(th.arg_error(format!("user {} doesn't exist", user)))
}
fn normalize_abs(full: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    let mut up = false;
    for seg in full.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                up = true;
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    // CRuby keeps a run of leading separators ("////some/path", "//") unless a ".."
    // walked back over it
    let lead = full.len() - full.trim_start_matches('/').len();
    let root = if up || lead <= 1 { "/" } else { &full[..lead] };
    format!("{}{}", root, parts.join("/"))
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
    normalize_abs(&full)
}
fn expand_path_th(th: &mut Thread, p: &str, base: Option<&str>) -> R<String> {
    if let Some(rest) = p.strip_prefix('~') {
        let (user, tail) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, ""),
        };
        let h = home_of(th, user)?;
        if !h.starts_with('/') {
            return Err(th.arg_error("non-absolute home"));
        }
        return Ok(normalize_abs(&format!("{}{}", h, tail)));
    }
    if let Some(b) = base {
        if b.starts_with('~') {
            let bb = expand_path_th(th, b, None)?;
            return Ok(absolute(p, Some(&bb)));
        }
    }
    Ok(absolute(p, base))
}
/// File.fnmatch with CRuby flag semantics.
pub const FNM_NOESCAPE: i64 = 1;
pub const FNM_PATHNAME: i64 = 2;
pub const FNM_DOTMATCH: i64 = 4;
pub const FNM_CASEFOLD: i64 = 8;
pub const FNM_EXTGLOB: i64 = 16;
fn lc(c: u8, fold: bool) -> u8 {
    if fold { c.to_ascii_lowercase() } else { c }
}
/// Bracket expression at p[0] == '['; returns (matched, len consumed) or None if malformed.
fn bracket(p: &[u8], c: u8, flags: i64) -> Option<(bool, usize)> {
    let fold = flags & FNM_CASEFOLD != 0;
    let mut i = 1;
    let neg = i < p.len() && (p[i] == b'!' || p[i] == b'^');
    if neg {
        i += 1;
    }
    let mut ok = false;
    let mut first = true;
    while i < p.len() && (p[i] != b']' || first) {
        first = false;
        let mut lo = p[i];
        if lo == b'\\' && flags & FNM_NOESCAPE == 0 && i + 1 < p.len() {
            i += 1;
            lo = p[i];
        }
        i += 1;
        let mut hi = lo;
        if i + 1 < p.len() && p[i] == b'-' && p[i + 1] != b']' {
            hi = p[i + 1];
            if hi == b'\\' && flags & FNM_NOESCAPE == 0 && i + 2 < p.len() {
                i += 1;
                hi = p[i + 1];
            }
            i += 2;
        }
        let cc = lc(c, fold);
        if (lc(lo, fold) <= cc && cc <= lc(hi, fold)) || (lo <= c && c <= hi) {
            ok = true;
        }
    }
    if i >= p.len() {
        return None;
    }
    Some((ok != neg, i + 1))
}
fn fnmatch_seg(p: &[u8], s: &[u8], flags: i64, start: bool) -> bool {
    let pathname = flags & FNM_PATHNAME != 0;
    let fold = flags & FNM_CASEFOLD != 0;
    let dotmatch = flags & FNM_DOTMATCH != 0;
    if p.is_empty() {
        return s.is_empty();
    }
    let leading_dot = !s.is_empty() && s[0] == b'.' && (start || false);
    match p[0] {
        b'*' => {
            if leading_dot && !dotmatch {
                return false;
            }
            let rest = &p[1..];
            for k in 0..=s.len() {
                if k > 0 && pathname && s[k - 1] == b'/' {
                    break;
                }
                if fnmatch_seg(rest, &s[k..], flags, k > 0 && pathname && s[k - 1] == b'/') {
                    return true;
                }
            }
            false
        }
        b'?' => {
            if s.is_empty() || (pathname && s[0] == b'/') || (leading_dot && !dotmatch) {
                return false;
            }
            let n = utf8_len(s[0]).min(s.len()).max(1);
            fnmatch_seg(&p[1..], &s[n..], flags, pathname && s[0] == b'/')
        }
        b'[' => {
            if s.is_empty() || (pathname && s[0] == b'/') || (leading_dot && !dotmatch) {
                return false;
            }
            match bracket(p, s[0], flags) {
                Some((true, n)) => fnmatch_seg(&p[n..], &s[1..], flags, false),
                Some((false, _)) => false,
                None => !s.is_empty() && s[0] == b'[' && fnmatch_seg(&p[1..], &s[1..], flags, false),
            }
        }
        b'\\' if flags & FNM_NOESCAPE == 0 && p.len() > 1 => !s.is_empty() && lc(p[1], fold) == lc(s[0], fold) && fnmatch_seg(&p[2..], &s[1..], flags, false),
        c => !s.is_empty() && lc(c, fold) == lc(s[0], fold) && fnmatch_seg(&p[1..], &s[1..], flags, pathname && s[0] == b'/'),
    }
}
/// cpx2: brace expansion is a pure function of the pattern and a Rails
/// request expands the same watcher patterns again and again (0.5% of its
/// instructions): the last 32 patterns are remembered per OS thread.
/// `JDRUBY_GLOB_RUN=0`: no memo.
pub fn expand_braces(p: &[u8]) -> Vec<Vec<u8>> {
    if !p.contains(&b'{') {
        return vec![p.to_vec()];
    }
    if !glob_literal_run() {
        return expand_braces_raw(p);
    }
    thread_local! {
        static MEMO: std::cell::RefCell<Vec<(Vec<u8>, Vec<Vec<u8>>)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    if let Some(r) = MEMO.with(|m| m.borrow().iter().find(|e| e.0 == p).map(|e| e.1.clone())) {
        return r;
    }
    let r = expand_braces_raw(p);
    MEMO.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() >= 32 {
            m.remove(0);
        }
        m.push((p.to_vec(), r.clone()));
    });
    r
}
fn expand_braces_raw(p: &[u8]) -> Vec<Vec<u8>> {
    let mut depth = 0;
    let mut start = None;
    let mut i = 0;
    while i < p.len() {
        match p[i] {
            b'\\' => {
                i += 1;
            }
            b'{' => {
                if depth == 0 {
                    start = Some(i);
                }
                depth += 1;
            }
            b'}' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    let s = start.unwrap();
                    let inner = &p[s + 1..i];
                    let mut alts = vec![];
                    let (mut d, mut last) = (0, 0);
                    let mut j = 0;
                    while j < inner.len() {
                        match inner[j] {
                            b'\\' => j += 1,
                            b'{' => d += 1,
                            b'}' => d -= 1,
                            b',' if d == 0 => {
                                alts.push(&inner[last..j]);
                                last = j + 1;
                            }
                            _ => {}
                        }
                        j += 1;
                    }
                    alts.push(&inner[last..]);
                    let mut out = vec![];
                    for alt in alts {
                        let mut np = p[..s].to_vec();
                        np.extend_from_slice(alt);
                        np.extend_from_slice(&p[i + 1..]);
                        out.extend(expand_braces_raw(&np));
                    }
                    return out;
                }
            }
            _ => {}
        }
        i += 1;
    }
    vec![p.to_vec()]
}
pub fn fnmatch(p: &[u8], s: &[u8], flags: i64) -> bool {
    if flags & FNM_EXTGLOB != 0 {
        return expand_braces(p).iter().any(|q| fnmatch1(q, s, flags));
    }
    fnmatch1(p, s, flags)
}
fn fnmatch1(p: &[u8], s: &[u8], flags: i64) -> bool {
    if flags & FNM_PATHNAME != 0 {
        // '**/' matches zero or more directories
        let ps: Vec<&[u8]> = p.split(|&c| c == b'/').collect();
        let ss: Vec<&[u8]> = s.split(|&c| c == b'/').collect();
        return match_segs(&ps, &ss, flags);
    }
    fnmatch_seg(p, s, flags, true)
}
fn match_segs(ps: &[&[u8]], ss: &[&[u8]], flags: i64) -> bool {
    if ps.is_empty() {
        return ss.is_empty();
    }
    if ps[0] == b"**" && ps.len() > 1 {
        for k in 0..=ss.len() {
            if k > 0 && ss[k - 1].starts_with(b".") && flags & FNM_DOTMATCH == 0 {
                return false;
            }
            if match_segs(&ps[1..], &ss[k..], flags) {
                return true;
            }
        }
        return false;
    }
    !ss.is_empty() && fnmatch_seg(ps[0], ss[0], flags, true) && match_segs(&ps[1..], &ss[1..], flags)
}
fn has_magic(seg: &[u8]) -> bool {
    seg.iter().any(|&c| matches!(c, b'*' | b'?' | b'[' | b'{'))
}
fn unescape_glob(seg: &[u8]) -> Vec<u8> {
    let mut out = vec![];
    let mut i = 0;
    while i < seg.len() {
        if seg[i] == b'\\' && i + 1 < seg.len() {
            i += 1;
        }
        out.push(seg[i]);
        i += 1;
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
    List(String, Option<[i64; 7]>),
    /// `is_dir` following links.
    IsDir(String, bool),
    /// lstat says directory.
    IsRealDir(String, bool),
    /// lstat succeeds.
    Exists(String, bool),
}
struct GlobMemo {
    pat: String,
    flags: i64,
    base: Option<String>,
    deps: Vec<GlobDep>,
    out: Vec<String>,
}
thread_local! {
    static GLOB_REC: std::cell::RefCell<Option<Vec<GlobDep>>> = const { std::cell::RefCell::new(None) };
    static GLOB_MEMO: std::cell::RefCell<Vec<GlobMemo>> = const { std::cell::RefCell::new(Vec::new()) };
}
fn glob_memo_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GLOB_MEMO").as_deref() != Ok("0"))
}
fn dir_sig(p: &str) -> Option<[i64; 7]> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(p).ok()?;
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
        GlobDep::IsDir(p, b) => std::path::Path::new(p).is_dir() == *b,
        GlobDep::IsRealDir(p, b) => std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()) == *b,
        GlobDep::Exists(p, b) => std::fs::symlink_metadata(p).is_ok() == *b,
    }
}
fn glob_dep_path(d: &GlobDep) -> &str {
    match d {
        GlobDep::List(p, _) | GlobDep::IsDir(p, _) | GlobDep::IsRealDir(p, _) | GlobDep::Exists(p, _) => p,
    }
}
fn glob_memo_get(pat: &str, flags: i64, base: Option<&str>) -> Option<Vec<String>> {
    GLOB_MEMO.with(|m| {
        let m = m.borrow();
        let e = m.iter().find(|e| e.flags == flags && e.pat == pat && e.base.as_deref() == base)?;
        e.deps.iter().all(glob_dep_holds).then(|| e.out.clone())
    })
}
fn glob_memo_put(pat: &str, flags: i64, base: Option<&str>, deps: Vec<GlobDep>, out: &[String]) {
    if deps.len() > 4096 || out.len() > 65536 || deps.iter().any(|d| !glob_dep_path(d).starts_with('/')) {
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
        m.push(GlobMemo { pat: pat.to_string(), flags, base: base.map(str::to_string), deps, out: out.to_vec() });
    });
}
fn glob_exists(fp: &str) -> bool {
    if jdruby_runtime::vfs::kind(fp).is_some() {
        glob_poison();
        return true;
    }
    let r = std::fs::symlink_metadata(fp).is_ok();
    if glob_recording() {
        glob_note(GlobDep::Exists(fp.to_string(), r));
    }
    r
}
fn list_dir(d: &str) -> Vec<String> {
    let dd = if d.is_empty() { "." } else { d };
    if let Some(v) = jdruby_runtime::vfs::read_dir(dd) {
        return v;
    }
    let mut v: Vec<String> = match std::fs::read_dir(dd) {
        Ok(rd) => rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect(),
        Err(_) => vec![],
    };
    v.sort();
    v
}
fn is_dir(p: &str) -> bool {
    if let Some(k) = jdruby_runtime::vfs::kind(p) {
        glob_poison();
        return k;
    }
    let pp = if p.is_empty() { "." } else { p };
    let r = std::path::Path::new(pp).is_dir();
    if glob_recording() {
        glob_note(GlobDep::IsDir(pp.to_string(), r));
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
fn list_dir_typed(d: &str) -> Vec<(String, Ent)> {
    let dd = if d.is_empty() { "." } else { d };
    if let Some(v) = jdruby_runtime::vfs::read_dir(dd) {
        glob_poison();
        return v.into_iter().map(|n| (n, Ent::Unknown)).collect();
    }
    if glob_recording() {
        // the signature is taken before the listing: a change in between shows
        // as a different signature at the next check
        glob_note(GlobDep::List(dd.to_string(), dir_sig(dd)));
    }
    let mut v: Vec<(String, Ent)> = match std::fs::read_dir(dd) {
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
                (e.file_name().to_string_lossy().into_owned(), k)
            })
            .collect(),
        Err(_) => vec![],
    };
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}
/// `p` is a directory (following symlinks), using the readdir kind when it decides it.
fn ent_is_dir(p: &str, k: Ent) -> bool {
    match k {
        Ent::Dir => true,
        Ent::Other => false,
        Ent::Link | Ent::Unknown => is_dir(p),
    }
}
/// `p` is a directory, not following symlinks (`**` does not descend into links).
fn ent_is_real_dir(p: &str, k: Ent) -> bool {
    match k {
        Ent::Dir => true,
        Ent::Other | Ent::Link => false,
        Ent::Unknown => match jdruby_runtime::vfs::kind(p) {
            Some(k) => {
                glob_poison();
                k
            }
            None => {
                let r = std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
                if glob_recording() {
                    glob_note(GlobDep::IsRealDir(p.to_string(), r));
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
fn glob_rec(base: &str, prefix: &str, segs: &[&[u8]], flags: i64, out: &mut Vec<String>) {
    let join = |pre: &str, n: &str| if pre.is_empty() { n.to_string() } else if pre.ends_with('/') { format!("{}{}", pre, n) } else { format!("{}/{}", pre, n) };
    let full = |rel: &str| if base.is_empty() { rel.to_string() } else if rel.is_empty() { base.to_string() } else { format!("{}/{}", base.trim_end_matches('/'), rel) };
    if segs.is_empty() {
        out.push(prefix.to_string());
        return;
    }
    let seg = segs[0];
    let last = segs.len() == 1;
    if seg == b"**" && !last {
        // zero dirs
        // zero dirs, then each subdirectory; merged per entry in name order like CRuby's
        // glob_helper (a/b, a/b/2.rb, a/c.rb rather than a/b, a/c.rb, a/b/2.rb)
        let mut here = vec![];
        let flags = flags | GLOB_MAGIC_SEEN;
        glob_rec(base, prefix, &segs[1..], flags, &mut here);
        let plen = if prefix.is_empty() { 0 } else if prefix.ends_with('/') { prefix.len() } else { prefix.len() + 1 };
        let comp = |r: &str| -> String { r.get(plen..).unwrap_or("").split('/').next().unwrap_or("").to_string() };
        let mut hi = 0;
        for (n, k) in list_dir_typed(&full(prefix)) {
            while hi < here.len() && comp(&here[hi]).as_str() <= n.as_str() {
                out.push(std::mem::take(&mut here[hi]));
                hi += 1;
            }
            if n == "." || n == ".." || (n.starts_with('.') && flags & FNM_DOTMATCH == 0) {
                continue;
            }
            if k == Ent::Other || k == Ent::Link {
                continue;
            }
            let p = join(prefix, &n);
            if ent_is_real_dir(&full(&p), k) {
                glob_rec(base, &p, segs, flags, out);
            }
        }
        out.extend(here.drain(hi..));
        return;
    }
    if seg.is_empty() {
        // trailing slash: only directories ("**/" does not list the start directory itself)
        if !prefix.is_empty() && is_dir(&full(prefix)) {
            out.push(if prefix.ends_with('/') { prefix.to_string() } else { format!("{}/", prefix) });
        }
        return;
    }
    if !has_magic(seg) {
        let name = String::from_utf8_lossy(&unescape_glob(seg)).into_owned();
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
                    let name = String::from_utf8_lossy(&unescape_glob(segs[k])).into_owned();
                    p = join(&p, &name);
                    fp = full(&p);
                    k += 1;
                }
            }
            if is_dir(&fp) {
                glob_rec(base, &p, &segs[k..], flags, out);
            }
        }
        return;
    }
    let mut names = list_dir_typed(&full(prefix));
    // CRuby 3.1+: a magic segment starting with "." matches "." (never "..") in a directory
    // reached through literal segments only (".*" -> ".", "sub/.*" -> "sub/.", but not
    // "*/.*" or "**/.*"; ruby/spec core/dir/element_reference, compat7)
    let explicit_dot = flags & GLOB_MAGIC_SEEN == 0 && seg.starts_with(b".");
    if flags & FNM_DOTMATCH != 0 || explicit_dot {
        names.insert(0, (".".into(), Ent::Dir));
    }
    let mflags = flags & !GLOB_MAGIC_SEEN;
    // a braced last segment kept by `glob` (after a `**`): its alternatives, matched per entry
    let alts: Vec<Vec<u8>> = if last && seg.contains(&b'{') { expand_braces(seg) } else { vec![seg.to_vec()] };
    for (n, k) in names {
        let ok = alts.iter().any(|seg| {
            let seg = seg.as_slice();
            if n == ".." || (n == "." && (flags & FNM_DOTMATCH == 0 || !last)) {
                if !(n == "." && (seg == b"." || (explicit_dot && seg.starts_with(b".")))) {
                    return false;
                }
            }
            if n.starts_with('.') && !seg.starts_with(b".") && flags & FNM_DOTMATCH == 0 {
                return false;
            }
            fnmatch_seg(seg, n.as_bytes(), (mflags | FNM_DOTMATCH) & !FNM_PATHNAME, true)
        });
        if !ok {
            continue;
        }
        let p = join(prefix, &n);
        if last {
            out.push(p);
        } else if ent_is_dir(&full(&p), k) {
            glob_rec(base, &p, &segs[1..], flags | GLOB_MAGIC_SEEN, out);
        }
    }
}
/// Internal glob_rec flag: a magic segment or `**` was matched above this directory.
const GLOB_MAGIC_SEEN: i64 = 1 << 40;
pub fn glob(pattern: &str, flags: i64, base: Option<&str>) -> Vec<String> {
    // cpx3: the memo (see GlobDep); a scan already recording (never nested today) scans plainly
    if !glob_memo_on() || glob_recording() {
        return glob_scan(pattern, flags, base);
    }
    if let Some(r) = glob_memo_get(pattern, flags, base) {
        return r;
    }
    GLOB_REC.with(|r| *r.borrow_mut() = Some(Vec::new()));
    let out = glob_scan(pattern, flags, base);
    if let Some(deps) = GLOB_REC.with(|r| r.borrow_mut().take()) {
        glob_memo_put(pattern, flags, base, deps, &out);
    }
    out
}
fn glob_scan(pattern: &str, flags: i64, base: Option<&str>) -> Vec<String> {
    let mut out = vec![];
    // CRuby expands braces where it meets them: a braced last segment after `**` is matched
    // per directory entry (a/**/*.{rb,erb} lists a/b/c/3.erb before a/d.rb); elsewhere the
    // pattern is expanded up front (results per alternative, duplicates kept)
    let pb = pattern.as_bytes();
    let cut = pb.iter().rposition(|&c| c == b'/');
    let (head, tail) = match cut { Some(i) => (&pb[..=i], &pb[i + 1..]), None => (&pb[..0], pb) };
    let keep_tail = tail.contains(&b'{') && head.split(|&c| c == b'/').any(|s| s == b"**")
        && !tail.contains(&b'\\') && expand_braces(tail).len() > 1;
    let pats: Vec<Vec<u8>> = if keep_tail {
        expand_braces(head).into_iter().map(|mut h| { h.extend_from_slice(tail); h }).collect()
    } else {
        expand_braces(pb)
    };
    for pat in pats {
        let (prefix, rest): (String, &[u8]) = if pat.starts_with(b"/") { ("/".into(), &pat[1..]) } else { (String::new(), &pat[..]) };
        let segs: Vec<&[u8]> = rest.split(|&c| c == b'/').collect();
        let mut segs2: Vec<&[u8]> = vec![];
        for (k, s) in segs.iter().enumerate() {
            // collapse empty segments except a trailing one
            if s.is_empty() && k + 1 < segs.len() {
                continue;
            }
            if *s == b"**" && segs2.last().is_some_and(|l: &&[u8]| *l == b"**") {
                continue;
            }
            segs2.push(s);
        }
        if segs2.last() == Some(&&b"**"[..]) {
            segs2.pop();
            segs2.push(b"*");
        }
        let mut res = vec![];
        glob_rec(base.unwrap_or(""), &prefix, &segs2, flags, &mut res);
        // duplicates across brace alternatives stay (CRuby: Dir.glob("{a,a}") == ["a", "a"]);
        // one alternative never yields a path twice
        let mut mine: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for r in &res {
            if mine.insert(r.as_str()) {
                out.push(r.clone());
            }
        }
    }
    out
}

// ---- File::Stat -----------------------------------------------------------------------------
pub struct Stat(pub sys::stat_t);
impl Payload for Stat {
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        Some(Box::new(Stat(self.0)))
    }
}
fn stat_new(st: sys::stat_t) -> Value {
    let c = const_get_own(vm().c.file, intern("Stat")).unwrap();
    typed_new(c, Kind::Struct, Box::new(Stat(st)))
}
fn st(v: Value) -> sys::stat_t {
    typed::<Stat>(v).map(|s| s.0).unwrap_or_default()
}
fn stat_of(th: &mut Thread, v: Value, follow: bool) -> R<Result<sys::stat_t, i32>> {
    if let Some(i) = io(v) {
        if i.closed {
            return Err(closed_stream(th));
        }
        return Ok(sys::stat_fd(i.fd));
    }
    let p = path_arg(th, v)?;
    Ok(sys::stat_path(&p, follow))
}
fn stat_or_raise(th: &mut Thread, v: Value, follow: bool, func: &str) -> R<sys::stat_t> {
    match stat_of(th, v, follow)? {
        Ok(s) => Ok(s),
        Err(e) => {
            let p = if io(v).is_some() { io(v).unwrap().path.clone().unwrap_or_default() } else { path_arg(th, v)? };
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
fn access_ok(p: &str, m: i32) -> bool {
    let c = sys::cstr(p);
    unsafe { sys::access(c.as_ptr(), m) == 0 }
}
type StatPred = fn(&sys::stat_t) -> bool;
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
    ("grpowned?", |s| s.gid == unsafe { sys::getegid() }),
];

// ---- Dir ------------------------------------------------------------------------------------
fn dir_open(th: &mut Thread, c: Value, p: &str) -> R {
    let names = entries(th, p, true)?;
    let mut b = Io::blank(-1);
    b.closed = false;
    b.path = Some(p.to_string());
    b.dir = Some((names, 0));
    Ok(typed_new(c, Kind::Io, b))
}
fn dir_state(th: &mut Thread, s: Value) -> R<&'static mut (Vec<String>, usize)> {
    match io(s) {
        Some(i) if i.closed => Err(th.raise(vm().c.io_error, "closed directory")),
        Some(i) if i.dir.is_some() => Ok(i.dir.as_mut().unwrap()),
        _ => Err(th.type_error("not a Dir")),
    }
}
fn entries(th: &mut Thread, p: &str, with_dots: bool) -> R<Vec<String>> {
    let rd = match jdruby_runtime::vfs::read_dir(p) {
        Some(v) => Ok(v),
        None => std::fs::read_dir(p).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect::<Vec<String>>()),
    };
    match rd {
        Ok(mut v) => {
            v.sort();
            if with_dots {
                v.insert(0, "..".into());
                v.insert(0, ".".into());
            }
            Ok(v)
        }
        Err(e) => Err(crate::exception::raise_errno_at(th, e.raw_os_error().unwrap_or(0), "dir_initialize", p)),
    }
}
fn bool_path(th: &mut Thread, a: &[Value], f: fn(&std::path::Path) -> bool) -> R {
    let p = path_arg(th, a[0])?;
    Ok(bool_v(f(std::path::Path::new(&p))))
}
fn errno_of(e: &std::io::Error) -> i32 {
    e.raw_os_error().unwrap_or(0)
}
fn str_list(v: Vec<String>) -> Value {
    ary_collect(v.into_iter().map(str_from))
}
fn f_join(th: &mut Thread, a: &[Value], depth: usize) -> R<String> {
    if depth > 100 {
        return Err(th.arg_error("recursive array"));
    }
    let mut parts: Vec<String> = Vec::new();
    for &x in a {
        if is_array(x) {
            let items = ary(x).to_vec();
            if items.iter().any(|&y| y == x) {
                return Err(th.arg_error("recursive array"));
            }
            parts.push(f_join(th, &items, depth + 1)?);
        } else {
            let p = path_arg_raw(th, x)?;
            if p.contains('\0') {
                return Err(th.arg_error("string contains null byte"));
            }
            parts.push(p);
        }
    }
    let mut out = String::new();
    for (i, p) in parts.iter().enumerate() {
        if i == 0 {
            out.push_str(p);
            continue;
        }
        let l = out.ends_with('/');
        let r = p.starts_with('/');
        match (l, r) {
            // both sides have separators: the right part's are kept ("usr/" + "//bin")
            (true, true) => {
                let keep = out.trim_end_matches('/').len();
                out.truncate(keep);
                out.push_str(p);
            }
            (false, false) => {
                out.push('/');
                out.push_str(p);
            }
            (true, false) => out.push_str(p),
            (false, true) => {
                out.push_str(p);
            }
        }
    }
    Ok(out)
}

pub fn init() {
    let c = &vm().c;
    let (ioc, fc, dc) = (c.io, c.file, c.dir);
    include_module(main_thread(), ioc, c.enumerable).ok();
    include_module(main_thread(), dc, c.enumerable).ok();
    cdata(ioc).alloc = Some(io_alloc);
    cdata(dc).alloc = Some(io_alloc);
    cdata(fc).alloc = Some(io_alloc);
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
    let stdin = new_io_fd(ioc, 0, true, false, Some("<STDIN>".into()));
    let stdout = new_io_fd(ioc, 1, false, true, Some("<STDOUT>".into()));
    let stderr = new_io_fd(ioc, 2, false, true, Some("<STDERR>".into()));
    for (n, v) in [("STDOUT", stdout), ("STDERR", stderr), ("STDIN", stdin)] {
        const_set(c.object, intern(n), v);
    }
    fn std_setter(th: &mut Thread, v: Value, name: &str) -> R<()> {
        if !respond_to(v, intern("write"), false) {
            let cn = class_name(obj_class(v));
            return Err(th.type_error(format!("{} must have write method, {} given", name, cn)));
        }
        flush_stdout(th);
        vm().globals.get_mut(&intern(name).0).unwrap().val = v;
        Ok(())
    }
    gvar_define("$stdout", stdout, None, Some(|th, v| std_setter(th, v, "$stdout")));
    gvar_define("$stderr", stderr, None, Some(|th, v| std_setter(th, v, "$stderr")));
    gvar_define("$stdin", stdin, None, None);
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
    vm().shutdown_hooks.push(|th| {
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
        ("syswrite", 1, |th, s, a, _| { let st = to_s(th, a[0])?; let b = str_bytes(st).to_vec(); let i = writable(th, s)?; i.flush().map_err(|e| sys_err(th, e, ""))?; let n = unsafe { sys::write(i.wfd(), b.as_ptr(), b.len()) }; if n < 0 { return Err(sys_err(th, sys::errno(), "")); } Ok(fix(n as i64)) }),
        ("sysread", -1, |th, s, a, _| { check_args(th, a, 1, 2)?; let n = expect_int(th, a[0])? as usize; let i = readable(th, s)?; if n == 0 { if let Some(&o) = a.get(1).filter(|v| !v.is_nil()) { return expect_str(th, o); } return Ok(str_from_vec(vec![], ENC_BINARY)); } if !i.unread().is_empty() { return Err(th.raise(vm().c.io_error, "sysread for buffered IO")); } let mut b = vec![0u8; n]; let k = sys::read_fd(i.fd, &mut b); if k < 0 { return Err(sys_err(th, sys::errno(), "")); } if k == 0 && n > 0 { if let Some(&o) = a.get(1).filter(|v| !v.is_nil()) { let o = expect_str(th, o)?; check_frozen(th, o)?; str_replace_bytes(o, b""); } return Err(th.raise(vm().c.eof_error, "end of file reached")); } b.truncate(k as usize); if let Some(&o) = a.get(1).filter(|v| !v.is_nil()) { let o = expect_str(th, o)?; check_frozen(th, o)?; str_replace_bytes(o, &b); return Ok(o); } Ok(str_from_vec(b, ENC_BINARY)) }),
        ("sysseek", -1, |th, s, a, _| { io_seek(th, s, a)?; io_tell(th, s) }),
        ("pread", -1, io_pread),
        ("puts", -1, io_puts),
        ("print", -1, io_print),
        ("<<", 1, |th, s, a, b| { io_write(th, s, a, b)?; Ok(s) }),
        ("printf", -1, |th, s, a, b| { if a.is_empty() { return Ok(Value::NIL); } let k = vm().c.kernel; let st = call_blk(th, k, intern("format"), a, b)?; io_write(th, s, &[st], Value::NIL)?; Ok(Value::NIL) }),
        // rb_io_putc: a String gives its first character, anything else NUM2CHR (#to_int);
        // written through a dynamic #write
        ("putc", 1, |th, s, a, _| { let b = if is_string(a[0]) { let b = str_bytes(a[0]).to_vec(); let n = if b.is_empty() { 0 } else { utf8_len(b[0]).min(b.len()) }; b[..n].to_vec() } else { vec![expect_int(th, a[0])? as u8] }; let st = str_from_vec(b, ENC_BINARY); call_str(th, s, "write", &[st])?; Ok(a[0]) }),
        ("flush", 0, |th, s, _, _| { let i = io_of(th, s)?; i.flush().map_err(|e| sys_err(th, e, ""))?; Ok(s) }),
        ("fsync", 0, |th, s, _, _| { let i = io_of(th, s)?; i.flush().map_err(|e| sys_err(th, e, ""))?; unsafe { sys::fsync(i.fd) }; Ok(fix(0)) }),
        ("fdatasync", 0, |th, s, _, _| { let i = io_of(th, s)?; i.flush().map_err(|e| sys_err(th, e, ""))?; unsafe { sys::fsync(i.fd) }; Ok(fix(0)) }),
        ("seek", -1, |th, s, a, _| io_seek(th, s, a)),
        ("pos=", 1, |th, s, a, _| { io_seek(th, s, &[a[0]])?; Ok(a[0]) }),
        ("rewind", 0, |th, s, _, _| { io_seek(th, s, &[fix(0)])?; io_of(th, s)?.lineno = 0; Ok(fix(0)) }),
        ("pos", 0, |th, s, _, _| io_tell(th, s)),
        ("tell", 0, |th, s, _, _| io_tell(th, s)),
        ("sync", 0, |th, s, _, _| Ok(bool_v(io_of(th, s)?.sync))),
        ("sync=", 1, |th, s, a, _| { let i = io_of(th, s)?; i.sync = a[0].truthy(); if i.sync { let _ = i.flush(); } Ok(a[0]) }),
        ("fileno", 0, |th, s, _, _| Ok(fix(io_of(th, s)?.fd as i64))),
        ("to_i", 0, |th, s, _, _| Ok(fix(io_of(th, s)?.fd as i64))),
        ("to_io", 0, |_, s, _, _| Ok(s)),
        ("tty?", 0, |th, s, _, _| Ok(bool_v(unsafe { sys::isatty(io_of(th, s)?.fd) } == 1))),
        ("isatty", 0, |th, s, _, _| Ok(bool_v(unsafe { sys::isatty(io_of(th, s)?.fd) } == 1))),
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
        ("binmode", 0, |th, s, _, _| { let i = io_of(th, s)?; i.binmode = true; i.ext_enc = Some(ENC_BINARY); Ok(s) }),
        ("binmode?", 0, |th, s, _, _| Ok(bool_v(io_of(th, s)?.binmode))),
        ("autoclose?", 0, |th, s, _, _| Ok(bool_v(io_of(th, s)?.autoclose))),
        ("autoclose=", 1, |th, s, a, _| { io_of(th, s)?.autoclose = a[0].truthy(); Ok(a[0]) }),
        ("close_on_exec?", 0, |th, s, _, _| { let fd = io_of(th, s)?.fd; Ok(bool_v(unsafe { sys::fcntl(fd, sys::F_GETFD) } & sys::FD_CLOEXEC != 0)) }),
        ("close_on_exec=", 1, |th, s, a, _| { let fd = io_of(th, s)?.fd; sys::set_cloexec(fd, a[0].truthy()); Ok(a[0]) }),
        // CRuby rb_io_external_encoding: the set one; else nil for a writable IO, else
        // Encoding.default_external
        ("external_encoding", 0, |th, s, _, _| { let i = match io(s) { Some(i) => i, None => io_of(th, s)? }; Ok(match i.ext_enc { Some(e) => crate::string::enc_object(e), None if i.can_write => Value::NIL, None => crate::string::enc_object(crate::string::DEF_EXT.load(std::sync::atomic::Ordering::Relaxed)) }) }),
        ("internal_encoding", 0, |th, s, _, _| { let i = match io(s) { Some(i) => i, None => io_of(th, s)? }; Ok(i.int_enc.map_or(Value::NIL, crate::string::enc_object)) }),
        ("set_encoding", -1, io_set_encoding),
        ("set_encoding_by_bom", 0, io_set_encoding_by_bom),
        ("stat", 0, |th, s, _, _| { let i = io_of(th, s)?; match sys::stat_fd(i.fd) { Ok(x) => Ok(stat_new(x)), Err(e) => Err(sys_err(th, e, "")) } }),
        ("fcntl", -1, |th, s, a, _| { let fd = io_of(th, s)?.fd; let cmd = expect_int(th, a[0])? as i32; let arg = if a.len() > 1 { expect_int(th, a[1])? as i32 } else { 0 }; let r = unsafe { sys::fcntl(fd, cmd, arg) }; if r < 0 { return Err(sys_err(th, sys::errno(), "")); } Ok(fix(r as i64)) }),
        ("ioctl", -1, |_, _, _, _| Ok(fix(0))),
        ("wait_readable", -1, |th, s, a, _| { let i = readable(th, s)?; if !i.unread().is_empty() { return Ok(s); } let t = match a.first() { Some(&v) if !v.is_nil() => (expect_f64(th, v)? * 1000.0) as i32, _ => -1 }; Ok(if sys::wait_fd_th(th, i.fd, sys::POLLIN, t)? != 0 { s } else { Value::NIL }) }),
        ("wait_writable", -1, |th, s, a, _| { let i = io_of(th, s)?; let t = match a.first() { Some(&v) if !v.is_nil() => (expect_f64(th, v)? * 1000.0) as i32, _ => -1 }; Ok(if sys::wait_fd_th(th, i.wfd(), sys::POLLOUT, t)? != 0 { s } else { Value::NIL }) }),
        ("wait", -1, io_wait),
        ("ready?", 0, |th, s, _, _| { let i = io_of(th, s)?; Ok(bool_v(!i.unread().is_empty() || sys::wait_fd(i.fd, sys::POLLIN, 0) != 0)) }),
        ("nread", 0, |th, s, _, _| { let i = io_of(th, s)?; Ok(usz(i.unread().len())) }),
        ("nonblock=", 1, |th, s, a, _| { let fd = io_of(th, s)?.fd; sys::set_nonblock(fd, a[0].truthy()); Ok(a[0]) }),
        ("nonblock?", 0, |th, s, _, _| { let fd = io_of(th, s)?.fd; Ok(bool_v(unsafe { sys::fcntl(fd, sys::F_GETFL) } & sys::O_NONBLOCK != 0)) }),
        ("nonblock", 0, |th, s, _, b| { let fd = io_of(th, s)?.fd; sys::set_nonblock(fd, true); let r = yield1(th, b, s); sys::set_nonblock(fd, false); r }),
        ("reopen", -1, |th, s, a, _| {
            let (a, kw) = kwargs(th, a);
            check_args(th, &a, 1, 2)?;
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
                a[0] = x;
            }
            if let Some(o) = io(a[0]) {
                if o.closed || io(s).is_some_and(|i| i.closed) {
                    return Err(closed_stream(th));
                }
            }
            let other = io(a[0]).map(|o| (o.sync, obj_class(a[0])));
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
            let (nfd, md, path) = if let Some(o) = io(a[0]) { let _ = o.flush(); (unsafe { sys::dup(o.fd) }, Mode { flags: 0, r: o.can_read, w: o.can_write, bin: o.binmode, ext: o.ext_enc, int_: None, bom: false, wnl: 0 }, o.path.clone()) } else {
                let p = path_arg(th, a[0])?;
                let cur = io(s).map(|i| if i.append { if i.can_read { "a+" } else { "a" } } else if i.can_write && i.can_read { "r+" } else if i.can_write { "w" } else { "r" }).unwrap_or("r");
                let md = mode_arg(th, a.get(1).copied(), kw, cur)?;
                (sys_open(th, &p, &md, 0o666)?, md, Some(p))
            };
            let i = io(s).unwrap();
            let _ = i.flush();
            if i.fd >= 0 && !i.closed {
                unsafe { sys::dup2(nfd, i.fd) };
                unsafe { sys::close(nfd) };
                let fd = i.fd;
                init_io_from(s, fd, &md, path);
            } else {
                init_io_from(s, nfd, &md, path);
            }
            if let Some(i) = io(s) {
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
            Ok(s)
        }),
        ("inspect", 0, |_, s, _, _| { let i = io(s).unwrap(); let cn = class_name(obj_class(s)); let s = match (&i.path, i.closed) { (Some(p), true) => format!("{} (closed)", p), (Some(p), false) => p.clone(), (None, true) => "(closed)".to_string(), (None, false) => format!("fd {}", i.fd) }; Ok(str_from(format!("#<{}:{}>", cn, s))) }),
        ("path", 0, |_, s, _, _| Ok(io(s).and_then(|i| i.path.clone()).filter(|p| !p.starts_with('<') || matches!(p.as_str(), "<STDIN>" | "<STDOUT>" | "<STDERR>")).map_or(Value::NIL, str_from))),
    ] {
        def(ioc, n, ar, f);
    }
    // CRuby: IO#to_path is an alias of IO#path (ruby/spec core/file/path_spec)
    def_alias(ioc, "to_path", "path");
    def(ioc, "pwrite", 2, io_pwrite);
    def(ioc, "advise", -1, io_advise);
    def(ioc, "initialize_copy", 1, |_, s, a, _| {
        if let (Some(_), Some(o)) = (io(s), io(a[0])) {
            let _ = o.flush();
            if let Some(p) = o.clone_payload() {
                let b: Box<dyn std::any::Any> = p;
                if let Ok(x) = b.downcast::<Io>() {
                    let i = io(s).unwrap();
                    *i = *x;
                    i.can_read = o.can_read;
                    i.can_write = o.can_write;
                    i.closed = false;
                }
            }
        }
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
    def_s(ioc, "sysopen", -1, |th, _, a, _| { let p = path_arg(th, a[0])?; let md = mode_arg(th, a.get(1).copied(), None, "r")?; let perm = if a.len() > 2 { expect_int(th, a[2])? as u32 } else { 0o666 }; let fd = sys_open(th, &p, &md, perm)?; sys::set_cloexec(fd, false); Ok(fix(fd as i64)) });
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
    def(fc, "truncate", 1, |th, s, a, _| { let n = expect_int(th, a[0])?; let i = io_of(th, s)?; let _ = i.flush(); if unsafe { sys::ftruncate(i.fd, n) } < 0 { return Err(sys_err(th, sys::errno(), "")); } Ok(fix(0)) });
    def(fc, "flock", 1, |th, s, a, _| {
        let op = expect_int(th, a[0])? as i32;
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
        let id = |th: &mut Thread, v: Value| -> R<u32> { if v.is_nil() { Ok(u32::MAX) } else { Ok(expect_int(th, v)? as u32) } };
        let (u, g) = (id(th, a[0])?, id(th, a[1])?);
        let fd = io_of(th, s)?.fd;
        if unsafe { fchown(fd, u, g) } < 0 {
            return Err(sys_err(th, sys::errno(), ""));
        }
        Ok(fix(0))
    });
    def(fc, "chmod", 1, |th, s, a, _| { let m = expect_int(th, a[0])? as u32; let fd = io_of(th, s)?.fd; unsafe { sys::fchmod(fd, m) }; Ok(fix(0)) });
    def(fc, "lstat", 0, |th, s, _, _| { let p = io_of(th, s)?.path.clone().unwrap_or_default(); match sys::stat_path(&p, false) { Ok(x) => Ok(stat_new(x)), Err(e) => Err(sys_err(th, e, &p)) } });
    for (n, which) in [("mtime", 0), ("atime", 1), ("ctime", 2), ("birthtime", 2)] {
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
    def_s(fc, "readable?", 1, |th, _, a, _| { let p = path_arg(th, a[0])?; Ok(bool_v(access_ok(&p, 4))) });
    def_s(fc, "writable?", 1, |th, _, a, _| { let p = path_arg(th, a[0])?; Ok(bool_v(access_ok(&p, 2))) });
    def_s(fc, "executable?", 1, |th, _, a, _| { let p = path_arg(th, a[0])?; Ok(bool_v(access_ok(&p, 1))) });
    def_s(fc, "readable_real?", 1, |th, _, a, _| { let p = path_arg(th, a[0])?; Ok(bool_v(access_ok(&p, 4))) });
    def_s(fc, "writable_real?", 1, |th, _, a, _| { let p = path_arg(th, a[0])?; Ok(bool_v(access_ok(&p, 2))) });
    def_s(fc, "executable_real?", 1, |th, _, a, _| { let p = path_arg(th, a[0])?; Ok(bool_v(access_ok(&p, 1))) });
    def_s(fc, "world_readable?", 1, |th, _, a, _| { Ok(match stat_of(th, a[0], true)? { Ok(s) if s.mode & 0o004 != 0 => fix((s.mode & 0o777) as i64), _ => Value::NIL }) });
    def_s(fc, "world_writable?", 1, |th, _, a, _| { Ok(match stat_of(th, a[0], true)? { Ok(s) if s.mode & 0o002 != 0 => fix((s.mode & 0o777) as i64), _ => Value::NIL }) });
    macro_rules! pred_fns {
        ($($i:literal),*) => { [$( ((|th, _, a, _| { let (n, p) = PREDS[$i]; Ok(bool_v(stat_of(th, a[0], n != "symlink?")?.is_ok_and(|s| p(&s)))) }) as RFn, (|_, s, _, _| Ok(bool_v((PREDS[$i].1)(&st(s))))) as RFn) ),*] };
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
    def_s(fc, "stat", 1, |th, _, a, _| { let x = stat_or_raise(th, a[0], true, "rb_file_s_stat")?; Ok(stat_new(x)) });
    def_s(fc, "lstat", 1, |th, _, a, _| { let x = stat_or_raise(th, a[0], false, "rb_file_s_lstat")?; Ok(stat_new(x)) });
    def_s(fc, "mtime", 1, |th, _, a, _| { let x = stat_or_raise(th, a[0], true, "rb_file_s_mtime")?; Ok(time_of(x.mtime, x.mtime_ns)) });
    def_s(fc, "atime", 1, |th, _, a, _| { let x = stat_or_raise(th, a[0], true, "rb_file_s_atime")?; Ok(time_of(x.atime, x.atime_ns)) });
    def_s(fc, "ctime", 1, |th, _, a, _| { let x = stat_or_raise(th, a[0], true, "rb_file_s_ctime")?; Ok(time_of(x.ctime, x.ctime_ns)) });
    def_s(fc, "birthtime", 1, |th, _, a, _| { let x = stat_or_raise(th, a[0], true, "rb_file_s_birthtime")?; Ok(time_of(x.ctime, x.ctime_ns)) });
    def_s(fc, "identical?", 2, |th, _, a, _| { let x = stat_of(th, a[0], true)?; let y = stat_of(th, a[1], true)?; Ok(bool_v(matches!((x, y), (Ok(x), Ok(y)) if x.dev == y.dev && x.ino == y.ino))) });
    def_s(fc, "split", 1, |th, _, a, _| { let p = path_arg(th, a[0])?; Ok(ary_new(vec![path_ret(a[0], dirname(&p)), path_ret(a[0], basename(&p))])) });
    def_s(fc, "realpath", -1, |th, _, a, _| { let mut p = path_arg(th, a[0])?; if let Some(&d) = a.get(1) { if !d.is_nil() && !p.starts_with('/') { let d = path_arg(th, d)?; p = format!("{}/{}", d, p); } } match jdruby_runtime::vfs::canonicalize(&p) { Ok(r) => Ok(path_ret(a[0], r.to_string_lossy().into_owned())), Err(e) => Err(crate::exception::raise_errno_at(th, errno_of(&e), "rb_check_realpath_internal", &p)) } });
    def_s(fc, "realdirpath", -1, |th, _, a, _| {
        let mut p = path_arg(th, a[0])?;
        if let Some(&d) = a.get(1) { if !d.is_nil() && !p.starts_with('/') { let d = path_arg(th, d)?; p = format!("{}/{}", d, p); } }
        let abs = absolute(&p, None);
        match jdruby_runtime::vfs::canonicalize(&abs) {
            Ok(r) => Ok(path_ret(a[0], r.to_string_lossy().into_owned())),
            Err(_) => { let d = dirname(&abs); match jdruby_runtime::vfs::canonicalize(&d) { Ok(r) => Ok(str_from(format!("{}/{}", r.to_string_lossy().trim_end_matches('/'), basename(&abs)))), Err(e) => Err(crate::exception::raise_errno_at(th, errno_of(&e), "rb_check_realpath_internal", &d)) } }
        }
    });
    def_s(fc, "symlink", 2, |th, _, a, _| { let (x, y) = (path_arg(th, a[0])?, path_arg(th, a[1])?); if let Err(e) = std::os::unix::fs::symlink(&x, &y) { return Err(crate::exception::raise_errno_at(th, errno_of(&e), "rb_file_s_symlink", &format!("({}, {})", x, y))); } Ok(fix(0)) });
    def_s(fc, "link", 2, |th, _, a, _| { let (x, y) = (path_arg(th, a[0])?, path_arg(th, a[1])?); if let Err(e) = std::fs::hard_link(&x, &y) { return Err(crate::exception::raise_errno_at(th, errno_of(&e), "rb_file_s_link", &format!("({}, {})", x, y))); } Ok(fix(0)) });
    def_s(fc, "readlink", 1, |th, _, a, _| { let p = path_arg(th, a[0])?; match std::fs::read_link(&p) { Ok(r) => Ok(str_from(r.to_string_lossy())), Err(e) => Err(crate::exception::raise_errno_at(th, errno_of(&e), "rb_readlink", &p)) } });
    def_s(fc, "chmod", -1, |th, _, a, _| { let m = expect_int(th, a[0])? as u32; for &x in &a[1..] { let p = path_arg(th, x)?; let c = sys::cstr(&p); if unsafe { sys::chmod(c.as_ptr(), m) } < 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "apply2files", &p)); } } Ok(usz(a.len() - 1)) });
    def_s(fc, "lchmod", -1, |th, _, a, _| { Ok(usz(a.len().saturating_sub(1))).and_then(|v| { let _ = th; Ok(v) }) });
    def_s(fc, "chown", -1, |th, _, a, _| { let u = if a[0].is_nil() { u32::MAX } else { expect_int(th, a[0])? as u32 }; let g = if a[1].is_nil() { u32::MAX } else { expect_int(th, a[1])? as u32 }; for &x in &a[2..] { let p = path_arg(th, x)?; let c = sys::cstr(&p); if unsafe { sys::chown(c.as_ptr(), u, g) } < 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "apply2files", &p)); } } Ok(usz(a.len() - 2)) });
    def_s(fc, "lchown", -1, |_, _, a, _| Ok(usz(a.len().saturating_sub(2))));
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
        for &x in &a[2..] { let p = path_arg(th, x)?; let c = sys::cstr(&p); let ts = [at[0], at[1], mt[0], mt[1]]; if unsafe { sys::utimensat(-100, c.as_ptr(), &ts, flags) } < 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "apply2files", &p)); } }
        Ok(usz(a.len() - 2))
    }
    def_s(fc, "utime", -1, |th, _, a, _| f_utime(th, a, 0));
    // File.lutime: the link itself (utimensat AT_SYMLINK_NOFOLLOW)
    def_s(fc, "lutime", -1, |th, _, a, _| f_utime(th, a, 0x100));
    def_s(fc, "truncate", 2, |th, _, a, _| { let p = path_arg(th, a[0])?; let n = expect_int(th, a[1])?; let c = sys::cstr(&p); if unsafe { sys::truncate(c.as_ptr(), n) } < 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "rb_file_s_truncate", &p)); } Ok(fix(0)) });
    def_s(fc, "umask", -1, |th, _, a, _| { check_args(th, a, 0, 1)?; if a.is_empty() { let m = unsafe { sys::umask(0o022) }; unsafe { sys::umask(m) }; return Ok(fix(m as i64)); } let m = expect_int(th, a[0])? as u32; Ok(fix(unsafe { sys::umask(m) } as i64)) });
    def_s(fc, "mkfifo", -1, |th, _, a, _| { let p = path_arg(th, a[0])?; let m = if a.len() > 1 { expect_int(th, a[1])? as u32 } else { 0o666 }; let c = sys::cstr(&p); if unsafe { sys::mkfifo(c.as_ptr(), m) } < 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "rb_file_s_mkfifo", &p)); } Ok(fix(0)) });
    def_s(fc, "fnmatch", -1, |th, _, a, _| { check_args(th, a, 2, 3)?; let p = expect_str(th, a[0])?; let pb = str_bytes(p).to_vec(); let sv = path_arg(th, a[1])?; let fl = if a.len() > 2 { expect_int(th, a[2])? } else { 0 }; Ok(bool_v(fnmatch(&pb, sv.as_bytes(), fl))) });
    def_alias(fs, "fnmatch?", "fnmatch");
    def_s(fc, "basename", -1, |th, _, a, _| {
        check_args(th, a, 1, 2)?;
        let p = path_arg(th, a[0])?;
        let mut b = basename(&p);
        if a.len() > 1 {
            let suf = expect_string(th, a[1])?;
            if suf == ".*" {
                let e = extname(&b);
                b.truncate(b.len() - e.len());
            } else if b.ends_with(&suf) && b != suf {
                b.truncate(b.len() - suf.len());
            }
        }
        Ok(path_ret(a[0], b))
    });
    def_s(fc, "dirname", -1, |th, _, a, _| { check_args(th, a, 1, 2)?; let p = path_arg(th, a[0])?; let n = if a.len() > 1 { let n = expect_int(th, a[1])?; if n < 0 { return Err(th.arg_error(format!("negative level: {}", n))); } n as usize } else { 1 }; Ok(path_ret(a[0], dirname_n(&p, n))) });
    def_s(fc, "extname", 1, |th, _, a, _| { let p = path_arg(th, a[0])?; Ok(path_ret(a[0], extname(&p))) });
    def_s(fc, "join", -1, |th, _, a, _| { let s = f_join(th, a, 0)?; let src = a.iter().copied().find(|v| is_string(*v)).unwrap_or(Value::NIL); Ok(path_ret(src, s)) });
    def_s(fc, "expand_path", -1, |th, _, a, _| { check_args(th, a, 1, 2)?; let p = path_arg(th, a[0])?; let b = if a.len() > 1 && !a[1].is_nil() { Some(path_arg(th, a[1])?) } else { None }; Ok(path_ret(a[0], expand_path_th(th, &p, b.as_deref())?)) });
    def_s(fc, "absolute_path", -1, |th, _, a, _| { check_args(th, a, 1, 2)?; let p = path_arg(th, a[0])?; let b = if a.len() > 1 && !a[1].is_nil() { Some(path_arg(th, a[1])?) } else { None }; Ok(path_ret(a[0], absolute(&p, b.as_deref()))) });
    def_s(fc, "absolute_path?", 1, |th, _, a, _| { let p = path_arg(th, a[0])?; Ok(bool_v(p.starts_with('/'))) });
    def_s(fc, "path", 1, |th, _, a, _| { let p = path_arg(th, a[0])?; Ok(path_ret(a[0], p)) });
    def_s(fc, "delete", -1, |th, _, a, _| { for &x in a { let p = path_arg(th, x)?; if let Err(e) = std::fs::remove_file(&p) { return Err(crate::exception::raise_errno_at(th, errno_of(&e), "apply2files", &p)); } } Ok(usz(a.len())) });
    def_alias(fs, "unlink", "delete");
    def_s(fc, "rename", 2, |th, _, a, _| { let (x, y) = (path_arg(th, a[0])?, path_arg(th, a[1])?); match std::fs::rename(&x, &y) { Ok(()) => Ok(fix(0)), Err(e) => Err(crate::exception::raise_errno_at(th, errno_of(&e), "rb_file_s_rename", &format!("({}, {})", x, y))) } });
    // File::Stat
    include_module(main_thread(), stc, c.comparable).ok();
    def_private(stc, "initialize", 1, |th, s, a, _| { let x = stat_or_raise(th, a[0], true, "rb_file_s_stat")?; if let Some(p) = typed::<Stat>(s) { p.0 = x; } Ok(Value::NIL) });
    cdata(stc).alloc = Some(|_, c| Ok(typed_new(c, Kind::Struct, Box::new(Stat(sys::stat_t::default())))));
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
        ("birthtime", |_, s, _, _| { let x = st(s); Ok(time_of(x.ctime, x.ctime_ns)) }),
        ("ftype", |_, s, _, _| Ok(str_from(ftype(st(s).mode)))),
        ("readable?", |_, s, _, _| { let x = st(s); let me = unsafe { sys::geteuid() }; Ok(bool_v(me == 0 || if x.uid == me { x.mode & 0o400 != 0 } else { x.mode & 0o044 != 0 })) }),
        ("writable?", |_, s, _, _| { let x = st(s); let me = unsafe { sys::geteuid() }; Ok(bool_v(me == 0 || if x.uid == me { x.mode & 0o200 != 0 } else { x.mode & 0o022 != 0 })) }),
        ("executable?", |_, s, _, _| { let x = st(s); let me = unsafe { sys::geteuid() }; Ok(bool_v(if me == 0 { x.mode & 0o111 != 0 } else if x.uid == me { x.mode & 0o100 != 0 } else { x.mode & 0o011 != 0 })) }),
        // the real-uid/gid forms (rb_stat_r_real & co): owner, then group, then other bits
        ("readable_real?", |_, s, _, _| { let x = st(s); let (u, g) = unsafe { (sys::getuid(), sys::getgid()) }; Ok(bool_v(u == 0 || if x.uid == u { x.mode & 0o400 != 0 } else if x.gid == g { x.mode & 0o040 != 0 } else { x.mode & 0o004 != 0 })) }),
        ("writable_real?", |_, s, _, _| { let x = st(s); let (u, g) = unsafe { (sys::getuid(), sys::getgid()) }; Ok(bool_v(u == 0 || if x.uid == u { x.mode & 0o200 != 0 } else if x.gid == g { x.mode & 0o020 != 0 } else { x.mode & 0o002 != 0 })) }),
        ("executable_real?", |_, s, _, _| { let x = st(s); let (u, g) = unsafe { (sys::getuid(), sys::getgid()) }; Ok(bool_v(if u == 0 { x.mode & 0o111 != 0 || x.mode & 0o170000 == 0o040000 } else if x.uid == u { x.mode & 0o100 != 0 } else if x.gid == g { x.mode & 0o010 != 0 } else { x.mode & 0o001 != 0 })) }),
        // glibc gnu_dev_major / gnu_dev_minor
        ("rdev_major", |_, s, _, _| { let d = st(s).rdev as u64; Ok(int_from_i128((((d >> 32) & 0xffff_f000) | ((d >> 8) & 0xfff)) as i128)) }),
        ("rdev_minor", |_, s, _, _| { let d = st(s).rdev as u64; Ok(int_from_i128((((d >> 12) & 0xffff_ff00) | (d & 0xff)) as i128)) }),
        ("world_readable?", |_, s, _, _| { let x = st(s); Ok(if x.mode & 0o004 != 0 { fix((x.mode & 0o777) as i64) } else { Value::NIL }) }),
        ("world_writable?", |_, s, _, _| { let x = st(s); Ok(if x.mode & 0o002 != 0 { fix((x.mode & 0o777) as i64) } else { Value::NIL }) }),
        ("<=>", |_, s, a, _| { if typed::<Stat>(a[0]).is_none() { return Ok(Value::NIL); } let (x, y) = (st(s), st(a[0])); Ok(fix(((x.mtime, x.mtime_ns).cmp(&(y.mtime, y.mtime_ns))) as i64)) }),
        ("inspect", |_, s, _, _| { let x = st(s); Ok(str_from(format!("#<File::Stat dev=0x{:x}, ino={}, mode=0{:o}, nlink={}, uid={}, gid={}, size={}>", x.dev, x.ino, x.mode, x.nlink, x.uid, x.gid, x.size))) }),
    ] {
        def(stc, n, 0.max(if n == "<=>" { 1 } else { 0 }), f);
    }
    // Dir
    def_s(dc, "new", -1, |th, c, a, _| { let (a, _kw) = kwargs(th, a); let p = path_arg(th, a[0])?; dir_open(th, c, &p) });
    def_s(dc, "open", -1, |th, c, a, b| { let (a, _kw) = kwargs(th, a); let p = path_arg(th, a[0])?; let d = dir_open(th, c, &p)?; if b.is_nil() { return Ok(d); } let _g = root_scope(); root(d); let r = yield1(th, b, d); if let Some(i) = io(d) { i.closed = true; } r });
    def(dc, "read", 0, |th, s, _, _| { let d = dir_state(th, s)?; if d.1 < d.0.len() { d.1 += 1; Ok(str_from(&d.0[d.1 - 1])) } else { Ok(Value::NIL) } });
    def(dc, "each", 0, |th, s, _, b| { need_block!(th, b, s, "each", &[]); loop { let d = dir_state(th, s)?; if d.1 >= d.0.len() { break; } d.1 += 1; let n = str_from(&d.0[d.1 - 1]); yield1(th, b, n)?; } Ok(s) });
    def(dc, "children", 0, |th, s, _, _| { let d = dir_state(th, s)?; Ok(str_list(d.0.iter().filter(|n| *n != "." && *n != "..").cloned().collect())) });
    def(dc, "each_child", 0, |th, s, _, b| { need_block!(th, b, s, "each_child", &[]); let d = dir_state(th, s)?; let names: Vec<String> = d.0.iter().filter(|n| *n != "." && *n != "..").cloned().collect(); for n in names { yield1(th, b, str_from(n))?; } Ok(s) });
    def(dc, "entries", 0, |th, s, _, _| { let d = dir_state(th, s)?; Ok(str_list(d.0.clone())) });
    def(dc, "tell", 0, |th, s, _, _| Ok(usz(dir_state(th, s)?.1)));
    def(dc, "pos", 0, |th, s, _, _| Ok(usz(dir_state(th, s)?.1)));
    def(dc, "rewind", 0, |th, s, _, _| { dir_state(th, s)?.1 = 0; Ok(s) });
    def(dc, "close", 0, |_, s, _, _| { if let Some(i) = io(s) { i.closed = true; if i.fd >= 0 { unsafe { sys::close(i.fd) }; i.fd = -1; } } Ok(Value::NIL) });
    def(dc, "path", 0, |_, s, _, _| Ok(io(s).and_then(|i| i.path.clone()).map_or(Value::NIL, str_from)));
    def(dc, "to_path", 0, |_, s, _, _| Ok(io(s).and_then(|i| i.path.clone()).map_or(Value::NIL, str_from)));
    // Dir#fileno: a directory fd opened on first use (closed by Dir#close)
    def(dc, "fileno", 0, |th, s, _, _| { dir_state(th, s)?; let i = io(s).unwrap(); if i.fd < 0 { let p = i.path.clone().unwrap_or_default(); let c = sys::cstr(&p); let fd = unsafe { sys::open(c.as_ptr(), sys::O_RDONLY | sys::O_DIRECTORY | sys::O_CLOEXEC) }; if fd < 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "dir_fileno", &p)); } i.fd = fd; } Ok(fix(i.fd as i64)) });
    def(dc, "inspect", 0, |_, s, _, _| Ok(str_from(format!("#<Dir:{}>", io(s).and_then(|i| i.path.clone()).unwrap_or_default()))));
    def(dc, "chdir", 0, |th, s, _, b| { let p = io(s).and_then(|i| i.path.clone()).unwrap_or_default(); let dcls = vm().c.dir; call_blk(th, dcls, intern("chdir"), &[str_from(p)], b) });
    let cwd = || std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    let _ = cwd;
    def_s(dc, "pwd", 0, |_, _, _, _| Ok(str_from(std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default())));
    def_s(dc, "getwd", 0, |_, _, _, _| Ok(str_from(std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default())));
    def_s(dc, "exist?", 1, |th, _, a, _| bool_path(th, a, |p| p.to_str().and_then(jdruby_runtime::vfs::kind).unwrap_or_else(|| p.is_dir())));
    def_s(dc, "empty?", 1, |th, _, a, _| bool_path(th, a, |p| if let Some(v) = p.to_str().and_then(jdruby_runtime::vfs::read_dir) { v.is_empty() } else { std::fs::read_dir(p).is_ok_and(|mut d| d.next().is_none()) }));
    for n in ["delete", "unlink", "rmdir"] {
        def_s(dc, n, 1, |th, _, a, _| { let p = path_arg(th, a[0])?; match std::fs::remove_dir(&p) { Ok(()) => Ok(fix(0)), Err(e) => Err(crate::exception::raise_errno_at(th, errno_of(&e), "dir_s_rmdir", &p)) } });
    }
    def_s(dc, "home", -1, |th, _, a, _| { let u = if a.is_empty() || a[0].is_nil() { String::new() } else { expect_string(th, a[0])? }; Ok(str_from(home_of(th, &u)?)) });
    def_s(dc, "mkdir", -1, |th, _, a, _| { check_args(th, a, 1, 2)?; let p = path_arg(th, a[0])?; let mode = if a.len() > 1 { expect_int(th, a[1])? as u32 } else { 0o777 }; use std::os::unix::fs::DirBuilderExt; match std::fs::DirBuilder::new().mode(mode).create(&p) { Ok(()) => Ok(fix(0)), Err(e) => Err(crate::exception::raise_errno_at(th, errno_of(&e), "dir_s_mkdir", &p)) } });
    // Dir.fchdir(fd) [{ ... }]: fchdir(2); with a block the old cwd comes back afterwards
    def_s(dc, "fchdir", 1, |th, _, a, b| {
        let fd = expect_int(th, a[0])? as i32;
        let old = std::env::current_dir().ok();
        if unsafe { sys::fchdir(fd) } < 0 {
            return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "fchdir"));
        }
        if b.truthy() {
            let r = yield_(th, b, &[]);
            if let Some(o) = old {
                let _ = std::env::set_current_dir(o);
            }
            return r;
        }
        Ok(fix(0))
    });
    def(dc, "seek", 1, |th, s, a, _| { let n = expect_int(th, a[0])?; dir_state(th, s)?.1 = n.max(0) as usize; Ok(s) });
    def(dc, "pos=", 1, |th, s, a, _| { let n = expect_int(th, a[0])?; dir_state(th, s)?.1 = n.max(0) as usize; Ok(a[0]) });
    def_s(dc, "chdir", -1, |th, _, a, b| {
        let p = if a.is_empty() { std::env::var("HOME").unwrap_or_default() } else { path_arg(th, a[0])? };
        let old = std::env::current_dir().ok();
        if let Err(e) = std::env::set_current_dir(&p) {
            return Err(crate::exception::raise_errno_at(th, errno_of(&e), "dir_s_chdir", &p));
        }
        if b.truthy() {
            let r = yield1(th, b, str_from(&p));
            if let Some(o) = old {
                let _ = std::env::set_current_dir(o);
            }
            return r;
        }
        Ok(fix(0))
    });
    def_s(dc, "children", -1, |th, _, a, _| { let (a, _kw) = kwargs(th, a); let p = path_arg(th, a[0])?; Ok(str_list(entries(th, &p, false)?)) });
    def_s(dc, "entries", -1, |th, _, a, _| { let (a, _kw) = kwargs(th, a); let p = path_arg(th, a[0])?; Ok(str_list(entries(th, &p, true)?)) });
    def_s(dc, "each_child", -1, |th, c, a, b| { if b.is_nil() { return enum_for(th, c, "each_child", a); } let (a, _kw) = kwargs(th, a); let p = path_arg(th, a[0])?; for n in entries(th, &p, false)? { yield1(th, b, str_from(n))?; } Ok(Value::NIL) });
    def_s(dc, "foreach", -1, |th, c, a, b| { if b.is_nil() { return enum_for(th, c, "foreach", a); } let (a, _kw) = kwargs(th, a); let p = path_arg(th, a[0])?; for n in entries(th, &p, true)? { yield1(th, b, str_from(n))?; } Ok(Value::NIL) });
    def_s(dc, "glob", -1, |th, _, a, b| {
        let (a, kw) = kwargs(th, a);
        check_args(th, &a, 1, 2)?;
        // CRuby dir_s_glob: flags: wins over the positional flags (which is then ignored)
        let flags = match kw_get(th, kw, "flags")? {
            Some(f) => expect_int(th, f)?,
            None => if a.len() > 1 { expect_int(th, a[1])? } else { 0 },
        };
        let pats = if is_array(a[0]) { ary(a[0]).to_vec() } else { vec![a[0]] };
        dir_glob(th, pats, flags, kw, b, false)
    });
    def_s(dc, "[]", -1, |th, _, a, _| {
        let (a, kw) = kwargs(th, a);
        dir_glob(th, a.to_vec(), 0, kw, Value::NIL, true)
    });
    fn dir_glob(th: &mut Thread, pats: Vec<Value>, flags: i64, kw: Option<Value>, b: Value, aref: bool) -> R {
        let base = match kw_get(th, kw, "base")? { Some(v) if !v.is_nil() => Some(path_arg(th, v)?), _ => None };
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
            let enc = if is_string(p) { str_enc(p) } else { ENC_UTF8 };
            let p = path_arg_raw(th, p)?;
            if p.contains('\0') {
                let _ = aref;
                return Err(th.arg_error("nul-separated glob pattern is deprecated"));
            }
            let mut m = glob(&p, flags, base.as_deref());
            if !sort { m.reverse(); }
            for x in m {
                let v = str_from(x);
                if enc != ENC_UTF8 {
                    set_kbits(v, (kbits(v) & !0xff) | enc);
                }
                ary_push(out, v);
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
    def_s(dc, "tmpdir", 0, |_, _, _, _| Ok(str_from(std::env::var("TMPDIR").ok().filter(|d| std::path::Path::new(d).is_dir()).unwrap_or_else(|| "/tmp".into()))));
}
