//! Native services behind lib/jdruby/etc.rb. Use libc so lookups follow the
//! configured name service (including users absent from /etc/passwd).
use crate::exception::raise_errno_code;
use crate::sys;
use crate::util::fix;
use jdruby_runtime::*;
use std::ffi::{CStr, CString};

enum Lookup {
    Id(u32),
    Name(CString),
    Next,
}
impl Lookup {
    fn name(th: &mut Thread, name: Value) -> R<Self> {
        let name = expect_str(th, name)?;
        let c = CString::new(str_bytes(name).as_slice()).map_err(|_| th.arg_error("string contains null byte"))?;
        Ok(Self::Name(c))
    }
    fn id(th: &mut Thread, args: &[Value], default: u32) -> R<Self> {
        check_args(th, args, 0, 1)?;
        let Some(&v) = args.first() else { return Ok(Self::Id(default)) };
        let n = expect_int(th, v)?;
        if !(i32::MIN as i64..=u32::MAX as i64).contains(&n) {
            return Err(th.range_error("integer out of range for unsigned int"));
        }
        Ok(Self::Id(n as u32))
    }
    fn missing(&self, th: &mut Thread, kind: &str) -> R {
        let label = match self {
            Self::Id(n) => n.to_string(),
            Self::Name(s) => s.to_string_lossy().into_owned(),
            Self::Next => return Ok(Value::NIL),
        };
        Err(th.arg_error(format!("can't find {kind} for {label}")))
    }
}

// Copy libc's result before calling any Ruby methods. The get*ent cursors
// below are process-wide and may be advanced by a later call.
unsafe fn field(p: *const libc::c_char, enc: u64) -> Value {
    let bytes = if p.is_null() { &[][..] } else { CStr::from_ptr(p).to_bytes() };
    root(str_from_vec(bytes.to_vec(), enc))
}
fn entry(th: &mut Thread, name: &str, args: &[Value]) -> R {
    let etc = jdruby_runtime::entry::const_get_in(th, vm().c.object, intern("Etc"), false)?;
    let class = jdruby_runtime::entry::const_get_in(th, etc, intern(name), false)?;
    call(th, class, sym::NEW, args)
}

fn passwd(th: &mut Thread, lookup: Lookup) -> R {
    passwd_result(th, lookup, false)
}
pub(super) fn id_by_name(th: &mut Thread, name: CString, user: bool) -> R<u32> {
    let lookup = Lookup::Name(name);
    let id = if user { passwd_result(th, lookup, true)? } else { group_result(th, lookup, true)? };
    Ok(id.as_fixnum() as u32)
}
fn passwd_result(th: &mut Thread, lookup: Lookup, id_only: bool) -> R {
    let _g = root_scope();
    let mut buf = Vec::<libc::c_char>::new();
    let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
    let mut result = std::ptr::null_mut();
    if matches!(lookup, Lookup::Next) {
        result = unsafe { libc::getpwent() };
    } else {
        loop {
            buf.resize(buf.len().max(512) * 2, 0);
            let rc = unsafe {
                match &lookup {
                    Lookup::Id(id) => libc::getpwuid_r(*id, &mut pw, buf.as_mut_ptr(), buf.len(), &mut result),
                    Lookup::Name(s) => libc::getpwnam_r(s.as_ptr(), &mut pw, buf.as_mut_ptr(), buf.len(), &mut result),
                    Lookup::Next => unreachable!(),
                }
            };
            if rc == libc::ERANGE && buf.len() < 1 << 24 { continue }
            if rc != 0 && rc != libc::ENOENT { return Err(raise_errno_code(th, rc, "getpw")) }
            break;
        }
    }
    if result.is_null() { return lookup.missing(th, "user") }
    if id_only { return Ok(fix(unsafe { (*result).pw_uid } as i64)); }
    let locale = crate::string::locale_encoding();
    let fs = crate::string::DEF_EXT.load(std::sync::atomic::Ordering::Relaxed);
    let data = unsafe {
        let p = &*result;
        [
            field(p.pw_name, locale), field(p.pw_passwd, ENC_BINARY), fix(p.pw_uid as i64), fix(p.pw_gid as i64),
            field(p.pw_gecos, locale), field(p.pw_dir, fs), field(p.pw_shell, fs),
        ]
    };
    entry(th, "Passwd", &data)
}
fn group(th: &mut Thread, lookup: Lookup) -> R {
    group_result(th, lookup, false)
}
fn group_result(th: &mut Thread, lookup: Lookup, id_only: bool) -> R {
    let _g = root_scope();
    let mut buf = Vec::<libc::c_char>::new();
    let mut gr: libc::group = unsafe { std::mem::zeroed() };
    let mut result = std::ptr::null_mut();
    if matches!(lookup, Lookup::Next) {
        result = unsafe { libc::getgrent() };
    } else {
        loop {
            buf.resize(buf.len().max(512) * 2, 0);
            let rc = unsafe {
                match &lookup {
                    Lookup::Id(id) => libc::getgrgid_r(*id, &mut gr, buf.as_mut_ptr(), buf.len(), &mut result),
                    Lookup::Name(s) => libc::getgrnam_r(s.as_ptr(), &mut gr, buf.as_mut_ptr(), buf.len(), &mut result),
                    Lookup::Next => unreachable!(),
                }
            };
            if rc == libc::ERANGE && buf.len() < 1 << 24 { continue }
            if rc != 0 && rc != libc::ENOENT { return Err(raise_errno_code(th, rc, "getgr")) }
            break;
        }
    }
    if result.is_null() { return lookup.missing(th, "group") }
    if id_only { return Ok(fix(unsafe { (*result).gr_gid } as i64)); }
    let locale = crate::string::locale_encoding();
    let data = unsafe {
        let g = &*result;
        let members = root(ary_new(Vec::new()));
        let mut ptr = g.gr_mem;
        while !ptr.is_null() && !(*ptr).is_null() {
            ary_push(members, field(*ptr, locale));
            ptr = ptr.add(1);
        }
        [field(g.gr_name, locale), field(g.gr_passwd, ENC_BINARY), fix(g.gr_gid as i64), members]
    };
    entry(th, "Group", &data)
}

fn config_id(th: &mut Thread, key: Value) -> R<i32> {
    i32::try_from(expect_int(th, key)?).map_err(|_| th.range_error("integer out of range for int"))
}
fn config_value(th: &mut Thread, n: libc::c_long, what: &str) -> R {
    if n != -1 { return Ok(int_from_i64(n as i64)) }
    match sys::errno() {
        0 => Ok(Value::NIL),
        e => Err(raise_errno_code(th, e, what)),
    }
}
fn nprocessors(th: &mut Thread, _s: Value, _a: &[Value], _b: Value) -> R {
    // Linux can require a larger bitmap than cpu_set_t on hosts with
    // sparse CPU numbers. Only EINVAL means that growing it can help.
    let mut mask = vec![0usize; 16];
    loop {
        let len = std::mem::size_of_val(mask.as_slice());
        if unsafe { libc::sched_getaffinity(0, len, mask.as_mut_ptr().cast()) } == 0 {
            let count: i64 = mask.iter().map(|word| word.count_ones() as i64).sum();
            if count > 0 { return Ok(fix(count)); }
            break;
        }
        if sys::errno() != libc::EINVAL || len >= 2048 { break; }
        mask.resize(mask.len() * 2, 0);
    }
    sys::set_errno(0);
    let n = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };
    if n < 0 { return Err(raise_errno_code(th, sys::errno(), "sysconf(_SC_NPROCESSORS_ONLN)")); }
    Ok(fix(n as i64))
}

pub(super) fn define(_th: &mut Thread) -> R<()> {
    let etc = define_module("Etc");
    def_mf(etc, "getpwuid", -1, |th, _, a, _| {
        let key = Lookup::id(th, a, unsafe { libc::getuid() })?;
        passwd(th, key)
    });
    def_mf(etc, "getpwnam", 1, |th, _, a, _| {
        let key = Lookup::name(th, a[0])?;
        passwd(th, key)
    });
    def_mf(etc, "getgrgid", -1, |th, _, a, _| {
        let key = Lookup::id(th, a, unsafe { libc::getgid() })?;
        group(th, key)
    });
    def_mf(etc, "getgrnam", 1, |th, _, a, _| {
        let key = Lookup::name(th, a[0])?;
        group(th, key)
    });
    def_mf(etc, "getpwent", 0, |th, _, _, _| passwd(th, Lookup::Next));
    def_mf(etc, "getgrent", 0, |th, _, _, _| group(th, Lookup::Next));
    def_mf(etc, "setpwent", 0, |_, _, _, _| { unsafe { libc::setpwent() }; Ok(Value::NIL) });
    def_mf(etc, "setgrent", 0, |_, _, _, _| { unsafe { libc::setgrent() }; Ok(Value::NIL) });
    def_mf(etc, "endpwent", 0, |_, _, _, _| { unsafe { libc::endpwent() }; Ok(Value::NIL) });
    def_mf(etc, "endgrent", 0, |_, _, _, _| { unsafe { libc::endgrent() }; Ok(Value::NIL) });
    def_mf(etc, "nprocessors", 0, nprocessors);
    def_mf(etc, "getlogin", 0, |th, _, _, _| {
        use std::os::unix::ffi::OsStringExt;
        let login = unsafe { libc::getlogin() };
        let bytes = if !login.is_null() {
            unsafe { CStr::from_ptr(login).to_bytes().to_vec() }
        } else if let Some(user) = std::env::var_os("USER") {
            user.into_vec()
        } else {
            return Ok(Value::NIL);
        };
        crate::io::external_name(th, bytes, crate::string::locale_encoding())
    });
    def_mf(etc, "sysconf", 1, |th, _, a, _| {
        let key = config_id(th, a[0])?;
        sys::set_errno(0);
        config_value(th, unsafe { libc::sysconf(key) }, "sysconf")
    });
    def(vm().c.io, "pathconf", 1, |th, s, a, _| {
        let key = config_id(th, a[0])?;
        let fd = crate::io::io_of(th, s)?.fd;
        sys::set_errno(0);
        config_value(th, unsafe { libc::fpathconf(fd, key) }, "fpathconf")
    });
    def_mf(etc, "confstr", 1, |th, _, a, _| {
        let key = config_id(th, a[0])?;
        let mut buf = Vec::<u8>::new();
        loop {
            sys::set_errno(0);
            let n = unsafe { libc::confstr(key, buf.as_mut_ptr().cast(), buf.len()) };
            if n == 0 { return config_value(th, -1, "confstr") }
            if n <= buf.len() {
                buf.truncate(n - 1);
                return Ok(str_from_vec(buf, ENC_BINARY));
            }
            buf.resize(n, 0);
        }
    });
    def_mf(etc, "uname", 0, |th, _, _, _| {
        let mut data: libc::utsname = unsafe { std::mem::zeroed() };
        if unsafe { libc::uname(&mut data) } != 0 { return Err(raise_errno_code(th, sys::errno(), "uname")) }
        let _g = root_scope();
        let h = root(hash_new());
        for (key, ptr) in [
            ("sysname", data.sysname.as_ptr()), ("nodename", data.nodename.as_ptr()),
            ("release", data.release.as_ptr()), ("version", data.version.as_ptr()),
            ("machine", data.machine.as_ptr()),
        ] {
            hash_set(th, h, intern(key), unsafe { field(ptr, ENC_BINARY) })?;
        }
        Ok(h)
    });
    Ok(())
}
