//! `JDRUBY_MEM_STATS=1`: resident-memory decomposition at exit (runtime
//! `shutdown` prints `mem_report`).
//!
//! Sources: `/proc/self/status` (VmRSS, VmHWM), `/proc/self/smaps`
//! (per-mapping Rss, attributed by path: libLLVM, the executable, other
//! shared objects, `[stack]`, anonymous) and `mincore` over the GC's own
//! memory, so the GC lines are exact resident bytes:
//! * `blocks_used`: resident pages of blocks holding at least one used line;
//! * `blocks_free`: resident pages of entirely free blocks (retained);
//! * `young`: the part of `blocks_used` in blocks allocated into since the
//!   last collection (`Heap::young_blocks`);
//! * `meta`: block metadata lines (bitmaps, line marks) of resident blocks
//!   plus the card prefixes of large objects;
//! * `large`: resident pages of large objects (allocated through the global
//!   allocator, so they are inside its anonymous mappings).
//! `anon_other` = anonymous Rss - GC chunks - large objects: the global
//! allocator's other memory (runtime tables, buffers, HIR, LLVM's heap) and
//! thread stacks.
use crate::block::*;
use crate::heap;

#[cfg(target_os = "linux")]
extern "C" {
    fn mincore(addr: *mut core::ffi::c_void, len: usize, vec: *mut u8) -> i32;
}

const PAGE: usize = 4096;

/// Resident bytes of `[a, a + len)` (page-rounded).
#[cfg(target_os = "linux")]
fn resident(a: usize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let lo = a & !(PAGE - 1);
    let hi = (a + len + PAGE - 1) & !(PAGE - 1);
    let n = (hi - lo) / PAGE;
    let mut v = vec![0u8; n];
    if unsafe { mincore(lo as *mut _, hi - lo, v.as_mut_ptr()) } != 0 {
        return 0;
    }
    v.iter().filter(|&&b| b & 1 != 0).count() * PAGE
}
#[cfg(not(target_os = "linux"))]
fn resident(_a: usize, len: usize) -> usize {
    len
}

fn status_kb(key: &str) -> usize {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    s.lines()
        .find(|l| l.starts_with(key))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|x| x.parse().ok())
        .unwrap_or(0)
}

/// Rss by mapping class from `/proc/self/smaps`, in bytes:
/// (llvm, executable, other files, stack, anon).
fn smaps() -> [usize; 5] {
    let s = std::fs::read_to_string("/proc/self/smaps").unwrap_or_default();
    let exe = std::fs::read_link("/proc/self/exe").map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let mut out = [0usize; 5];
    let mut class = 4usize;
    for l in s.lines() {
        let first = l.split_whitespace().next().unwrap_or("");
        if first.contains('-') && first.chars().next().map_or(false, |c| c.is_ascii_hexdigit()) && !first.ends_with(':') {
            let path = l.split_whitespace().nth(5).unwrap_or("");
            class = if path.contains("LLVM") || path.contains("llvm") {
                0
            } else if !exe.is_empty() && path == exe {
                1
            } else if path.starts_with('/') {
                2
            } else if path.starts_with("[stack") {
                3
            } else {
                4
            };
        } else if let Some(r) = l.strip_prefix("Rss:") {
            let kb: usize = r.split_whitespace().next().and_then(|x| x.parse().ok()).unwrap_or(0);
            out[class] += kb * 1024;
        }
    }
    out
}

/// The `JDRUBY_MEM_STATS` report (several lines, MB).
pub fn mem_report() -> String {
    let rec = crate::thread::current();
    let mut h = heap::lock_heap(rec);
    unsafe { crate::collect::finish_sweep(&mut h) };
    let (mut used, mut free, mut young, mut meta) = (0usize, 0usize, 0usize, 0usize);
    let young_set: std::collections::HashSet<usize> = h.young_blocks.iter().copied().collect();
    for &b in h.blocks.iter() {
        let r = resident(b, BLOCK_SIZE);
        if r == 0 {
            continue;
        }
        let lm = unsafe { line_marks(b) };
        let fl = (META_LINES..LINES).filter(|&l| unsafe { *lm.add(l) } == 0).count();
        // the metadata lines share their last page with data
        let m = if resident(b, DATA_START) != 0 { DATA_START } else { 0 };
        meta += m;
        let data = r.saturating_sub(m);
        if fl == USABLE_LINES {
            free += data;
        } else {
            used += data;
            if young_set.contains(&b) {
                young += data;
            }
        }
    }
    // live objects by (kind, sub-kind): count, bytes (sweep finished above,
    // so start bits are exactly the objects not known dead)
    let mut kinds: std::collections::HashMap<(u8, u8), (usize, usize)> = std::collections::HashMap::new();
    for &b in h.blocks.iter() {
        unsafe {
            for wi in (DATA_START / GRANULE / 64)..(BLOCK_SIZE / GRANULE / 64) {
                let mut w = *((b + OFF_START_BM + wi * 8) as *const u64);
                while w != 0 {
                    let g = wi * 64 + w.trailing_zeros() as usize;
                    w &= w - 1;
                    let p = (b + g * GRANULE) as *const jdruby_abi::Header;
                    let e = kinds.entry(((*p).kind_bits(), ((*p).flags >> jdruby_abi::FL_KIND_SHIFT & 0xff) as u8)).or_default();
                    e.0 += 1;
                    e.1 += (find_end(b, g) + 1 - g) * GRANULE;
                }
            }
        }
    }
    let idx = heap::INDEX.read().unwrap_or_else(|e| e.into_inner());
    for (&p, &sz) in idx.large.iter() {
        let p = p as *const jdruby_abi::Header;
        let e = unsafe { kinds.entry(((*p).kind_bits(), ((*p).flags >> jdruby_abi::FL_KIND_SHIFT & 0xff) as u8)).or_default() };
        e.0 += 1;
        e.1 += sz;
    }
    let mut kv: Vec<_> = kinds.into_iter().collect();
    kv.sort_by(|a, b| b.1 .1.cmp(&a.1 .1));
    let objs: usize = kv.iter().map(|k| k.1 .0).sum();
    let top: Vec<String> = kv.iter().take(8).map(|((k, s), (n, by))| format!("{k}/{s}:{n}x{:.1}MB", *by as f64 / 1048576.0)).collect();
    let chunks_res: usize = idx.chunks.iter().map(|&c| resident(c, CHUNK_SIZE)).sum();
    let mut large = 0usize;
    let mut large_n = 0usize;
    let mut large_virt = 0usize;
    for (&p, &sz) in idx.large.iter() {
        let pre = unsafe { *((p - 8) as *const u64) } as usize;
        large += resident(p, sz);
        meta += resident(p - pre, pre);
        large_n += 1;
        large_virt += sz;
    }
    let chunks_virt = idx.chunks.len() * CHUNK_SIZE;
    drop(idx);
    let nblocks = h.blocks.len();
    let free_list = h.free.len();
    drop(h);
    let m = smaps();
    let gc_total = chunks_res + large;
    let anon_other = m[4].saturating_sub(gc_total);
    let mb = |x: usize| x as f64 / 1048576.0;
    format!(
        "JDMEM rss={:.1} hwm={:.1} gc={:.1} anon_other={:.1} llvm={:.1} exe={:.1} libs={:.1} stack={:.1}\n\
         JDMEM gc blocks_used={:.1} (young={:.1}) blocks_free={:.1} meta={:.1} large={:.1} chunks_resident={:.1} chunks_virt={:.1} blocks={} free_list={} large_n={} large_virt={:.1}\n\
         JDMEM live objects={} (header word 3 = {:.1}MB) by kind/sub: {}",
        mb(status_kb("VmRSS:") * 1024),
        mb(status_kb("VmHWM:") * 1024),
        mb(gc_total),
        mb(anon_other),
        mb(m[0]),
        mb(m[1]),
        mb(m[2]),
        mb(m[3]),
        mb(used),
        mb(young),
        mb(free),
        mb(meta),
        mb(large),
        mb(chunks_res),
        mb(chunks_virt),
        nblocks,
        free_list,
        large_n,
        mb(large_virt),
        objs,
        mb(objs * 8),
        top.join(" "),
    )
}
