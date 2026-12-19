//! GC::Profiler, GC.latest_gc_info and optional timing. All mutations are
//! serialized by the heap lock. Records contain no Ruby pointers. Take a
//! snapshot before building Ruby hashes, since that can itself start a GC.
use crate::block::LINE_SIZE;
use crate::collect::Cycle;
use crate::heap::{lock_heap, Heap, History, FLUSHED_OBJECTS};
use crate::thread::current;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

const LIMIT: usize = 4096;
static MEASURED: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Default)]
pub struct Flags {
    pub major: bool,
    pub forced: bool,
    pub manual: bool,
    pub finalizers: bool,
    pub immediate_sweep: bool,
    pub weak: u64,
    pub retained: u64,
}

#[derive(Clone, Copy, Default)]
pub struct Record {
    pub flags: Flags,
    pub invoke_ns: u64,
    pub gc_ns: u64,
    pub used: usize,
    pub total: usize,
    pub objects: u64,
    pub moved: u64,
    allocated_at_mark: u64,
}

pub(crate) struct Tracker {
    origin: Option<Instant>,
    enabled: bool,
    measure: bool,
    recording: bool,
    current: Option<Record>,
    latest: Flags,
    records: History<Record>,
    elapsed: u64,
}

impl Tracker {
    pub(crate) const fn new() -> Self {
        Self {
            origin: None,
            enabled: false,
            measure: true,
            recording: false,
            current: None,
            latest: Flags {
                major: false,
                forced: false,
                manual: false,
                finalizers: false,
                immediate_sweep: false,
                weak: 0,
                retained: 0,
            },
            records: History::new(LIMIT),
            elapsed: 0,
        }
    }

    pub(crate) fn init(&mut self) {
        self.origin.get_or_insert_with(Instant::now);
    }

    pub(crate) fn begin(&mut self, start: Instant, moved: u64, major: bool) {
        if self.current.is_none() {
            self.recording = self.enabled;
            let origin = *self.origin.get_or_insert(start);
            self.current = Some(Record {
                invoke_ns: start.saturating_duration_since(origin).as_nanos() as u64,
                moved,
                flags: Flags { major, ..Flags::default() },
                ..Record::default()
            });
        }
    }

    pub(crate) fn manual(&mut self, full: bool, sweep: bool) {
        if let Some(r) = &mut self.current {
            r.flags.manual = true;
            r.flags.forced = full;
            r.flags.immediate_sweep = sweep;
        }
    }

    pub(crate) fn weak(&mut self, checked: u64, retained: u64, finalizers: bool) {
        if let Some(r) = &mut self.current {
            r.flags.weak += checked;
            r.flags.retained += retained;
            r.flags.finalizers |= finalizers;
        }
    }
}

fn measure(h: &mut Heap, elapsed: u64, sweep: u64) {
    if h.profile.measure {
        let s = &mut h.stats;
        s.measured_mark_ns += elapsed.saturating_sub(sweep);
        s.measured_sweep_ns += sweep;
        MEASURED.store(s.measured_mark_ns + s.measured_sweep_ns, Ordering::Relaxed);
    }
}

/// Multiple incremental pauses belong to the same collection. Use the
/// actual completed collections, not the number of assists, as the index.
pub(crate) fn pause(h: &mut Heap, elapsed: u64, sweep: u64, done: bool) {
    measure(h, elapsed, elapsed.min(sweep));
    let Some(r) = &mut h.profile.current else { return };
    r.gc_ns += elapsed;
    if !done {
        return;
    }
    let mut r = h.profile.current.take().unwrap();
    h.profile.latest = r.flags;
    if h.profile.recording {
        r.moved = h.stats.moved_objects.saturating_sub(r.moved);
        r.allocated_at_mark = h.stats.allocated_objects + FLUSHED_OBJECTS.load(Ordering::Relaxed);
        h.profile.elapsed += r.gc_ns;
        h.profile.records.push(r);
        update_space(h);
    }
}

/// Refine the estimate at mark termination once each block has been
/// swept. Use the allocation watermark at mark termination, so objects
/// created during lazy sweeping do not inflate the reported object count.
pub(crate) fn update_space(h: &mut Heap) {
    if !h.profile.recording || h.profile.current.is_some() {
        return;
    }
    let bytes = h.heap_bytes();
    if let Some(r) = h.profile.records.last_mut() {
        r.used = h.used_lines.max(0) as usize * LINE_SIZE + h.large_bytes;
        r.total = bytes;
        r.objects = r.allocated_at_mark.saturating_sub(h.stats.freed_objects);
    }
}

/// Sweeping under a pause is already included in the pause timer.
pub(crate) fn sweep(h: &mut Heap, phase: usize, elapsed: u64) {
    h.stats.phase_ns[phase] += elapsed;
    if h.in_pause {
        return;
    }
    if phase == crate::collect::PH_LAZY_SWEEP {
        h.stats.max_lazy_sweep_ns = h.stats.max_lazy_sweep_ns.max(elapsed);
    }
    measure(h, elapsed, elapsed);
    if h.profile.recording && h.profile.current.is_none() {
        if let Some(r) = h.profile.records.last_mut() {
            r.gc_ns += elapsed;
            h.profile.elapsed += elapsed;
        }
    }
}

pub fn latest() -> (Flags, bool, &'static str) {
    let h = lock_heap(current());
    let state = match h.cycle {
        Cycle::Idle if h.sweep.is_empty() && h.sweep_large.is_empty() => "none",
        Cycle::Idle => "sweeping",
        _ => "marking",
    };
    let flags = h.profile.current.as_ref().map_or(h.profile.latest, |r| r.flags);
    (flags, h.need_full, state)
}

pub fn set_measure(value: bool) {
    lock_heap(current()).profile.measure = value;
}

pub fn measuring() -> bool {
    lock_heap(current()).profile.measure
}

pub fn measured_ns() -> u64 {
    MEASURED.load(Ordering::Relaxed)
}

pub fn set_enabled(value: bool) {
    let mut h = lock_heap(current());
    h.profile.enabled = value;
    if !value {
        h.profile.recording = false;
    }
}

pub fn enabled() -> bool {
    lock_heap(current()).profile.enabled
}

pub fn clear() {
    let mut h = lock_heap(current());
    h.profile.records.clear();
    h.profile.elapsed = 0;
    h.profile.recording = false;
}

pub fn elapsed_ns() -> u64 {
    let h = lock_heap(current());
    if h.profile.enabled { h.profile.elapsed } else { 0 }
}

pub fn snapshot() -> Option<(u64, Vec<Record>)> {
    let h = lock_heap(current());
    h.profile.enabled.then(|| {
        (h.stats.full_collections + h.stats.young_collections, h.profile.records.iter().copied().collect())
    })
}
