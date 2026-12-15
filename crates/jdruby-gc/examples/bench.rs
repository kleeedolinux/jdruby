//! Allocation benchmark: `cargo run --release -p jdruby-gc --example bench`.
use jdruby_abi::{Header, Value};
use jdruby_gc::*;
use std::hint::black_box;
use std::time::Instant;

const K: u8 = 240;
unsafe fn trace(o: *mut Header, v: &mut Visitor) {
    let n = ((*o).flags >> 32) as usize;
    v.visit_slice((o as *mut Value).add(2), n);
}
static mut RING: [Value; 4096] = [Value::NIL; 4096];
unsafe fn roots(v: &mut Visitor) {
    v.visit_slice(&raw mut RING as *mut Value, 4096);
}

#[inline(never)]
unsafe fn alloc_n(n: usize, keep_every: usize) {
    for i in 0..n {
        // 40-byte object: header + 3 slots
        let o = alloc(40, K as u64 | (3u64 << 32), Value::NIL);
        if i % keep_every == 0 {
            let r = &raw mut RING;
            let slot = &mut (*r)[(i / keep_every) % 4096];
            *slot = Value::from_ptr(o);
        }
        black_box(o);
    }
}

/// For inspecting the inlined fast path: `objdump -d --no-show-raw-insn`.
#[inline(never)]
#[no_mangle]
pub unsafe fn jdgc_bench_alloc40(class: Value) -> *mut Header {
    alloc(40, K as u64, class)
}

fn main() {
    black_box(jdgc_bench_alloc40 as *const () as usize);
    let anchor = 0u64;
    unsafe { register_thread(core::ptr::null_mut(), black_box(&anchor) as *const u64 as *const u8) };
    set_kind_hooks(K, Some(trace), None);
    add_root_provider(roots);
    init(Config::default());
    unsafe { alloc_n(1_000_000, 1 << 30) }; // warm up
    for (name, keep) in [("all garbage", 1usize << 30), ("1/64 retained in ring", 64), ("1/8 retained in ring", 8)] {
        let s0 = stats();
        let n = 20_000_000;
        let t = Instant::now();
        unsafe { alloc_n(n, keep) };
        let el = t.elapsed();
        let s = stats();
        let gcs = s.young_collections + s.full_collections - s0.young_collections - s0.full_collections;
        println!(
            "{name:24} {:.2} ns/alloc (40 B), {} GCs ({} young, {} full), max pause {:.1} us, avg pause {:.1} us, heap {} KiB",
            el.as_nanos() as f64 / n as f64,
            gcs,
            s.young_collections - s0.young_collections,
            s.full_collections - s0.full_collections,
            s.max_pause_ns as f64 / 1e3,
            (s.total_pause_ns - s0.total_pause_ns) as f64 / gcs.max(1) as f64 / 1e3,
            s.heap_bytes / 1024
        );
    }
    let t = Instant::now();
    collect(true);
    println!("explicit full collection: {:.1} us", t.elapsed().as_nanos() as f64 / 1e3);
    unsafe { unregister_thread(core::ptr::null_mut()) };
}
