//! TracePoint support for the eager JIT. A global guard is cheap enough
//! for every function entry. Only observed calls need an interpreter
//! activation, with the original locals, parameters and source positions.
//! Running activations can observe enable/disable at subsequent events.
use super::*;
use std::sync::{LazyLock, Mutex, MutexGuard};

pub(super) static MASK: AtomicU32 = AtomicU32::new(0);

/// The owning module provides an array of its compiled FuncMeta pointers.
/// It is a constant in the same JIT allocation as the functions, retained
/// through execution even after the LLVM IR is discarded. A lazy subtree
/// passes (null, 0) because it reuses the parent's metadata.
#[no_mangle]
pub unsafe extern "C" fn jd_interp_trace_mask(metas: *const *const FuncMeta, count: usize) -> *const u32 {
    if count != 0 && !metas.is_null() {
        let key = (**metas).file as usize;
        sources().insert(key, Source::Compiled { metas: metas as usize, count, original: None });
    }
    MASK.as_ptr()
}

enum Source {
    Compiled {
        metas: usize,
        count: usize,
        original: Option<(Box<[u8]>, usize)>,
    },
    Loaded(usize),
}

// Use the VM-wide registry also on foreign OS threads borrowing the VM.
// Each module has a distinct, permanent file reference (even two evals
// with the same origin). Like MODS these are addresses of permanent code
// and metadata, only dereferenced by the thread holding the Ruby VM.
type Sources = std::collections::HashMap<usize, Source>;
static SOURCES: LazyLock<Mutex<Sources>> = LazyLock::new(Default::default);
fn sources() -> MutexGuard<'static, Sources> {
    SOURCES.lock().unwrap_or_else(|e| e.into_inner())
}

/// Keep only the compact pre-optimisation HIR until the first observed
/// call. The compiled module (and its file reference) lives for this VM.
pub unsafe fn register_eager(entry: *const FuncMeta, hir: Vec<u8>) {
    let key = (*entry).file as usize;
    // An eval's outer lexical scope is specific to this invocation
    // and is absent from the serialized program.
    if let Some(Source::Compiled { original, .. }) = sources().get_mut(&key) {
        *original = Some((hir.into_boxed_slice(), (*entry).parent as usize));
    }
}

unsafe fn module(meta: *const FuncMeta) -> Option<&'static Module> {
    let file = meta.as_ref()?.file;
    let key = file as usize;
    // Drop the guard before loading code or running Ruby.
    let (metas, count, (bytes, parent)) = match sources().get_mut(&key)? {
        Source::Loaded(m) => return Some(&*(*m as *const Module)),
        Source::Compiled { metas, count, original } => {
            (*metas as *const *const FuncMeta, *count, original.take()?)
        }
    };
    let prog = jdruby_ir::ser::decode(&bytes)?;
    if prog.funcs.len() != count {
        return None;
    }
    let m = load_with(prog, None, file, parent as *const FuncMeta);
    // Include blocks created by interpreted parents and called after
    // tracing has been disabled.
    for f in m.funcs_iter() {
        rt::binding_trace_alias(&f.meta, *metas.add(f.fi as usize));
    }
    sources().insert(key, Source::Loaded(m as *const Module as usize));
    Some(m)
}

fn missing(th: *mut ThreadHead) -> Value {
    rt::Thread::from_head(th).raise(rt::vm().c.runtime_error, "missing HIR for traced JIT activation");
    Value::UNDEF
}

/// The JIT's metadata is a FuncMeta, not an IFunc. Enter the matching
/// function explicitly instead of dispatching via the Proc/Method entry.
#[no_mangle]
pub unsafe extern "C" fn jd_interp_trace_enter(
    th: *mut ThreadHead, self_: Value, argc: usize, argv: *const Value, blk: Value, data: Value,
    meta: *const FuncMeta, fi: usize,
) -> Value {
    let Some(m) = module(meta).filter(|m| fi < m.nfuncs()) else { return missing(th) };
    // Keep the run-once activation count balanced across re-entry by
    // hooks, so another call cannot release this frame's decoded code.
    enter(m.func(fi), th, self_, argc, argv, blk, data)
}

/// The spilled registers and binding are in the compiled frame and stay
/// rooted across nested callbacks, GC and Fiber switches.
#[no_mangle]
pub unsafe extern "C" fn jd_interp_trace_event(
    th: *mut ThreadHead, fr: *mut Frame, event: u64, value: Value, fi: usize,
    registers: *mut Value, count: usize, binding: *mut Value,
) -> Value {
    let event = event as u32;
    if count == 0 {
        return rt::jd_rt_trace(th, event, fr, value);
    }
    let Some(m) = module((*fr).meta) else { return missing(th) };
    let table = &m.prog.register_locals;
    let Ok(index) = table.binary_search_by_key(&(fi as u32), |(fi, _)| *fi) else {
        return missing(th);
    };
    rt::trace_interpreted(th, event, fr, value, registers, count, &table[index].1, &mut *binding)
}
