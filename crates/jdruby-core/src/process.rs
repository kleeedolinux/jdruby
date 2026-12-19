//! Processes: Process module, Process::Status, Kernel#system/`/spawn/exec/fork,
//! IO.popen. Children are started with fork+exec; between the two only
//! async-signal-safe calls run (all C strings are prepared before fork).
use crate::io::{io, io_int, io_uint, new_io_fd};
use crate::sys;
use crate::util::*;
use jdruby_runtime::*;
use std::ffi::CString;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, Ordering};
mod etc;

// glibc passes the initial argc and argv to .init_array constructors. Capture
// the original argument storage and standard descriptors before Rust replaces
// missing standard descriptors with /dev/null. No allocations before main.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
mod startup {
    use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering::{Acquire, Relaxed, Release}};
    static ARGS: AtomicPtr<u8> = AtomicPtr::new(std::ptr::null_mut());
    static CAPACITY: AtomicUsize = AtomicUsize::new(0);
    static ABSENT: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "C" fn remember(argc: i32, argv: *const *mut libc::c_char, envp: *const *const libc::c_char) {
        let mut absent = 0;
        for fd in 0..3 {
            if libc::fcntl(fd, libc::F_GETFD) < 0 { absent |= 1 << fd; }
        }
        ABSENT.store(absent, Relaxed);
        if argc <= 0 || argv.is_null() || (*argv).is_null() { return; }
        // Linux puts the argument strings consecutively on the writable
        // initial stack. Only claim the verified contiguous prefix. Never
        // extend into the environment or change any argv/envp pointers.
        let start = *argv;
        let mut len = 0;
        for i in 0..argc as usize {
            let arg = *argv.add(i);
            if arg.is_null() || arg != start.wrapping_add(len) { break; }
            let Some(next) = len.checked_add(libc::strlen(arg)).and_then(|n| n.checked_add(1)) else { return };
            if next > isize::MAX as usize { return; }
            len = next;
        }
        let Some(end) = (start as usize).checked_add(len) else { return };
        if !envp.is_null() && !(*envp).is_null() {
            let env = *envp as usize;
            if (start as usize..end).contains(&env) { return; }
        }
        ARGS.store(start as *mut u8, Relaxed);
        CAPACITY.store(len, Release);
    }
    #[used]
    #[link_section = ".init_array.00102"]
    static REMEMBER: unsafe extern "C" fn(i32, *const *mut libc::c_char, *const *const libc::c_char) = remember;

    pub(super) fn absent(fd: i32) -> bool {
        ABSENT.load(Relaxed) & (1 << fd) != 0
    }
    pub(super) fn set_title(title: &[u8]) {
        let capacity = CAPACITY.load(Acquire);
        let start = ARGS.load(Relaxed);
        if capacity == 0 || start.is_null() { return; }
        // SAFETY: remember verified this range at startup. Ruby setters
        // execute on the VM thread after the CLI has copied its arguments.
        // This operation cannot yield, call Ruby or run a GC safepoint.
        let slot = unsafe { std::slice::from_raw_parts_mut(start, capacity) };
        super::copy_title(slot, title);
    }
}

// CRuby's setproctitle uses a 1024 byte temporary buffer including NUL.
// Clear the old arguments even when replacing a long title with a short one.
fn copy_title(slot: &mut [u8], title: &[u8]) {
    let n = title.len().min(1023).min(slot.len().saturating_sub(1));
    slot[..n].copy_from_slice(&title[..n]);
    slot[n..].fill(0);
}

pub(crate) fn set_title(th: &mut Thread, value: Value) -> R {
    let title = expect_str(th, value)?;
    if str_bytes(title).contains(&0) {
        return Err(th.arg_error("string contains null byte"));
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    startup::set_title(str_bytes(title));
    Ok(title)
}

pub(crate) fn absent_standard_fd(fd: i32) -> bool {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    { startup::absent(fd) }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    { unsafe { libc::fcntl(fd, libc::F_GETFD) < 0 } }
}

extern "C" {
    fn execve(p: *const i8, argv: *const *const i8, envp: *const *const i8) -> i32;
    static environ: *const *const i8;
}

// ---- Process::Status ------------------------------------------------------------------------
#[derive(Clone, Copy)]
pub struct PStatus {
    pub pid: i32,
    pub st: i32,
    error: i32,
}
impl Payload for PStatus {
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        Some(Box::new(*self))
    }
}
fn ps(v: Value) -> (i32, i32) {
    typed::<PStatus>(v).map(|p| (p.pid, p.st)).unwrap_or((0, 0))
}
fn status_class() -> Value {
    const_get_own(vm().c.process, intern("Status")).unwrap()
}
pub fn status_new(pid: i32, st: i32) -> Value {
    status_result(pid, st, 0)
}
fn status_result(pid: i32, st: i32, error: i32) -> Value {
    freeze(typed_new(status_class(), Kind::Struct, Box::new(PStatus { pid, st, error })))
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
/// The child status belongs to the Ruby thread. Fibers on the same thread
/// share it, while a Process::Waiter reaps independently of its creator.
pub fn set_status(v: Value) {
    ivar_set_raw(crate::conc::current(), intern("__last_status"), v);
}
pub fn last_status() -> Value {
    ivar_get(crate::conc::current(), intern("__last_status"))
}
fn status_desc(pid: i32, st: i32) -> String {
    let mut desc = format!("pid {pid}");
    if exited(st) {
        desc.push_str(&format!(" exit {}", exitcode(st)));
    } else if signaled(st) || st & 0xff == 0x7f {
        let sig = if signaled(st) { st & 0x7f } else {
            desc.push_str(" stopped");
            exitcode(st)
        };
        if let Some(name) = sys::signame(sig) {
            desc.push_str(&format!(" SIG{name} (signal {sig})"));
        } else {
            desc.push_str(&format!(" signal {sig}"));
        }
    }
    if st & 0x80 != 0 { desc.push_str(" (core dumped)"); }
    desc
}

/// Return a status without changing $?, as Process::Status.wait does.
fn wait_status(th: &mut Thread, pid: i32, flags: i32) -> R {
    let blocking = flags & sys::WNOHANG == 0;
    if blocking {
        let scheduler = crate::conc::current_scheduler();
        if !scheduler.is_nil() && respond_to(scheduler, intern("process_wait"), true) {
            let status = call_str(th, scheduler, "process_wait", &[fix(pid as i64), fix(flags as i64)])?;
            if !status.is_nil() && typed::<PStatus>(status).is_none() {
                return Err(th.type_error(format!("wrong argument type {} (expected Process::Status)", class_name(obj_class(status)))));
            }
            return Ok(status);
        }
    }
    crate::io::flush_stdout(th);
    let mut st = 0;
    // Poll and sleep cooperatively so DRb, pipe readers and other Ruby
    // threads continue to progress while we wait for a child.
    let mut nap = std::time::Duration::from_micros(200);
    loop {
        let r = unsafe { sys::waitpid(pid, &mut st, flags | sys::WNOHANG) };
        match r {
            -1 => match sys::errno() {
                libc::EINTR => continue,
                // Process::Status.wait returns the failed wait result.
                // Only Process.wait and its aliases turn errno into an exception.
                e => return Ok(status_result(-1, 0, e)),
            },
            0 if blocking => {
                jdruby_runtime::sched_sleep(th, nap)?;
                nap = (nap * 2).min(std::time::Duration::from_millis(20));
            }
            0 => return Ok(Value::NIL),
            _ => return Ok(status_new(r, st)),
        }
    }
}
pub fn waitpid(th: &mut Thread, pid: i32, flags: i32) -> R<Option<Value>> {
    let s = wait_status(th, pid, flags)?;
    if s.is_nil() {
        return Ok(None);
    }
    if ps(s).0 == -1 {
        let error = typed::<PStatus>(s).unwrap().error;
        return Err(crate::exception::raise_errno_at(th, error, "", ""));
    }
    set_status(s);
    Ok(Some(s))
}
fn wait_all(th: &mut Thread, _s: Value, _a: &[Value], _b: Value) -> R {
    let _guard = root_scope();
    let result = root(ary_new(vec![]));
    set_status(Value::NIL);
    loop {
        let status = wait_status(th, -1, 0)?;
        let pid = ps(status).0;
        if pid == -1 {
            let error = typed::<PStatus>(status).unwrap().error;
            if error != libc::ECHILD { return Err(crate::exception::raise_errno_at(th, error, "", "")); }
            break;
        }
        if pid == 0 { break; }
        set_status(status);
        ary_push(result, ary_new(vec![fix(pid as i64), status]));
    }
    Ok(result)
}
fn detach(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let _guard = root_scope();
    let pid = fix(io_int(th, a[0])? as i64);
    let waiter = const_get_own(vm().c.process, intern("Waiter")).unwrap();
    let body = root(native_proc(|th, proc, _, _| {
        let pid = rproc(proc).extra.as_fixnum() as i32;
        let status = wait_status(th, pid, 0)?;
        if status.is_nil() || ps(status).0 == -1 {
            return Ok(Value::NIL);
        }
        set_status(status);
        Ok(status)
    }, pid, 0, false));
    let thread = root(call_blk(th, waiter, intern("start"), &[], body)?);
    call_str(th, thread, "[]=", &[intern("pid"), pid])?;
    Ok(thread)
}
pub fn wait_child(th: &mut Thread, pid: i32, flags: i32) -> R<()> {
    waitpid(th, pid, flags).map(|_| ())
}

// ---- spawn ----------------------------------------------------------------------------------
enum Src {
    Fd(i32),
    Child(i32),
    Path(CString, i32, u32),
    Close,
}
#[derive(Default)]
pub struct Spec {
    argv: Vec<CString>,
    /// program to exec when it differs from argv[0] (`[cmd, argv0]` form)
    prog: Option<CString>,
    shell: bool,
    env: Vec<(CString, Option<CString>)>,
    unsetenv_others: bool,
    redirs: Vec<(i32, Src)>,
    chdir: Option<CString>,
    pgroup: Option<i32>,
    umask: Option<u32>,
    close_others: bool,
    limits: Vec<(i32, libc::rlimit)>,
    uid: Option<u32>,
    gid: Option<u32>,
    pub exception: bool,
    /// command name for error messages
    pub name: String,
}
const META: &[u8] = b"*?{}[]<>()~&|\\$;'`\"\n#";
fn command_words(cmd: &[u8]) -> impl Iterator<Item = &[u8]> {
    cmd.split(|b| matches!(*b, b' ' | b'\t')).filter(|word| !word.is_empty())
}
fn needs_shell(cmd: &[u8]) -> bool {
    if cmd.iter().any(|c| META.contains(c)) { return true }
    let first = command_words(cmd).next().unwrap_or_default();
    // Assignment preceding the command name, or a reserved word / special built-in.
    first.iter().take_while(|&&c| c != b'/').any(|&c| c == b'=')
        || matches!(first, b"case" | b"do" | b"done" | b"elif" | b"else" | b"esac" | b"fi" | b"for" | b"if" | b"in" | b"then" | b"until" | b"while" | b"!" | b"." | b":" | b"break" | b"continue" | b"eval" | b"exec" | b"exit" | b"export" | b"readonly" | b"return" | b"set" | b"shift" | b"times" | b"trap" | b"unset")
}
fn command_string(th: &mut Thread, v: Value) -> R<CString> {
    let v = expect_str(th, v)?;
    CString::new(str_bytes(v).as_slice()).map_err(|_| th.arg_error("string contains null byte"))
}
fn id_arg(th: &mut Thread, v: Value, user: bool) -> R<u32> {
    // process.c accepts names via #to_str and numeric IDs via #to_int.
    let name = if is_string(v) {
        Some(v)
    } else if !is_integer(v) {
        match call_opt(th, v, sym::TO_STR, &[])? {
            Some(s) if is_string(s) => Some(s),
            Some(s) if !s.is_nil() => {
                let c = class_name(obj_class(v));
                return Err(th.type_error(format!("can't convert {} to String ({}#to_str gives {})", c, c, class_name(obj_class(s)))));
            }
            _ => None,
        }
    } else { None };
    let Some(name) = name else {
        return io_uint(th, v);
    };
    let name = CString::new(str_bytes(name).as_slice()).map_err(|_| th.arg_error("string contains null byte"))?;
    etc::id_by_name(th, name, user)
}
fn fd_of(th: &mut Thread, v: Value) -> R<Option<i32>> {
    if is_integer(v) {
        let fd = io_int(th, v)?;
        if fd < 0 { return Err(th.arg_error("negative file descriptor")); }
        return Ok(Some(fd));
    }
    if is_symbol(v) {
        return Ok(match sym_str(v) {
            "in" => Some(0),
            "out" => Some(1),
            "err" => Some(2),
            _ => None,
        });
    }
    let obj = if io(v).is_some() {
        v
    } else {
        match call_opt(th, v, intern("to_io"), &[])? {
            Some(obj) if !obj.is_nil() => obj,
            _ => return Ok(None),
        }
    };
    let stream = crate::io::io_of(th, obj)?;
    if stream.wfd >= 0 { return Err(th.arg_error("duplex IO redirection")); }
    Ok(Some(stream.fd))
}
fn path_arg(th: &mut Thread, v: Value) -> R<CString> {
    let path = crate::io::path_string(th, v)?;
    Ok(sys::cstr_b(str_bytes(path)))
}
fn redirect_source(th: &mut Thread, v: Value, targets: &[i32]) -> R<Src> {
    if v == intern("close") { return Ok(Src::Close); }
    if is_array(v) {
        let items = ary(v).to_vec();
        if items.len() == 2 && items[0] == intern("child") {
            let from = fd_of(th, items[1])?.ok_or_else(|| th.arg_error("wrong exec redirect"))?;
            return Ok(Src::Child(from));
        }
        let path = path_arg(th, items.first().copied().unwrap_or(Value::NIL))?;
        let flags = match items.get(1) {
            Some(&m) if is_string(m) => crate::io::mode_arg(th, Some(m), None, "r")?.flags,
            Some(&m) if !m.is_nil() => io_int(th, m)?,
            _ => sys::O_RDONLY,
        };
        let perm = match items.get(2) {
            Some(&p) if !p.is_nil() => io_uint(th, p)?,
            _ => 0o644,
        };
        return Ok(Src::Path(path, flags, perm));
    }
    if is_string(v) {
        let flags = if targets.iter().all(|fd| matches!(fd, 1 | 2)) {
            sys::O_WRONLY | sys::O_CREAT | sys::O_TRUNC
        } else {
            sys::O_RDONLY
        };
        return Ok(Src::Path(path_arg(th, v)?, flags, 0o644));
    }
    match fd_of(th, v)? {
        Some(fd) => Ok(Src::Fd(fd)),
        None if is_symbol(v) => Err(th.arg_error(format!("wrong exec redirect symbol: {}", sym_str(v)))),
        None => Err(th.arg_error("wrong exec redirect action")),
    }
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
        let targets = if is_array(k) {
            let mut fds = vec![];
            for x in ary(k).to_vec() {
                fds.push(fd_of(th, x)?.ok_or_else(|| th.arg_error("wrong exec redirect"))?);
            }
            if fds.is_empty() { continue; }
            fds
        } else {
            fd_of(th, k)?.into_iter().collect()
        };
        if let Some(&first) = targets.first() {
            let src = redirect_source(th, v, &targets)?;
            let close = matches!(src, Src::Close);
            sp.redirs.push((first, src));
            for target in targets.into_iter().skip(1) {
                sp.redirs.push((target, if close { Src::Close } else { Src::Child(first) }));
            }
            continue;
        }
        if !is_symbol(k) {
            return Err(th.arg_error("wrong exec option"));
        }
        match sym_str(k) {
            "chdir" => sp.chdir = Some(path_arg(th, v)?),
            "unsetenv_others" => sp.unsetenv_others = bool_opt(th, v, "unsetenv_others")?,
            "pgroup" => {
                sp.pgroup = if v.is_nil() || v == Value::FALSE {
                    None
                } else if v == Value::TRUE {
                    Some(0)
                } else {
                    let g = io_int(th, v)?;
                    if g < 0 {
                        return Err(th.arg_error(format!("negative process group ID : {}", g)));
                    }
                    Some(g)
                };
            }
            "uid" => {
                check_id_switch::<true>(th)?;
                sp.uid = Some(id_arg(th, v, true)?);
            }
            "gid" => {
                check_id_switch::<false>(th)?;
                sp.gid = Some(id_arg(th, v, false)?);
            }
            "umask" => {
                if is_float(v) && !float_val(v).is_finite() {
                    return Err(th.range_error(format!("float {} out of range of integer", float_to_s(float_val(v)))));
                }
                sp.umask = Some(io_uint(th, v)?);
            }
            "close_others" => sp.close_others = bool_opt(th, v, "close_others")?,
            "exception" => sp.exception = bool_opt(th, v, "exception")?,
            opt if opt.starts_with("rlimit_") => {
                let (_, resource) = RLIMITS.iter().find(|(name, _)| name.eq_ignore_ascii_case(&opt[7..]))
                    .ok_or_else(|| th.arg_error(format!("wrong exec option symbol: {opt}")))?;
                let values = match check_ary(th, v)? {
                    Some(array) => ary(array).to_vec(),
                    None => vec![v],
                };
                if !(1..=2).contains(&values.len()) { return Err(th.arg_error("wrong exec rlimit option")); }
                let soft = expect_integer(th, values[0])?;
                let cur = rlimit_value(th, soft)?;
                let max = if values.len() == 2 {
                    let hard = expect_integer(th, values[1])?;
                    rlimit_value(th, hard)?
                } else { cur };
                sp.limits.push((*resource as i32, libc::rlimit { rlim_cur: cur as _, rlim_max: max as _ }));
            }
            o => return Err(th.arg_error(format!("wrong exec option symbol: {}", o))),
        }
    }
    Ok(())
}
fn exec_hash(th: &mut Thread, v: Value) -> R<Option<Value>> {
    if is_hash(v) { return Ok(Some(v)); }
    if !v.is_heap() || is_string(v) || is_array(v) { return Ok(None); }
    match call_opt(th, v, sym::TO_HASH, &[])? {
        Some(h) if is_hash(h) => Ok(Some(h)),
        Some(h) if !h.is_nil() => Err(th.type_error(format!("can't convert {} to Hash ({}#to_hash gives {})",
            class_name(obj_class(v)), class_name(obj_class(v)), class_name(obj_class(h))))),
        _ => Ok(None),
    }
}
fn parse_env(th: &mut Thread, sp: &mut Spec, env: Value) -> R<()> {
    sp.env.clear();
    for (key, value) in hash_pairs(env) {
        let k = command_string(th, key)?;
        if k.as_bytes().contains(&b'=') {
            return Err(th.arg_error(format!("environment name contains a equal : {}", k.to_string_lossy())));
        }
        let v = if value.is_nil() { None } else { Some(command_string(th, value)?) };
        sp.env.push((k, v));
    }
    Ok(())
}
/// Parses `[env,] command... [,options]` as Kernel#spawn takes it.
pub fn parse_spawn(th: &mut Thread, a: &[Value]) -> R<Spec> {
    parse_command(th, a, true)
}
fn parse_command(th: &mut Thread, a: &[Value], shell: bool) -> R<Spec> {
    let _g = root_scope();
    let mut a: Vec<Value> = a.to_vec();
    let mut sp = Spec::default();
    if let Some(&h) = a.last() {
        if let Some(opts) = exec_hash(th, h)? {
            a.pop();
            parse_opts(th, &mut sp, root(opts))?;
        }
    }
    if let Some(&h) = a.first() {
        if let Some(env) = exec_hash(th, h)? {
            a.remove(0);
            parse_env(th, &mut sp, root(env))?;
        }
    }
    if a.is_empty() {
        return Err(raise_argc(th, 0, 1, -1));
    }
    if let Some(array) = check_ary(th, a[0])? { a[0] = root(array); }
    let (prog, argv0) = if is_array(a[0]) {
        let pair = ary(a[0]).to_vec();
        if pair.len() != 2 {
            return Err(th.arg_error("wrong first argument"));
        }
        (command_string(th, pair[0])?, Some(command_string(th, pair[1])?))
    } else {
        (command_string(th, a[0])?, None)
    };
    sp.name = prog.to_string_lossy().into_owned();
    if shell && a.len() == 1 && argv0.is_none() {
        if needs_shell(prog.as_bytes()) || prog.as_bytes().iter().all(|c| matches!(c, b' ' | b'\t')) {
            sp.shell = true;
            sp.argv = vec![prog];
        } else {
            sp.argv = command_words(prog.as_bytes()).map(sys::cstr_b).collect();
            sp.name = sp.argv[0].to_string_lossy().into_owned();
        }
        return Ok(sp);
    }
    sp.argv.push(argv0.unwrap_or_else(|| prog.clone()));
    sp.prog = Some(prog);
    for &x in &a[1..] {
        sp.argv.push(command_string(th, x)?);
    }
    Ok(sp)
}
fn build_env(sp: &Spec) -> Option<Vec<CString>> {
    use std::os::unix::ffi::OsStrExt;
    if sp.env.is_empty() && !sp.unsetenv_others {
        return None;
    }
    let mut vars = vec![];
    if !sp.unsetenv_others {
        for (key, value) in std::env::vars_os() {
            if sp.env.iter().any(|(k, _)| k.as_bytes() == key.as_bytes()) { continue; }
            let mut bytes = key.as_bytes().to_vec();
            bytes.push(b'=');
            bytes.extend_from_slice(value.as_bytes());
            vars.push(sys::cstr_b(&bytes));
        }
    }
    for (k, v) in &sp.env {
        if let Some(v) = v {
            vars.push(sys::cstr_b(&[k.as_bytes(), b"=", v.as_bytes()].concat()));
        }
    }
    Some(vars)
}
/// Like dln_find_exe_r, skip non-executable PATH entries. A path specified
/// directly (with a slash) goes to exec unchanged, preserving its errno.
fn find_program(sp: &Spec) -> Option<CString> {
    use std::os::unix::ffi::OsStrExt;
    if sp.shell { return None }
    let prog = sp.prog.as_ref().unwrap_or(&sp.argv[0]);
    if prog.as_bytes().contains(&b'/') { return Some(prog.clone()) }
    let inherited = std::env::var_os("PATH");
    let path = sp.env.iter().find(|(k, _)| k.as_bytes() == b"PATH").and_then(|(_, v)| v.as_ref()).map(|s| s.as_bytes())
        .or_else(|| inherited.as_ref().map(|s| s.as_bytes())).unwrap_or(b"/bin:/usr/bin");
    for dir in path.split(|&b| b == b':') {
        let dir = if dir.is_empty() { b".".as_slice() } else { dir };
        let name = [dir, b"/", prog.as_bytes()].concat();
        let candidate = sys::cstr_b(&name);
        if unsafe { sys::access(candidate.as_ptr(), libc::X_OK) } == 0 &&
            sys::stat_path_bytes(&name, true).is_ok_and(|s| s.mode & libc::S_IFMT == libc::S_IFREG) {
            return Some(candidate);
        }
    }
    None
}

/// Internal descriptors must never occupy a file number the caller mentions.
/// This includes both sides of a redirect and the pipe reporting exec errors.
fn private_fd(sp: &Spec, fd: i32) -> bool {
    fd >= 3 && !sp.redirs.iter().any(|(target, src)| {
        *target == fd || matches!(src, Src::Fd(n) | Src::Child(n) if *n == fd)
    })
}
fn duplicate_fd(th: &mut Thread, sp: &Spec, fd: i32) -> R<OwnedFd> {
    let mut min = 3;
    loop {
        let result = unsafe { sys::fcntl(fd, libc::F_DUPFD_CLOEXEC, min) };
        if result < 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "dup")); }
        let dup = unsafe { OwnedFd::from_raw_fd(result) };
        if private_fd(sp, result) { return Ok(dup); }
        min = result + 1;
    }
}
fn move_fd(th: &mut Thread, sp: &Spec, fd: OwnedFd) -> R<OwnedFd> {
    if private_fd(sp, fd.as_raw_fd()) { Ok(fd) } else { duplicate_fd(th, sp, fd.as_raw_fd()) }
}
fn make_pipe(th: &mut Thread, sp: &Spec) -> R<(OwnedFd, OwnedFd)> {
    crate::io::ownership::drain();
    let mut fds = [-1; 2];
    if unsafe { sys::pipe2(fds.as_mut_ptr(), sys::O_CLOEXEC) } < 0 {
        return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "pipe(2)"));
    }
    let (r, w) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    Ok((move_fd(th, sp, r)?, move_fd(th, sp, w)?))
}
/// Resolve :child links before fork. All aliases of one path must refer to
/// the same open file description, regardless of Hash insertion order.
fn redirects(th: &mut Thread, sp: &Spec) -> R<(Vec<OwnedFd>, Vec<(i32, i32)>)> {
    let mut index = std::collections::HashMap::new();
    for (i, (target, _)) in sp.redirs.iter().enumerate() {
        if index.insert(*target, i).is_some() {
            return Err(th.arg_error(format!("fd {target} specified twice")));
        }
    }
    let mut roots = Vec::with_capacity(sp.redirs.len());
    for (i, (_, src)) in sp.redirs.iter().enumerate() {
        let mut slot = i;
        if let Src::Child(first) = src {
            let mut steps = 0;
            while let Src::Child(from) = &sp.redirs[slot].1 {
                if steps >= sp.redirs.len() {
                    return Err(th.arg_error(format!("cyclic child fd redirection from {first}")));
                }
                let Some(&next) = index.get(from) else {
                    return Err(th.arg_error(format!("child fd {first} is not redirected")));
                };
                slot = next;
                steps += 1;
            }
            if matches!(sp.redirs[slot].1, Src::Close) {
                return Err(th.arg_error(format!("child fd {first} is not redirected")));
            }
        }
        roots.push(slot);
    }
    let mut files = Vec::new();
    let mut sources = Vec::with_capacity(sp.redirs.len());
    for (target, src) in &sp.redirs {
        let file = match src {
            // A self mapping keeps the original open file description.
            // Child links can safely use it directly: targets are unique.
            Src::Fd(fd) if fd == target => {
                sources.push(*fd);
                continue;
            }
            Src::Fd(fd) => duplicate_fd(th, sp, *fd)?,
            Src::Path(path, flags, mode) => {
                let fd = crate::io::redirect_fd(th, path.as_bytes(), *flags, *mode)?;
                move_fd(th, sp, unsafe { OwnedFd::from_raw_fd(fd) })?
            }
            Src::Child(_) | Src::Close => {
                sources.push(-1);
                continue;
            }
        };
        sources.push(file.as_raw_fd());
        files.push(file);
    }
    let ops = sp.redirs.iter().zip(roots).map(|((target, _), slot)| {
        let source = match &sp.redirs[slot].1 {
            Src::Fd(fd) if fd == target => *target,
            _ => sources[slot],
        };
        (*target, source)
    }).collect();
    Ok((files, ops))
}
/// Prepare pointers and open redirect files before fork. The owned file
/// descriptors are closed automatically on every error and in the parent.
struct ExecArgs {
    _env: Option<Vec<CString>>,
    envp: Option<Vec<*const i8>>,
    argv: Vec<*const i8>,
    program: Option<CString>,
    _files: Vec<OwnedFd>,
    ops: Vec<(i32, i32)>,
    fd_limit: i32,
}
impl ExecArgs {
    fn new(th: &mut Thread, sp: &Spec) -> R<Self> {
        let (files, ops) = redirects(th, sp)?;
        let env = build_env(sp);
        let pointers = |args: &[CString]| args.iter().map(|s| s.as_ptr()).chain(std::iter::once(std::ptr::null())).collect();
        let envp = env.as_ref().map(|e| pointers(e));
        let mut argv: Vec<*const i8> = pointers(&sp.argv);
        argv.insert(0, c"sh".as_ptr()); // reserved for ENOEXEC fallback
        let fd_limit = if sp.close_others { unsafe { libc::sysconf(libc::_SC_OPEN_MAX) }.clamp(4096, i32::MAX as _) as i32 } else { 0 };
        Ok(Self { _env: env, envp, argv, program: find_program(sp), _files: files, ops, fd_limit })
    }
}
/// Applies redirections etc. in the child (or in-process for exec). Only raw syscalls.
unsafe fn child_setup(sp: &Spec, args: &ExecArgs, redirected: &mut usize) -> i32 {
    if let Some(pg) = sp.pgroup {
        if sys::setpgid(0, pg) < 0 { return sys::errno(); }
    }
    if sp.close_others {
        // Set CLOEXEC before dup2, which clears the bit for all destinations.
        // The error pipe must stay usable until execve succeeds.
        if libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, libc::CLOSE_RANGE_CLOEXEC) < 0 {
            for fd in 3..args.fd_limit { sys::set_cloexec(fd, true); }
        }
    }
    for &(target, from) in &args.ops {
        if from < 0 {
            if sys::close(target) < 0 { return sys::errno(); }
        } else if target == from {
            // dup2(fd, fd) would leave CLOEXEC set. Failed exec must
            // leave the IO accessible with that bit cleared.
            let flags = sys::fcntl(target, sys::F_GETFD);
            if flags < 0 || sys::fcntl(target, sys::F_SETFD, flags & !sys::FD_CLOEXEC) < 0 {
                return sys::errno();
            }
        } else if sys::dup2(from, target) < 0 {
            return sys::errno();
        }
        *redirected += 1;
    }
    if let Some(d) = &sp.chdir {
        if sys::chdir(d.as_ptr()) < 0 {
            // A negative error is specific to chdir. Send it through
            // the same pipe as exec errors so the parent can name the path.
            return -sys::errno();
        }
    }
    if let Some(m) = sp.umask { sys::umask(m); }
    for (resource, limit) in &sp.limits {
        if libc::setrlimit(*resource as _, limit) < 0 { return sys::errno(); }
    }
    if let Some(gid) = sp.gid {
        if libc::setgid(gid) < 0 { return sys::errno(); }
    }
    if let Some(uid) = sp.uid {
        if libc::setuid(uid) < 0 { return sys::errno(); }
    }
    for fd in 0..=2 { sys::set_nonblock(fd, false); }
    0
}
unsafe fn do_exec(sp: &Spec, args: &mut ExecArgs) -> i32 {
    let envp = args.envp.as_ref().map(|v| v.as_ptr()).unwrap_or(environ);
    if sp.shell {
        // Like proc_exec_sh, report an empty command through the child error
        // pipe so system returns nil and the parent records status 127.
        if sp.argv[0].as_bytes().iter().all(|c| matches!(c, b' ' | b'\t' | b'\n')) {
            return libc::ENOENT;
        }
        let argv = [c"sh".as_ptr(), c"-c".as_ptr(), sp.argv[0].as_ptr(), std::ptr::null()];
        execve(c"/bin/sh".as_ptr(), argv.as_ptr(), envp);
        return sys::errno();
    }
    let Some(prog) = &args.program else { return libc::ENOENT };
    execve(prog.as_ptr(), args.argv.as_ptr().add(1), envp);
    let e = sys::errno();
    if e == libc::ENOEXEC {
        args.argv[1] = prog.as_ptr();
        execve(c"/bin/sh".as_ptr(), args.argv.as_ptr(), envp);
    }
    e
}
/// fork + exec; returns the pid or raises (exec failure is reported through a pipe).
pub fn spawn_spec(th: &mut Thread, sp: &Spec) -> R<Result<i32, i32>> {
    crate::io::flush_stdout(th);
    let mut args = ExecArgs::new(th, sp)?;
    let (ep_read, ep_write) = make_pipe(th, sp)?;
    let pid = unsafe { sys::fork() };
    if pid < 0 {
        let error = sys::errno();
        return Err(crate::exception::raise_errno_at(th, error, "", "fork(2)"));
    }
    if pid == 0 {
        unsafe {
            sys::close(ep_read.as_raw_fd());
            let mut redirected = 0;
            let mut e = child_setup(sp, &args, &mut redirected);
            if e == 0 {
                e = do_exec(sp, &mut args);
            }
            let b = e.to_ne_bytes();
            while sys::write(ep_write.as_raw_fd(), b.as_ptr(), 4) < 0 && sys::errno() == libc::EINTR {}
            sys::_exit(127);
        }
    }
    drop(ep_write);
    drop(args);
    let mut b = [0u8; 4];
    let n = sys::read_fd(ep_read.as_raw_fd(), &mut b);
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
    if e < 0 {
        if let Some(dir) = &sp.chdir {
            return crate::io::path_error(th, -e, "", dir.as_bytes(), ENC_BINARY);
        }
    }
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
    let (reader, writer) = make_pipe(th, &sp)?;
    sp.redirs.push((1, Src::Fd(writer.as_raw_fd())));
    let r = spawn_spec(th, &sp)?;
    drop(writer);
    let pid = match r {
        Ok(p) => p,
        Err(e) => return Err(exec_error(th, e, &sp)),
    };
    let mut out = vec![];
    let mut buf = [0u8; 65536];
    loop {
        let n = sys::read_fd(reader.as_raw_fd(), &mut buf);
        if n <= 0 {
            break;
        }
        out.extend_from_slice(&buf[..n as usize]);
    }
    drop(reader);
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
    // Coercion can execute Ruby, resize a prior string, or trigger GC.
    // Complete it and detach any copy-on-write buffers before taking raw
    // pointers. No callbacks or allocations may occur from then to syscall.
    for (i, &x) in a[1..].iter().enumerate() {
        if is_string(x) {
            crate::string::modify(th, x)?;
        } else {
            v[i] = expect_int(th, x)? as libc::c_long;
        }
    }
    for &x in &a[1..] {
        if is_string(x) {
            crate::string::modify(th, x)?;
            str_bytes(x).as_mut_slice();
        }
    }
    for (i, &x) in a[1..].iter().enumerate() {
        if is_string(x) { v[i] = str_bytes(x).as_mut_ptr_raw() as libc::c_long; }
    }
    let r = unsafe { libc::syscall(num, v[0], v[1], v[2], v[3], v[4], v[5]) };
    if r == -1 {
        let e = std::io::Error::last_os_error();
        return Err(crate::exception::raise_errno(th, &e, ""));
    }
    // These syscalls may act on an fd with a live Ruby wrapper. Protect
    // its replacement even if it denotes the very same regular file.
    #[cfg(target_arch = "x86_64")]
    let dup2 = num == libc::SYS_dup2 && v[0] as i32 != v[1] as i32;
    #[cfg(not(target_arch = "x86_64"))]
    let dup2 = false;
    if num == libc::SYS_close {
        descriptor_replaced(v[0] as i32);
    } else if num == libc::SYS_dup3 || dup2 {
        descriptor_replaced(r as i32);
    }
    Ok(fix(r as i64))
}
fn descriptor_replaced(fd: i32) {
    crate::io::ownership::forget(fd);
    jdruby_runtime::sched_fd_closed(fd);
}
fn k_exec(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    let mut a = a;
    if let Some(k) = kw {
        a.push(k);
    }
    let sp = parse_spawn(th, &a)?;
    crate::io::flush_stdout(th);
    let mut args = ExecArgs::new(th, &sp)?;
    let saved_dir = if sp.chdir.is_some() {
        let dir = std::fs::File::open(".").map_err(|e| crate::exception::raise_errno(th, &e, "."))?;
        Some(move_fd(th, &sp, dir.into())?)
    } else {
        None
    };
    let mut redirected = 0;
    let e = unsafe {
        let saved_mask = sp.umask.map(|_| {
            let mask = sys::umask(0);
            sys::umask(mask);
            mask
        });
        let setup = child_setup(&sp, &args, &mut redirected);
        let e = if setup != 0 { setup } else { do_exec(&sp, &mut args) };
        if let Some(dir) = saved_dir { sys::fchdir(dir.as_raw_fd()); }
        if let Some(mask) = saved_mask { sys::umask(mask); }
        e
    };
    // A failed Kernel.exec leaves successful redirections in place. Only
    // touch the registry here, never in the child between fork and exec.
    for &(target, from) in &args.ops[..redirected] {
        if target != from { descriptor_replaced(target); }
    }
    Err(exec_error(th, e, &sp))
}
/// Process._fork (3.1+): the raw fork every fork path goes through, so a prepended
/// override (ActiveSupport::ForkTracker, connection pools) sees each fork.
fn p_raw_fork(th: &mut Thread, _s: Value, _a: &[Value], _b: Value) -> R {
    crate::conc::ractor_before_fork(th)?;
    crate::io::flush_stdout(th);
    crate::io::ownership::drain();
    let pid = unsafe { sys::fork() };
    if pid < 0 {
        return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "fork(2)"));
    }
    if pid == 0 {
        jdruby_runtime::sched_after_fork();
        crate::conc::ractor_after_fork();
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
/// Own both ends until a fork succeeds. Every failed conversion, pipe or
/// spawn drops all descriptors, including half of a duplex pair.
fn popen_spec(th: &mut Thread, class: Value, mut sp: Spec, mode: &crate::io::Mode, fork: bool, b: Value) -> R {
    if !mode.r && !mode.w { return Err(th.arg_error("invalid access mode")); }
    let read_pipe = if mode.r { Some(make_pipe(th, &sp)?) } else { None };
    let write_pipe = if mode.w { Some(make_pipe(th, &sp)?) } else { None };
    let pid = if fork {
        // IO.popen("-") goes through Process._fork. In the child, the
        // caller receives nil and communicates through standard streams.
        let pid = call(th, vm().c.process, intern("_fork"), &[])?;
        let pid = io_int(th, pid)?;
        if pid == 0 {
            if let Some((_, w)) = read_pipe.as_ref() {
                if unsafe { sys::dup2(w.as_raw_fd(), 1) } < 0 {
                    return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "dup2"));
                }
            }
            if let Some((r, _)) = write_pipe.as_ref() {
                if unsafe { sys::dup2(r.as_raw_fd(), 0) } < 0 {
                    return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "dup2"));
                }
            }
            drop(read_pipe);
            drop(write_pipe);
            if b.is_nil() { return Ok(Value::NIL); }
            let code = match yield1(th, b, Value::NIL) {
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
        pid
    } else {
        if let Some((_, w)) = read_pipe.as_ref() {
            sp.redirs.push((1, Src::Fd(w.as_raw_fd())));
        }
        if let Some((r, _)) = write_pipe.as_ref() {
            sp.redirs.push((0, Src::Fd(r.as_raw_fd())));
        }
        spawn_spec(th, &sp)?.map_err(|e| exec_error(th, e, &sp))?
    };
    let (fd, wfd) = match (read_pipe, write_pipe) {
        (Some((r, _)), Some((_, w))) => (r.into_raw_fd(), w.into_raw_fd()),
        (Some((r, _)), None) => (r.into_raw_fd(), -1),
        (None, Some((_, w))) => (w.into_raw_fd(), -1),
        (None, None) => unreachable!(),
    };
    let _g = root_scope();
    let v = root(new_io_fd(class, fd, mode.r, mode.w, None));
    let i = io(v).unwrap();
    i.wfd = wfd;
    i.own_descriptors();
    i.duplex = wfd >= 0;
    i.pid = pid;
    i.sync = true;
    i.binmode = mode.bin;
    i.wnl = mode.wnl;
    (i.ext_enc, i.int_enc) = crate::io::ext_int_to_encs(mode.ext, mode.int_);
    if b.is_nil() { return Ok(v); }
    let result = yield1(th, b, v);
    if io(v).is_some_and(|i| !i.closed) {
        call_str(th, v, "close", &[])?;
    }
    result
}
pub fn popen_str(th: &mut Thread, cmd: &str, mode: &str) -> R {
    let _g = root_scope();
    let sp = parse_spawn(th, &[root(str_from(cmd))])?;
    let md = crate::io::mode_arg(th, Some(root(str_from(mode))), None, "r")?;
    popen_spec(th, vm().c.io, sp, &md, false, Value::NIL)
}
pub fn popen(th: &mut Thread, c: Value, a: &[Value], b: Value) -> R {
    let _g = root_scope();
    th.take_kw();
    let mut argv = a;
    let mut opts = None;
    let mut env = None;
    if argv.len() > 1 {
        if let Some(h) = exec_hash(th, argv[argv.len() - 1])? {
            opts = Some(root(h));
            argv = &argv[..argv.len() - 1];
        }
    }
    if argv.len() > 1 {
        if let Some(h) = exec_hash(th, argv[0])? {
            env = Some(root(h));
            argv = &argv[1..];
        }
    }
    check_args(th, argv, 1, 2)?;
    // A one-element Array is always argv, even when its name contains spaces.
    let (mut sp, fork) = if let Some(items) = check_ary(th, argv[0])? {
        (parse_command(th, &ary(root(items)).to_vec(), false)?, false)
    } else {
        let cmd = root(expect_str(th, argv[0])?);
        if str_bytes(cmd).as_slice() == b"-" { (Spec::default(), true) }
        else { (parse_spawn(th, &[cmd])?, false) }
    };
    if !fork {
        if let Some(opt) = opts {
            let exec = root(hash_new());
            for (k, v) in hash_pairs(opt) {
                if is_symbol(k) && matches!(sym_str(k), "mode" | "flags" | "external_encoding" | "internal_encoding" | "encoding" |
                    "binmode" | "textmode" | "autoclose" | "newline" | "universal_newline" | "crlf_newline" | "cr_newline" |
                    "invalid" | "undef" | "replace" | "fallback") { continue; }
                hash_set(th, exec, k, v)?;
            }
            parse_opts(th, &mut sp, exec)?;
        }
        if let Some(env) = env { parse_env(th, &mut sp, env)?; }
    }
    let mode = crate::io::mode_arg(th, argv.get(1).copied(), opts, "r")?;
    popen_spec(th, c, sp, &mode, fork, b)
}

// ---- Process module -------------------------------------------------------------------------
fn sig_arg(th: &mut Thread, v: Value) -> R<i32> {
    if is_integer(v) {
        return io_int(th, v);
    }
    let s = if is_symbol(v) {
        sym_str(v).to_string()
    } else if is_string(v) {
        str_lossy(v)
    } else {
        return Err(th.arg_error("bad signal type"));
    };
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r.to_string()),
        None => (false, s),
    };
    match sys::signo(&s) {
        Some(n) => Ok(if neg { -n } else { n }),
        None => Err(th.arg_error(format!("unsupported signal 'SIG{}'", s.trim_start_matches("SIG")))),
    }
}
fn p_kill(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    if a.len() < 2 { return Err(raise_argc(th, a.len(), 2, -1)); }
    let sig = sig_arg(th, a[0])?;
    for &x in &a[1..] {
        let pid = io_int(th, x)?;
        let result = if sig < 0 {
            let sig = sig.checked_abs().ok_or_else(|| crate::exception::raise_errno_at(th, libc::EINVAL, "", ""))?;
            unsafe { libc::killpg(pid, sig) }
        } else {
            // pid zero targets the caller's process group. The synchronous
            // Ruby trap shortcut applies only to the caller's actual pid.
            if pid == std::process::id() as i32 && self_signal(th, sig)? { continue; }
            unsafe { sys::kill(pid, sig) }
        };
        if result < 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "")); }
    }
    Ok(usz(a.len() - 1))
}
fn p_wait(th: &mut Thread, a: &[Value], two: bool) -> R {
    check_args(th, a, 0, 2)?;
    let pid = match a.first() {
        Some(&v) => io_int(th, v)?,
        _ => -1,
    };
    let fl = match a.get(1) {
        Some(&v) if !v.is_nil() => io_uint(th, v)? as i32,
        _ => 0,
    };
    match waitpid(th, pid, fl)? {
        None => { set_status(Value::NIL); Ok(Value::NIL) },
        Some(s) => {
            let p = fix(ps(s).0 as i64);
            Ok(if two { ary_new(vec![p, s]) } else { p })
        }
    }
}
/// clock_gettime and clock_getres share clock identifiers and output units.
/// Keep nanoseconds integral until the final conversion to a float unit.
pub(crate) fn clock(th: &mut Thread, a: &[Value], resolution: bool) -> R {
    check_args(th, a, 1, 2)?;
    let syscall = if resolution { "clock_getres" } else { "clock_gettime" };
    let err = |th: &mut Thread, e: i32| crate::exception::raise_errno_at(th, e, "", syscall);
    let posix = |th: &mut Thread, id: i32| -> R<i128> {
        let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        let rc = unsafe { if resolution { libc::clock_getres(id, &mut ts) } else { libc::clock_gettime(id, &mut ts) } };
        if rc < 0 { return Err(err(th, sys::errno())); }
        Ok(ts.tv_sec as i128 * 1_000_000_000 + ts.tv_nsec as i128)
    };
    let ns = if is_symbol(a[0]) {
        match sym_str(a[0]) {
            "CLOCK_REALTIME" => posix(th, libc::CLOCK_REALTIME)?,
            "CLOCK_MONOTONIC" => posix(th, libc::CLOCK_MONOTONIC)?,
            "CLOCK_PROCESS_CPUTIME_ID" => posix(th, libc::CLOCK_PROCESS_CPUTIME_ID)?,
            "CLOCK_THREAD_CPUTIME_ID" => posix(th, libc::CLOCK_THREAD_CPUTIME_ID)?,
            "GETTIMEOFDAY_BASED_CLOCK_REALTIME" => {
                if resolution { 1000 } else { posix(th, libc::CLOCK_REALTIME)? / 1000 * 1000 }
            }
            "TIME_BASED_CLOCK_REALTIME" => {
                if resolution { 1_000_000_000 } else { unsafe { libc::time(std::ptr::null_mut()) as i128 * 1_000_000_000 } }
            }
            "GETRUSAGE_BASED_CLOCK_PROCESS_CPUTIME_ID" => {
                if resolution {
                    1000
                } else {
                    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
                    if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) } < 0 { return Err(err(th, sys::errno())); }
                    let (u, s) = (usage.ru_utime, usage.ru_stime);
                    (u.tv_sec + s.tv_sec) as i128 * 1_000_000_000 + (u.tv_usec + s.tv_usec) as i128 * 1000
                }
            }
            "CLOCK_BASED_CLOCK_PROCESS_CPUTIME_ID" => {
                if resolution { 1000 } else { posix(th, libc::CLOCK_PROCESS_CPUTIME_ID)? / 1000 * 1000 }
            }
            name @ ("TIMES_BASED_CLOCK_MONOTONIC" | "TIMES_BASED_CLOCK_PROCESS_CPUTIME_ID") => {
                let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as i128;
                let ticks = if resolution { 1 } else {
                    let mut t: libc::tms = unsafe { std::mem::zeroed() };
                    let x = unsafe { libc::times(&mut t) };
                    if x == -1 { return Err(err(th, sys::errno())); }
                    if name == "TIMES_BASED_CLOCK_MONOTONIC" { x } else { t.tms_utime + t.tms_stime }
                };
                ticks as i128 * 1_000_000_000 / hz
            }
            _ => return Err(err(th, libc::EINVAL)),
        }
    } else {
        let id = io_int(th, a[0])?;
        posix(th, id)?
    };
    let unit = arg(a, 1);
    let name = if unit.is_nil() { "float_second" } else if is_symbol(unit) { sym_str(unit) } else { "" };
    Ok(match name {
        "nanosecond" => int_from_i128(ns),
        "microsecond" => int_from_i128(ns.div_euclid(1000)),
        "millisecond" => int_from_i128(ns.div_euclid(1_000_000)),
        "second" => int_from_i128(ns.div_euclid(1_000_000_000)),
        "float_microsecond" => float_new(ns as f64 / 1e3),
        "float_millisecond" => float_new(ns as f64 / 1e6),
        "float_second" => float_new(ns as f64 / 1e9),
        "hertz" if resolution => float_new(1e9 / ns as f64),
        _ => {
            let s = inspect_str(th, unit)?;
            return Err(th.arg_error(format!("unexpected unit: {}", s)));
        }
    })
}
fn supplementary_groups() -> Result<Vec<libc::gid_t>, i32> {
    let count = unsafe { libc::getgroups(0, std::ptr::null_mut()) };
    if count < 0 { return Err(sys::errno()); }
    let mut gids = vec![0; count as usize];
    let found = unsafe { libc::getgroups(count, gids.as_mut_ptr()) };
    if found < 0 { return Err(sys::errno()); }
    gids.truncate(found as usize);
    Ok(gids)
}
pub(crate) fn group_member(gid: libc::gid_t) -> bool {
    gid == unsafe { sys::getgid() } || gid == unsafe { sys::getegid() }
        || supplementary_groups().is_ok_and(|gids| gids.contains(&gid))
}
fn groups(th: &mut Thread) -> R {
    let gids = supplementary_groups().map_err(|e| crate::exception::raise_errno_at(th, e, "", ""))?;
    Ok(ary_new(gids.into_iter().map(|g| fix(g as i64)).collect()))
}
fn group_limit() -> i64 {
    let n = unsafe { libc::sysconf(libc::_SC_NGROUPS_MAX) };
    if n > 0 { n as i64 } else { 65536 }
}
fn max_groups() -> i64 {
    let configured = ivar_get(vm().c.process, intern("__maxgroups"));
    if configured.is_fixnum() { configured.as_fixnum() } else { group_limit() }
}

// Process::UID and Process::GID have parallel interfaces. On Linux, query
// the kernel for the saved ID too, including after a direct Sys operation.
static SWITCHING_UID: AtomicBool = AtomicBool::new(false);
static SWITCHING_GID: AtomicBool = AtomicBool::new(false);
const KEEP_ID: u32 = u32::MAX;
fn check_id_switch<const USER: bool>(th: &mut Thread) -> R<&'static AtomicBool> {
    let flag = if USER { &SWITCHING_UID } else { &SWITCHING_GID };
    if flag.load(Ordering::Relaxed) {
        let what = if USER { "UID" } else { "GID" };
        return Err(th.runtime_error(format!("can't handle {what} while evaluating block given to Process::UID.switch method")));
    }
    Ok(flag)
}
fn id_result(th: &mut Thread, rc: i32) -> R<()> {
    if rc == 0 { Ok(()) } else { Err(crate::exception::raise_errno_at(th, sys::errno(), "", "")) }
}
fn ids<const USER: bool>(th: &mut Thread) -> R<(u32, u32, u32)> {
    let (mut r, mut e, mut s) = (0, 0, 0);
    let rc = unsafe {
        if USER { libc::getresuid(&mut r, &mut e, &mut s) }
        else { libc::getresgid(&mut r, &mut e, &mut s) }
    };
    id_result(th, rc)?;
    Ok((r, e, s))
}
fn set_ids<const USER: bool>(th: &mut Thread, r: u32, e: u32, s: u32) -> R<()> {
    let rc = unsafe {
        if USER { libc::setresuid(r, e, s) } else { libc::setresgid(r, e, s) }
    };
    id_result(th, rc)
}
fn switch_ids<const USER: bool>(th: &mut Thread, _: Value, _: &[Value], b: Value) -> R {
    let active = check_id_switch::<USER>(th)?;
    let (real, effective, saved) = ids::<USER>(th)?;
    let next = if real != effective { real } else if effective != saved { saved } else {
        return Err(crate::exception::raise_errno_at(th, libc::EPERM, "", ""));
    };
    set_ids::<USER>(th, KEEP_ID, next, KEEP_ID)?;
    if b.is_nil() { return Ok(fix(effective as i64)); }
    active.store(true, Ordering::Relaxed);
    let result = yield1(th, b, Value::NIL);
    active.store(false, Ordering::Relaxed);
    // Restore even across exceptions and non-local block exits.
    set_ids::<USER>(th, KEEP_ID, effective, KEEP_ID)?;
    result
}
fn init_ids<const USER: bool>(process: Value, sys: Value) {
    let module = define_module_under(process, if USER { "UID" } else { "GID" });
    let name = if USER { "uid" } else { "gid" };
    let rid: RFn = |_, _, _, _| Ok(fix(unsafe { if USER { libc::getuid() } else { libc::getgid() } } as i64));
    let eid: RFn = |_, _, _, _| Ok(fix(unsafe { if USER { libc::geteuid() } else { libc::getegid() } } as i64));
    def_mf(module, "rid", 0, rid);
    def_mf(module, "eid", 0, eid);
    def_mf(sys, &format!("get{name}"), 0, rid);
    def_mf(sys, &format!("gete{name}"), 0, eid);
    def_mf(module, "from_name", 1, |th, _, a, _| Ok(fix(id_arg(th, a[0], USER)? as i64)));
    def_mf(module, "re_exchangeable?", 0, |_, _, _, _| Ok(Value::TRUE));
    def_mf(module, "sid_available?", 0, |_, _, _, _| Ok(Value::TRUE));
    def_mf(module, "switch", 0, switch_ids::<USER>);
    def_mf(module, "re_exchange", 0, |th, _, _, _| {
        check_id_switch::<USER>(th)?;
        let (r, e, _) = ids::<USER>(th)?;
        set_ids::<USER>(th, e, r, r)?;
        Ok(fix(r as i64))
    });
    def_mf(module, "change_privilege", 1, |th, _, a, _| {
        check_id_switch::<USER>(th)?;
        let id = id_arg(th, a[0], USER)?;
        set_ids::<USER>(th, id, id, id)?;
        Ok(a[0])
    });
    def_mf(module, "grant_privilege", 1, |th, _, a, _| {
        check_id_switch::<USER>(th)?;
        let id = id_arg(th, a[0], USER)?;
        let real = ids::<USER>(th)?.0;
        set_ids::<USER>(th, KEEP_ID, id, if real == id { KEEP_ID } else { id })?;
        Ok(a[0])
    });
    def_alias(singleton_class_of(module).unwrap(), "eid=", "grant_privilege");

    // Unlike Sys.setuid/setgid the Process setters only change the named
    // field, preserving both other credentials.
    def_mf(process, &format!("{name}="), 1, |th, _, a, _| {
        check_id_switch::<USER>(th)?;
        let id = id_arg(th, a[0], USER)?;
        set_ids::<USER>(th, id, KEEP_ID, KEEP_ID)?;
        Ok(a[0])
    });
    def_mf(process, &format!("e{name}="), 1, |th, _, a, _| {
        check_id_switch::<USER>(th)?;
        let id = id_arg(th, a[0], USER)?;
        set_ids::<USER>(th, KEEP_ID, id, KEEP_ID)?;
        Ok(a[0])
    });
    def_mf(sys, &format!("set{name}"), 1, |th, _, a, _| {
        check_id_switch::<USER>(th)?;
        let id = id_arg(th, a[0], USER)?;
        let rc = unsafe { if USER { libc::setuid(id) } else { libc::setgid(id) } };
        id_result(th, rc)?;
        Ok(Value::NIL)
    });
    def_mf(sys, &format!("sete{name}"), 1, |th, _, a, _| {
        check_id_switch::<USER>(th)?;
        let id = id_arg(th, a[0], USER)?;
        let rc = unsafe { if USER { libc::seteuid(id) } else { libc::setegid(id) } };
        id_result(th, rc)?;
        Ok(Value::NIL)
    });
    def_mf(sys, &format!("setre{name}"), 2, |th, _, a, _| {
        check_id_switch::<USER>(th)?;
        let r = id_arg(th, a[0], USER)?;
        let e = id_arg(th, a[1], USER)?;
        let rc = unsafe { if USER { libc::setreuid(r, e) } else { libc::setregid(r, e) } };
        id_result(th, rc)?;
        Ok(Value::NIL)
    });
    def_mf(sys, &format!("setres{name}"), 3, |th, _, a, _| {
        check_id_switch::<USER>(th)?;
        let r = id_arg(th, a[0], USER)?;
        let e = id_arg(th, a[1], USER)?;
        let s = id_arg(th, a[2], USER)?;
        set_ids::<USER>(th, r, e, s)?;
        Ok(Value::NIL)
    });
}
pub fn init() {
    vm().builtin_features.insert("jdruby/etc_native.so".into(), etc::define);
    // A standalone binary or static bundle can lack the platform extension.
    if resolve_feature("etc.so").is_none() {
        vm().builtin_features.insert("etc".into(), |th| require(th, "jdruby/etc").map(|_| ()));
    }
    let c = &vm().c;
    let p = c.process;
    gvar_readonly("$?", |_| Ok(last_status()));
    let stc = define_class_under(p, "Status", c.object);
    cdata(stc).alloc = Some(|_, c| Ok(typed_new(c, Kind::Struct, Box::new(PStatus { pid: 0, st: 0, error: 0 }))));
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
        ("==", 1, |th, s, a, _| Ok(bool_v(s == a[0] || rb_eq(th, fix(ps(s).1 as i64), a[0])?))),
        ("to_s", 0, |_, s, _, _| { let (pid, st) = ps(s); Ok(str_from_vec(status_desc(pid, st).into_bytes(), ENC_BINARY)) }),
        ("inspect", 0, |_, s, _, _| {
            let (pid, st) = ps(s);
            let desc = if pid == 0 { "uninitialized".to_owned() } else { status_desc(pid, st) };
            Ok(str_from_vec(format!("#<{}: {}>", class_name(obj_class(s)), desc).into_bytes(), ENC_BINARY))
        }),
    ] {
        def(stc, n, ar, f);
    }
    // Process::Status.wait(pid = -1, flags = 0): the Status (pid -1 when there is no child,
    // ECHILD); $? is left alone (rb_process_status_waitv)
    def_s(stc, "wait", -1, |th, _, a, _| {
        check_args(th, a, 0, 2)?;
        let pid = match a.first() { Some(&v) => io_int(th, v)?, None => -1 };
        let flags = match a.get(1) { Some(&v) => io_int(th, v)?, None => 0 };
        wait_status(th, pid, flags)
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
    for (n, v) in [("CLOCK_MONOTONIC_RAW", 4), ("CLOCK_REALTIME_COARSE", 5), ("CLOCK_MONOTONIC_COARSE", 6), ("CLOCK_BOOTTIME", 7), ("CLOCK_REALTIME_ALARM", 8), ("CLOCK_BOOTTIME_ALARM", 9), ("CLOCK_TAI", 11)] {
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
        ("setpgrp", 0, |th, _, _, _| {
            if unsafe { sys::setpgid(0, 0) } < 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "")); }
            Ok(fix(0))
        }),
        ("getpgid", 1, |th, _, a, _| { let p = io_int(th, a[0])?; let r = unsafe { sys::getpgid(p) }; if r < 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "")); } Ok(fix(r as i64)) }),
        ("setpgid", 2, |th, _, a, _| { let p = io_int(th, a[0])?; let g = io_int(th, a[1])?; if unsafe { sys::setpgid(p, g) } < 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "")); } Ok(fix(0)) }),
        ("setsid", 0, |th, _, _, _| { let r = unsafe { sys::setsid() }; if r < 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "")); } Ok(fix(r as i64)) }),
        ("wait", -1, |th, _, a, _| p_wait(th, a, false)),
        ("waitpid", -1, |th, _, a, _| p_wait(th, a, false)),
        ("wait2", -1, |th, _, a, _| p_wait(th, a, true)),
        ("waitpid2", -1, |th, _, a, _| p_wait(th, a, true)),
        ("waitall", 0, wait_all),
        ("detach", 1, detach),
        ("kill", -1, p_kill),
        ("spawn", -1, k_spawn),
        ("exec", -1, k_exec),
        ("fork", 0, k_fork),
        ("_fork", 0, p_raw_fork),
        ("times", 0, |th, _, _, _| { let mut t = sys::tms { utime: 0, stime: 0, cutime: 0, cstime: 0 }; unsafe { sys::times(&mut t) }; let hz = unsafe { sys::sysconf(2) }.max(1) as f64; let tms = const_get_own(vm().c.process, intern("Tms")).unwrap(); call(th, tms, sym::NEW, &[float_new(t.utime as f64 / hz), float_new(t.stime as f64 / hz), float_new(t.cutime as f64 / hz), float_new(t.cstime as f64 / hz)]) }),
        ("last_status", 0, |_, _, _, _| Ok(last_status())),
        ("getrlimit", 1, p_getrlimit),
        ("setrlimit", -1, p_setrlimit),
        ("argv0", 0, |_, _, _, _| Ok(ivar_get(vm().c.process, intern("__argv0")))),
        ("setproctitle", 1, |th, _, a, _| set_title(th, a[0])),
        ("warmup", 0, |_, _, _, _| Ok(Value::TRUE)),
        ("getpriority", 2, |th, _, a, _| {
            let which = io_int(th, a[0])?;
            let who = io_int(th, a[1])?;
            sys::set_errno(0);
            let prio = unsafe { libc::getpriority(which as _, who as _) };
            if prio == -1 && sys::errno() != 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "")); }
            Ok(fix(prio as i64))
        }),
        ("setpriority", 3, |th, _, a, _| {
            let which = io_int(th, a[0])?;
            let who = io_int(th, a[1])?;
            let prio = io_int(th, a[2])?;
            if unsafe { libc::setpriority(which as _, who as _, prio as _) } < 0 {
                return Err(crate::exception::raise_errno_at(th, sys::errno(), "", ""));
            }
            Ok(fix(0))
        }),
        ("groups", 0, |th, _, _, _| groups(th)),
        ("groups=", 1, |th, _, a, _| {
            if !is_array(a[0]) {
                return Err(th.type_error(format!("wrong argument type {} (expected Array)", class_name(obj_class(a[0])))));
            }
            let limit = max_groups();
            if ary_ref(a[0]).len() > limit as usize { return Err(th.arg_error(format!("too many groups, {} max", limit))); }
            let gids = ary_ref(a[0]).to_vec().into_iter().map(|v| id_arg(th, v, false)).collect::<R<Vec<_>>>()?;
            if unsafe { libc::setgroups(gids.len(), gids.as_ptr()) } < 0 {
                return Err(crate::exception::raise_errno_at(th, sys::errno(), "", ""));
            }
            groups(th)
        }),
        ("initgroups", 2, |th, _, a, _| {
            let user = expect_str(th, a[0])?;
            let name = CString::new(str_bytes(user).as_slice()).map_err(|_| th.arg_error("string contains null byte"))?;
            let gid = id_arg(th, a[1], false)?;
            if unsafe { libc::initgroups(name.as_ptr(), gid) } < 0 { return Err(crate::exception::raise_errno_at(th, sys::errno(), "", "")); }
            groups(th)
        }),
        ("maxgroups", 0, |_, _, _, _| Ok(fix(max_groups()))),
        ("maxgroups=", 1, |th, _, a, _| {
            let n = expect_int(th, a[0])?;
            if n <= 0 { return Err(th.arg_error(format!("maxgroups {} should be positive", n))); }
            let limit = fix(n.min(group_limit()));
            ivar_set_raw(vm().c.process, intern("__maxgroups"), limit);
            Ok(limit)
        }),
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
        ("clock_getres", -1, |th, _, a, _| clock(th, a, true)),
    ] {
        def_mf(p, n, ar, f);
    }
    let k = c.kernel;
    for (n, ar, f) in [("system", -1, k_system as RFn), ("`", 1, k_backtick), ("spawn", -1, k_spawn), ("exec", -1, k_exec), ("fork", 0, k_fork), ("syscall", -1, k_syscall)] {
        def_mf(k, n, ar, f);
    }
    let wc = define_class_under(p, "Waiter", c.thread);
    def(wc, "pid", 0, |th, s, _, _| call_str(th, s, "[]", &[intern("pid")]));
    let ids = define_module_under(p, "Sys");
    init_ids::<true>(p, ids);
    init_ids::<false>(p, ids);
    def_mf(p, "getsid", -1, |th, _, a, _| {
        let pid = match a.first() { Some(&v) if !v.is_nil() => io_int(th, v)?, _ => 0 };
        let r = unsafe { libc::getsid(pid) };
        if r < 0 {
            return Err(crate::exception::raise_errno_at(th, sys::errno(), "", ""));
        }
        Ok(fix(r as i64))
    });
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
        None => io_int(th, v),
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
