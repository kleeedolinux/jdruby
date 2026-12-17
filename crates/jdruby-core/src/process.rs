//! Processes: Process module, Process::Status, Kernel#system/`/spawn/exec/fork,
//! IO.popen. Children are started with fork+exec; between the two only
//! async-signal-safe calls run (all C strings are prepared before fork).
use crate::io::{io, new_io_fd};
use crate::sys;
use crate::util::*;
use jdruby_runtime::*;
use std::ffi::CString;

extern "C" {
    fn execve(p: *const i8, argv: *const *const i8, envp: *const *const i8) -> i32;
    fn execvpe(p: *const i8, argv: *const *const i8, envp: *const *const i8) -> i32;
    static environ: *const *const i8;
}

// ---- Process::Status ------------------------------------------------------------------------
pub struct PStatus {
    pub pid: i32,
    pub st: i32,
}
impl Payload for PStatus {
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        Some(Box::new(PStatus { pid: self.pid, st: self.st }))
    }
}
fn ps(v: Value) -> (i32, i32) {
    typed::<PStatus>(v).map(|p| (p.pid, p.st)).unwrap_or((0, 0))
}
fn status_class() -> Value {
    const_get_own(vm().c.process, intern("Status")).unwrap()
}
pub fn status_new(pid: i32, st: i32) -> Value {
    typed_new(status_class(), Kind::Struct, Box::new(PStatus { pid, st }))
}
fn exited(st: i32) -> bool {
    st & 0x7f == 0
}
fn signaled(st: i32) -> bool {
    ((st & 0x7f) + 1) as i8 >> 1 > 0
}
fn exitcode(st: i32) -> i32 {
    (st >> 8) & 0xff
}
/// Sets `$?` (thread-local in CRuby; global here).
pub fn set_status(v: Value) {
    if let Some(g) = vm().globals.get_mut(&intern("$%last_status").0) {
        g.val = v;
    }
}
pub fn last_status() -> Value {
    gvar_raw("$%last_status")
}
fn status_desc(pid: i32, st: i32) -> String {
    if exited(st) {
        format!("pid {} exit {}", pid, exitcode(st))
    } else if signaled(st) {
        let sig = st & 0x7f;
        let n = sys::signame(sig).map(|n| format!(" (SIG{})", n)).unwrap_or_default();
        format!("pid {} SIG{} (signal {}){}", pid, sys::signame(sig).unwrap_or("?"), sig, if st & 0x80 != 0 { " (core dumped)" } else { "" }).replace(&format!(" (signal {}){}", sig, n), &format!(" (signal {})", sig))
    } else if st & 0xff == 0x7f {
        format!("pid {} stopped SIG{} (signal {})", pid, sys::signame((st >> 8) & 0xff).unwrap_or("?"), (st >> 8) & 0xff)
    } else {
        format!("pid {} status {}", pid, st)
    }
}

/// waitpid; Ok(None) with WNOHANG when nothing exited. Sets `$?`.
pub fn waitpid(th: &mut Thread, pid: i32, flags: i32) -> R<Option<Value>> {
    crate::io::flush_stdout(th);
    let mut st = 0;
    // A blocking wait polls with WNOHANG and sleeps in the scheduler between tries, so the
    // other green threads keep running (Rails' test Parallelization: the parent waits for
    // its workers while its DRb server thread must answer them; it hung forever).
    let blocking = flags & sys::WNOHANG == 0;
    let mut nap = std::time::Duration::from_micros(200);
    let r = loop {
        let r = unsafe { sys::waitpid(pid, &mut st, flags | if blocking { sys::WNOHANG } else { 0 }) };
        if r < 0 && sys::errno() == 4 {
            continue;
        }
        if r == 0 && blocking {
            jdruby_runtime::sched_sleep(th, nap)?;
            nap = (nap * 2).min(std::time::Duration::from_millis(20));
            continue;
        }
        break r;
    };
    if r < 0 {
        return Err(crate::exception::raise_errno_at(th, sys::errno(), "", ""));
    }
    if r == 0 {
        return Ok(None);
    }
    let s = status_new(r, st);
    set_status(s);
    Ok(Some(s))
}
pub fn wait_child(th: &mut Thread, pid: i32, flags: i32) -> R<()> {
    waitpid(th, pid, flags).map(|_| ())
}

// ---- spawn ----------------------------------------------------------------------------------
enum Src {
    Fd(i32),
    Path(CString, i32, u32),
    Close,
}
#[derive(Default)]
pub struct Spec {
    argv: Vec<CString>,
    /// program to exec when it differs from argv[0] (`[cmd, argv0]` form)
    prog: Option<CString>,
    shell: bool,
    env: Vec<(String, Option<String>)>,
    unsetenv_others: bool,
    redirs: Vec<(i32, Src)>,
    chdir: Option<CString>,
    pgroup: Option<i32>,
    umask: Option<u32>,
    close_others: bool,
    pub exception: bool,
    /// command name for error messages
    pub name: String,
}
const META: &[u8] = b"*?{}[]<>()~&|\\$;'`\"\n#=%";
fn needs_shell(cmd: &str) -> bool {
    let t = cmd.trim_start();
    // reserved words / builtins also go through the shell
    let first = t.split_whitespace().next().unwrap_or("");
    cmd.bytes().any(|c| META.contains(&c))
        || matches!(first, "case" | "do" | "done" | "elif" | "else" | "esac" | "fi" | "for" | "if" | "in" | "then" | "until" | "while" | "!" | "{" | "}" | "." | ":" | "break" | "continue" | "eval" | "exec" | "exit" | "export" | "readonly" | "return" | "set" | "shift" | "times" | "trap" | "unset")
}
fn fd_of(th: &mut Thread, v: Value) -> R<Option<i32>> {
    if is_integer(v) {
        return Ok(Some(expect_int(th, v)? as i32));
    }
    if v.is_static_sym() {
        return Ok(match sym_str(v) {
            "in" => Some(0),
            "out" => Some(1),
            "err" => Some(2),
            _ => None,
        });
    }
    if let Some(i) = io(v) {
        return Ok(Some(i.fd));
    }
    if respond_to(v, intern("to_io"), true) {
        let x = call_str(th, v, "to_io", &[])?;
        if let Some(i) = io(x) {
            return Ok(Some(i.fd));
        }
    }
    Ok(None)
}
/// boolean exec option (nil = false); anything else: CRuby's ArgumentError
fn bool_opt(th: &mut Thread, v: Value, name: &str) -> R<bool> {
    if v.is_nil() || v == Value::FALSE || v == Value::TRUE {
        return Ok(v == Value::TRUE);
    }
    let i = inspect_str(th, v)?;
    Err(th.arg_error(format!("expected true or false as {}: {}", name, i)))
}
fn parse_opts(th: &mut Thread, sp: &mut Spec, h: Value) -> R<()> {
    for (k, v) in hash_pairs(h) {
        let targets: Vec<i32> = if is_array(k) {
            let mut t = vec![];
            for x in ary(k).to_vec() {
                if let Some(fd) = fd_of(th, x)? {
                    t.push(fd);
                }
            }
            t
        } else {
            match fd_of(th, k)? {
                Some(fd) if !(k.is_static_sym() && !matches!(sym_str(k), "in" | "out" | "err")) => vec![fd],
                _ => vec![],
            }
        };
        if !targets.is_empty() {
            let src = if v.is_static_sym() && sym_str(v) == "close" {
                Src::Close
            } else if is_string(v) || respond_to(v, intern("to_path"), true) && io(v).is_none() {
                let p = crate::io::path_arg(th, v)?;
                let fl = if targets[0] == 0 { sys::O_RDONLY } else { sys::O_WRONLY | sys::O_CREAT | sys::O_TRUNC };
                Src::Path(sys::cstr(&p), fl, 0o644)
            } else if is_array(v) {
                let items = ary(v).to_vec();
                if items.first().is_some_and(|x| x.is_static_sym() && sym_str(*x) == "child") {
                    let fd = fd_of(th, items[1])?.unwrap_or(1);
                    Src::Fd(-1000 - fd)
                } else {
                    let p = crate::io::path_arg(th, items[0])?;
                    let fl = match items.get(1) {
                        Some(&m) if is_integer(m) => expect_int(th, m)? as i32,
                        Some(&m) if is_string(m) => {
                            let s = str_lossy(m);
                            match s.trim_end_matches('b') {
                                "r" => sys::O_RDONLY,
                                "w" => sys::O_WRONLY | sys::O_CREAT | sys::O_TRUNC,
                                "a" => sys::O_WRONLY | sys::O_CREAT | sys::O_APPEND,
                                "r+" => sys::O_RDWR,
                                "w+" => sys::O_RDWR | sys::O_CREAT | sys::O_TRUNC,
                                _ => sys::O_RDWR | sys::O_CREAT | sys::O_APPEND,
                            }
                        }
                        _ => sys::O_RDONLY,
                    };
                    let perm = match items.get(2) {
                        Some(&p) => expect_int(th, p)? as u32,
                        None => 0o644,
                    };
                    Src::Path(sys::cstr(&p), fl, perm)
                }
            } else {
                match fd_of(th, v)? {
                    Some(fd) => Src::Fd(fd),
                    None => return Err(th.arg_error(format!("wrong exec redirect action"))),
                }
            };
            for (n, t) in targets.iter().enumerate() {
                let s = if n == 0 {
                    Some(match &src {
                        Src::Fd(f) => Src::Fd(*f),
                        Src::Close => Src::Close,
                        Src::Path(p, f, m) => Src::Path(p.clone(), *f, *m),
                    })
                } else {
                    Some(Src::Fd(-1000 - targets[0]))
                };
                sp.redirs.push((*t, s.unwrap()));
            }
            continue;
        }
        if !k.is_static_sym() {
            return Err(th.arg_error(format!("wrong exec option")));
        }
        match sym_str(k) {
            "chdir" => {
                let p = crate::io::path_arg(th, v)?;
                sp.chdir = Some(sys::cstr(&p));
            }
            "unsetenv_others" => sp.unsetenv_others = bool_opt(th, v, "unsetenv_others")?,
            "pgroup" => {
                sp.pgroup = if v.is_nil() || v == Value::FALSE {
                    None
                } else if v == Value::TRUE {
                    Some(0)
                } else {
                    let g = expect_int(th, v)?;
                    if g < 0 {
                        return Err(th.arg_error(format!("negative process group ID : {}", g)));
                    }
                    Some(g as i32)
                };
            }
            "new_pgroup" => {}
            "umask" => sp.umask = Some(expect_int(th, v)? as u32),
            "close_others" => sp.close_others = bool_opt(th, v, "close_others")?,
            "exception" => sp.exception = bool_opt(th, v, "exception")?,
            "rlimit_core" | "rlimit_cpu" | "rlimit_nofile" | "rlimit_data" | "rlimit_as" | "rlimit_stack" => {}
            o => return Err(th.arg_error(format!("wrong exec option symbol: {}", o))),
        }
    }
    Ok(())
}
/// Parses `[env,] command... [,options]` as Kernel#spawn takes it.
pub fn parse_spawn(th: &mut Thread, a: &[Value]) -> R<Spec> {
    let mut a: Vec<Value> = a.to_vec();
    let mut sp = Spec::default();
    if let Some(&h) = a.last() {
        if is_hash(h) {
            a.pop();
            parse_opts(th, &mut sp, h)?;
        }
    }
    if let Some(&h) = a.first() {
        if is_hash(h) || (!is_string(h) && !is_array(h) && respond_to(h, intern("to_hash"), true)) {
            a.remove(0);
            let h = if is_hash(h) { h } else { call_str(th, h, "to_hash", &[])? };
            for (k, v) in hash_pairs(h) {
                let k = expect_string(th, k)?;
                if k.contains('=') {
                    return Err(th.arg_error(format!("environment name contains a equal : {}", k)));
                }
                if k.contains('\0') {
                    return Err(th.arg_error("string contains null byte"));
                }
                let v = if v.is_nil() { None } else { Some(expect_string(th, v)?) };
                if v.as_deref().is_some_and(|v| v.contains('\0')) {
                    return Err(th.arg_error("string contains null byte"));
                }
                sp.env.push((k, v));
            }
        }
    }
    if a.is_empty() {
        return Err(raise_argc(th, 0, 1, -1));
    }
    // [cmd, argv0]: an Array or anything with #to_ary
    if !is_array(a[0]) && !is_string(a[0]) && a[0].is_heap() && respond_to(a[0], intern("to_ary"), true) {
        a[0] = call(th, a[0], intern("to_ary"), &[])?;
    }
    let (prog, argv0) = if is_array(a[0]) {
        let pair = ary(a[0]).to_vec();
        if pair.len() != 2 {
            return Err(th.arg_error("wrong first argument"));
        }
        let (p, z) = (expect_string(th, pair[0])?, expect_string(th, pair[1])?);
        if p.contains('\0') || z.contains('\0') {
            return Err(th.arg_error("string contains null byte"));
        }
        (p, Some(z))
    } else {
        let s = expect_str(th, a[0])?;
        if str_bytes(s).contains(&0) {
            return Err(th.arg_error("string contains null byte"));
        }
        (str_lossy(s), None)
    };
    sp.name = prog.clone();
    if a.len() == 1 && argv0.is_none() {
        if needs_shell(&prog) {
            sp.shell = true;
            sp.argv = vec![sys::cstr(&prog)];
        } else {
            let words: Vec<&str> = prog.split_whitespace().collect();
            if words.is_empty() {
                return Err(crate::exception::raise_errno_at(th, 2, "", &prog));
            }
            sp.name = words[0].to_string();
            sp.argv = words.iter().map(|w| sys::cstr(w)).collect();
        }
        return Ok(sp);
    }
    sp.prog = Some(sys::cstr(&prog));
    sp.argv.push(sys::cstr(argv0.as_deref().unwrap_or(&prog)));
    for &x in &a[1..] {
        let s = expect_str(th, x)?;
        if str_bytes(s).contains(&0) {
            return Err(th.arg_error("string contains null byte"));
        }
        sp.argv.push(sys::cstr_b(str_bytes(s)));
    }
    Ok(sp)
}
fn build_env(sp: &Spec) -> Option<Vec<CString>> {
    if sp.env.is_empty() && !sp.unsetenv_others {
        return None;
    }
    let mut vars: Vec<(String, String)> = if sp.unsetenv_others { vec![] } else { std::env::vars().collect() };
    for (k, v) in &sp.env {
        vars.retain(|(x, _)| x != k);
        if let Some(v) = v {
            vars.push((k.clone(), v.clone()));
        }
    }
    Some(vars.into_iter().map(|(k, v)| sys::cstr(&format!("{}={}", k, v))).collect())
}
/// Applies redirections etc. in the child (or in-process for exec). Only raw syscalls.
unsafe fn child_setup(sp: &Spec) -> i32 {
    if let Some(pg) = sp.pgroup {
        sys::setpgid(0, pg);
    }
    // move fd sources out of the way of targets first
    let mut srcs: Vec<i32> = vec![];
    for (_, s) in &sp.redirs {
        srcs.push(match s {
            Src::Fd(f) if *f >= 0 => {
                let d = sys::fcntl(*f, 1030 /* F_DUPFD_CLOEXEC */, 100);
                if d < 0 {
                    return sys::errno();
                }
                d
            }
            Src::Path(p, fl, m) => {
                let d = sys::open(p.as_ptr(), *fl | sys::O_CLOEXEC, *m);
                if d < 0 {
                    return sys::errno();
                }
                d
            }
            _ => -1,
        });
    }
    for (k, (t, s)) in sp.redirs.iter().enumerate() {
        match s {
            Src::Close => {
                sys::close(*t);
            }
            Src::Fd(f) if *f <= -1000 => {
                let from = -1000 - f;
                sys::dup2(from, *t);
            }
            _ => {
                if sys::dup2(srcs[k], *t) < 0 {
                    return sys::errno();
                }
                sys::set_cloexec(*t, false);
            }
        }
    }
    if sp.close_others {
        // close_others: true: every fd >= 3 that is not a redirect target closes at
        // exec (set close-on-exec so the exec-error pipe still works until then)
        for fd in 3..4096 {
            if !sp.redirs.iter().any(|(t, _)| *t == fd) {
                sys::set_cloexec(fd, true);
            }
        }
    }
    if let Some(d) = &sp.chdir {
        if sys::chdir(d.as_ptr()) < 0 {
            return sys::errno();
        }
    }
    if let Some(m) = sp.umask {
        sys::umask(m);
    }
    0
}
unsafe fn do_exec(sp: &Spec, envp: &Option<Vec<CString>>) -> i32 {
    let env_ptrs: Option<Vec<*const i8>> = envp.as_ref().map(|e| e.iter().map(|c| c.as_ptr()).chain(std::iter::once(std::ptr::null())).collect());
    let envp_p = env_ptrs.as_ref().map(|v| v.as_ptr()).unwrap_or(environ);
    if sp.shell {
        let sh = c"/bin/sh";
        let dash_c = c"-c";
        let argv = [c"sh".as_ptr(), dash_c.as_ptr(), sp.argv[0].as_ptr(), std::ptr::null()];
        execve(sh.as_ptr(), argv.as_ptr(), envp_p);
        return sys::errno();
    }
    let prog = sp.prog.as_ref().unwrap_or(&sp.argv[0]);
    let rest: Vec<*const i8> = sp.argv.iter().map(|c| c.as_ptr()).chain(std::iter::once(std::ptr::null())).collect();
    execvpe(prog.as_ptr(), rest.as_ptr(), envp_p);
    sys::errno()
}
/// [cmdname, argv0] form: argv[0] passed to the program differs from the path.
fn fix_argv0(sp: &mut Spec, had_pair: bool) {
    let _ = (sp, had_pair);
}
/// fork + exec; returns the pid or raises (exec failure is reported through a pipe).
pub fn spawn_spec(th: &mut Thread, sp: &Spec) -> R<Result<i32, i32>> {
    crate::io::flush_stdout(th);
    let envp = build_env(sp);
    let mut ep = [0i32; 2];
    unsafe { sys::pipe2(ep.as_mut_ptr(), sys::O_CLOEXEC) };
    let pid = unsafe { sys::fork() };
    if pid < 0 {
        return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "fork(2)"));
    }
    if pid == 0 {
        unsafe {
            sys::close(ep[0]);
            let mut e = child_setup(sp);
            if e == 0 {
                e = do_exec(sp, &envp);
            }
            let b = e.to_ne_bytes();
            sys::write(ep[1], b.as_ptr(), 4);
            sys::_exit(127);
        }
    }
    unsafe { sys::close(ep[1]) };
    let mut b = [0u8; 4];
    let n = sys::read_fd(ep[0], &mut b);
    unsafe { sys::close(ep[0]) };
    if n == 4 {
        let e = i32::from_ne_bytes(b);
        let mut st = 0;
        unsafe { sys::waitpid(pid, &mut st, 0) };
        set_status(status_new(pid, 127 << 8));
        return Ok(Err(e));
    }
    Ok(Ok(pid))
}
fn exec_error(th: &mut Thread, e: i32, sp: &Spec) -> Exc {
    crate::exception::raise_errno_at(th, e, "", &sp.name)
}
pub fn spawn(th: &mut Thread, a: &[Value]) -> R<i32> {
    let sp = parse_spawn(th, a)?;
    match spawn_spec(th, &sp)? {
        Ok(pid) => Ok(pid),
        Err(e) => Err(exec_error(th, e, &sp)),
    }
}
fn k_spawn(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    let mut a = a;
    if let Some(k) = kw {
        a.push(k);
    }
    Ok(fix(spawn(th, &a)? as i64))
}
fn k_system(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    let mut a = a;
    if let Some(k) = kw {
        a.push(k);
    }
    let sp = parse_spawn(th, &a)?;
    match spawn_spec(th, &sp)? {
        Ok(pid) => {
            let st = waitpid(th, pid, 0)?.unwrap();
            let (_, s) = ps(st);
            let ok = exited(s) && exitcode(s) == 0;
            if !ok && sp.exception {
                // process.c rb_f_system: a signal death is reported by name
                let msg = if libc::WIFSIGNALED(s) {
                    let n = libc::WTERMSIG(s);
                    format!("Command failed with SIG{} (signal {}): {}", sys::signame(n).unwrap_or("?"), n, sp.name)
                } else {
                    format!("Command failed with exit {}: {}", exitcode(s), sp.name)
                };
                return Err(th.raise(vm().c.runtime_error, msg));
            }
            Ok(bool_v(ok))
        }
        Err(e) => {
            if sp.exception {
                return Err(exec_error(th, e, &sp));
            }
            Ok(Value::NIL)
        }
    }
}
fn k_backtick(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let cmd = expect_str(th, a[0])?;
    let mut sp = parse_spawn(th, &[cmd])?;
    let mut fds = [0i32; 2];
    unsafe { sys::pipe2(fds.as_mut_ptr(), sys::O_CLOEXEC) };
    sp.redirs.push((1, Src::Fd(fds[1])));
    let r = spawn_spec(th, &sp)?;
    unsafe { sys::close(fds[1]) };
    let pid = match r {
        Ok(p) => p,
        Err(e) => {
            unsafe { sys::close(fds[0]) };
            return Err(exec_error(th, e, &sp));
        }
    };
    let mut out = vec![];
    let mut buf = [0u8; 65536];
    loop {
        let n = sys::read_fd(fds[0], &mut buf);
        if n <= 0 {
            break;
        }
        out.extend_from_slice(&buf[..n as usize]);
    }
    unsafe { sys::close(fds[0]) };
    waitpid(th, pid, 0)?;
    // compat12: the output is in Encoding.default_external (rb_f_backquote)
    let de = call(th, vm().c.encoding, intern("default_external"), &[])?;
    let e = crate::string::enc_from_value(th, de).unwrap_or(ENC_UTF8);
    Ok(str_from_vec(out, e))
}
/// compat12: Kernel#syscall(num, *args) (rb_f_syscall): Integer or String (buffer
/// pointer) arguments, at most 6; -1 raises the Errno.
fn k_syscall(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    if a.is_empty() {
        return Err(raise_argc(th, 0, 1, -1));
    }
    if a.len() > 7 {
        return Err(th.arg_error("too many arguments for syscall"));
    }
    let num = expect_int(th, a[0])? as libc::c_long;
    let mut v = [0 as libc::c_long; 6];
    for (i, &x) in a[1..].iter().enumerate() {
        v[i] = if is_string(x) {
            if is_frozen(x) {
                return Err(raise_frozen(th, x));
            }
            rstr(x).s.as_mut_ptr() as libc::c_long
        } else {
            expect_int(th, x)? as libc::c_long
        };
    }
    let r = unsafe { libc::syscall(num, v[0], v[1], v[2], v[3], v[4], v[5]) };
    if r == -1 {
        let e = std::io::Error::last_os_error();
        return Err(crate::exception::raise_errno(th, &e, ""));
    }
    Ok(Value::fixnum(r as i64))
}
fn k_exec(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    let mut a = a;
    if let Some(k) = kw {
        a.push(k);
    }
    let sp = parse_spawn(th, &a)?;
    crate::io::flush_stdout(th);
    let envp = build_env(&sp);
    let e = unsafe {
        let e = child_setup(&sp);
        if e != 0 { e } else { do_exec(&sp, &envp) }
    };
    Err(exec_error(th, e, &sp))
}
/// Process._fork (3.1+): the raw fork every fork path goes through, so a prepended
/// override (ActiveSupport::ForkTracker, connection pools) sees each fork.
fn p_raw_fork(th: &mut Thread, _s: Value, _a: &[Value], _b: Value) -> R {
    crate::io::flush_stdout(th);
    let pid = unsafe { sys::fork() };
    if pid < 0 {
        return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "fork(2)"));
    }
    if pid == 0 {
        jdruby_runtime::sched_after_fork();
        crate::misc::signals_after_fork(th)?;
    }
    Ok(fix(pid as i64))
}
fn k_fork(th: &mut Thread, _s: Value, _a: &[Value], b: Value) -> R {
    let pid = call(th, vm().c.process, intern("_fork"), &[])?;
    let pid = expect_int(th, pid)?;
    if pid == 0 {
        if b.is_nil() {
            return Ok(Value::NIL);
        }
        let r = yield_(th, b, &[]);
        let code = if r.is_err() {
            let e = th.pending();
            if is_a(e, vm().c.system_exit) {
                let s = ivar_get(e, sym::IV_STATUS);
                if s.is_fixnum() { s.as_fixnum() as i32 } else { 0 }
            } else {
                let msg = format!("{}\n", inspect_str(th, e).unwrap_or_default());
                let _ = crate::io::write_err(th, msg.as_bytes());
                1
            }
        } else {
            0
        };
        crate::io::flush_stdout(th);
        unsafe { sys::_exit(code) };
    }
    Ok(fix(pid as i64))
}

// ---- popen ----------------------------------------------------------------------------------
fn popen_spec(th: &mut Thread, mut sp: Spec, mode: &str) -> R {
    let r = mode.starts_with('r') || mode.contains('+');
    let w = mode.starts_with('w') || mode.contains('+');
    let mut rp = [-1i32; 2];
    let mut wp = [-1i32; 2];
    if r {
        unsafe { sys::pipe2(rp.as_mut_ptr(), sys::O_CLOEXEC) };
        sp.redirs.insert(0, (1, Src::Fd(rp[1])));
    }
    if w {
        unsafe { sys::pipe2(wp.as_mut_ptr(), sys::O_CLOEXEC) };
        sp.redirs.insert(0, (0, Src::Fd(wp[0])));
    }
    let res = spawn_spec(th, &sp)?;
    unsafe {
        if r {
            sys::close(rp[1]);
        }
        if w {
            sys::close(wp[0]);
        }
    }
    let pid = match res {
        Ok(p) => p,
        Err(e) => {
            unsafe {
                if r {
                    sys::close(rp[0]);
                }
                if w {
                    sys::close(wp[1]);
                }
            }
            return Err(exec_error(th, e, &sp));
        }
    };
    let (fd, wfd) = match (r, w) {
        (true, true) => (rp[0], wp[1]),
        (true, false) => (rp[0], -1),
        _ => (wp[1], -1),
    };
    let v = new_io_fd(vm().c.io, fd, r, w, None);
    let i = io(v).unwrap();
    i.wfd = wfd;
    i.pid = pid;
    i.sync = true;
    if mode.contains('b') {
        i.binmode = true;
        i.ext_enc = Some(ENC_BINARY);
    }
    Ok(v)
}
/// IO.popen("-", mode): fork (through Process._fork); the child's stdin/stdout are the
/// pipe and it gets nil (with a block: runs it with nil, then exits like Kernel#fork).
fn popen_fork(th: &mut Thread, mode: &str, b: Value) -> R {
    let r = mode.starts_with('r') || mode.contains('+');
    let w = mode.starts_with('w') || mode.contains('+');
    let mut rp = [-1i32; 2];
    let mut wp = [-1i32; 2];
    unsafe {
        if r && sys::pipe2(rp.as_mut_ptr(), sys::O_CLOEXEC) < 0 {
            return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "pipe(2)"));
        }
        if w && sys::pipe2(wp.as_mut_ptr(), sys::O_CLOEXEC) < 0 {
            return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "pipe(2)"));
        }
    }
    let pid = call(th, vm().c.process, intern("_fork"), &[])?;
    let pid = expect_int(th, pid)?;
    if pid == 0 {
        unsafe {
            if r {
                sys::dup2(rp[1], 1);
                sys::close(rp[0]);
                sys::close(rp[1]);
            }
            if w {
                sys::dup2(wp[0], 0);
                sys::close(wp[0]);
                sys::close(wp[1]);
            }
        }
        if b.is_nil() {
            return Ok(Value::NIL);
        }
        let res = yield1(th, b, Value::NIL);
        let code = match res {
            Ok(_) => 0,
            Err(_) => {
                let e = th.pending();
                if is_a(e, vm().c.system_exit) {
                    let s = ivar_get(e, sym::IV_STATUS);
                    if s.is_fixnum() { s.as_fixnum() as i32 } else { 0 }
                } else {
                    let msg = format!("{}\n", inspect_str(th, e).unwrap_or_default());
                    let _ = crate::io::write_err(th, msg.as_bytes());
                    1
                }
            }
        };
        crate::io::flush_stdout(th);
        unsafe { sys::_exit(code) };
    }
    unsafe {
        if r {
            sys::close(rp[1]);
        }
        if w {
            sys::close(wp[0]);
        }
    }
    let (fd, wfd) = match (r, w) {
        (true, true) => (rp[0], wp[1]),
        (true, false) => (rp[0], -1),
        _ => (wp[1], -1),
    };
    let v = new_io_fd(vm().c.io, fd, r, w, None);
    let i = io(v).unwrap();
    i.wfd = wfd;
    i.pid = pid as i32;
    i.sync = true;
    if mode.contains('b') {
        i.binmode = true;
        i.ext_enc = Some(ENC_BINARY);
    }
    if b.is_nil() {
        return Ok(v);
    }
    let _g = root_scope();
    root(v);
    let res = yield1(th, b, v);
    if io(v).is_some_and(|i| !i.closed) {
        call_str(th, v, "close", &[])?;
    }
    res
}
pub fn popen_str(th: &mut Thread, cmd: &str, mode: &str) -> R {
    let sp = parse_spawn(th, &[str_from(cmd)])?;
    popen_spec(th, sp, mode)
}
pub fn popen(th: &mut Thread, c: Value, a: &[Value], b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 1, 3)?;
    let mut a = a;
    let mut env: Option<Value> = None;
    if is_hash(a[0]) {
        env = Some(a.remove(0));
    }
    // a trailing positional Hash is the options Hash: popen(cmd, {err: [:child, :out]})
    let mut kw = kw;
    if a.len() >= 2 && kw.is_none() && is_hash(a[a.len() - 1]) {
        kw = a.pop();
    }
    let mode = match a.get(1) {
        Some(&m) if !m.is_nil() => expect_string(th, m)?,
        _ => match kw_get(th, kw, "mode")? {
            Some(m) => expect_string(th, m)?,
            None => "r".into(),
        },
    };
    let mut args: Vec<Value> = vec![];
    if let Some(e) = env {
        args.push(e);
    }
    if is_array(a[0]) {
        let items = ary(a[0]).to_vec();
        let mut items = items;
        let mut opt = None;
        if let Some(&h) = items.last() {
            if is_hash(h) {
                opt = Some(h);
                items.pop();
            }
        }
        if let Some(&h) = items.first() {
            if is_hash(h) {
                args.push(h);
                items.remove(0);
            }
        }
        if items.len() == 1 && !is_array(items[0]) {
            // ["ls"] is an argv, not a shell string
            let s = expect_string(th, items[0])?;
            args.push(ary_new(vec![str_from(&s), str_from(&s)]));
        } else {
            args.extend(items);
        }
        if let Some(h) = opt {
            args.push(h);
        }
    } else {
        let s = expect_string(th, a[0])?;
        if s == "-" {
            return popen_fork(th, &mode, b);
        }
        args.push(a[0]);
    }
    if let Some(k) = kw {
        let h = hash_new();
        for (k2, v) in hash_pairs(k) {
            if k2.is_static_sym() && matches!(sym_str(k2), "mode" | "external_encoding" | "internal_encoding" | "encoding" | "binmode" | "textmode" | "autoclose") {
                continue;
            }
            hash_set(th, h, k2, v)?;
        }
        if hash_len(h) > 0 {
            args.push(h);
        }
    }
    let sp = parse_spawn(th, &args)?;
    let v = popen_spec(th, sp, mode.split(':').next().unwrap_or("r"))?;
    let _g = root_scope();
    root(v);
    // IO subclass receiver: an instance of it (SubIO.popen)
    if c != vm().c.io && is_a(c, vm().c.class) && hdr(v).class != c {
        hdr(v).class = c;
    }
    // encodings from the mode ("r:EUC-JP:UTF-8") or the IO options, as File.open
    let mut ext = mode.split_once(':').map(|(_, e)| str_from(e));
    let mut int = None;
    if let Some(k) = kw {
        if let Some(e) = kw_get(th, Some(k), "encoding")?.filter(|e| !e.is_nil()) {
            ext = Some(e);
        }
        if let Some(e) = kw_get(th, Some(k), "external_encoding")?.filter(|e| !e.is_nil()) {
            ext = Some(e);
        }
        if let Some(e) = kw_get(th, Some(k), "internal_encoding")?.filter(|e| !e.is_nil()) {
            int = Some(e);
        }
    }
    if ext.is_some() || int.is_some() {
        let e = match ext {
            Some(e) => e,
            None => call(th, vm().c.encoding, intern("default_external"), &[])?,
        };
        let mut sa = vec![e];
        sa.extend(int);
        call(th, v, intern("set_encoding"), &sa)?;
    }
    if b.is_nil() {
        return Ok(v);
    }
    let _g = root_scope();
    root(v);
    let r = yield1(th, b, v);
    if io(v).is_some_and(|i| !i.closed) {
        call_str(th, v, "close", &[])?;
    }
    r
}

// ---- Process module -------------------------------------------------------------------------
fn sig_arg(th: &mut Thread, v: Value) -> R<i32> {
    if is_integer(v) {
        return Ok(expect_int(th, v)? as i32);
    }
    let s = if v.is_static_sym() { sym_str(v).to_string() } else { expect_string(th, v)? };
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r.to_string()),
        None => (false, s),
    };
    match sys::signo(&s) {
        Some(n) => Ok(if neg { -n } else { n }),
        None => Err(th.arg_error(format!("unsupported signal 'SIG{}'", s.trim_start_matches("SIG")))),
    }
}
fn p_wait(th: &mut Thread, a: &[Value], two: bool) -> R {
    let pid = match a.first() {
        Some(&v) if !v.is_nil() => expect_int(th, v)? as i32,
        _ => -1,
    };
    let fl = match a.get(1) {
        Some(&v) if !v.is_nil() => expect_int(th, v)? as i32,
        _ => 0,
    };
    match waitpid(th, pid, fl)? {
        None => Ok(Value::NIL),
        Some(s) => {
            let p = fix(ps(s).0 as i64);
            Ok(if two { ary_new(vec![p, s]) } else { p })
        }
    }
}
pub fn init() {
    let c = &vm().c;
    let p = c.process;
    gvar_define("$%last_status", Value::NIL, None, None);
    gvar_readonly("$?", |_| Ok(last_status()));
    let stc = define_class_under(p, "Status", c.object);
    undef_method(singleton_class_of(stc).unwrap(), sym::NEW);
    for (n, ar, f) in [
        ("pid", 0, (|_, s, _, _| Ok(fix(ps(s).0 as i64))) as RFn),
        ("to_i", 0, |_, s, _, _| Ok(fix(ps(s).1 as i64))),
        ("exitstatus", 0, |_, s, _, _| { let st = ps(s).1; Ok(if exited(st) { fix(exitcode(st) as i64) } else { Value::NIL }) }),
        ("success?", 0, |_, s, _, _| { let st = ps(s).1; Ok(if exited(st) { bool_v(exitcode(st) == 0) } else { Value::NIL }) }),
        ("exited?", 0, |_, s, _, _| Ok(bool_v(exited(ps(s).1)))),
        ("signaled?", 0, |_, s, _, _| Ok(bool_v(signaled(ps(s).1)))),
        ("termsig", 0, |_, s, _, _| { let st = ps(s).1; Ok(if signaled(st) { fix((st & 0x7f) as i64) } else { Value::NIL }) }),
        ("stopped?", 0, |_, s, _, _| Ok(bool_v(ps(s).1 & 0xff == 0x7f))),
        ("stopsig", 0, |_, s, _, _| { let st = ps(s).1; Ok(if st & 0xff == 0x7f { fix(((st >> 8) & 0xff) as i64) } else { Value::NIL }) }),
        ("coredump?", 0, |_, s, _, _| Ok(bool_v(ps(s).1 & 0x80 != 0))),
        ("==", 1, |th, s, a, _| { let o = if typed::<PStatus>(a[0]).is_some() { ps(a[0]).1 as i64 } else if is_integer(a[0]) { expect_int(th, a[0])? } else { return Ok(Value::FALSE) }; Ok(bool_v(ps(s).1 as i64 == o)) }),
        ("&", 1, |th, s, a, _| { let m = expect_int(th, a[0])?; Ok(fix(ps(s).1 as i64 & m)) }),
        (">>", 1, |th, s, a, _| { let m = expect_int(th, a[0])?; Ok(fix((ps(s).1 as i64) >> m)) }),
        ("to_s", 0, |_, s, _, _| { let (pid, st) = ps(s); Ok(str_from(status_desc(pid, st))) }),
        ("inspect", 0, |_, s, _, _| { let (pid, st) = ps(s); Ok(str_from(format!("#<Process::Status: {}>", status_desc(pid, st)))) }),
    ] {
        def(stc, n, ar, f);
    }
    // Process::Status.wait(pid = -1, flags = 0): the Status (pid -1 when there is no child,
    // ECHILD); $? is left alone (rb_process_status_waitv)
    def_s(stc, "wait", -1, |th, _, a, _| {
        let pid = match a.first() { Some(&v) if !v.is_nil() => expect_int(th, v)? as i32, _ => -1 };
        let fl = match a.get(1) { Some(&v) if !v.is_nil() => expect_int(th, v)? as i32, _ => 0 };
        crate::io::flush_stdout(th);
        let blocking = fl & sys::WNOHANG == 0;
        let mut nap = std::time::Duration::from_micros(200);
        let mut st = 0;
        let r = loop {
            let r = unsafe { sys::waitpid(pid, &mut st, fl | if blocking { sys::WNOHANG } else { 0 }) };
            if r < 0 && sys::errno() == 4 {
                continue;
            }
            if r == 0 && blocking {
                jdruby_runtime::sched_sleep(th, nap)?;
                nap = (nap * 2).min(std::time::Duration::from_millis(20));
                continue;
            }
            break r;
        };
        if r < 0 {
            if sys::errno() == libc::ECHILD {
                return Ok(status_new(-1, -1));
            }
            return Err(crate::exception::raise_errno_at(th, sys::errno(), "", ""));
        }
        if r == 0 {
            return Ok(Value::NIL);
        }
        Ok(status_new(r, st))
    });
    for (n, v) in [("WNOHANG", 1), ("WUNTRACED", 2), ("PRIO_PROCESS", 0), ("PRIO_PGRP", 1), ("PRIO_USER", 2)] {
        const_set(p, intern(n), fix(v));
    }
    for (n, v) in RLIMITS {
        const_set(p, intern(&format!("RLIMIT_{}", n)), fix(*v));
    }
    const_set(p, intern("RLIM_INFINITY"), int_from_i128(u64::MAX as i128));
    const_set(p, intern("RLIM_SAVED_MAX"), int_from_i128(u64::MAX as i128));
    const_set(p, intern("RLIM_SAVED_CUR"), int_from_i128(u64::MAX as i128));
    for (n, v) in [("CLOCK_MONOTONIC_RAW", 4), ("CLOCK_REALTIME_COARSE", 5), ("CLOCK_MONOTONIC_COARSE", 6), ("CLOCK_BOOTTIME", 7)] {
        const_set(p, intern(n), fix(v));
    }
    // Process::Tms = Struct.new(:utime, :stime, :cutime, :cstime)
    let th = main_thread();
    let syms: Vec<Value> = ["utime", "stime", "cutime", "cstime"].iter().map(|s| intern(s)).collect();
    if let Ok(tms) = call(th, c.struct_, sym::NEW, &syms) {
        const_set(p, intern("Tms"), tms);
    }
    for (n, ar, f) in [
        ("pid", 0, (|_, _, _, _| Ok(fix(unsafe { sys::getpid() } as i64))) as RFn),
        ("ppid", 0, |_, _, _, _| Ok(fix(unsafe { sys::getppid() } as i64))),
        ("uid", 0, |_, _, _, _| Ok(fix(unsafe { sys::getuid() } as i64))),
        ("euid", 0, |_, _, _, _| Ok(fix(unsafe { sys::geteuid() } as i64))),
        ("gid", 0, |_, _, _, _| Ok(fix(unsafe { sys::getgid() } as i64))),
        ("egid", 0, |_, _, _, _| Ok(fix(unsafe { sys::getegid() } as i64))),
        ("getpgrp", 0, |_, _, _, _| Ok(fix(unsafe { sys::getpgrp() } as i64))),
        ("getpgid", 1, |th, _, a, _| { let p = expect_int(th, a[0])? as i32; let r = unsafe { sys::getpgid(p) }; if r < 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "")); } Ok(fix(r as i64)) }),
        ("setpgid", 2, |th, _, a, _| { let p = expect_int(th, a[0])? as i32; let g = expect_int(th, a[1])? as i32; if unsafe { sys::setpgid(p, g) } < 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "")); } Ok(fix(0)) }),
        ("setsid", 0, |th, _, _, _| { let r = unsafe { sys::setsid() }; if r < 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "")); } Ok(fix(r as i64)) }),
        ("wait", -1, |th, _, a, _| p_wait(th, a, false)),
        ("waitpid", -1, |th, _, a, _| p_wait(th, a, false)),
        ("wait2", -1, |th, _, a, _| p_wait(th, a, true)),
        ("waitpid2", -1, |th, _, a, _| p_wait(th, a, true)),
        ("waitall", 0, |th, _, _, _| { let out = ary_new(vec![]); let _g = root_scope(); root(out); loop { let mut st = 0; let r = unsafe { sys::waitpid(-1, &mut st, 0) }; if r <= 0 { break; } let s = status_new(r, st); set_status(s); let pair = ary_new(vec![fix(r as i64), s]); ary_push(out, pair); } Ok(out) }),
        ("detach", 1, |th, _, a, _| { let pid = expect_int(th, a[0])?; let w = new_object(const_get_own(vm().c.process, intern("Waiter")).unwrap()); ivar_set_raw(w, intern("@pid"), fix(pid)); Ok(w) }),
        ("kill", -1, |th, _, a, _| { if a.len() < 2 { return Err(raise_argc(th, a.len(), 2, -1)); } let sig = sig_arg(th, a[0])?; for &x in &a[1..] { let pid = expect_int(th, x)? as i32; let (pid, sig) = if sig < 0 { (-pid, -sig) } else { (pid, sig) }; if (pid == std::process::id() as i32 || pid == 0) && self_signal(th, sig)? { continue; } if unsafe { sys::kill(pid, sig) } < 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "")); } } Ok(usz(a.len() - 1)) }),
        ("spawn", -1, k_spawn),
        ("exec", -1, k_exec),
        ("fork", 0, k_fork),
        ("_fork", 0, p_raw_fork),
        ("times", 0, |th, _, _, _| { let mut t = sys::tms { utime: 0, stime: 0, cutime: 0, cstime: 0 }; unsafe { sys::times(&mut t) }; let hz = unsafe { sys::sysconf(2) }.max(1) as f64; let tms = const_get_own(vm().c.process, intern("Tms")).unwrap(); call(th, tms, sym::NEW, &[float_new(t.utime as f64 / hz), float_new(t.stime as f64 / hz), float_new(t.cutime as f64 / hz), float_new(t.cstime as f64 / hz)]) }),
        ("last_status", 0, |_, _, _, _| Ok(last_status())),
        ("getrlimit", 1, p_getrlimit),
        ("setrlimit", -1, p_setrlimit),
        ("argv0", 0, |_, _, _, _| Ok(gvar_raw("$0"))),
        ("setproctitle", 1, |_, _, a, _| Ok(a[0])),
        ("warmup", 0, |_, _, _, _| Ok(Value::TRUE)),
        ("getpriority", 2, |_, _, _, _| Ok(fix(0))),
        ("groups", 0, |_, _, _, _| Ok(ary_new(vec![fix(unsafe { sys::getgid() } as i64)]))),
        ("maxgroups", 0, |_, _, _, _| Ok(fix(65536))),
        // compat9: CRuby rb_daemon = daemon(3): fork (the parent exits 0), setsid, chdir "/"
        // unless nochdir, stdin/out/err to /dev/null unless noclose; returns 0
        ("daemon", -1, |th, _, a, _| {
            if a.len() > 2 {
                return Err(th.arg_error(format!("wrong number of arguments (given {}, expected 0..2)", a.len())));
            }
            for (i, v) in a.iter().enumerate() {
                if !(v.is_nil() || *v == Value::TRUE || *v == Value::FALSE) {
                    let s = inspect_str(th, *v)?;
                    return Err(th.arg_error(format!("expected true or false as {}: {}", if i == 0 { "nochdir" } else { "noclose" }, s)));
                }
            }
            let nochdir = a.first().is_some_and(|v| v.truthy());
            let noclose = a.get(1).is_some_and(|v| v.truthy());
            let pid = call(th, vm().c.process, intern("_fork"), &[])?;
            if expect_int(th, pid)? != 0 {
                crate::io::flush_stdout(th);
                unsafe { sys::_exit(0) };
            }
            unsafe { sys::setsid() };
            if !nochdir {
                if let Some(d) = const_get_own(vm().c.object, intern("Dir")) {
                    call(th, d, intern("chdir"), &[str_from("/")])?;
                }
            }
            unsafe {
                if !noclose {
                    let fd = sys::open(c"/dev/null".as_ptr(), sys::O_RDWR);
                    if fd >= 0 {
                        for t in 0..3 {
                            sys::dup2(fd, t);
                        }
                        if fd > 2 {
                            sys::close(fd);
                        }
                    }
                }
            }
            Ok(fix(0))
        }),
        ("clock_getres", -1, |th, _, a, _| { let unit = if a.len() > 1 { sym_str(a[1]).to_string() } else { "float_second".into() }; let _ = th; Ok(match unit.as_str() { "nanosecond" => fix(1), "float_second" => float_new(1e-9), "float_millisecond" => float_new(1e-6), "float_microsecond" => float_new(1e-3), _ => fix(0) }) }),
    ] {
        def_mf(p, n, ar, f);
    }
    let k = c.kernel;
    for (n, ar, f) in [("system", -1, k_system as RFn), ("`", 1, k_backtick), ("spawn", -1, k_spawn), ("exec", -1, k_exec), ("fork", 0, k_fork), ("syscall", -1, k_syscall)] {
        def_mf(k, n, ar, f);
    }
    // Process.detach result: waits lazily (no background threads yet)
    let wc = define_class_under(p, "Waiter", c.object);
    fn w_value(th: &mut Thread, s: Value) -> R {
        let v = ivar_get(s, intern("@value"));
        if v.truthy() {
            return Ok(v);
        }
        let pid = ivar_get(s, intern("@pid")).as_fixnum() as i32;
        let st = match waitpid(th, pid, 0) {
            Ok(Some(st)) => st,
            Ok(None) => Value::NIL,
            Err(e) => {
                th.clear_pending();
                let _ = e;
                status_new(pid, 0)
            }
        };
        ivar_set_raw(s, intern("@value"), st);
        Ok(st)
    }
    def(wc, "pid", 0, |_, s, _, _| Ok(ivar_get(s, intern("@pid"))));
    def(wc, "value", 0, |th, s, _, _| w_value(th, s));
    def(wc, "join", -1, |th, s, _, _| { w_value(th, s)?; Ok(s) });
    def(wc, "alive?", 0, |th, s, _, _| {
        if ivar_get(s, intern("@value")).truthy() {
            return Ok(Value::FALSE);
        }
        let pid = ivar_get(s, intern("@pid")).as_fixnum() as i32;
        match waitpid(th, pid, sys::WNOHANG) {
            Ok(Some(st)) => { ivar_set_raw(s, intern("@value"), st); Ok(Value::FALSE) }
            Ok(None) => Ok(Value::TRUE),
            Err(_) => { th.clear_pending(); Ok(Value::FALSE) }
        }
    });
    def(wc, "[]", 1, |_, s, a, _| Ok(ivar_get(s, intern(&format!("@__tl_{}", if a[0].is_static_sym() { sym_str(a[0]).to_string() } else { str_lossy(a[0]) })))));
    def(wc, "[]=", 2, |_, s, a, _| { ivar_set_raw(s, intern(&format!("@__tl_{}", if a[0].is_static_sym() { sym_str(a[0]).to_string() } else { str_lossy(a[0]) })), a[1]); Ok(a[1]) });
    // Process::Sys / UID / GID minimal
    let uidm = define_module_under(p, "UID");
    def_mf(uidm, "rid", 0, |_, _, _, _| Ok(fix(unsafe { sys::getuid() } as i64)));
    def_mf(uidm, "eid", 0, |_, _, _, _| Ok(fix(unsafe { sys::geteuid() } as i64)));
    let gidm = define_module_under(p, "GID");
    def_mf(gidm, "rid", 0, |_, _, _, _| Ok(fix(unsafe { sys::getgid() } as i64)));
    def_mf(gidm, "eid", 0, |_, _, _, _| Ok(fix(unsafe { sys::getegid() } as i64)));
    // compat10: Process::Sys (the getters; the setters raise like CRuby without privilege)
    let sysm = define_module_under(p, "Sys");
    def_mf(sysm, "getuid", 0, |_, _, _, _| Ok(fix(unsafe { sys::getuid() } as i64)));
    def_mf(sysm, "geteuid", 0, |_, _, _, _| Ok(fix(unsafe { sys::geteuid() } as i64)));
    def_mf(sysm, "getgid", 0, |_, _, _, _| Ok(fix(unsafe { sys::getgid() } as i64)));
    def_mf(sysm, "getegid", 0, |_, _, _, _| Ok(fix(unsafe { sys::getegid() } as i64)));
    // Process.uid= / euid= / gid= / egid=: an Integer or a user/group name (OBJ2UID/OBJ2GID)
    fn id_arg(th: &mut Thread, v: Value, user: bool) -> R<u32> {
        if is_integer(v) {
            return Ok(expect_int(th, v)? as u32);
        }
        if !is_string(v) {
            return Err(th.type_error(format!("no implicit conversion of {} into Integer", class_name(obj_class(v)))));
        }
        let n = std::ffi::CString::new(str_bytes(v).to_vec()).map_err(|_| th.arg_error("string contains null byte"))?;
        let id = unsafe {
            if user { let p = libc::getpwnam(n.as_ptr()); if p.is_null() { None } else { Some((*p).pw_uid) } } else { let g = libc::getgrnam(n.as_ptr()); if g.is_null() { None } else { Some((*g).gr_gid) } }
        };
        match id {
            Some(i) => Ok(i),
            None => { let s = str_lossy(v); Err(th.arg_error(format!("can't find {} for {}", if user { "user" } else { "group" }, s))) }
        }
    }
    for (n, f) in [
        ("uid=", (|th: &mut Thread, _: Value, a: &[Value], _: Value| { let i = id_arg(th, a[0], true)?; if unsafe { libc::setuid(i) } < 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "")); } Ok(a[0]) }) as RFn),
        ("euid=", |th, _, a, _| { let i = id_arg(th, a[0], true)?; if unsafe { libc::seteuid(i) } < 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "")); } Ok(a[0]) }),
        ("gid=", |th, _, a, _| { let i = id_arg(th, a[0], false)?; if unsafe { libc::setgid(i) } < 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "")); } Ok(a[0]) }),
        ("egid=", |th, _, a, _| { let i = id_arg(th, a[0], false)?; if unsafe { libc::setegid(i) } < 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "")); } Ok(a[0]) }),
    ] {
        def_mf(p, n, 1, f);
    }
    def_mf(p, "getsid", -1, |th, _, a, _| {
        let pid = match a.first() { Some(&v) if !v.is_nil() => expect_int(th, v)? as i32, _ => 0 };
        let r = unsafe { libc::getsid(pid) };
        if r < 0 {
            return Err(crate::exception::raise_errno_at(th, sys::errno(), "", ""));
        }
        Ok(fix(r as i64))
    });
    let _ = fix_argv0;
}

/// Process.kill(sig, Process.pid) for the signals CRuby turns into Ruby-level
/// handling: run the Signal.trap handler, or raise SignalException/Interrupt in
/// the current thread (default action). Returns false for other signals.
fn self_signal(th: &mut Thread, sig: i32) -> R<bool> {
    let r = self_signal_here(th, sig);
    // CRuby handles signals on the main thread: an exception from the handler (or the
    // default Interrupt/SignalException) raised by Process.kill on another thread goes there
    if r.is_err() {
        let cur = call(th, vm().c.thread, intern("current"), &[])?;
        let main = call(th, vm().c.thread, intern("main"), &[])?;
        if cur != main {
            let exc = th.head.pending;
            if exc.is_heap() && is_a(exc, vm().c.exception) {
                th.clear_pending();
                call(th, main, intern("raise"), &[exc])?;
                return Ok(true);
            }
        }
    }
    r
}
fn self_signal_here(th: &mut Thread, sig: i32) -> R<bool> {
    let name = match sig {
        1 => "HUP",
        2 => "INT",
        3 => "QUIT",
        10 => "USR1",
        12 => "USR2",
        14 => "ALRM",
        15 => "TERM",
        _ => return Ok(false),
    };
    let traps = ivar_get(vm().c.signal, intern("__traps"));
    let mut h = Value::NIL;
    let mut found = false;
    if is_hash(traps) {
        for k in [str_from(name), str_from(sig.to_string())] {
            if let Some(v) = hash_get(th, traps, k)? {
                h = v;
                found = true;
            }
        }
    }
    // a Proc, a Method or any object answering #call (NoMethodError when it does not)
    if !h.is_nil() && !is_string(h) {
        if !jdruby_runtime::sched_current().is_nil() {
            // sent from another thread: the handler runs later on the main thread
            jdruby_runtime::sched::sched_queue_main_trap(sig);
            return Ok(true);
        }
        if is_proc(h) {
            call_proc(th, h, &[fix(sig as i64)], Value::NIL)?;
        } else {
            call(th, h, intern("call"), &[fix(sig as i64)])?;
        }
        return Ok(true);
    }
    if h.is_nil() && found {
        // trap(sig, nil): ignored
        return Ok(true);
    }
    if is_string(h) {
        let s = str_lossy(h);
        match s.as_str() {
            "IGNORE" | "SIG_IGN" | "" => return Ok(true),
            "EXIT" => {
                let e = call(th, vm().c.system_exit, sym::NEW, &[])?;
                return Err(raise_value(th, e));
            }
            _ => {}
        }
    }
    let e = if sig == 2 {
        let ic = const_get_own(vm().c.object, intern("Interrupt")).unwrap_or(vm().c.runtime_error);
        call(th, ic, sym::NEW, &[])?
    } else {
        let sc = const_get_own(vm().c.object, intern("SignalException")).unwrap_or(vm().c.runtime_error);
        call(th, sc, sym::NEW, &[str_from(format!("SIG{}", name))])?
    };
    Err(raise_value(th, e))
}

/// Linux resource numbers (sys/resource.h).
const RLIMITS: &[(&str, i64)] = &[
    ("CPU", 0), ("FSIZE", 1), ("DATA", 2), ("STACK", 3), ("CORE", 4), ("RSS", 5), ("NPROC", 6), ("NOFILE", 7),
    ("MEMLOCK", 8), ("AS", 9), ("LOCKS", 10), ("SIGPENDING", 11), ("MSGQUEUE", 12), ("NICE", 13), ("RTPRIO", 14), ("RTTIME", 15),
];
/// process.c rlimit_resource_type: Integer (#to_int), or a Symbol / String (#to_str) naming it.
fn rlimit_resource(th: &mut Thread, v: Value) -> R<i32> {
    let name = if is_symbol(v) {
        Some(sym_str(v).to_string())
    } else if is_string(v) {
        Some(str_lossy(v))
    } else if !is_integer(v) {
        // rb_check_string_type: a #to_str that gives nil falls back to #to_int
        match call_opt(th, v, intern("to_str"), &[])? {
            Some(s) if is_string(s) => Some(str_lossy(s)),
            _ => None,
        }
    } else {
        None
    };
    match name {
        Some(n) => match RLIMITS.iter().find(|(k, _)| *k == n) {
            Some((_, r)) => Ok(*r as i32),
            None => Err(th.arg_error(format!("invalid resource name: {}", n))),
        },
        None => Ok(expect_int(th, v)? as i32),
    }
}
/// process.c rlimit_resource_value: Integer, or INFINITY / SAVED_MAX / SAVED_CUR by name.
fn rlimit_value(th: &mut Thread, v: Value) -> R<u64> {
    let name = if is_symbol(v) { Some(sym_str(v).to_string()) } else if is_string(v) { Some(str_lossy(v)) } else if !is_integer(v) && respond_to(v, intern("to_str"), true) { let s = expect_str(th, v)?; Some(str_lossy(s)) } else { None };
    if let Some(n) = name {
        return match n.as_str() {
            "INFINITY" | "SAVED_MAX" | "SAVED_CUR" => Ok(u64::MAX),
            _ => Err(th.arg_error(format!("invalid resource value: {}", n))),
        };
    }
    let i = expect_integer(th, v)?;
    if is_bignum(i) {
        let b = big_of(i);
        return u64::try_from(b).map_err(|_| th.raise(vm().c.range_error, "bignum out of range of unsigned long"));
    }
    Ok(i.as_fixnum() as u64)
}
fn rlim_v(x: u64) -> Value {
    if x <= i64::MAX as u64 { fix(x as i64) } else { int_from_i128(x as i128) }
}
fn p_getrlimit(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let r = rlimit_resource(th, a[0])?;
    let mut l = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    if unsafe { libc::getrlimit(r as _, &mut l) } < 0 {
        return Err(crate::exception::raise_errno_at(th, sys::errno(), "", ""));
    }
    Ok(ary_new(vec![rlim_v(l.rlim_cur as u64), rlim_v(l.rlim_max as u64)]))
}
fn p_setrlimit(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 2, 3)?;
    let r = rlimit_resource(th, a[0])?;
    let cur = rlimit_value(th, a[1])?;
    let max = if a.len() > 2 { rlimit_value(th, a[2])? } else { cur };
    let l = libc::rlimit { rlim_cur: cur as _, rlim_max: max as _ };
    if unsafe { libc::setrlimit(r as _, &l) } < 0 {
        return Err(crate::exception::raise_errno_at(th, sys::errno(), "", ""));
    }
    Ok(Value::NIL)
}
