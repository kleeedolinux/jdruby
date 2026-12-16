//! Embedded files of an ahead-of-time executable (`jdruby build`, cg18).
//!
//! An AOT executable carries an archive of source files (the app, the files
//! it requires, jdruby's `lib/` and the stdlib files used) appended to the
//! executable file. They appear read-only under the absolute path prefix
//! [`PREFIX`] (`/jdruby-embedded/`): `require`, `require_relative`, `load`,
//! `__FILE__`/`__dir__`, `DATA`, `File.read`/`File.open`/`File.exist?` (any
//! `stat`) of such a path see the embedded file. Directories exist
//! implicitly (every proper prefix of a file path) and list ([`read_dir`]:
//! `Dir.glob`, `Dir.children`, `Dir.each_child`, `Dir.entries`, `Dir.new`).
//! Not supported: writes (EROFS).
//!
//! Without an installed archive every query is a single relaxed load.
//!
//! Archive layout (all integers little-endian):
//! `"JDRBVFS1"`, u32 count, then per file: u32 path length, path bytes
//! (relative to `PREFIX`), u64 data length, data. The executable ends with
//! u64 archive offset, u64 archive length, `"JDRBVFS1"`.

use std::sync::OnceLock;

/// Mount point of embedded files.
pub const PREFIX: &str = "/jdruby-embedded/";
pub const MAGIC: &[u8; 8] = b"JDRBVFS1";

pub struct Vfs {
    /// (path relative to `PREFIX`, data), sorted by path.
    files: Vec<(&'static str, &'static [u8])>,
}

static VFS: OnceLock<Vfs> = OnceLock::new();
static LOAD_PATH: OnceLock<Vec<String>> = OnceLock::new();

/// Parses `blob` (the archive, see the module doc) and installs it. Returns
/// false when it is malformed or an archive is installed already.
pub fn install(blob: &'static [u8]) -> bool {
    match parse(blob) {
        Some(v) => VFS.set(v).is_ok(),
        None => false,
    }
}

fn parse(b: &'static [u8]) -> Option<Vfs> {
    let mut at = 0usize;
    let mut take = |n: usize| -> Option<&'static [u8]> {
        let s = b.get(at..at.checked_add(n)?)?;
        at += n;
        Some(s)
    };
    if take(8)? != MAGIC {
        return None;
    }
    let n = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
    let mut files = Vec::with_capacity(n);
    for _ in 0..n {
        let pl = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
        let p = std::str::from_utf8(take(pl)?).ok()?;
        let dl = u64::from_le_bytes(take(8)?.try_into().ok()?) as usize;
        files.push((p, take(dl)?));
    }
    files.sort_by(|a, b| a.0.cmp(b.0));
    Some(Vfs { files })
}

/// Serialises `files` (relative path, data) in the archive layout.
pub fn pack(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut o = Vec::new();
    o.extend_from_slice(MAGIC);
    o.extend_from_slice(&(files.len() as u32).to_le_bytes());
    for (p, d) in files {
        o.extend_from_slice(&(p.len() as u32).to_le_bytes());
        o.extend_from_slice(p.as_bytes());
        o.extend_from_slice(&(d.len() as u64).to_le_bytes());
        o.extend_from_slice(d);
    }
    o
}

/// An archive is installed (this process is an AOT executable with files).
#[inline]
pub fn active() -> bool {
    VFS.get().is_some()
}

/// `p` relative to `PREFIX` with `.`/`..`/`//` resolved, or None when `p`
/// is not under `PREFIX` (or no archive is installed).
fn rel(p: &str) -> Option<String> {
    VFS.get()?;
    let r = p.strip_prefix(PREFIX).or_else(|| (p == PREFIX.trim_end_matches('/')).then_some(""))?;
    let mut parts: Vec<&str> = vec![];
    for c in r.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            c => parts.push(c),
        }
    }
    Some(parts.join("/"))
}

/// Contents of the embedded file at absolute path `p`.
pub fn get(p: &str) -> Option<&'static [u8]> {
    let r = rel(p)?;
    let v = VFS.get()?;
    v.files.binary_search_by(|f| f.0.cmp(r.as_str())).ok().map(|i| v.files[i].1)
}

/// `Some(true)` directory, `Some(false)` file, None: not embedded.
pub fn kind(p: &str) -> Option<bool> {
    let r = rel(p)?;
    if r.is_empty() {
        return Some(true);
    }
    if get(p).is_some() {
        return Some(false);
    }
    let v = VFS.get()?;
    let d = format!("{r}/");
    let i = v.files.partition_point(|f| f.0 < d.as_str());
    v.files.get(i).is_some_and(|f| f.0.starts_with(d.as_str())).then_some(true)
}

/// Names in embedded directory `p` (sorted, without `.`/`..`), None when
/// `p` is not an embedded directory (cg19: Dir.glob/children/each_child/
/// entries of embedded trees, as Zeitwerk and gem loaders need).
pub fn read_dir(p: &str) -> Option<Vec<String>> {
    if kind(p)? != true {
        return None;
    }
    let r = rel(p)?;
    let v = VFS.get()?;
    let d = if r.is_empty() { String::new() } else { format!("{r}/") };
    let mut out: Vec<String> = vec![];
    let mut i = v.files.partition_point(|f| f.0 < d.as_str());
    while let Some(f) = v.files.get(i) {
        let Some(rest) = f.0.strip_prefix(d.as_str()) else { break };
        let name = rest.split('/').next().unwrap_or(rest);
        // internal members (.jdruby/...) are not listed at the root
        if !name.is_empty() && !(d.is_empty() && name == ".jdruby") && out.last().map(|l| l.as_str()) != Some(name) {
            out.push(name.to_string());
        }
        i += 1;
    }
    out.sort();
    out.dedup();
    Some(out)
}

/// `p` names an embedded file or directory.
pub fn exists(p: &std::path::Path) -> bool {
    p.to_str().is_some_and(|s| kind(s).is_some())
}

/// Lexically normalised form of an embedded path (the `canonicalize` of the
/// embedded tree: it has no symlinks), None for other paths.
pub fn canon(p: &str) -> Option<String> {
    rel(p).map(|r| format!("{PREFIX}{r}"))
}

/// `std::fs::canonicalize` that knows embedded paths (ENOENT for missing
/// ones).
pub fn canonicalize(p: &str) -> std::io::Result<std::path::PathBuf> {
    match canon(p) {
        Some(c) if kind(&c).is_some() => Ok(c.into()),
        Some(_) => Err(std::io::Error::from_raw_os_error(2)),
        None => std::fs::canonicalize(p),
    }
}

/// The `$LOAD_PATH` an AOT executable starts with (replaces
/// `default_load_path`).
pub fn set_load_path(v: Vec<String>) {
    let _ = LOAD_PATH.set(v);
}
pub fn load_path() -> Option<&'static Vec<String>> {
    LOAD_PATH.get()
}

/// A read-only, seekable file descriptor with the contents of embedded file
/// `p` (a memfd), or None if `p` is not embedded.
pub fn open_fd(p: &str) -> Option<Result<i32, i32>> {
    let d = get(p)?;
    extern "C" {
        fn memfd_create(name: *const i8, flags: u32) -> i32;
        fn write(fd: i32, b: *const u8, n: usize) -> isize;
        fn lseek(fd: i32, off: i64, wh: i32) -> i64;
        fn close(fd: i32) -> i32;
        fn __errno_location() -> *mut i32;
    }
    unsafe {
        let fd = memfd_create(c"jdruby-embedded".as_ptr(), 1 /* MFD_CLOEXEC */);
        if fd < 0 {
            return Some(Err(*__errno_location()));
        }
        let mut off = 0;
        while off < d.len() {
            let n = write(fd, d.as_ptr().add(off), d.len() - off);
            if n <= 0 {
                let e = *__errno_location();
                close(fd);
                return Some(Err(e));
            }
            off += n as usize;
        }
        lseek(fd, 0, 0);
        Some(Ok(fd))
    }
}

/// Finds an archive appended to the running executable (see the module doc)
/// and installs it; false when there is none. The archive is mapped, not
/// read: only the pages of files that are used become resident.
pub fn install_from_exe() -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open("/proc/self/exe") else { return false };
    let Ok(len) = f.seek(SeekFrom::End(0)) else { return false };
    if len < 24 || f.seek(SeekFrom::End(-24)).is_err() {
        return false;
    }
    let mut t = [0u8; 24];
    if f.read_exact(&mut t).is_err() || &t[16..] != MAGIC {
        return false;
    }
    let off = u64::from_le_bytes(t[0..8].try_into().unwrap());
    let n = u64::from_le_bytes(t[8..16].try_into().unwrap());
    if off.checked_add(n).is_none_or(|e| e > len - 24) {
        return false;
    }
    extern "C" {
        fn mmap(a: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
    }
    use std::os::fd::AsRawFd;
    let page = off & !4095;
    let span = (off - page + n) as usize;
    let p = unsafe { mmap(std::ptr::null_mut(), span.max(1), 1 /* PROT_READ */, 2 /* MAP_PRIVATE */, f.as_raw_fd(), page as i64) };
    if p as isize == -1 {
        return false;
    }
    let blob: &'static [u8] = unsafe { std::slice::from_raw_parts(p.add((off - page) as usize), n as usize) };
    install(blob)
}
