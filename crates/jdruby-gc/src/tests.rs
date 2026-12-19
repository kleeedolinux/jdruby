//! Tests with a fake object model: kind `TK` = header, slot 0 = id (fixnum),
//! slots 1..=n = references; n is stored in flags bits 32..64.

use crate::*;
use std::collections::HashSet;
use std::hint::black_box;
use std::sync::atomic::{AtomicI64, AtomicU64};
use std::sync::Once;

const TK: u8 = 250;
static SERIAL: Mutex<()> = Mutex::new(());
static NEXT_ID: AtomicI64 = AtomicI64::new(1);
static FINALIZED: Mutex<Option<HashSet<i64>>> = Mutex::new(None);
static DOUBLE: AtomicU64 = AtomicU64::new(0);
static TROOTS: [AtomicU64; 64] = [const { AtomicU64::new(0) }; 64];
static SETUP: Once = Once::new();

#[test]
fn config_and_object_sizes_cannot_wrap() {
    assert_eq!(micros("123"), Some(123_000));
    assert_eq!(micros(&u64::MAX.to_string()), None);
    assert_eq!(kib("0"), Some(0));
    assert_eq!(kib("8"), Some(8192));
    assert_eq!(kib(&(usize::MAX / 1024 + 1).to_string()), None);
    assert_eq!(collect::runaway_ns(u64::MAX, usize::MAX), u64::MAX);
    assert_eq!(heap::object_size(0), Some(16));
    assert_eq!(heap::object_size(17), Some(24));
    assert_eq!(heap::object_size(1 << 30), Some(1 << 30));
    assert_eq!(heap::object_size(isize::MAX as usize), None);
    assert_eq!(heap::object_size(usize::MAX - 7), None);
    assert_eq!(heap::object_size(usize::MAX), None);
    assert!(heap::card_prefix(usize::MAX) > usize::MAX >> heap::CARD_SHIFT);
}

#[test]
fn bounded_history_keeps_paired_samples_in_order() {
    let mut h = heap::History::new(4);
    for n in 0..10_000 {
        h.push((n, n + 1));
    }
    assert_eq!(h.iter().copied().collect::<Vec<_>>(), [(9996, 9997), (9997, 9998), (9998, 9999), (9999, 10_000)]);
    h.set_limit(1);
    assert_eq!(h.iter().next(), Some(&(9999, 10_000)));
    h.push((1, 2));
    assert_eq!(h.iter().copied().collect::<Vec<_>>(), [(1, 2)]);
}

#[test]
fn profiles_complete_cycles_excluding_heap_walks() {
    with_thread(|| unsafe {
        init(Config { slice_ns: 1, ..Config::default() });
        collect(true);
        profile::clear();
        profile::set_enabled(true);
        profile::set_measure(false);
        let ns = profile::measured_ns();
        let p = new_obj(1);
        root(0, p);
        let big = new_obj(4096);
        root(1, big);
        let before = stats();
        collect::start_cycle(&mut heap::lock_heap(thread::current()));
        verify_internal_consistency().unwrap();
        assert!(profile::snapshot().unwrap().1.is_empty());
        assert_eq!(profile::latest().2, "marking");
        start(true, true, true);
        verify_internal_consistency().unwrap();
        assert_eq!(profile::measured_ns(), ns);
        profile::set_measure(true);
        let (count, rows) = profile::snapshot().unwrap();
        assert_eq!(count, before.young_collections + before.full_collections + 1);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].flags.major && rows[0].flags.immediate_sweep);
        assert_eq!(rows[0].gc_ns, profile::elapsed_ns());
        assert!(rows[0].gc_ns > 0 && rows[0].objects >= 2);
        assert!(rows[0].used <= rows[0].total);
        profile::set_enabled(false);
        collect(false);
        assert!(profile::snapshot().is_none());
        assert!(profile::measured_ns() > ns);
        profile::set_enabled(true);
        assert_eq!(profile::snapshot().unwrap().1.len(), 1);
        profile::clear();
        assert!(profile::snapshot().unwrap().1.is_empty());
        profile::set_enabled(false);
    });
}

#[test]
fn metadata_verifier_rejects_mismatched_marks_and_resumes_mutators() {
    with_thread(|| unsafe {
        init(Config::default());
        let p = new_obj(1);
        root(0, p);
        collect(true);
        verify_internal_consistency().unwrap();
        (*p).flags ^= GC_MARK;
        let err = verify_internal_consistency();
        (*p).flags ^= GC_MARK;
        assert_eq!(err, Err("JDGC: inconsistent mark and header"));
        verify_internal_consistency().unwrap();
        collect(true);
        assert!(is_heap_object(p as u64));
    });
}

#[test]
fn occupancy_counts_open_regions_and_shared_lines_once() {
    with_thread(|| unsafe {
        collect(true);
        let before = collect::occupancy(&mut heap::lock_heap(thread::current()));
        for i in 0..32 {
            root(i, new_obj(0));
        }
        let mut h = heap::lock_heap(thread::current());
        let now = collect::occupancy(&mut h);
        assert_eq!(now.bytes, before.bytes + 32 * 24);
        assert_eq!(now.free + now.partial + now.full, h.blocks.len());
        assert!(now.lines * block::LINE_SIZE >= now.bytes);
        assert!(now.lines - before.lines < 32);
    });
}

#[test]
fn size_counts_follow_open_regions_growth_and_collection() {
    with_thread(|| unsafe {
        init(Config::default());
        collect(true);
        let before = stats_by_size();
        let count = stats().young_collections;
        // 24, 40, 48, 80, 88, 160, 168, 320, 328, 640, 648 and 32,792 bytes.
        for (i, n) in [0, 2, 3, 7, 8, 17, 18, 37, 38, 77, 78, 4096].into_iter().enumerate() {
            root(i, new_obj(n));
        }
        let p = new_obj(1);
        root(12, p);
        let now = stats_by_size();
        let kinds = heap_kind_counts();
        assert!(kinds[TK as usize] >= 13);
        assert_eq!(kinds.iter().sum::<u64>(), now.iter().map(|p| p.live).sum::<u64>());
        assert_eq!(count, stats().young_collections);
        for (i, n) in [3, 2, 2, 2, 4].into_iter().enumerate() {
            assert_eq!(now[i].live - before[i].live, n);
            assert!(now[i].total_blocks >= now[i].blocks && now[i].blocks > 0);
        }
        if try_extend(p, 32, 80) {
            let next = stats_by_size();
            assert_eq!(next[0].live + 1, now[0].live);
            assert_eq!(next[1].live, now[1].live + 1);
            (*p).flags = ((*p).flags & 0xffff_ffff) | (7u64 << 32);
        }
        assert!(!grow_large(get_root(11), usize::MAX));
        verify_internal_consistency().unwrap();
        clear_roots();
        for full in [false, true] {
            clobber_stack();
            collect(full);
            let pools = stats_by_size();
            let st = stats();
            assert_eq!(pools.iter().map(|p| p.live).sum::<u64>(), st.allocated_objects - st.freed_objects);
            assert_eq!(pools.iter().map(|p| p.freed).sum::<u64>(), st.freed_objects);
            verify_internal_consistency().unwrap();
        }
    });
}

#[test]
fn requested_verification_checks_references_for_one_cycle() {
    with_thread(|| unsafe {
        init(Config::default());
        collect(true);
        // Unit tests start with verification forced on.
        heap::lock_heap(thread::current()).cfg.verify = false;
        let holder = new_obj(1);
        root(0, holder);
        let child = new_obj(0);
        set(holder, 1, Value::from_ptr(child));
        let before = stats();
        collect_verified().unwrap();
        assert_eq!(stats().verified, before.verified + 1);
        assert_eq!(stats().full_collections, before.full_collections + 1);
        collect(true);
        assert_eq!(stats().verified, before.verified + 1);
        assert_eq!(get(holder, 1), child);
        heap::lock_heap(thread::current()).cfg.verify = true;
    });
}

#[test]
fn suspending_gc_finishes_pending_work_and_manual_gc_still_runs() {
    with_thread(|| unsafe {
        init(Config { young_size: 256 << 10, ..Config::default() });
        collect(true);
        let p = new_obj(1);
        root(0, p);
        collect::start_cycle(&mut heap::lock_heap(thread::current()));
        assert!(!set_disabled(true));
        assert!(set_disabled(true));
        let before = stats();
        let _ = make_garbage(20_000, 8);
        let after = stats();
        assert_eq!(before.pause_count, after.pause_count);
        start(true, false, false);
        assert_eq!(stats().full_collections, before.full_collections + 1);
        assert!(set_disabled(false));
        assert!(!set_disabled(false));
        assert!(is_heap_object(p as u64));
    });
}

#[test]
fn no_automatic_majors_keeps_survivors_and_barriers_young() {
    with_thread(|| unsafe {
        init(Config { young_size: 256 << 10, ..Config::default() });
        let parent = new_obj(2);
        root(0, parent);
        collect(true);
        set_allow_full_mark(false);
        let n = stats().full_collections;
        let small = new_obj(1);
        let large = new_obj(4096);
        set(parent, 1, Value::from_ptr(small));
        set(parent, 2, Value::from_ptr(large));
        for _ in 0..8 {
            heap::lock_heap(thread::current()).need_full = true;
            let _ = make_garbage(4000, 9);
            collect(false);
            assert!(value_is_young(Value::from_ptr(small)));
            assert!(value_is_young(Value::from_ptr(large)));
        }
        assert_eq!(stats().full_collections, n);
        collect(true);
        assert_eq!(stats().full_collections, n + 1);
        assert!(!allow_full_mark());
        set_allow_full_mark(true);
        init(Config::default());
    });
}

unsafe fn nslots(o: *mut Header) -> usize {
    ((*o).flags >> 32) as usize
}
unsafe fn slot(o: *mut Header, i: usize) -> *mut Value {
    (o as *mut Value).add(2 + i)
}
unsafe fn t_trace(o: *mut Header, v: &mut Visitor) {
    v.visit_slice(slot(o, 1), nslots(o));
}
unsafe fn t_fin(o: *mut Header) {
    let id = (*slot(o, 0)).as_fixnum();
    let mut g = lock(&FINALIZED);
    if !g.get_or_insert_with(HashSet::new).insert(id) {
        DOUBLE.fetch_add(1, Ordering::Relaxed);
    }
}
static GENR: Mutex<GenRoots> = Mutex::new(GenRoots::new());
unsafe fn t_genroots(v: &mut Visitor) {
    lock(&GENR).visit(v);
}
unsafe fn t_roots(v: &mut Visitor) {
    for r in TROOTS.iter() {
        // root slots are updated in place when their object is evacuated
        v.visit_slot(&mut *(r.as_ptr() as *mut Value));
    }
}
/// Movable test kind: same layout as `TK`, no finalizer.
const TM: u8 = 251;
unsafe fn t_can_move(_o: *mut Header) -> bool {
    true
}

fn finalized(id: i64) -> bool {
    lock(&FINALIZED).as_ref().map_or(false, |s| s.contains(&id))
}
fn count_finalized(ids: &[i64]) -> usize {
    ids.iter().filter(|&&i| finalized(i)).count()
}

unsafe fn new_obj(n: usize) -> *mut Header {
    let o = alloc(16 + 8 * (n + 1), TK as u64 | ((n as u64) << 32), Value::NIL);
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    *slot(o, 0) = Value::fixnum(id);
    o
}
unsafe fn id(o: *mut Header) -> i64 {
    let k = (*o).kind_bits();
    assert!(k == TK || k == TM, "object header clobbered (kind {k}, flags {:#x})", (*o).flags);
    (*slot(o, 0)).as_fixnum()
}
unsafe fn set(o: *mut Header, i: usize, v: Value) {
    assert!(i >= 1 && i <= nslots(o));
    *slot(o, i) = v;
    // JDGC_TEST_DROP_BARRIER=1 drops barriers on purpose: the verifier must abort
    if std::env::var_os("JDGC_TEST_DROP_BARRIER").is_none() {
        write_barrier(o, v);
    }
}
unsafe fn get(o: *mut Header, i: usize) -> *mut Header {
    (*slot(o, i)).as_ptr()
}
fn root(i: usize, o: *mut Header) {
    TROOTS[i].store(o as u64, Ordering::Relaxed);
}
fn clear_roots() {
    for r in TROOTS.iter() {
        r.store(Value::NIL.0, Ordering::Relaxed);
    }
}

#[inline(never)]
fn clobber_stack() {
    let a = [0u64; 8192];
    black_box(&a);
}

#[inline(never)]
fn run_inner<R>(f: &mut dyn FnMut() -> R) -> R {
    f()
}

fn with_thread<R>(mut f: impl FnMut() -> R) -> R {
    let _g = lock(&SERIAL);
    SETUP.call_once(|| {
        // the unit tests run with rt20's young-root mechanisms on (unless
        // the environment says otherwise)
        if std::env::var_os("JDRUBY_GC_YOUNG_ROOTS").is_none() {
            std::env::set_var("JDRUBY_GC_YOUNG_ROOTS", "1");
        }
        set_kind_hooks(TK, Some(t_trace), Some(t_fin));
        set_kind_hooks(TM, Some(t_trace), None);
        set_move_hooks(TM, Some(t_can_move), None);
        add_root_provider(t_roots);
        add_root_provider(t_genroots);
    });
    clear_roots();
    init(Config::default());
    let anchor = 0u64;
    let base = black_box(&anchor) as *const u64 as *const u8;
    unsafe { register_thread(core::ptr::null_mut(), base) };
    // A failing test must not leave its mutator registered: every later
    // collection would wait forever for that dead thread to stop (the
    // "hang" of rt16's testloop was buffer_retired_during_cycle_freed_by_it
    // FAILING and the next tests blocking on the stop-the-world request).
    struct Unreg;
    impl Drop for Unreg {
        fn drop(&mut self) {
            if std::thread::panicking() {
                clear_roots();
                unsafe { unregister_thread(core::ptr::null_mut()) };
                init(Config::default());
            }
        }
    }
    let unreg = Unreg;
    let r = run_inner(&mut f);
    core::mem::forget(unreg);
    clear_roots();
    collect(true);
    unsafe { unregister_thread(core::ptr::null_mut()) };
    init(Config::default());
    r
}

/// Regression (rt16's testloop "hangs"): a test that panics inside
/// `with_thread` left its mutator registered and RUNNING, so the next
/// test's first collection waited forever in `stop_world`. Now the failure
/// stays a failure: the next collection completes.
#[test]
fn failed_test_does_not_block_the_next_collection() {
    let t = std::thread::spawn(|| {
        with_thread(|| unsafe {
            let _ = make_garbage(100, 1);
            let _slot = TestWeakSlot::new(Value::NIL);
            panic!("deliberate test failure");
        })
    });
    assert!(t.join().is_err());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        with_thread(|| unsafe {
            assert!(lock(&WEAK_SLOTS).is_empty(), "failed test left a dangling weak slot");
            let _ = make_garbage(100, 1);
            collect(true);
        });
        let _ = tx.send(());
    });
    assert!(rx.recv_timeout(std::time::Duration::from_secs(60)).is_ok(), "collection after a failed test hung");
}

/// `JDRUBY_GC_WATCHDOG_MS`: a mutator that never reaches a safepoint makes
/// the stop-the-world request abort with a thread dump instead of hanging.
/// Runs the ignored child test below in a subprocess.
#[test]
fn watchdog_aborts_unanswered_stop() {
    let exe = std::env::current_exe().unwrap();
    let out = std::process::Command::new(exe)
        // --nocapture: the report is written just before abort()
        .args(["--exact", "tests::watchdog_child", "--ignored", "--test-threads", "1", "--nocapture"])
        .env("JDRUBY_GC_WATCHDOG_MS", "300")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "child did not abort: {err}");
    assert!(err.contains("stop-the-world request not answered"), "no watchdog report: {err}");
    assert!(err.contains("state=RUNNING"), "no thread dump: {err}");
}

#[test]
#[ignore]
fn watchdog_child() {
    with_thread(|| unsafe {
        std::thread::spawn(|| {
            let anchor = 0u64;
            register_thread(core::ptr::null_mut(), black_box(&anchor) as *const u64 as *const u8);
            // never polls a safepoint
            loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        });
        std::thread::sleep(std::time::Duration::from_millis(100));
        collect(true);
    });
}

/// rt22: a frame-allocated (`FL_STACK`) TK object with `n` slots in
/// memory the conservative scan does not see (a Box), so its fields are
/// kept alive only by precise tracing through a root.
unsafe fn new_stack_obj(n: usize) -> (Box<[u64]>, *mut Header) {
    let mut mem = vec![0u64; 3 + n].into_boxed_slice();
    let o = mem.as_mut_ptr() as *mut Header;
    init_stack_obj(o, TK as u64 | ((n as u64) << 32), Value::NIL);
    *slot(o, 0) = Value::fixnum(NEXT_ID.fetch_add(1, Ordering::Relaxed));
    (mem, o)
}

#[inline(never)]
unsafe fn stack_child(s: *mut Header) -> i64 {
    let y = new_obj(0);
    set(s, 1, Value::from_ptr(y));
    id(y)
}

// Only the numeric id may survive in the caller's stack frame when
// checking that dropping the last precise root releases the child.
#[inline(never)]
unsafe fn stack_child_id(s: *mut Header) -> i64 {
    id(get(s, 1))
}

#[test]
fn stack_objects_are_roots_only() {
    with_thread(|| unsafe {
        let (_mem, s) = new_stack_obj(2);
        assert!(is_stack_obj(Value::from_ptr(s)));
        assert!(!is_heap_object(s as u64), "a stack object is not a heap object");
        root(0, s);
        let mut ids = Vec::new();
        for round in 0..6 {
            // young child stored with the stack object as owner: the
            // barrier must not remember it
            let y = new_obj(1);
            let z = new_obj(0);
            set(y, 1, Value::from_ptr(z));
            set(s, 1 + round % 2, Value::from_ptr(y));
            remember(s);
            ids.push((id(y), id(z)));
            clobber_stack();
            collect(round == 3);
            assert_eq!((*s).flags & GC_BITS_MASK, 0, "stack object got GC bits: {:#x}", (*s).flags);
            let y = get(s, 1 + round % 2);
            assert_eq!(id(y), ids[round].0);
            assert_eq!(id(get(y, 1)), ids[round].1);
        }
        // a stack object reached only through another stack object
        let (_m2, s2) = new_stack_obj(1);
        let yid = stack_child(s2);
        set(s, 1, Value::from_ptr(s2));
        clobber_stack();
        collect(false);
        collect(true);
        assert_eq!(stack_child_id(s2), yid);
        assert!(!finalized(yid));
        // dropped from the root: its children die
        clear_roots();
        clobber_stack();
        collect(true);
        collect(true);
        assert!(finalized(yid), "child of an unreachable stack object survived");
    });
}

/// The verifier reports a heap object referring to a stack object.
#[test]
fn stack_object_escape_is_reported() {
    let exe = std::env::current_exe().unwrap();
    let out = std::process::Command::new(exe)
        .args(["--exact", "tests::stack_escape_child", "--ignored", "--test-threads", "1", "--nocapture"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "child did not abort: {err}");
    assert!(err.contains("refer to stack-allocated objects"), "no escape report: {err}");
}

#[test]
#[ignore]
fn stack_escape_child() {
    with_thread(|| unsafe {
        let (_mem, s) = new_stack_obj(0);
        let h = new_obj(1);
        root(0, h);
        set(h, 1, Value::from_ptr(s));
        collect(true);
    });
}

/// Build a list of `n` nodes; returns the head.
unsafe fn make_list(n: usize) -> *mut Header {
    let mut head = new_obj(1);
    for _ in 1..n {
        let x = new_obj(1);
        set(x, 1, Value::from_ptr(head));
        head = x;
    }
    head
}
unsafe fn list_ids(mut o: *mut Header) -> Vec<i64> {
    let mut v = Vec::new();
    loop {
        v.push(id(o));
        let n = *slot(o, 1);
        if !n.is_heap() {
            return v;
        }
        o = n.as_ptr();
    }
}

#[inline(never)]
unsafe fn make_garbage(n: usize, size: usize) -> Vec<i64> {
    (0..n).map(|_| id(new_obj(size))).collect()
}

/// New objects read as zero past their header, whether their block is
/// fresh (known-zero mapping, not cleared again: block.rs RF_*), released
/// or reused after a collection (cleared by `prepare_hole`).
#[test]
fn new_objects_are_zeroed() {
    with_thread(|| unsafe {
        for round in 0..6 {
            let mut objs = Vec::new();
            for _ in 0..20_000 {
                let o = alloc(16 + 8 * 6, TM as u64, Value::NIL);
                let p = (o as *mut u8).add(16) as *mut u64;
                for i in 0..6 {
                    assert_eq!(*p.add(i), 0, "round {round}: dirty new object");
                }
                objs.push(p);
            }
            for &p in &objs {
                for i in 0..6 {
                    *p.add(i) = 0xabab_abab_abab_abab;
                }
            }
            drop(objs);
            clobber_stack();
            collect(round % 2 == 1);
        }
    });
}

#[test]
fn reachability() {
    with_thread(|| unsafe {
        let head = make_list(1000);
        root(0, head);
        let before = list_ids(head);
        let garbage = make_garbage(10_000, 2);
        clobber_stack();
        collect(true);
        assert_eq!(list_ids(get_root(0)), before);
        assert!(count_finalized(&before) == 0);
        let fin = count_finalized(&garbage);
        assert!(fin >= 9_990, "only {fin} of 10000 garbage objects finalized");
        assert_eq!(DOUBLE.load(Ordering::Relaxed), 0);
        // Allocation reuses the freed lines and stays correct.
        let _ = make_garbage(10_000, 2);
        collect(false);
        assert_eq!(list_ids(get_root(0)), before);
    });
}

fn get_root(i: usize) -> *mut Header {
    TROOTS[i].load(Ordering::Relaxed) as *mut Header
}

#[inline(never)]
unsafe fn make_cycles(n: usize) -> Vec<i64> {
    let mut ids = Vec::new();
    for _ in 0..n {
        let a = new_obj(1);
        let b = new_obj(1);
        set(a, 1, Value::from_ptr(b));
        set(b, 1, Value::from_ptr(a));
        ids.push(id(a));
        ids.push(id(b));
    }
    ids
}

#[test]
fn cycles_are_collected() {
    with_thread(|| unsafe {
        let ids = make_cycles(500);
        clobber_stack();
        collect(true);
        let fin = count_finalized(&ids);
        assert!(fin >= 990, "only {fin} of 1000 cycle members finalized");
    });
}

#[inline(never)]
unsafe fn interior_only() -> (u64, i64) {
    let o = new_obj(3);
    let c = new_obj(0);
    set(o, 2, Value::from_ptr(c));
    ((o as u64) + 20, id(c))
}

#[test]
fn conservative_stack_pins() {
    with_thread(|| unsafe {
        let o = black_box(new_obj(2));
        let oid = id(o);
        let (inner, cid) = interior_only();
        let inner = black_box(inner);
        clobber_stack();
        collect(true);
        collect(false);
        assert!(!finalized(oid) && is_heap_object(o as u64));
        assert!(!is_heap_object(o as u64 + 8));
        assert!(!finalized(cid), "object referenced only by an interior stack word died");
        let base = black_box(inner) - 20;
        assert!(is_heap_object(base));
        assert_eq!(id(get(base as *mut Header, 2)), cid);
        black_box(o);
    });
}

#[inline(never)]
unsafe fn store_young(o: *mut Header) -> i64 {
    let y = new_obj(1);
    assert_eq!((*y).flags & GC_MARK, 0, "new object must be young");
    let z = new_obj(0);
    set(y, 1, Value::from_ptr(z));
    set(o, 1, Value::from_ptr(y));
    id(z)
}

/// gcx4: the runtime's default promotion age is 2 (vm.rs; the crate default
/// stays 1): an object is promoted by its THIRD young collection, and an
/// old holder's edge to a child that is still aging across several young
/// collections must keep the child (and its referents) alive every time
/// (rt18's dangling-key hazard), with the heap verified after each one.
#[test]
fn promotion_age_two() {
    with_thread(|| unsafe {
        init(Config { young_age: 2, verify: true, ..Config::default() });
        let o = new_obj(1);
        root(0, o);
        collect(false);
        assert_eq!((*o).flags & (GC_MARK | GC_AGED), GC_AGED, "age 2: first survival, young");
        collect(false);
        assert_eq!((*o).flags & GC_MARK, 0, "age 2: second survival, still young");
        collect(false);
        assert_ne!((*o).flags & GC_MARK, 0, "age 2: third collection promotes");
        // old holder -> child that ages over the next collections
        let zid = store_young(get_root(0));
        let mut seen_young = 0;
        for _ in 0..4 {
            clobber_stack();
            let _ = make_garbage(2_000, 2);
            collect(false);
            let y = get(get_root(0), 1);
            assert_eq!(id(get(y, 1)), zid, "child of an old holder lost while aging");
            assert!(!finalized(zid));
            if (*y).flags & GC_MARK == 0 {
                seen_young += 1;
            }
        }
        assert!(seen_young >= 2, "the child stays young for two collections at age 2 (saw {seen_young})");
        assert_ne!((*get(get_root(0), 1)).flags & GC_MARK, 0, "and is old in the end");
        init(Config::default());
    });
}

#[test]
fn remembered_set() {
    with_thread(|| unsafe {
        let o = new_obj(1);
        root(0, o);
        collect(false);
        assert_eq!((*o).flags & (GC_MARK | GC_AGED), GC_AGED, "first survivor is aged, still young");
        collect(false);
        assert_ne!((*o).flags & GC_MARK, 0, "survivor past young_age must be old");
        let mut zids = Vec::new();
        for _ in 0..50 {
            zids.push(store_young(get_root(0)));
            clobber_stack();
            collect(false);
            // the old->young edge survived a young collection
            let y = get(get_root(0), 1);
            assert_eq!(id(get(y, 1)), *zids.last().unwrap());
        }
        clobber_stack();
        collect(true);
        // all but the last stored pair are now garbage
        let fin = count_finalized(&zids[..49]);
        assert!(fin >= 45, "replaced young objects not reclaimed: {fin}");
        assert!(!finalized(zids[49]));
    });
}

#[inline(never)]
unsafe fn make_large_garbage(n: usize) -> Vec<i64> {
    (0..n).map(|_| id(new_obj(20_000))).collect()
}

#[test]
fn large_objects() {
    with_thread(|| unsafe {
        let big = new_obj(20_000); // 160 KB
        assert_ne!((*big).flags & GC_LARGE, 0);
        root(0, big);
        let child = new_obj(0);
        let cid = id(child);
        collect(false); // big is aged
        collect(false); // big becomes old
        assert_ne!((*big).flags & GC_MARK, 0);
        let c2 = new_obj(0);
        let c2id = id(c2);
        set(big, 19_999, Value::from_ptr(c2));
        set(big, 1, Value::from_ptr(child));
        let garbage = make_large_garbage(20);
        clobber_stack();
        collect(false);
        assert_eq!(id(get(big, 19_999)), c2id);
        collect(true);
        assert!(count_finalized(&garbage) >= 18);
        assert!(!finalized(cid) && !finalized(c2id) && !finalized(id(big)));
        let idx = heap::INDEX.read().unwrap();
        assert_eq!(idx.find(big as usize + 80_000, true), Some(big));
        assert_eq!(idx.find(big as usize + 8, false), None);
    });
}

/// gcx4: a program that allocates mostly multi-MB pointer buffers must still
/// complete young collections and free the dead buffers (large-allocation
/// assist of young and full slices). Before, each new buffer got one
/// ~300 us slice while adding more to scan than the slice marked: 0
/// collections completed and the heap grew by every buffer
/// (bench/micro/array_sparse.rb: 229 MB heap for 20 MB live).
#[test]
fn large_buffer_churn_is_collected() {
    with_thread(|| unsafe {
        let n = 500_000; // 4 MB each
        let s0 = stats();
        let y0 = s0.young_collections + s0.full_collections;
        // (`peak_heap_bytes` is per process: other tests raise it)
        let mut peak = 0u64;
        for i in 0..60 {
            let big = new_obj(n);
            // nil-filled like an Array buffer; one live buffer at a time
            set(big, n - 1, Value::NIL);
            root(0, big);
            if i % 7 == 0 {
                clobber_stack();
            }
            peak = peak.max(stats().heap_bytes);
        }
        let s = stats();
        let done = s.young_collections + s.full_collections - y0;
        assert!(done >= 3, "collections must complete under large-buffer churn: {done} completed");
        // (alone: peak < 150 MB of 240 MB allocated; inside the whole suite
        // the heap state other tests leave makes the bound unstable, so the
        // peak is covered by bench/micro/array_sparse.rb instead)
        let _ = peak;
    });
}

/// rt22: a refused address-space reservation (RLIMIT_AS, overcommit
/// policy; simulated by `JDRUBY_GC_TEST_REFUSE_RESERVE`) falls back to a
/// plain mapping: growth in place is refused, the object works.
#[test]
fn large_reserve_refused_falls_back() {
    let exe = std::env::current_exe().unwrap();
    let out = std::process::Command::new(exe)
        .args(["--exact", "tests::large_reserve_refused_child", "--ignored", "--test-threads", "1", "--nocapture"])
        .env("JDRUBY_GC_TEST_REFUSE_RESERVE", "1")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    let o = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "child failed: {err} {o}");
    assert!(o.contains("1 passed"), "child did not run: {o}");
}

#[test]
#[ignore]
fn large_reserve_refused_child() {
    with_thread(|| unsafe {
        let n0 = 40_000;
        let big = new_obj(n0);
        root(0, big);
        let c = new_obj(0);
        let cid = id(c);
        set(big, n0, Value::from_ptr(c));
        collect(false);
        collect(false);
        assert!(!grow_large(big, 16 + 8 * (3 * n0 + 1)), "no reservation: no growth in place");
        clobber_stack();
        collect(true);
        assert_eq!(id(get(big, n0)), cid);
        assert_eq!(heap::RESERVE_STATS[0].load(Ordering::Relaxed), 0);
    });
}

#[test]
fn large_grow_in_place() {
    with_thread(|| unsafe {
        let n0 = 40_000; // 320 KB: mapped, address space reserved
        let big = new_obj(n0);
        root(0, big);
        let c1 = new_obj(0);
        let c1id = id(c1);
        set(big, n0, Value::from_ptr(c1));
        collect(false);
        collect(false); // big (and c1) old
        let n1 = 3 * n0;
        let ok = grow_large(big, 16 + 8 * (n1 + 1));
        if !cfg!(target_os = "linux") {
            assert!(!ok);
            return;
        }
        assert!(ok, "grow in place");
        // the new part reads as zero; widen the fake object to it
        for i in (n0 + 1)..=n1 {
            assert_eq!((*slot(big, i)).0, 0);
        }
        (*big).flags = ((*big).flags & 0xffff_ffff) | ((n1 as u64) << 32);
        let c2 = new_obj(0);
        let c2id = id(c2);
        set(big, n1, Value::from_ptr(c2)); // young into old, new card
        clobber_stack();
        collect(false);
        assert_eq!(id(get(big, n1)), c2id);
        assert_eq!(id(get(big, n0)), c1id);
        collect(true);
        assert!(!finalized(c1id) && !finalized(c2id) && !finalized(id(big)));
        {
            let idx = heap::INDEX.read().unwrap();
            assert_eq!(idx.find(big as usize + 8 * n1, true), Some(big));
            assert_eq!(idx.large.get(&(big as usize)).copied(), Some(16 + 8 * (n1 + 1)));
        }
        // past the reserve: refused, object unchanged
        assert!(!grow_large(big, 16 + 8 * (80 * n0)));
        assert_eq!(id(get(big, n1)), c2id);
        // freeing unmaps the whole reservation (garbage grown buffers)
        clear_roots();
        let mut ids = Vec::new();
        for _ in 0..4 {
            let g = new_obj(n0);
            ids.push(id(g));
            assert!(grow_large(g, 16 + 8 * (2 * n0 + 1)));
        }
        clobber_stack();
        collect(true);
        collect(true);
        assert!(count_finalized(&ids) >= 3);
    });
}

#[test]
fn finalizers_exactly_once() {
    with_thread(|| unsafe {
        let mut all = Vec::new();
        for round in 0..20 {
            all.extend(make_garbage(2_000, round % 5));
            let keep = make_list(100);
            root(1, keep);
            collect(round % 3 == 0);
        }
        clear_roots();
        clobber_stack();
        collect(true);
        collect(true);
        assert_eq!(DOUBLE.load(Ordering::Relaxed), 0, "an object was finalized twice");
        let fin = count_finalized(&all);
        assert!(fin >= all.len() - 10, "{fin} of {}", all.len());
    });
}

static WEAK_CB_SEEN: AtomicU64 = AtomicU64::new(0);
static WEAK_TARGET: AtomicU64 = AtomicU64::new(0);

// A failed assertion must not leave the next test's collector writing
// through a dead stack address. Keep the slot stable even if this guard
// moves, and unregister it before its storage is freed, including on unwind.
struct TestWeakSlot(Box<core::cell::UnsafeCell<Value>>);

impl TestWeakSlot {
    fn new(value: Value) -> Self {
        let slot = Self(Box::new(core::cell::UnsafeCell::new(value)));
        unsafe { register_weak_slot(slot.0.get()) };
        slot
    }
}

impl Drop for TestWeakSlot {
    fn drop(&mut self) {
        unsafe { unregister_weak_slot(self.0.get()) };
    }
}

unsafe fn weak_cb(ctx: &WeakCtx) {
    let t = Value(WEAK_TARGET.load(Ordering::Relaxed));
    if t.is_heap() && !ctx.is_alive(t) {
        WEAK_CB_SEEN.fetch_add(1, Ordering::Relaxed);
        WEAK_TARGET.store(Value::NIL.0, Ordering::Relaxed);
    }
}

#[inline(never)]
unsafe fn weak_setup(s1: *mut Value) {
    *s1 = Value::from_ptr(new_obj(0));
    WEAK_TARGET.store(new_obj(0) as u64, Ordering::Relaxed);
}

#[test]
fn weak_refs_cleared() {
    with_thread(|| unsafe {
        let s1 = TestWeakSlot::new(Value::NIL);
        let s2 = TestWeakSlot::new(Value::NIL);
        add_weak_callback(weak_cb);
        weak_setup(s1.0.get());
        let live = new_obj(0);
        root(0, live);
        *s2.0.get() = Value::from_ptr(live);
        clobber_stack();
        collect(false);
        assert!((*s1.0.get()).is_nil(), "weak slot to dead object not cleared");
        assert_eq!(*s2.0.get(), Value::from_ptr(live));
        assert_eq!(WEAK_CB_SEEN.load(Ordering::Relaxed), 1);
    });
}

#[inline(never)]
fn mutator(t: usize, iters: usize) {
    let anchor = 0u64;
    unsafe { register_thread(core::ptr::null_mut(), black_box(&anchor) as *const u64 as *const u8) };
    run_inner(&mut || unsafe {
        let keep = make_list(50);
        let keep_ids = list_ids(keep);
        for i in 0..iters {
            let head = make_list(200);
            let ids = list_ids(head);
            let _ = make_garbage(300, i % 4);
            let mid = new_obj(40); // medium
            set(mid, 40, Value::from_ptr(head));
            safepoint(core::ptr::null_mut());
            if i % 50 == 0 && t == 0 {
                collect(i % 100 == 0);
            }
            if i % 97 == 0 {
                let l = new_obj(1500); // large
                set(l, 1500, Value::from_ptr(mid));
                black_box(l);
            }
            assert_eq!(list_ids(get(mid, 40)), ids);
            assert_eq!(list_ids(keep), keep_ids);
        }
        black_box(keep);
    });
    unsafe { unregister_thread(core::ptr::null_mut()) };
}

#[test]
fn allocation_totals_survive_concurrent_refills_and_thread_exit() {
    with_thread(|| unsafe {
        const THREADS: u64 = 4;
        const N: u64 = 12_000;
        init(Config { young_size: 128 << 10, ..Config::default() });
        let start = total_allocated_objects();
        let workers: Vec<_> = (0..THREADS).map(|_| std::thread::spawn(|| {
            let anchor = 0u64;
            register_thread(core::ptr::null_mut(), black_box(&anchor) as *const u64 as *const u8);
            for i in 0..N {
                black_box(new_obj(if i % 512 == 0 { 4096 } else { 3 }));
            }
            unregister_thread(core::ptr::null_mut());
        })).collect();
        blocking_enter(core::ptr::null_mut());
        let mut last = start;
        let mut monotonic = true;
        while workers.iter().any(|worker| !worker.is_finished()) {
            let n = total_allocated_objects();
            monotonic &= n >= last;
            last = n;
            std::thread::yield_now();
        }
        blocking_leave(core::ptr::null_mut());
        for worker in workers {
            worker.join().unwrap();
        }
        assert!(monotonic && last <= start + THREADS * N);
        assert_eq!(total_allocated_objects(), start + THREADS * N);
        assert_eq!(stats().allocated_objects, total_allocated_objects());
        collect(true);
        assert_eq!(total_allocated_objects(), start + THREADS * N);
        let h = heap::lock_heap(thread::current());
        assert_eq!(h.young_objs0, start + THREADS * N, "a major must start a new survival window");
    });
}

#[test]
fn multi_thread_stress() {
    with_thread(|| {
        let before = stats();
        // JDGC_STRESS_ITERS / JDGC_STRESS_THREADS scale this up for release runs.
        let env = |k: &str, d: usize| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
        let (iters, nt) = (env("JDGC_STRESS_ITERS", 400), env("JDGC_STRESS_THREADS", 4));
        // JDGC_STRESS_MODE=1: collect on every slow path while threads race.
        if env("JDGC_STRESS_MODE", 0) == 1 {
            init(Config { stress: true, ..Config::default() });
        }
        let hs: Vec<_> = (0..nt).map(|t| std::thread::spawn(move || mutator(t, iters))).collect();
        blocking_enter(core::ptr::null_mut());
        for h in hs {
            h.join().unwrap();
        }
        blocking_leave(core::ptr::null_mut());
        let s = stats();
        assert!(s.young_collections + s.full_collections > before.young_collections + before.full_collections + 4);
        assert_eq!(DOUBLE.load(Ordering::Relaxed), 0);
    });
}

#[test]
fn stress_mode() {
    with_thread(|| unsafe {
        init(Config { stress: true, ..Config::default() });
        let before = stats().pause_count;
        let keep = make_list(300);
        let ids = list_ids(keep);
        for i in 0..300 {
            let m = new_obj(30 + i % 20);
            set(m, 1, Value::from_ptr(keep));
            let _ = make_garbage(10, i % 3);
            if i % 50 == 0 {
                black_box(new_obj(2000));
            }
            assert_eq!(list_ids(get(m, 1)), ids);
        }
        // every slow path pauses (young collection or full-cycle slice)
        assert!(stats().pause_count - before > 100);
        assert!(stats().full_collections > 0);
        assert_eq!(list_ids(keep), ids);
        init(Config::default());
    });
}

#[test]
fn external_memory_drives_collection() {
    with_thread(|| unsafe {
        collect(false);
        let before = stats().young_collections + stats().full_collections;
        adjust_external(64 << 20);
        let _ = make_garbage(10_000, 2);
        let after = stats().young_collections + stats().full_collections;
        adjust_external(-(64 << 20));
        assert!(after > before, "external memory did not trigger a collection");
    });
}

/// `JDRUBY_ALLOC_STATS` (allocstats.rs): allocations are counted by kind and
/// a rooted object is counted as promoted once it gets old; garbage is not.
#[test]
fn alloc_stats_count_and_promotion() {
    with_thread(|| unsafe {
        init(Config::default());
        let _ = allocstats::take_kind(TK);
        allocstats::ON.store(true, Ordering::Relaxed);
        let keep = new_obj(0);
        root(0, keep);
        let _ = make_garbage(500, 0);
        clobber_stack();
        for _ in 0..3 {
            collect(false);
        }
        allocstats::ON.store(false, Ordering::Relaxed);
        assert_ne!((*get_root(0)).flags & GC_MARK, 0, "kept object old");
        let (n, promoted) = allocstats::take_kind(TK);
        assert!(n >= 501, "allocations not recorded: {n}");
        assert!(promoted >= 1 && promoted < 100, "promoted {promoted} of {n}");
        assert!(alloc_stats_report(5).contains("JDGC alloc"));
    });
}

/// Aging: a young object surviving one young collection stays young (and
/// dies in the next young one if dropped); a promoted object that refers to
/// an aging one is remembered so the aging object survives.
#[test]
fn aging_and_promotion_edges() {
    with_thread(|| unsafe {
        init(Config::default());
        let o = new_obj(1);
        root(0, o);
        collect(true); // o old
        assert_ne!((*o).flags & GC_MARK, 0);
        // p: aged in this collection, then promoted in the next one, while
        // its child q is aged only in that next one (p -> q edge must be
        // remembered after it)
        let p = new_obj(1);
        set(o, 1, Value::from_ptr(p));
        collect(false);
        assert_eq!((*p).flags & (GC_MARK | GC_AGED), GC_AGED);
        let q = new_obj(0);
        let qid = id(q);
        set(p, 1, Value::from_ptr(q));
        clobber_stack();
        collect(false);
        assert_ne!((*p).flags & GC_MARK, 0, "p promoted");
        assert_eq!((*q).flags & (GC_MARK | GC_AGED), GC_AGED, "q aged");
        clobber_stack();
        collect(false);
        collect(false);
        assert!(!finalized(qid), "q reachable from promoted p died");
        assert_eq!(id(get(get(get_root(0), 1), 1)), qid);
        // garbage aged once is reclaimed by the next young collection
        let g = make_garbage(200, 0);
        clobber_stack();
        collect(false);
        clobber_stack();
        collect(false);
        assert!(count_finalized(&g) >= 150, "aged garbage not reclaimed by a young collection");
    });
}

fn cycle_active() -> bool {
    !matches!(heap::lock_heap(thread::current()).cycle, collect::Cycle::Idle)
}

/// Mutate an old graph while an incremental full cycle runs in tiny slices:
/// references are moved from not-yet-traced objects into traced ones and
/// the old path is cut (the incremental-update hazard). The verifier runs at
/// termination; afterwards every expected payload must still be intact.
#[inline(never)]
unsafe fn incremental_round(seed: u64, nodes: usize, weak: bool) {
    let mut rng = seed;
    let mut next = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    // node: slot1 = next, slot2 = payload (payload: slot1 = child)
    let mut ns: Vec<*mut Header> = Vec::new();
    let mut head: *mut Header = core::ptr::null_mut();
    for _ in 0..nodes {
        let n = new_obj(2);
        let p = new_obj(1);
        set(p, 1, Value::from_ptr(new_obj(0)));
        set(n, 2, Value::from_ptr(p));
        if !head.is_null() {
            set(n, 1, Value::from_ptr(head));
        }
        head = n;
        ns.push(n);
    }
    root(0, head);
    collect(true); // everything old
    let _weak_slot = if weak {
        let w = new_obj(1);
        set(w, 1, Value::from_ptr(new_obj(0)));
        let slot = TestWeakSlot::new(Value::from_ptr(w));
        set(ns[0], 2, Value::from_ptr(w)); // reachable now
        Some(slot)
    } else {
        None
    };
    let mut want: Vec<i64> = ns.iter().map(|&n| id(get(n, 2))).collect();
    init(Config { slice_ns: 1, slice_bytes: 0, ..Config::default() });
    {
        let mut h = heap::lock_heap(thread::current());
        collect::start_cycle(&mut h);
    }
    let mut steps = 0;
    while cycle_active() && steps < 200_000 {
        steps += 1;
        let (i, j) = (next() as usize % nodes, next() as usize % nodes);
        // move payload of i into j, give i a fresh payload
        let pi = get(ns[i], 2);
        set(ns[j], 2, Value::from_ptr(pi));
        let fresh = new_obj(1);
        set(fresh, 1, Value::from_ptr(new_obj(0)));
        set(ns[i], 2, Value::from_ptr(fresh));
        want[j] = want[i];
        want[i] = id(fresh);
        let _ = make_garbage(4, (steps % 3) as usize);
    }
    assert!(steps > 10, "cycle ended too fast to test anything ({steps} steps)");
    assert!(!cycle_active(), "cycle did not finish");
    init(Config::default());
    collect(true);
    let got: Vec<i64> = ns.iter().map(|&n| id(get(n, 2))).collect();
    assert_eq!(got, want);
    for &n in ns.iter() {
        assert_eq!(id(get(get(n, 2), 1)) > 0, true);
    }
    black_box(&ns);
}

#[test]
fn incremental_cycle_with_mutation() {
    with_thread(|| unsafe {
        for k in 0..20u64 {
            incremental_round(0x9e3779b97f4a7c15 ^ k, 3000, k % 2 == 0);
            clear_roots();
        }
        assert_eq!(DOUBLE.load(Ordering::Relaxed), 0);
    });
}

/// rt23: the same mutation rounds with concurrent marking (conc.rs): the
/// marker thread traces while this thread moves payloads from untraced
/// nodes into traced ones; the verifier (on in tests) checks every cycle.
/// `stress`: the marker sleeps / yields at random points.
unsafe fn concurrent_rounds(stress: bool, rounds: u64) {
    crate::conc::FORCE.store(1, Ordering::Relaxed);
    crate::conc::STRESS_FORCE.store(stress, Ordering::Relaxed);
    set_kind_concurrent(TK, true);
    let c0 = crate::conc::HANDOVERS.load(Ordering::Relaxed);
    let m0 = crate::conc::MARKED.load(Ordering::Relaxed);
    for k in 0..rounds {
        incremental_round(0x51ed_270b_27a1_c3e5 ^ k ^ (stress as u64) << 40, 3000, k % 2 == 0);
        clear_roots();
    }
    let c = crate::conc::HANDOVERS.load(Ordering::Relaxed) - c0;
    let m = crate::conc::MARKED.load(Ordering::Relaxed) - m0;
    crate::conc::FORCE.store(0, Ordering::Relaxed);
    crate::conc::STRESS_FORCE.store(false, Ordering::Relaxed);
    set_kind_concurrent(TK, false);
    assert_eq!(DOUBLE.load(Ordering::Relaxed), 0);
    // (the marker may get no CPU on a loaded machine: only the handover is required)
    assert!(c > 0, "no work was handed to the markers (handovers {c}, traced {m})");
}

#[test]
fn concurrent_cycle_with_mutation() {
    with_thread(|| unsafe { concurrent_rounds(false, 10) });
}

#[test]
fn concurrent_cycle_with_mutation_stress() {
    with_thread(|| unsafe { concurrent_rounds(true, 6) });
}

/// A process-wide barrier failure must disable all markers before one can
/// consume the unfenced work of another. Isolate the permanent fallback
/// in a child so subsequent concurrent tests still exercise the markers.
#[test]
fn concurrent_barrier_failure_finishes_in_pauses() {
    if std::env::var_os("JDGC_TEST_FAIL_FENCE").is_none() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::concurrent_barrier_failure_finishes_in_pauses", "--nocapture"])
            .env("JDRUBY_GC_MARKERS", "2")
            .env("JDGC_TEST_FAIL_FENCE", "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"));
        return;
    }
    with_thread(|| unsafe {
        concurrent_rounds(false, 2);
        assert!(crate::conc::FENCES.load(Ordering::Relaxed) > 0);
        crate::conc::FORCE.store(1, Ordering::Relaxed);
        assert!(!crate::conc::on(), "markers still active after losing the barrier");
    });
}

fn young_active() -> bool {
    matches!(heap::lock_heap(thread::current()).cycle, collect::Cycle::Young(_))
}

/// Incremental young collections (tiny pause budget, a pause on every slow
/// path) while old holders get young lists moved between them and replaced.
/// Old holders that refer to aging objects are remembered only when the
/// collection ends (`Visitor::defer_rem`): if they carried `GC_REM` during
/// it, the barrier would skip later stores into them and the verifier (run
/// at the end of every young collection here) would abort, or a moved list
/// would be freed.
#[test]
fn incremental_young_with_mutation() {
    with_thread(|| unsafe {
        const H: usize = 300;
        // holders: slot k = a young list; one large holder (card path)
        let big = new_obj(3000);
        root(1, big);
        let hs: Vec<*mut Header> = (0..H).map(|_| new_obj(4)).collect();
        let hold = new_obj(H);
        for (i, &x) in hs.iter().enumerate() {
            set(hold, i + 1, Value::from_ptr(x));
        }
        root(0, hold);
        collect(true); // holders old
        let mut want: Vec<Vec<i64>> = Vec::new();
        for (i, &x) in hs.iter().enumerate() {
            for k in 1..=4 {
                let l = make_list(3);
                want.push(list_ids(l));
                set(x, k, Value::from_ptr(l));
            }
            let l = make_list(2);
            set(big, i + 1, Value::from_ptr(l));
        }
        let mut bwant: Vec<Vec<i64>> = (0..H).map(|i| list_ids(get(big, i + 1))).collect();
        let before = stats();
        init(Config { slice_ns: 1, slice_bytes: 0, young_size: 256 << 10, verify: true, ..Config::default() });
        let mut rng = 0x2545f4914f6cdd1du64;
        let mut seen_young = 0;
        for step in 0..40_000usize {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            let (a, b) = (rng as usize % (H * 4), (rng >> 20) as usize % (H * 4));
            let (ha, ka, hb, kb) = (hs[a / 4], a % 4 + 1, hs[b / 4], b % 4 + 1);
            // move list a into b's slot, give a a fresh list
            let la = get(ha, ka);
            set(hb, kb, Value::from_ptr(la));
            want[b] = want[a].clone();
            let fresh = make_list(3);
            want[a] = list_ids(fresh);
            set(ha, ka, Value::from_ptr(fresh));
            let c = step % H;
            let lb = make_list(2);
            bwant[c] = list_ids(lb);
            // slot barrier: the large holder is remembered by card
            *slot(big, c + 1) = Value::from_ptr(lb);
            write_barrier_slot(big, slot(big, c + 1), Value::from_ptr(lb));
            let _ = make_garbage(8, step % 3);
            if young_active() {
                seen_young += 1;
            }
        }
        assert!(stats().young_slices > before.young_slices + 10, "no incremental young collections ran");
        assert!(seen_young > 100, "mutator never ran during a young collection ({seen_young})");
        init(Config::default());
        collect(false);
        collect(true);
        for (i, &x) in hs.iter().enumerate() {
            for k in 1..=4 {
                assert_eq!(list_ids(get(x, k)), want[i * 4 + k - 1]);
            }
        }
        for i in 0..H {
            assert_eq!(list_ids(get(big, i + 1)), bwant[i]);
        }
        black_box(&hs);
        assert_eq!(DOUBLE.load(Ordering::Relaxed), 0);
    });
}

/// Root 2 holds `P`, root 3 holds `O` (both old). If `P`'s list is being
/// aged by the running young collection (marked, `GC_AGING`), move it into
/// `O` and drop it from `P`. No pointer to it stays on this frame.
#[inline(never)]
unsafe fn move_if_aging() -> bool {
    let p = get_root(2);
    let l = get(p, 1);
    if (*l).flags & (GC_MARK | GC_AGING) != (GC_MARK | GC_AGING) {
        return false;
    }
    set(get_root(3), 1, Value::from_ptr(l));
    set(p, 1, Value::NIL);
    true
}
#[inline(never)]
unsafe fn give_p_list() -> Vec<i64> {
    // long enough that marking it does not fit one (1 ns budget) pause
    let l = make_list(3000);
    set(get_root(2), 1, Value::from_ptr(l));
    list_ids(l)
}

/// A store of an object that the running (incremental) young collection is
/// aging into an old object that holds nothing young: the aging object
/// carries `GC_MARK` until the collection ends, so a barrier testing only
/// `GC_MARK` of the stored value treats it as old and does not remember the
/// holder; after the collection the object is young again and only the
/// unremembered holder refers to it, so the next young collection frees it
/// (rails-new `bundle install` crashed this way: a Hash entry). The barrier
/// must also fire for aging values (`write_barrier`). The verifier runs at
/// the end of every collection in tests and aborts on the lost object.
#[test]
fn aging_value_stored_into_old_holder() {
    with_thread(|| unsafe {
        root(2, new_obj(1));
        root(3, new_obj(1));
        collect(true); // P and O old
        init(Config { slice_ns: 1, slice_bytes: 0, young_size: 256 << 10, verify: true, ..Config::default() });
        let mut moved = None;
        for trial in 0..50 {
            if std::env::var_os("JDGC_TEST_DEBUG").is_some() {
                let s = stats();
                eprintln!("trial {trial}: young={} slices={} full={} heap_mb={}", s.young_collections, s.young_slices, s.full_collections, s.heap_bytes >> 20);
            }
            let want = give_p_list();
            // run until a young collection is in progress (a pause ran)
            let mut n = 0;
            while !young_active() && n < 200_000 {
                let _ = make_garbage(16, 2);
                n += 1;
            }
            if young_active() && move_if_aging() {
                moved = Some(want);
                break;
            }
            set(get_root(2), 1, Value::NIL);
            while young_active() {
                let _ = make_garbage(16, 2);
            }
        }
        let want = moved.expect("never caught P's list aging in a running young collection");
        while young_active() {
            let _ = make_garbage(16, 2);
        }
        init(Config::default());
        clobber_stack();
        collect(false);
        let _ = make_garbage(20_000, 2);
        collect(false);
        assert_eq!(list_ids(get(get_root(3), 1)), want);
    });
}

/// Background sweeping races the allocator: the mutator allocates (taking
/// freshly swept blocks) while a helper sweeps pending ones; every live list
/// must stay intact and garbage must be reclaimed. Without the heap lock in
/// `sweep_batch_bg` a block can be swept while the allocator fills it (live
/// lists corrupted) or listed twice.
#[test]
fn background_sweep_races_allocator() {
    with_thread(|| unsafe {
        collect::start_sweepers(1);
        assert!(collect::SWEEPERS.load(Ordering::Relaxed) >= 1);
        init(Config { young_size: 256 << 10, ..Config::default() });
        let mut keep: Vec<(*mut Header, Vec<i64>)> = Vec::new();
        for r in 0..400 {
            let l = make_list(50);
            if r % 4 == 0 {
                root(r / 4 % 60, l);
                keep.retain(|&(k, _)| (0..60).any(|i| get_root(i) == k));
                keep.push((l, list_ids(l)));
            }
            let _ = make_garbage(200, r % 3);
        }
        let before = stats().phase_ns[collect::PH_BG_SWEEP];
        for _ in 0..50 {
            let _ = make_garbage(500, 1);
        }
        for (l, ids) in keep.iter() {
            assert_eq!(&list_ids(*l), ids);
        }
        assert!(stats().phase_ns[collect::PH_BG_SWEEP] >= before);
        init(Config::default());
    });
}

/// Objects allocated during the cycle and kept only on the stack survive.
#[test]
fn incremental_new_objects_on_stack() {
    with_thread(|| unsafe {
        let keep = make_list(1000);
        root(0, keep);
        // a big (large-object) holder: its slots are scanned as queued ranges
        const HOLD: usize = 3000;
        root(1, new_obj(HOLD));
        for i in 0..HOLD {
            set(get_root(1), i + 1, Value::from_ptr(make_list(2)));
        }
        collect(true);
        init(Config { slice_ns: 1, slice_bytes: 0, ..Config::default() });
        {
            let mut h = heap::lock_heap(thread::current());
            collect::start_cycle(&mut h);
        }
        // holder is old (black once traced); new lists go into it
        let holder = get_root(1);
        let mut want: Vec<Vec<i64>> = (0..HOLD).map(|i| list_ids(get(holder, i + 1))).collect();
        let mut k = 0;
        // (the cycle normally ends within a few thousand rounds; on a loaded
        // machine it took more than 20k in ~3% of runs, the known flake)
        while cycle_active() && k < 200_000 {
            let l = make_list(20);
            want[k * 7 % HOLD] = list_ids(l);
            set(holder, k * 7 % HOLD + 1, Value::from_ptr(l));
            let _ = make_garbage(50, 1);
            k += 1;
        }
        assert!(!cycle_active());
        init(Config::default());
        collect(false);
        collect(true);
        for i in 0..HOLD {
            assert_eq!(list_ids(get(holder, i + 1)), want[i]);
        }
        assert_eq!(list_ids(keep), list_ids(get_root(0)));
    });
}

#[inline(never)]
unsafe fn rt19_store_young(big: *mut Header, i: usize) -> i64 {
    let x = new_obj(1);
    *slot(big, i) = Value::from_ptr(x);
    write_barrier_slot(big, slot(big, i), Value::from_ptr(x));
    id(x)
}

/// State of the young object in slot `i` of old large `big`: aging in the
/// running young collection and its card already scanned (card = tag).
#[inline(never)]
unsafe fn rt19_card_tagged(big: *mut Header, i: usize) -> bool {
    let x = get(big, i);
    let c = *heap::cards_of(big as usize).add((slot(big, i) as usize - big as usize) >> heap::CARD_SHIFT);
    (*x).flags & (GC_MARK | GC_AGING) == (GC_MARK | GC_AGING) && c > 1
}

/// The rails-new dangling Hash key (root cause): an old large buffer with a
/// young reference stored through the barrier carries GC_CREM (its entry is
/// pending in a remembered set). When the running young collection traces
/// the buffer (it was adopted / promoted in it, so it is traced through its
/// owner) the cards holding aging references get the collection's tag; if
/// the holder is not recorded then because of GC_CREM, the pending entry's
/// scan skips the tagged cards and clears GC_CREM, nothing remembers the
/// buffer for the next collection and that one frees the referents.
/// `JDRUBY_GC_CHECK_LARGE=1` showed exactly this state on the box (tagged
/// card, buffer in no remembered set, key unmarked).
#[test]
fn carded_trace_records_holder_with_pending_entry() {
    with_thread(|| unsafe {
        init(Config::default());
        const N: usize = 4000;
        let big = new_obj(N);
        root(6, big);
        collect(false);
        collect(false);
        assert!((*big).flags & GC_MARK != 0 && (*big).flags & GC_LARGE != 0);
        let x = new_obj(1);
        *slot(big, 9) = Value::from_ptr(x);
        write_barrier_slot(big, slot(big, 9), Value::from_ptr(x));
        assert!((*big).flags & GC_CREM != 0, "barrier did not leave a pending card entry");
        assert!(collect::test_carded_trace_records(big, slot(big, 1), N), "tagged cards of a GC_CREM holder were not recorded");
        // leave a clean state: the next collection rescans the card
        *heap::cards_of(big as usize).add((slot(big, 9) as usize - big as usize) >> heap::CARD_SHIFT) = 1;
        collect(false);
        collect(false);
        TROOTS[6].store(Value::NIL.0, Ordering::Relaxed);
    });
}

/// One regrow of `owner`'s old large buffer (slot 1) during an incremental
/// young collection, as hash.rs `regrow` does it (copy, owner field updated
/// without a barrier, `adopt_buffer`, `retire_buffer`). `aging_new`: wait
/// until the fresh buffer is aging (found on the stack by the running
/// collection) before adopting it; else wait until the old buffer's card
/// holding the young key was scanned in it (card = tag). Returns the key's
/// id and the new buffer's id when the state was reached. Kept out of the
/// test's frame so no stale stack word keeps the buffers alive.
#[inline(never)]
unsafe fn rt19_regrow(owner: *mut Header, aging_new: bool) -> Option<(i64, i64)> {
    const N: usize = 4000;
    init(Config::default());
    let b = new_obj(N);
    set(owner, 1, Value::from_ptr(b));
    collect(false);
    collect(false); // owner and b old
    assert!((*b).flags & GC_MARK != 0 && (*b).flags & GC_LARGE != 0);
    init(Config { slice_ns: 1, slice_bytes: 0, young_size: 256 << 10, verify: true, ..Config::default() });
    let xid = rt19_store_young(b, 7);
    let ready = |nb: *mut Header| young_active() && if aging_new { (*nb).flags & GC_AGING != 0 } else { rt19_card_tagged(b, 7) };
    let mut n = 0;
    let mut nb = core::ptr::null_mut();
    if aging_new {
        nb = black_box(new_obj(N));
    } else {
        // Allocating the replacement large buffer takes the slow path and
        // advances the marker by one slice. Leave more than two slices of
        // reachable work, so that adoption is actually between marking and
        // termination even if the collector no longer defers termination.
        root(5, make_list(2048));
    }
    while !ready(nb) && n < 100_000 {
        let _ = make_garbage(8, 2);
        n += 1;
    }
    if !aging_new {
        nb = new_obj(N);
    }
    let ok = ready(nb);
    TROOTS[5].store(Value::NIL.0, Ordering::Relaxed);
    core::ptr::copy_nonoverlapping(slot(b, 1), slot(nb, 1), N);
    // the owner refers to its buffer without a barrier (hash.rs regrow)
    *slot(owner, 1) = Value::from_ptr(nb);
    if !adopt_buffer(owner, nb, b, N) {
        write_barrier(owner, Value::from_ptr(nb));
    }
    retire_buffer(b);
    let nid = id(nb);
    while young_active() {
        let _ = make_garbage(16, 2);
    }
    if ok {
        Some((xid, nid))
    } else {
        None
    }
}

unsafe fn rt19_regrow_test(aging_new: bool) {
    let owner = new_obj(1);
    root(4, owner);
    let mut hit = false;
    for _trial in 0..300 {
        let Some((xid, nid)) = rt19_regrow(owner, aging_new) else { continue };
        hit = true;
        clobber_stack();
        for _ in 0..4 {
            collect(false);
            let _ = make_garbage(2000, 2);
        }
        assert!(!finalized(nid), "adopted buffer freed under its old owner");
        assert!(!finalized(xid), "key freed while its adopted buffer refers to it");
        assert_eq!(id(get(get(owner, 1), 7)), xid);
        break;
    }
    TROOTS[4].store(Value::NIL.0, Ordering::Relaxed);
    init(Config::default());
    assert!(hit, "state never reached in a running young collection");
}

/// Regrow of an old Hash's large entry buffer during an incremental young
/// collection (rails-new `bundle install` dangling Hash key): the old
/// buffer's card holding a young key was already scanned in the running
/// collection (card byte = the collection's tag); `adopt_buffer` copies the
/// tag into the new buffer, whose next scan skips that card, so the new
/// buffer must be put in the collection's deferred remembered list.
#[test]
fn adopted_buffer_keeps_tagged_cards() {
    with_thread(|| unsafe { rt19_regrow_test(false) });
}

/// A fresh large buffer found on the stack by a termination attempt of the
/// running young collection is aging (`GC_MARK|GC_AGING`) when its old
/// owner adopts it; `adopt_buffer` must make it old for good, otherwise the
/// collection's end unmarks it (young again, referenced only by an old,
/// unremembered owner) and the next young collection frees the whole entry
/// buffer under the Hash.
#[test]
fn adopted_buffer_aging_at_adoption() {
    with_thread(|| unsafe { rt19_regrow_test(true) });
}
/// crash1 (the Rails dangling key of String's __fstrings Hash): the owner's
/// large entry buffer `b` was young when the running incremental young
/// collection started and has been promoted by it (in `new_large`: a second
/// survival, tenure, or found first through a conservative root, which
/// marks a buffer without tracing its entries). Stores into it while it was
/// young were never carded, so its card bytes are 0 although it holds young
/// references. When the owner regrows into `nb` now, `adopt_buffer` must
/// not copy those clean cards: `nb` is born old and the owner's later trace
/// skips it (`visit_pairs`), so only dirty cards keep the young keys. Fails
/// with `JDRUBY_GC_ADOPT_FIX=0` (the card of slot 7 stays 0, no GC_CREM).
#[test]
fn adopted_buffer_promoted_by_running_collection() {
    with_thread(|| unsafe {
        const N: usize = 4000;
        init(Config::default());
        let owner = new_obj(1);
        root(4, owner);
        let mut hit = false;
        for _trial in 0..300 {
            init(Config::default());
            let b = new_obj(N);
            set(owner, 1, Value::from_ptr(b));
            let x = new_obj(1);
            *slot(b, 7) = Value::from_ptr(x);
            write_barrier_slot(b, slot(b, 7), Value::from_ptr(x));
            let xid = id(x);
            collect(false); // owner, b and x aged (young)
            assert!((*b).flags & GC_MARK == 0, "b must still be young");
            init(Config { slice_ns: 1, slice_bytes: 0, young_size: 256 << 10, verify: true, ..Config::default() });
            // until the running young collection has promoted b (marked, not aging)
            let ready = || young_active() && (*b).flags & (GC_MARK | GC_AGING) == GC_MARK;
            // allocated before the wait: an allocation between `ready` and the
            // adoption could finish the collection (then b is old for good and
            // its clean cards are exact)
            let nb = black_box(new_obj(N));
            let mut n = 0;
            while !ready() && n < 100_000 {
                let _ = make_garbage(8, 2);
                n += 1;
            }
            if !ready() {
                while young_active() {
                    let _ = make_garbage(16, 2);
                }
                continue;
            }
            hit = true;
            let card = |o: *mut Header| *heap::cards_of(o as usize).add((slot(o, 7) as usize - o as usize) >> heap::CARD_SHIFT);
            assert_eq!(card(b), 0, "stores into the young buffer were not carded");
            core::ptr::copy_nonoverlapping(slot(b, 1), slot(nb, 1), N);
            // the owner refers to its buffer without a barrier (hash.rs regrow)
            *slot(owner, 1) = Value::from_ptr(nb);
            let adopted = adopt_buffer(owner, nb, b, N);
            if !adopted {
                write_barrier(owner, Value::from_ptr(nb));
            } else {
                assert!(card(nb) != 0, "adopt_buffer copied the clean cards of a buffer promoted by the running collection");
                assert!((*nb).flags & GC_CREM != 0, "adopted buffer with dirty cards is in no remembered set");
            }
            retire_buffer(b);
            while young_active() {
                let _ = make_garbage(16, 2);
            }
            clobber_stack();
            for _ in 0..4 {
                collect(false);
                let _ = make_garbage(2000, 2);
            }
            assert!(!finalized(xid), "young key freed under its adopted buffer");
            assert_eq!(id(get(get(owner, 1), 7)), xid);
            break;
        }
        TROOTS[4].store(Value::NIL.0, Ordering::Relaxed);
        init(Config::default());
        assert!(hit, "state never reached in a running young collection");
    });
}

/// Card marking: a promoted large object receives young references through
/// `write_barrier_slot`; young pauses and a full cycle keep them alive
/// (the verifier runs after every marking in tests).
#[test]
fn card_marked_large_object() {
    with_thread(|| unsafe {
        let n = 20_000;
        let big = new_obj(n);
        root(0, big);
        collect(false);
        collect(false); // promoted
        assert!((*big).flags & GC_MARK != 0 && (*big).flags & GC_LARGE != 0);
        let mut ids = Vec::new();
        for round in 0..6 {
            for k in 0..50 {
                let i = 1 + (k * 397 + round * 31) % n;
                let x = new_obj(1);
                ids.push((i, id(x)));
                *slot(big, i) = Value::from_ptr(x);
                write_barrier_slot(big, slot(big, i), Value::from_ptr(x));
            }
            make_garbage(2000, 2);
            if round == 3 {
                collect(true);
            } else {
                collect(false);
            }
        }
        for &(i, xid) in ids.iter() {
            let o = get(big, i);
            if id(o) == xid {
                assert!(!finalized(xid));
            }
        }
    });
}

/// Leave a remembered card on a large object that is still young. This
/// happens when a mutator writes through a black, aging buffer during an
/// incremental young mark. A later collection can find a young referent
/// on the card without reaching the buffer itself.
#[inline(never)]
unsafe fn leave_unreachable_card() -> i64 {
    let holder = new_obj(8192);
    let value = Value::from_ptr(new_obj(2));
    (*holder).flags |= GC_MARK | GC_AGED | GC_AGING;
    *slot(holder, 30) = value;
    write_barrier_slot(holder, slot(holder, 30), value);
    assert_ne!((*holder).flags & GC_CREM, 0);
    (*holder).flags &= !(GC_MARK | GC_AGING);
    id(holder)
}

#[test]
fn dead_young_buffer_cannot_leave_a_remembered_card() {
    with_thread(|| unsafe {
        init(Config { young_age: 2, ..Config::default() });
        collect(true);
        let holder = leave_unreachable_card();
        clobber_stack();
        collect(false);
        assert!(finalized(holder), "the unreachable holder should be swept");
        {
            let rem = lock(&heap::GLOBAL_REMSET);
            let idx = heap::INDEX.read().unwrap();
            for &e in rem.iter().filter(|&&e| e & 1 != 0) {
                assert!(idx.large.contains_key(&(e & !1)), "remembered card points into a released buffer");
            }
        }
        collect(true);
    });
}

/// A young card scan over many dirty cards full of young references traces
/// what it finds as it goes (`scan_cards_from` drains the mark stack past
/// `card_drain()`), instead of pushing every reference first: the stack's
/// doubling reallocations were a 0.3-0.45 ms step inside one pause. Fails
/// when the drain is removed (the stack reaches ~20000). Everything stays
/// reachable (the verifier runs after every marking in tests).
#[test]
fn card_scan_drains_mark_stack() {
    with_thread(|| unsafe {
        let n = 20_000;
        let big = new_obj(n);
        root(0, big);
        collect(false);
        collect(false); // promoted
        assert!((*big).flags & GC_MARK != 0 && (*big).flags & GC_LARGE != 0);
        for i in 1..=n {
            let x = new_obj(1);
            let y = new_obj(1);
            set(x, 1, Value::from_ptr(y));
            *slot(big, i) = Value::from_ptr(x);
            write_barrier_slot(big, slot(big, i), Value::from_ptr(x));
        }
        collect::CARD_STACK_MAX.store(0, Ordering::Relaxed);
        collect(false);
        let depth = collect::CARD_STACK_MAX.load(Ordering::Relaxed);
        assert!(depth > 0, "the young collection did not scan cards");
        assert!(depth < 4096, "card scan pushed {depth} grey objects without tracing them");
        collect(false);
        collect(true);
        for i in 1..=n {
            let x = get(big, i);
            assert!(!finalized(id(x)) && !finalized(id(get(x, 1))));
        }
    });
}

/// Runaway slices are bounded: they grow with the runaway factor but never
/// past the cap (the old rule was one unbounded pause at 4x).
#[test]
fn runaway_slices_are_capped() {
    let base = 225_000;
    assert_eq!(collect::runaway_ns(base, 4), base);
    assert!(collect::runaway_ns(base, 6) > base);
    for k in [8, 16, 63, 1000] {
        assert!(collect::runaway_ns(base, k) <= 380_000);
    }
}

/// A young collection that hits the aging cap promotes its aging objects too
/// instead of remembering every promoted object that points to one (the
/// deferred `rem` list was ~one entry per survivor: 14 ms in one pause).
#[test]
fn aging_cap_promotes_all_survivors() {
    with_thread(|| unsafe {
        // holder: 100 objects A first (they fill the cap and age), then
        // 2000 objects B (promoted), each pointing to an A
        let (na, nb) = (100, 2000);
        let r = new_obj(na + nb);
        root(0, r);
        for i in 1..=na {
            set(r, i, Value::from_ptr(new_obj(0)));
        }
        for j in 0..nb {
            let b = new_obj(1);
            set(b, 1, Value::from_ptr(get(r, 1 + j % na)));
            set(r, na + 1 + j, Value::from_ptr(b));
        }
        let cap = collect::AGING_CAP_N.swap(na, Ordering::Relaxed);
        collect(false);
        collect::AGING_CAP_N.store(cap, Ordering::Relaxed);
        let young = (1..=na + nb).filter(|&i| (*get(r, i)).flags & GC_MARK == 0).count();
        let remset = lock(&heap::GLOBAL_REMSET).len();
        assert_eq!(young, 0, "aging objects left young past the cap");
        assert!(remset < 50, "{remset} objects remembered for aging ones");
        collect(true);
    });
}

/// One OS-thread mutator for `incremental_cycle_multi_thread`: a card-marked
/// large holder (kept only on this thread's stack) whose slots are shuffled
/// and refilled with fresh objects through `write_barrier_slot` while other
/// threads run incremental slices.
#[inline(never)]
fn cycle_mutator(t: usize, rounds: usize) {
    let anchor = 0u64;
    unsafe { register_thread(core::ptr::null_mut(), black_box(&anchor) as *const u64 as *const u8) };
    run_inner(&mut || unsafe {
        const N: usize = 1200;
        let holder = new_obj(N);
        assert!((*holder).flags & GC_LARGE != 0);
        let mut want = vec![0i64; N];
        let plain = std::env::var_os("JDGC_T_PLAIN").is_some();
        let put = |i: usize, x: *mut Header| {
            *slot(holder, i + 1) = Value::from_ptr(x);
            if plain {
                write_barrier(holder, Value::from_ptr(x));
            } else {
                write_barrier_slot(holder, slot(holder, i + 1), Value::from_ptr(x));
            }
        };
        for (i, w) in want.iter_mut().enumerate() {
            let x = new_obj(1);
            *w = id(x);
            put(i, x);
        }
        // run at least `rounds`, then until two full cycles have finished
        let start = stats().full_collections;
        let mut r = 0;
        // bounded by time, not rounds: on a loaded box (load 15-40) 50x
        // the rounds sometimes ended before two 2 us-slice cycles finished
        let t0 = std::time::Instant::now();
        while r < rounds || (stats().full_collections < start + 2 && t0.elapsed() < std::time::Duration::from_secs(60)) {
            r += 1;
            let (i, j) = ((r * 31 + t * 7) % N, (r * 17 + 3) % N);
            put(j, get(holder, i + 1));
            let fresh = new_obj(1);
            set(fresh, 1, Value::from_ptr(new_obj(0)));
            put(i, fresh);
            want[j] = want[i];
            want[i] = id(fresh);
            let _ = make_garbage(4, r % 3);
            safepoint(core::ptr::null_mut());
        }
        // count (do not assert here: a panicking registered thread would
        // leave the world unstoppable and hang the test)
        let bad = want.iter().enumerate().filter(|&(i, &w)| (*(*slot(holder, i + 1)).as_ptr()).kind_bits() != TK || id(get(holder, i + 1)) != w).count();
        BAD.fetch_add(bad as u64, Ordering::Relaxed);
        black_box(holder);
    });
    unsafe { unregister_thread(core::ptr::null_mut()) };
}
static BAD: AtomicU64 = AtomicU64::new(0);

/// Several OS threads mutate (with card-marked stores) while incremental
/// full cycles run in tiny slices taken by whichever thread allocates; the
/// verifier checks every marking.
#[test]
fn incremental_cycle_multi_thread() {
    with_thread(|| unsafe {
        init(Config { slice_ns: 2000, slice_bytes: 8 << 10, ..Config::default() });
        let before = stats().full_collections;
        let nt = std::env::var("JDGC_T_THREADS").ok().and_then(|s| s.parse().ok()).unwrap_or(4);
        let no_cycles = std::env::var_os("JDGC_T_NOCYCLE").is_some();
        let hs: Vec<_> = (0..nt).map(|t| std::thread::spawn(move || cycle_mutator(t, 20_000))).collect();
        while hs.iter().any(|h| !h.is_finished()) {
            if !no_cycles && !cycle_active() {
                let mut h = heap::lock_heap(thread::current());
                collect::start_cycle(&mut h);
            }
            blocking_enter(core::ptr::null_mut());
            std::thread::sleep(std::time::Duration::from_millis(1));
            blocking_leave(core::ptr::null_mut());
        }
        blocking_enter(core::ptr::null_mut());
        for h in hs {
            h.join().unwrap();
        }
        blocking_leave(core::ptr::null_mut());
        init(Config::default());
        assert_eq!(BAD.load(Ordering::Relaxed), 0, "slots lost their objects");
        assert!(no_cycles || stats().full_collections >= before + 2, "too few cycles ran");
        assert_eq!(DOUBLE.load(Ordering::Relaxed), 0);
    });
}

#[inline(never)]
unsafe fn attach_large(o: *mut Header) -> i64 {
    let b = new_obj(1500);
    set(o, 1, Value::from_ptr(b));
    id(b)
}
#[inline(never)]
unsafe fn detach_and_retire(o: *mut Header) {
    let b = get(o, 1);
    set(o, 1, Value::NIL);
    retire_buffer(b);
}

/// `retire_buffer`: an old large buffer dropped by its owner is freed by the
/// next young collection (not left for a full cycle), but not while a
/// conservative root still points into it.
#[test]
fn retired_buffer_freed_by_young_collection() {
    with_thread(|| unsafe {
        let o = new_obj(1);
        root(0, o);
        let bid = attach_large(o);
        clobber_stack();
        collect(false);
        collect(false); // the large object is old now
        assert!(!finalized(bid));
        // pinned: a stack reference keeps it through the young collection
        retire_while_held(o, bid);
        // no more references: the next young collection frees it
        clobber_stack();
        let before = stats().full_collections;
        for _ in 0..3 {
            clobber_stack();
            collect(false);
            if finalized(bid) {
                break;
            }
        }
        assert_eq!(stats().full_collections, before);
        assert!(finalized(bid), "retired buffer not freed by young collections");
        assert_eq!(id(o), id(get_root(0)));
    });
}
/// Replace `o`'s large buffer (retiring the old one); returns the old
/// buffer's address scrambled (so no stack word points at it) and the new
/// buffer's id.
#[inline(never)]
unsafe fn swap_buffer(o: *mut Header) -> (usize, i64) {
    let hidden = get(o, 1) as usize ^ 0x5555_0000_0000_5555;
    detach_and_retire(o);
    let nid = attach_large(o);
    clobber_stack();
    (hidden, nid)
}

#[inline(never)]
unsafe fn buffer_marked(o: *mut Header) -> bool {
    (*get(o, 1)).flags & GC_MARK != 0
}

// Keep the buffer address out of the caller's frame. Evaluating the
// receiver of set before make_list can spill it to a stack slot that
// remains a valid conservative root through the end of the cycle.
#[inline(never)]
unsafe fn attach_buffer_list(o: *mut Header) -> i64 {
    let bid = attach_large(o);
    let list = make_list(50_000);
    set(get(o, 1), 1, Value::from_ptr(list));
    bid
}

#[inline(never)]
fn step_cycle(work: usize) -> bool {
    clobber_stack();
    unsafe { collect::step_cycle(&mut heap::lock_heap(thread::current()), work) }
}

fn cycle_marking() -> bool {
    matches!(heap::lock_heap(thread::current()).cycle, collect::Cycle::Marking { .. })
}

/// A buffer replaced while a full cycle marks (already marked by it) is
/// freed by that cycle's sweep, not kept to the next cycle
/// (`Heap::retired_cycle`); the owner and its new buffer stay intact.
#[test]
fn buffer_retired_during_cycle_freed_by_it() {
    with_thread(|| unsafe {
        let o = new_obj(1);
        root(0, o);
        // a long list behind the buffer keeps the cycle marking for many
        // slices after the buffer itself was marked
        let bid = attach_buffer_list(o);
        clobber_stack();
        collect(true); // old
        clobber_stack();
        // Slices bounded by work, driven here (before: 1 ns time slices
        // taken by allocation; on a loaded box the cycle sometimes ended
        // before marking the buffer, or a stale stack word pinned it).
        collect::start_cycle(&mut heap::lock_heap(thread::current()));
        let mut n = 0;
        while !(cycle_marking() && buffer_marked(o)) && n < 1_000_000 {
            step_cycle(64);
            n += 1;
        }
        assert!(cycle_marking(), "the cycle ended before marking the buffer");
        assert!(buffer_marked(o), "the cycle never marked the buffer");
        let before = stats().full_collections;
        let (hidden, nid) = swap_buffer(o);
        clobber_stack();
        let mut n = 0;
        while !step_cycle(64) && n < 10_000_000 {
            n += 1;
        }
        assert!(!cycle_active(), "the cycle never ended");
        assert_eq!(stats().full_collections, before + 1);
        // the large sweep is lazy: finish it
        clobber_stack();
        collect(false);
        if !finalized(bid) {
            let p = (hidden ^ 0x5555_0000_0000_5555) as *mut Header;
            panic!("buffer retired during marking survived its cycle (flags {:#x})", (*p).flags);
        }
        assert!(!finalized(nid));
        assert_eq!(id(get(get_root(0), 1)), nid);
    });
}

#[inline(never)]
unsafe fn retire_while_held(o: *mut Header, bid: i64) {
    let held = black_box(get(o, 1));
    detach_and_retire(o);
    collect(false);
    assert!(!finalized(bid), "retired buffer freed while a stack slot pointed at it");
    assert_eq!(id(black_box(held)), bid);
}

/// Regression (debug-build verifier aborts in `multi_thread_stress`): the
/// collecting thread's stack window above its pause-time `sp` is reused by
/// GC code during the pause (e.g. `Index::find` leaving the start of a dead
/// large object in a local), so a later scan (the verifier) saw a "root"
/// the collection never saw. Scans of the collecting thread must read the
/// pause-start copy: a word written into the window after the snapshot is
/// not a root, while without a snapshot the live word is.
#[test]
fn collector_stack_window_is_snapshotted() {
    with_thread(|| unsafe {
        let l = new_obj(1500); // large
        let mut words = vec![0u64; 256].into_boxed_slice();
        let lo = words.as_mut_ptr() as usize;
        let mut rec = thread::ThreadRec {
            tlab: thread::Tlab::default(),
            th: core::ptr::null_mut(),
            stack_base: lo + 256 * 8,
            sp: lo,
            regs: [0; thread::NREGS],
            state: std::sync::atomic::AtomicU8::new(thread::RUNNING),
            remset: Vec::new(),
            block_seq: std::sync::atomic::AtomicU64::new(0),
        };
        let wp = words.as_mut_ptr();
        let r: *mut thread::ThreadRec = &mut rec;
        let seen = collect::test_scan_thread(r, Some(()), || core::ptr::write_volatile(wp.add(17), l as u64));
        assert!(!seen.contains(&(l as usize)), "scan read the live window instead of the snapshot");
        let seen = collect::test_scan_thread(r, None, || {});
        assert!(seen.contains(&(l as usize)), "live scan must see the word");
        black_box(&mut words);
    });
}

unsafe fn new_mov(n: usize) -> *mut Header {
    let o = alloc(16 + 8 * (n + 1), TM as u64 | ((n as u64) << 32), Value::NIL);
    *slot(o, 0) = Value::fixnum(NEXT_ID.fetch_add(1, Ordering::Relaxed));
    o
}
/// A rooted list of movable nodes interleaved with garbage, so that the
/// blocks holding it end up sparse (evacuation candidates).
#[inline(never)]
unsafe fn sparse_movable_list(n: usize, garbage: usize) {
    let head = new_mov(2);
    root(1, head);
    for i in 1..n {
        for _ in 0..garbage {
            black_box(new_mov(2));
        }
        let x = new_mov(2);
        set(x, 1, Value(TROOTS[1].load(Ordering::Relaxed)));
        if i % 7 == 0 {
            // a second reference to an earlier node (slot updated too)
            set(x, 2, Value(TROOTS[1].load(Ordering::Relaxed)));
        }
        root(1, x);
    }
}
unsafe fn list_ids_checked(o: *mut Header) -> Vec<i64> {
    let mut p = o;
    let mut v = Vec::new();
    loop {
        v.push(id(p));
        let b = *slot(p, 2);
        let n = *slot(p, 1);
        if b.is_heap() {
            assert_eq!(b, n, "second reference not updated with the first");
        }
        if !n.is_heap() {
            return v;
        }
        p = n.as_ptr();
    }
}

/// Evacuation: a stop-the-world full collection moves the live objects of
/// sparse blocks, updates every slot (heap and root) and the verifier finds
/// no reference to a forwarded copy; incremental cycles (stress mode) keep
/// moving them while the list is read and extended.
#[test]
fn evacuation_moves_and_updates_slots() {
    with_thread(|| unsafe {
        init(Config { evac_bytes: 1 << 20, evac_sync_bytes: 64 << 20, ..Config::default() });
        sparse_movable_list(20_000, 6);
        clobber_stack();
        let before = list_ids_checked(get_root(1));
        collect(true); // sweep records live bytes per block
        let m0 = stats().moved_objects;
        collect(true); // sparse blocks are candidates now
        let s = stats();
        assert!(s.moved_objects > m0 + 1000, "only {} objects moved ({} candidate blocks)", s.moved_objects - m0, s.evac_blocks);
        assert!(s.allocated_objects >= s.freed_objects + before.len() as u64, "moved objects counted as dead");
        assert_eq!(list_ids_checked(get_root(1)), before);
        let mut cfg = Config::default();
        cfg.stress = true;
        cfg.evac_bytes = 1 << 20;
        cfg.evac_sync_bytes = 64 << 20;
        init(cfg);
        let m1 = stats().moved_objects;
        for r in 0..40 {
            let _ = make_garbage(500, 3);
            let x = new_mov(2);
            set(x, 1, Value(TROOTS[1].load(Ordering::Relaxed)));
            root(1, x);
            if r % 10 == 0 {
                assert_eq!(list_ids_checked(get_root(1)).len(), before.len() + r + 1);
            }
        }
        init(Config::default());
        collect(true);
        let after = list_ids_checked(get_root(1));
        assert_eq!(&after[40..], &before[..]);
        let _ = m1;
    });
}

/// `GenRoots`: young collections skip the old prefix, entries stay alive
/// through young and full collections, entries added later are visited.
#[test]
fn genroots_skip_old_prefix_keep_alive() {
    with_thread(|| unsafe {
        let mut ids = Vec::new();
        for _ in 0..50 {
            let o = new_obj(1);
            ids.push(id(o));
            lock(&GENR).push(Value::from_ptr(o));
        }
        clobber_stack();
        collect(false); // aged
        clobber_stack();
        collect(false); // promoted
        clobber_stack();
        collect(false); // prefix advanced over the old entries
        assert_eq!(lock(&GENR).old_prefix(), 50);
        // a young entry after the old prefix
        let y = new_obj(0);
        let yid = id(y);
        lock(&GENR).push(Value::from_ptr(y));
        for _ in 0..3 {
            let _ = make_garbage(300, 1);
            clobber_stack();
            collect(false);
        }
        assert_eq!(lock(&GENR).old_prefix(), 51);
        clobber_stack();
        collect(true);
        let _ = make_garbage(300, 1);
        clobber_stack();
        collect(false);
        assert_eq!(count_finalized(&ids), 0, "old GenRoots entries freed");
        assert!(!finalized(yid), "young GenRoots entry freed");
        *lock(&GENR) = GenRoots::new();
    });
}

/// Timing probe (ignored; `cargo test --release -p jdruby-gc -- --ignored
/// stack_scan_cost --nocapture`): ns per conservative word for a 50k-word
/// suspended range of typical stack contents (small ints, stack and code
/// addresses), re-registered before every collection (no cache).
#[test]
#[ignore]
fn stack_scan_cost() {
    with_thread(|| unsafe {
        let n = 50_000;
        let mut fake: Vec<u64> = (0..n as u64).map(|i| match i % 4 { 0 => i, 1 => 0x7ffd_0000_0000 + i * 8, 2 => 0x5555_0000_0000 + i * 16, _ => 0 }).collect();
        let lo = fake.as_mut_ptr() as usize;
        let s0 = stats().phase_ns[PH_STACKS_T];
        let rounds = 50;
        for _ in 0..rounds {
            stack_range_set(0xbeef, core::ptr::null_mut(), lo, lo + n * 8);
            collect(false);
        }
        let ns = stats().phase_ns[PH_STACKS_T] - s0;
        eprintln!("stack_scan_cost: {:.2} ns/word (incl. thread stack)", ns as f64 / (rounds * n) as f64);
        stack_range_remove(0xbeef);
        black_box(&fake);
    });
}
const PH_STACKS_T: usize = 3;

/// Suspended stack ranges: even without re-registration, young referents survive aging and
/// promotion, also across a full collection, and a re-registered range
/// (resumed coroutine) with a new referent keeps that one alive.
#[test]
fn suspended_range_cache_keeps_referents() {
    with_thread(|| unsafe {
        #[inline(never)]
        unsafe fn put(fake: &mut [u64], i: usize, off: u64) -> i64 {
            let o = new_obj(0);
            fake[i] = o as u64 + off;
            id(o)
        }
        let mut fake: Vec<u64> = vec![0x1234; 512];
        let aid = put(&mut fake, 100, 8); // interior pointer
        let lo = fake.as_ptr() as usize;
        let hi = lo + fake.len() * 8;
        stack_range_set(0xfeed, core::ptr::null_mut(), lo, hi);
        for _ in 0..4 {
            let _ = make_garbage(300, 1);
            clobber_stack();
            collect(false);
        }
        assert!(!finalized(aid), "referent of a cached suspended range freed");
        collect(true);
        let bid = put(&mut fake, 200, 0);
        stack_range_set(0xfeed, core::ptr::null_mut(), lo, hi);
        for _ in 0..3 {
            let _ = make_garbage(300, 1);
            clobber_stack();
            collect(false);
        }
        assert!(!finalized(aid) && !finalized(bid), "referents of a re-registered range freed");
        stack_range_remove(0xfeed);
        black_box(&fake);
        // control: without the range they die (the test sees the range)
        for v in fake.iter_mut() {
            *v = 0;
        }
        clobber_stack();
        collect(true);
        clobber_stack();
        collect(true);
        assert!(finalized(bid), "control: b still alive without its range");
    });
}

/// Model a captured slot written from another context. Do not leave a
/// second root on the running stack.
#[inline(never)]
unsafe fn write_captured_slot(words: &mut [u64]) -> i64 {
    let o = new_obj(0);
    words[17] = o as u64 + 8; // interior pointer
    id(o)
}

#[test]
fn parked_stack_rechecks_batch_edges_and_partial_ranges() {
    with_thread(|| unsafe {
        #[inline(never)]
        unsafe fn write_refs(words: &mut [u64]) -> Vec<i64> {
            [0, 1, 2, 31, 32, 33, 34, 63, 64, 65, 66, 95, 96].map(|i| {
                let o = new_obj(if i == 64 { 4096 } else { 1 });
                words[i] = o as u64 + 8;
                id(o)
            }).to_vec()
        }
        collect(true);
        let mut words = vec![0u64; 97];
        let lo = words.as_mut_ptr() as usize;
        let top = lo + words.len() * 8;
        stack_range_set(0xface, core::ptr::null_mut(), lo, top);
        collect(false);
        let mut lost = 0;
        for _ in 0..2 {
            let ids = write_refs(&mut words);
            clobber_stack();
            collect(false);
            collect(false);
            lost += count_finalized(&ids);
        }
        // Shrink and regrow a cached range with the same stack base.
        stack_range_set(0xface, core::ptr::null_mut(), lo + 33 * 8, top);
        collect(false);
        let ids = write_refs(&mut words);
        stack_range_set(0xface, core::ptr::null_mut(), lo, top);
        clobber_stack();
        collect(false);
        lost += count_finalized(&ids);
        stack_range_remove(0xface);
        black_box(&words);
        assert_eq!(lost, 0);
    });
}

#[test]
fn parked_range_observes_writes_without_resuming() {
    with_thread(|| unsafe {
        collect(true);
        let mut words = vec![0u64; 64];
        let lo = words.as_mut_ptr() as usize;
        stack_range_set(0xface, core::ptr::null_mut(), lo, lo + words.len() * 8);
        // Prime the cache with no hits. The owner remains suspended.
        collect(false);
        let first = write_captured_slot(&mut words);
        clobber_stack();
        collect(false);
        let lost_first = finalized(first);
        // Replace an existing cached hit as well.
        let second = write_captured_slot(&mut words);
        clobber_stack();
        collect(false);
        collect(false);
        stack_range_remove(0xface);
        black_box(&words);
        assert!(!lost_first, "new root was lost from parked stack");
        assert!(!finalized(second), "replacement was lost from parked stack");
        clobber_stack();
        collect(true);
        assert!(finalized(second), "control: a second root masked the test");
    });
}

/// Use a synthetic blocked stack so the write between two pauses is
/// deterministic. Keep the registration valid even if the test panics.
#[test]
fn parked_thread_observes_writes_between_young_pauses() {
    if std::env::var("JDRUBY_GC_YOUNG_INC").as_deref() == Ok("0") {
        return;
    }
    with_thread(|| unsafe {
        collect(true);
        let mut words = vec![0u64; 64];
        let lo = words.as_mut_ptr() as usize;
        let mut rec = thread::ThreadRec {
            tlab: thread::Tlab::default(),
            th: core::ptr::null_mut(),
            stack_base: lo + words.len() * 8,
            sp: lo,
            regs: [0; thread::NREGS],
            state: std::sync::atomic::AtomicU8::new(thread::BLOCKING),
            remset: Vec::new(),
            block_seq: AtomicU64::new(1),
        };
        struct Registered(*mut thread::ThreadRec);
        impl Drop for Registered {
            fn drop(&mut self) {
                lock(&thread::THREADS).list.retain(|&r| r != self.0);
                collect::range_cache_forget_thread(self.0 as usize);
            }
        }
        let registered = Registered(&mut rec);
        lock(&thread::THREADS).list.push(registered.0);
        root(0, make_list(1000));
        {
            let mut h = heap::lock_heap(thread::current());
            h.cfg.stress = true; // budget of 200 objects, after scanning stacks
            collect::collect_young(&mut h);
            h.cfg.stress = false;
        }
        assert!(young_active(), "expected a second marking pause");
        let captured = write_captured_slot(&mut words);
        clobber_stack();
        {
            let mut h = heap::lock_heap(thread::current());
            collect::finish_young(&mut h);
            collect::finish_sweep(&mut h);
        }
        drop(registered);
        black_box(&words);
        assert!(!finalized(captured), "write to a blocked stack was lost");
        clobber_stack();
        collect(true);
        assert!(finalized(captured), "control: a second root masked the test");
    });
}

/// gcx2 `try_extend`: the newest object of the bump hole grows in place
/// (also after a pause recorded its end bit), keeps its contents, the added
/// words read as zero and are traced; an object that is not the newest is
/// refused; neighbours stay intact across collections.
#[test]
fn try_extend_newest_object_in_place() {
    with_thread(|| unsafe {
        let a = new_obj(2);
        root(1, a);
        let o = new_obj(2); // 16 + 8*3 = 40 bytes
        root(0, o);
        let id = (*slot(o, 0)).as_fixnum();
        // not the newest: refused
        assert!(!try_extend(a, 40, 80));
        // newest: grows to 6 slots (16 + 8*7 = 72)
        assert!(try_extend(o, 40, 72));
        (*o).flags = ((*o).flags & 0xffff_ffff) | (6u64 << 32);
        for i in 3..=6 {
            assert_eq!((*slot(o, i)).0, 0, "added words read as zero");
        }
        let k = new_obj(0);
        set(o, 6, Value::from_ptr(k));
        let kid = (*slot(k, 0)).as_fixnum();
        // k is the newest now
        assert!(!try_extend(o, 72, 104));
        clobber_stack();
        collect(false); // records end bits (pause), ages/promotes
        clobber_stack();
        collect(true);
        assert_eq!((*slot(o, 0)).as_fixnum(), id);
        assert_eq!((*slot(get(o, 6), 0)).as_fixnum(), kid, "object referenced from an added slot survived");
        assert!(!finalized(kid));
        // extension after a pause closed the region: allocate, pause, extend
        let p = new_obj(1); // 32 bytes
        root(2, p);
        clobber_stack();
        collect(false);
        // (the collection retired the hole: p is no longer the newest of an
        // open hole, so this may be refused; when accepted the end bit moved)
        if try_extend(p, 32, 64) {
            (*p).flags = ((*p).flags & 0xffff_ffff) | (5u64 << 32);
        }
        let q = new_obj(0);
        set(p, 1, Value::from_ptr(q));
        let qid = (*slot(q, 0)).as_fixnum();
        clobber_stack();
        collect(true);
        clobber_stack();
        collect(true);
        assert_eq!((*slot(get(p, 1), 0)).as_fixnum(), qid);
        assert_eq!((*slot(a, 0)).as_fixnum() > 0, true);
    });
}

/// A large mapping may be retired before deferred work on the small-object
/// bitmaps. Only small survivors can be in the list, including while the
/// mutator drains it in batches after sweeping.
#[test]
fn deferred_aging_batches_exclude_large_mappings() {
    with_thread(|| unsafe {
        const N: usize = 4200;
        init(Config { young_size: 4 << 20, young_age: 2, ..Config::default() });
        collect(true);
        let holder = new_obj(N + 2);
        root(0, holder);
        let mut ids = Vec::with_capacity(N + 2);
        for i in 1..=N + 2 {
            let item = new_obj(if i == 12 || i == N { 4500 } else { 0 });
            ids.push(id(item));
            set(holder, i, Value::from_ptr(item));
        }
        start(false, true, false);
        if collect::unage_lazy_on() {
            let mut h = heap::lock_heap(thread::current());
            assert!(h.aged_pending.iter().all(|&p| (*(p as *mut Header)).flags & GC_LARGE == 0));
            collect::unage_headers(&mut h, usize::MAX);
            collect::sweep_some(&mut h, &mut collect::Budget::unlimited());
            let n = h.aged_pending.len();
            assert!(n > 1024, "too few young survivors in the pending list ({n})");
            collect::on_slow_path(&mut h);
            assert_eq!(n - 1024, h.aged_pending.len());
        }
        // A new collection must finish any work left after the last batch.
        collect(false);
        verify_internal_consistency().unwrap();
        for (i, expected) in ids.into_iter().enumerate() {
            assert_eq!(id(get(holder, i + 1)), expected);
        }
    });
}

/// gcx5 (`JDRUBY_GC_UNAGE_LAZY`): the survivors of a young collection keep
/// `GC_MARK | GC_AGING` in their headers until `unage_headers` reaches them.
/// One that receives a young reference in that window is remembered by the
/// barrier (it looks black); it must become young again all the same, the
/// next young collection must keep what it refers to (through the entry),
/// and the entry must not outlive it (a dead young object in a remembered
/// set is traced after its memory was reused). The verifier runs at the end
/// of every collection here.
#[test]
fn survivor_remembered_before_lazy_unage() {
    with_thread(|| unsafe {
        const N: usize = 6000;
        let pending = |o: *mut Header| (*o).flags & (GC_MARK | GC_AGING) == GC_MARK | GC_AGING;
        let mut caught = false;
        for _trial in 0..40 {
            init(Config { verify: true, ..Config::default() });
            // a fresh list of N nodes (slot 1 = next, slot 2 = payload)
            let head = new_obj(2);
            root(2, head);
            let mut last = head;
            for _ in 1..N {
                let n = new_obj(2);
                set(last, 1, Value::from_ptr(n));
                last = n;
            }
            // until an allocation-triggered young collection has ended (an
            // explicit `collect` finishes the sweep and with it the lazy pass)
            let c0 = stats().young_collections;
            let mut k = 0;
            while (stats().young_collections == c0 || young_active()) && k < 2_000_000 {
                let _ = make_garbage(4, 2);
                k += 1;
            }
            // the last node whose header pass is still pending
            let mut s = core::ptr::null_mut();
            let mut n = head;
            loop {
                if pending(n) {
                    s = n;
                }
                if !(*slot(n, 1)).is_heap() {
                    break;
                }
                n = get(n, 1);
            }
            if s.is_null() {
                continue;
            }
            caught = true;
            let y = new_obj(1);
            let yid = id(y);
            if !pending(s) {
                // (that allocation's slow path reached it)
                continue;
            }
            set(s, 2, Value::from_ptr(y));
            assert!((*s).flags & GC_REM != 0, "a marked survivor that receives a young reference is remembered");
            // every header pass done: s is young again and still remembered
            let c1 = stats().young_collections;
            let mut k = 0;
            while pending(s) && stats().young_collections == c1 && k < 10_000 {
                let _ = make_garbage(200, 2);
                k += 1;
            }
            assert!(!pending(s) || stats().young_collections != c1, "header pass never reached the survivor");
            collect(false);
            assert!(!finalized(yid), "referent of a survivor remembered in the lazy window was freed");
            assert_eq!(id(get(s, 2)), yid);
            assert!((*s).flags & GC_REM == 0 || (*s).flags & (GC_MARK | GC_AGING) == GC_MARK, "young object left in a remembered set");
            // drop the list: s and y die; no entry may still name them
            TROOTS[2].store(Value::NIL.0, Ordering::Relaxed);
            clobber_stack();
            for _ in 0..4 {
                let _ = make_garbage(4000, 2);
                collect(false);
            }
            collect(true);
            break;
        }
        TROOTS[2].store(Value::NIL.0, Ordering::Relaxed);
        init(Config::default());
        assert!(caught || !collect::unage_lazy_on(), "no survivor seen in the lazy window");
    });
}
