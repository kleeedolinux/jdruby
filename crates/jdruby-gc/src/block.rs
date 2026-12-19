//! Immix blocks: 32 KiB, 32 KiB-aligned, carved from 1 MiB chunks.
//!
//! Layout of a block (metadata lives in the first `META_LINES` lines):
//!
//! ```text
//! 0     .. 256    line marks, one byte per 128-byte line (meta lines are always 1)
//! 256   .. 768    start bitmap: bit g set <=> an allocated, not-yet-swept object
//!                 starts at granule g (granule = 8 bytes)
//! 768   .. 1280   end bitmap: bit g set <=> that object's last word is granule g
//! 1280            young flag (u8): block must be swept by the next young
//!                 collection (received allocation, or holds aged objects);
//!                 set <=> the block is listed in `Heap::young_blocks`
//! 1284            free line count (u32), valid after a sweep
//! 1288            finalizable flag (u8): some object here may need a finalizer
//! 1289            released flag (u8): data pages were returned to the OS
//! 1290            list state (u8): free / recyclable / none (see `list_state`)
//! 1291            evacuation candidate flag (u8), only during a full cycle
//! 1292            live bytes at the last sweep (u32), picks candidates
//! 1296  .. 1328   one bit per line with a possible finalizer
//! 1328            aged flag (survivor with a deferred header update)
//! 1330  .. 1340   object counts by size (u16 each, updated with end bits)
//! 1340            size classes ever stored here, one bit per class
//! 1408  .. 1920   mark bitmap: bit g set <=> the object starting at g has
//!                 `GC_MARK` (mirror of the header bit, set by `Visitor::mark`,
//!                 cleared with the header bits at a full collection)
//! 1920  .. 32768  object data (lines 15..256)
//! ```
//!
//! Invariants:
//! * A start bit is set exactly for objects that were allocated and have not
//!   been found dead by a sweep. Dead objects have their start bit cleared in
//!   the sweep that finalizes them, so nothing can resurrect them.
//! * End bits are recorded lazily: objects bump-allocated into the current
//!   TLAB region after its `recorded` watermark have start bits only; their
//!   end bits are derived (next start - 1, last = cursor - 1) by
//!   `heap::close_tlab`, which runs before any collector code reads them
//!   (start of every pause, region switch, thread exit).
//! * End bits of dead objects may stay set (in marked lines), but each lies
//!   before every start that follows it, so "first end bit at or after a live
//!   start" is always that object's own end.
//! * A hole handed to a thread-local allocator lies entirely in unmarked lines;
//!   both bitmaps are cleared and the memory zeroed when it is handed out.
//! * Only the owning thread writes a block's bitmaps outside a collection.

pub const BLOCK_SIZE: usize = 32 * 1024;
pub const LINE_SIZE: usize = 128;
pub const LINES: usize = BLOCK_SIZE / LINE_SIZE;
pub const GRANULE: usize = 8;
pub const CHUNK_SIZE: usize = 1 << 20;
pub const BLOCKS_PER_CHUNK: usize = CHUNK_SIZE / BLOCK_SIZE;

pub const OFF_START_BM: usize = 256;
pub const OFF_END_BM: usize = 768;
pub const OFF_YOUNG: usize = 1280;
pub const OFF_FREE_LINES: usize = 1284;
pub const OFF_FIN: usize = 1288;
pub const OFF_FIN_LINES: usize = 1296;
const OFF_AGED: usize = 1328;
const OFF_COUNTS: usize = 1330;
pub const OFF_MARK_BM: usize = 1408;
pub const META_LINES: usize = 15;
pub const DATA_START: usize = META_LINES * LINE_SIZE;
pub const USABLE_LINES: usize = LINES - META_LINES;

// These constants are also consumed by raw loads, bitmap masks and the
// JIT allocator. Reject overlapping or unaligned layouts at compile time.
const _: () = {
    let bitmap = BLOCK_SIZE / GRANULE / 8;
    assert!(BLOCK_SIZE.is_power_of_two() && LINE_SIZE.is_power_of_two());
    assert!(CHUNK_SIZE.is_power_of_two() && CHUNK_SIZE >= BLOCK_SIZE);
    assert!(GRANULE == 8 && LINE_SIZE / GRANULE == 16 && LINES % 8 == 0);
    assert!(OFF_START_BM >= LINES && OFF_START_BM % 8 == 0);
    assert!(OFF_START_BM + bitmap <= OFF_END_BM && OFF_END_BM % 8 == 0);
    assert!(OFF_END_BM + bitmap <= OFF_YOUNG && OFF_YOUNG < OFF_FREE_LINES);
    assert!(OFF_FREE_LINES % 4 == 0 && OFF_FREE_LINES + 4 <= OFF_FIN);
    assert!(OFF_FIN % 4 == 0 && OFF_FIN + 8 <= OFF_FIN_LINES);
    assert!(OFF_FIN_LINES + LINES / 8 <= OFF_AGED && OFF_AGED < OFF_COUNTS);
    assert!(OFF_COUNTS % 2 == 0 && OFF_COUNTS + 2 * SIZE_CLASSES < OFF_MARK_BM);
    assert!(SIZE_CLASSES <= u8::BITS as usize);
    assert!(BLOCK_SIZE / 16 <= u16::MAX as usize);
    assert!(OFF_MARK_BM % 8 == 0 && OFF_MARK_BM + bitmap <= DATA_START);
    assert!(DATA_START < BLOCK_SIZE);
};

#[inline(always)]
pub fn block_of(a: usize) -> usize {
    a & !(BLOCK_SIZE - 1)
}
#[inline(always)]
pub fn granule(a: usize) -> usize {
    (a & (BLOCK_SIZE - 1)) >> 3
}
#[inline(always)]
unsafe fn word(b: usize, off: usize, g: usize) -> *mut u64 {
    (b + off + (g >> 6) * 8) as *mut u64
}
#[inline(always)]
pub unsafe fn bm_set(b: usize, off: usize, g: usize) {
    *word(b, off, g) |= 1u64 << (g & 63);
}
#[inline(always)]
pub unsafe fn bm_clear(b: usize, off: usize, g: usize) {
    *word(b, off, g) &= !(1u64 << (g & 63));
}
#[inline(always)]
pub unsafe fn bm_get(b: usize, off: usize, g: usize) -> bool {
    core::ptr::read_volatile(word(b, off, g)) & (1u64 << (g & 63)) != 0
}
/// Clear bits `[g0, g1)`.
pub unsafe fn bm_clear_range(b: usize, off: usize, g0: usize, g1: usize) {
    // word-wise with edge masks (rt24: the bit loop was 70% of prepare_hole)
    let mut g = g0;
    while g < g1 {
        let lo = g & 63;
        let n = (64 - lo).min(g1 - g);
        let mask = if n == 64 { !0u64 } else { ((1u64 << n) - 1) << lo };
        *word(b, off, g) &= !mask;
        g += n;
    }
}
/// First end bit at or after granule `s`.
pub unsafe fn find_end(b: usize, s: usize) -> usize {
    let mut wi = s >> 6;
    let mut w = *((b + OFF_END_BM + wi * 8) as *const u64) & (!0u64 << (s & 63));
    loop {
        if w != 0 {
            return wi * 64 + w.trailing_zeros() as usize;
        }
        wi += 1;
        if wi >= BLOCK_SIZE / GRANULE / 64 {
            return BLOCK_SIZE / GRANULE - 1; // corrupt; clamp
        }
        w = *((b + OFF_END_BM + wi * 8) as *const u64);
    }
}
/// Nearest start bit at or before granule `g` (within the data area).
pub unsafe fn find_start_before(b: usize, g: usize) -> Option<usize> {
    let lo = DATA_START / GRANULE;
    let mut wi = g >> 6;
    let sh = 63 - (g & 63);
    let mut w = (core::ptr::read_volatile((b + OFF_START_BM + wi * 8) as *const u64) << sh) >> sh;
    loop {
        if w != 0 {
            let s = wi * 64 + 63 - w.leading_zeros() as usize;
            return if s >= lo { Some(s) } else { None };
        }
        if wi * 64 <= lo {
            return None;
        }
        wi -= 1;
        w = core::ptr::read_volatile((b + OFF_START_BM + wi * 8) as *const u64);
    }
}
#[inline(always)]
pub unsafe fn line_marks(b: usize) -> *mut u8 {
    b as *mut u8
}
#[inline(always)]
pub unsafe fn young(b: usize) -> *mut u8 {
    (b + OFF_YOUNG) as *mut u8
}
#[inline(always)]
pub unsafe fn free_lines(b: usize) -> *mut u32 {
    (b + OFF_FREE_LINES) as *mut u32
}
#[inline(always)]
pub unsafe fn fin_flag(b: usize) -> *mut u8 {
    (b + OFF_FIN) as *mut u8
}
#[inline(always)]
pub unsafe fn released_flag(b: usize) -> *mut u8 {
    (b + OFF_FIN + 1) as *mut u8
}
/// Which allocator list currently owns the block (`LS_*`). Lists may hold
/// stale entries (a block taken into a pending sweep stays in the vector);
/// an entry is valid only if this byte matches the list, and popping it
/// resets the byte to `LS_NONE`.
#[inline(always)]
pub unsafe fn list_state(b: usize) -> *mut u8 {
    (b + OFF_FIN + 2) as *mut u8
}
/// Evacuation candidate of the running full cycle (collect.rs).
#[inline(always)]
pub unsafe fn evac_flag(b: usize) -> *mut u8 {
    (b + OFF_FIN + 3) as *mut u8
}
/// Bytes of live objects found by the block's last sweep.
#[inline(always)]
pub unsafe fn live_bytes(b: usize) -> *mut u32 {
    (b + OFF_FIN + 4) as *mut u32
}
/// Bytes 1296..1328: finalizable-line bitmap (rt24): bit l set if an object
/// that may need a finalizer (kind finalizer or `FL_FINALIZE`) starts in
/// line l. A superset hint: set at allocation / `set_finalizable` /
/// evacuation, cleared only for the lines of a prepared hole (no live object
/// there). The sweep reads dead headers only in flagged lines.
/// Byte 1328: aged flag (rt24): an aging young survivor (header GC_MARK
/// cleared, mark bitmap bit kept) lives here; cleared by a header-reading
/// sweep.
#[inline(always)]
pub unsafe fn aged_flag(b: usize) -> *mut u8 {
    (b + OFF_AGED) as *mut u8
}

/// Ruby's reporting classes, in bytes. JDGC uses variable-sized storage,
/// so objects larger than the last size go into the last class as well.
pub const SIZE_CLASSES: usize = 5;
pub type SizeCounts = [u16; SIZE_CLASSES];
#[inline(always)]
pub fn size_class(granules: usize) -> usize {
    // Index by size in words. For >320 bytes all sizes share the last bin.
    const CLASS: [u8; 42] = {
        let mut map = [0; 42];
        let mut i = 1;
        while i < map.len() {
            map[i] = (i > 5) as u8 + (i > 10) as u8 + (i > 20) as u8 + (i > 40) as u8;
            i += 1;
        }
        map
    };
    CLASS[granules.min(CLASS.len() - 1)] as usize
}
#[inline(always)]
pub unsafe fn size_counts(b: usize) -> *mut SizeCounts {
    (b + OFF_COUNTS) as *mut SizeCounts
}
#[inline(always)]
pub unsafe fn sizes_seen(b: usize) -> *mut u8 {
    (b + OFF_COUNTS + core::mem::size_of::<SizeCounts>()) as *mut u8
}
#[inline(always)]
pub unsafe fn fin_line_set(b: usize, a: usize) {
    let l = (a - b) / LINE_SIZE;
    *((b + OFF_FIN_LINES + (l >> 3)) as *mut u8) |= 1 << (l & 7);
}
/// Granule mask (64 granules = 4 lines) of the flagged lines of word `wi`.
#[inline(always)]
pub unsafe fn fin_granule_mask(b: usize, wi: usize) -> u64 {
    let lb = *((b + OFF_FIN_LINES + (wi >> 1)) as *const u8) >> ((wi & 1) * 4);
    let mut m = 0u64;
    for i in 0..4 {
        if lb & (1 << i) != 0 {
            m |= 0xffffu64 << (i * 16);
        }
    }
    m
}
pub const LS_NONE: u8 = 0;
pub const LS_FREE: u8 = 1;
pub const LS_RECYCLABLE: u8 = 2;
/// gcx2: a partial block with fewer than `heap::dense_lines()` free lines.
/// Young allocation leaves it alone (small holes: a slow path every few
/// objects, and a young sweep of a block full of old objects) until the heap
/// would otherwise grow; a later sweep that finds it sparse moves it back.
pub const LS_DENSE: u8 = 3;
/// Initialise metadata of a fresh (zeroed) block.
pub unsafe fn init_block(b: usize) {
    for i in 0..META_LINES {
        *line_marks(b).add(i) = 1;
    }
    *free_lines(b) = USABLE_LINES as u32;
}
/// Prepare `[start, end)` (line aligned, in unmarked lines) for bump allocation.
pub unsafe fn prepare_hole(start: usize, end: usize) {
    let b = block_of(start);
    let g0 = granule(start);
    let g1 = if end - b == BLOCK_SIZE { BLOCK_SIZE / GRANULE } else { granule(end) };
    #[cfg(debug_assertions)]
    for g in g0..g1 {
        assert!(!bm_get(b, OFF_START_BM, g), "JDGC: hole {start:#x}..{end:#x} contains object {:#x}", b + g * 8);
    }
    bm_clear_range(b, OFF_START_BM, g0, g1);
    bm_clear_range(b, OFF_END_BM, g0, g1);
    bm_clear_range(b, OFF_MARK_BM, g0, g1);
    for l in (start - b) / LINE_SIZE..(end - b) / LINE_SIZE {
        *((b + OFF_FIN_LINES + (l >> 3)) as *mut u8) &= !(1 << (l & 7));
    }
    // data known to read as zero (fresh mapping / released pages, see
    // `released_flag` RF_*) is not cleared again
    let mut z = end;
    if start == b + DATA_START {
        match *released_flag(b) {
            RF_ACQ_ZERO => z = start,
            RF_ACQ_RELEASED => z = (start + 4095) & !4095,
            _ => {}
        }
        if *released_flag(b) >= RF_ACQ_RELEASED {
            *released_flag(b) = 0;
        }
    }
    core::ptr::write_bytes(start as *mut u8, 0, z.min(end) - start);
}
/// `released_flag` values: 0 in use since the last trim, 1 free at the last
/// trim, 2 data pages released (read as zero from the first page boundary
/// after `DATA_START`), `RF_FRESH` fresh mapping (all data zero, maybe
/// resident), and while a just-acquired block waits for its first hole:
/// `RF_ACQ_RELEASED` / `RF_ACQ_ZERO` (from 2 / `RF_FRESH`).
pub const RF_FRESH: u8 = 3;
pub const RF_ACQ_RELEASED: u8 = 4;
pub const RF_ACQ_ZERO: u8 = 5;
