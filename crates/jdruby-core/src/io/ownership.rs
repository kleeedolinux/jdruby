//! Ownership of descriptors created by this runtime.
//!
//! A JDGC sweep may run on another allocating thread with the heap locked.
//! It must not call Ruby, wait for IO, allocate a queue entry, or inspect
//! another Ruby object. Each owned fd reserves its completion record when it
//! is created. The sweep only publishes the buffer into that record. A later
//! drain on the VM thread does the actual IO, outside the GC and registry lock.
//!
//! IO.new(raw_fd), IO.for_fd, sysopen and standard streams do not transfer
//! external ownership to this mechanism. A new fd from pipe/socket/accept
//! or recv_io can be claimed once when its Ruby wrapper calls IO#initialize.
//! Reaping a popen child and reporting write errors require explicit close.
//! Pipes and sockets may have buffered output discarded on a short write.

use crate::sys;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, atomic::{AtomicBool, Ordering}};

struct Finished {
    close: bool,
    buffer: Vec<u8>,
}

struct Record {
    fd: i32,
    dev: u64,
    ino: u64,
    kind: u32,
    revoked: AtomicBool,
    finished: OnceLock<Finished>,
}

impl Record {
    fn new(fd: i32) -> Option<Arc<Self>> {
        if fd < 3 { return None; }
        let meta = sys::stat_fd(fd).ok()?;
        Some(Arc::new(Self {
            fd, dev: meta.dev, ino: meta.ino, kind: meta.mode & libc::S_IFMT,
            revoked: AtomicBool::new(false), finished: OnceLock::new(),
        }))
    }
    fn matches(&self) -> bool {
        sys::stat_fd(self.fd).is_ok_and(|meta| {
            meta.dev == self.dev && meta.ino == self.ino && meta.mode & libc::S_IFMT == self.kind
        })
    }
    fn flush(&self, mut data: &[u8]) {
        // No callbacks, poll, locks or scheduler waits. Only ordinary files
        // and nonblocking pipe/socket operations are eligible. A finalizer
        // cannot report failed writes. Use explicit IO#close for that.
        while !data.is_empty() {
            let n = match self.kind {
                libc::S_IFREG => unsafe { sys::write(self.fd, data.as_ptr(), data.len()) },
                libc::S_IFSOCK => unsafe {
                    libc::send(self.fd, data.as_ptr().cast(), data.len(), libc::MSG_NOSIGNAL | libc::MSG_DONTWAIT)
                },
                libc::S_IFIFO => {
                    let flags = unsafe { sys::fcntl(self.fd, sys::F_GETFL) };
                    if flags < 0 || flags & sys::O_NONBLOCK == 0 { break; }
                    unsafe { sys::write(self.fd, data.as_ptr(), data.len()) }
                }
                _ => break,
            };
            if n < 0 && sys::errno() == libc::EINTR { continue; }
            if n <= 0 { break; }
            data = &data[n as usize..];
        }
    }
}

struct Entry {
    record: Arc<Record>,
    claimed: bool,
}
impl Drop for Entry {
    fn drop(&mut self) {
        // The original IO may still be reachable if an alias closed its fd.
        // In particular IO#close must not write a buffer to a reused fd.
        self.record.revoked.store(true, Ordering::Release);
    }
}
type Table = HashMap<i32, Entry>;
static TABLE: Mutex<Option<Table>> = Mutex::new(None);
static PENDING: AtomicBool = AtomicBool::new(false);

fn with_table<T>(f: impl FnOnce(&mut Table) -> T) -> T {
    let mut table = TABLE.lock().unwrap_or_else(|e| e.into_inner());
    f(table.get_or_insert_with(Table::new))
}

/// Hold the generation across Ruby callbacks that could themselves close
/// and replace a descriptor, e.g. a user-defined .for_fd or #initialize.
pub(crate) struct Reservation(Option<Arc<Record>>);
impl Reservation {
    pub(super) fn claimed_by(&self, owner: &Owner) -> bool {
        owner.managed && matches!((&self.0, &owner.record), (Some(r), Some(o)) if Arc::ptr_eq(r, o))
    }
    pub(crate) fn cancel(&self) {
        let Some(record) = &self.0 else { return };
        let removed = with_table(|table| {
            if !table.get(&record.fd).is_some_and(|e| !e.claimed && Arc::ptr_eq(&e.record, record)) {
                return false;
            }
            table.remove(&record.fd);
            true
        });
        if removed && record.matches() { unsafe { sys::close(record.fd) }; }
    }
}

/// Reserve an fd that crosses the Ruby boundary before its IO exists.
/// An unclaimed reservation is never closed by a drain.
pub(crate) fn reserve(fd: i32) -> Reservation {
    let record = Record::new(fd);
    with_table(|table| {
        table.remove(&fd);
        if let Some(record) = &record {
            table.insert(fd, Entry { record: record.clone(), claimed: false });
        }
    });
    Reservation(record)
}

/// The Arc's identity is the generation. Explicit close/dup2 invalidates it
/// even if the replacement has exactly the same device, inode and mode.
#[derive(Default)]
pub(super) struct Owner {
    record: Option<Arc<Record>>,
    // Aliases watch for revocation but cannot enqueue a close during GC.
    managed: bool,
}

/// A wait may yield control to another thread or Fiber. Keep the original
/// generation alive across that yield even if the IO is reopened in place.
pub(crate) struct Watch(Option<Arc<Record>>);
/// An owner that opts out of autoclose can leave aliases and watchers
/// alive. Once those are gone the next drain can retire its table entry.
fn release_observer(record: Arc<Record>) {
    if record.finished.get().is_some_and(|done| !done.close) {
        drop(record);
        PENDING.store(true, Ordering::Release);
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(record) = self.0.take() { release_observer(record); }
    }
}
impl Watch {
    /// Observe a borrowed descriptor without claiming its reservation.
    pub(crate) fn for_fd(fd: i32) -> Self {
        if fd < 3 { return Self(None) }
        Self(with_table(|table| table.get(&fd).map(|e| e.record.clone())))
    }
    pub(crate) fn revoked(&self) -> bool {
        self.0.as_ref().is_some_and(|r| r.revoked.load(Ordering::Acquire))
    }
    pub(super) fn same_generation(&self, now: &Owner) -> bool {
        match (&self.0, &now.record) {
            (None, None) => true,
            (Some(r), Some(n)) => Arc::ptr_eq(r, n),
            _ => false,
        }
    }
    pub(super) fn changed(&self, now: &Owner) -> bool {
        !self.same_generation(now) || self.revoked()
    }
}

// A duplicated IO receives its own fd and owner after a successful dup.
impl Clone for Owner {
    fn clone(&self) -> Self { Self::default() }
}

impl Owner {
    pub(super) fn watch(&self) -> Watch { Watch(self.record.clone()) }
    pub(super) fn borrowed(mut watch: Watch) -> Self {
        Self { record: watch.0.take(), managed: false }
    }
    pub(super) fn revoked(&self) -> bool {
        self.record.as_ref().is_some_and(|r| r.revoked.load(Ordering::Acquire))
    }
    pub(super) fn new(fd: i32) -> Self {
        let record = Record::new(fd);
        with_table(|table| {
            table.remove(&fd);
            if let Some(record) = &record {
                table.insert(fd, Entry { record: record.clone(), claimed: true });
            }
        });
        Self { managed: record.is_some(), record }
    }
    pub(super) fn claim(fd: i32) -> Self {
        if fd < 3 { return Self::default(); }
        with_table(|table| {
            let Some(e) = table.get_mut(&fd) else { return Self::default() };
            if !e.record.matches() {
                // An external owner replaced the fd since it was reserved.
                // Revoke the old IO and leave the new descriptor external.
                table.remove(&fd);
                return Self::default();
            }
            let managed = !e.claimed;
            e.claimed = true;
            Self { record: Some(e.record.clone()), managed }
        })
    }
    /// Called only from Drop. There is a single publisher, and OnceLock is
    /// inline in the record. If an alias closed the fd the record has already
    /// left TABLE, so publishing a stale completion is harmless.
    pub(super) fn finish(&mut self, close: bool, buffer: Vec<u8>) {
        if let Some(record) = self.record.take() {
            if !self.managed { return release_observer(record); }
            if record.revoked.load(Ordering::Acquire) { return; }
            let buffer = if close { buffer } else { Vec::new() };
            let _ = record.finished.set(Finished { close, buffer });
            PENDING.store(true, Ordering::Release);
        }
    }
    /// Return whether the caller should issue close(2). Even an unowned
    /// wrapper can explicitly close a descriptor with a registered owner.
    pub(super) fn release(&mut self, fd: i32, close: bool) -> bool {
        let owner = self.record.take();
        if fd < 3 { return false; }
        if !close && !self.managed {
            if let Some(record) = owner { release_observer(record); }
            return false;
        }
        with_table(|table| {
            if let Some(record) = &owner {
                if record.fd != fd || !table.get(&fd).is_some_and(|e| Arc::ptr_eq(record, &e.record)) {
                    return false;
                }
                // autoclose=false hands the still-open fd to the application.
                // Keep existing aliases valid until an actual close. The two
                // local references are this owner and the table entry.
                if !close && Arc::strong_count(record) > 2 {
                    // Retire the metadata once the last alias or watch
                    // leaves. A detached owner must never request a close.
                    let _ = record.finished.set(Finished { close: false, buffer: Vec::new() });
                    PENDING.store(true, Ordering::Release);
                    return false;
                }
            } else if table.contains_key(&fd) {
                // An untracked raw wrapper cannot own a generation that
                // was registered after the wrapper was constructed.
                return false;
            }
            table.remove(&fd);
            close
        })
    }
}

pub(crate) fn forget(fd: i32) {
    with_table(|table| { table.remove(&fd); });
}

/// Invoke on the VM thread with the GVL. No VM or GC allocation, no
/// execution of Ruby callbacks. Avoid clobbering a pending syscall's errno.
pub fn drain() {
    if !PENDING.swap(false, Ordering::AcqRel) { return; }
    let saved = sys::errno();
    let mut ready = Vec::new();
    with_table(|table| {
        table.retain(|_, entry| {
            let Some(done) = entry.record.finished.get() else { return true };
            if !done.close && Arc::strong_count(&entry.record) > 1 { return true; }
            if done.close { ready.push(entry.record.clone()); }
            false
        });
    });
    for record in ready {
        // Additional protection against native code which bypassed the
        // Ruby close paths. fstat alone cannot distinguish a native reopen
        // of the exact same file, so external fds are never enrolled.
        if !record.matches() { continue; }
        if let Some(done) = record.finished.get() { record.flush(&done.buffer); }
        jdruby_runtime::sched_fd_closed(record.fd);
        // On Linux even EINTR consumes the file descriptor. Never retry.
        unsafe { sys::close(record.fd) };
    }
    sys::set_errno(saved);
}
