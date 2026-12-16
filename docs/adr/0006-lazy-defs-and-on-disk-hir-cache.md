# ADR (proposed, cg25): lazy method lowering + on-disk HIR caches

Status: proposed (lazy defs + per-file cache by cg24, per-def cache and cache naming by
cg25; all default on). To be accepted by the CTO.

## Context

* A Rails boot loads ~1,700 files defining ~24,000 methods, of which ~2,700 run.
  Eager lowering of everything cost HIR memory (51.6 MB) and instructions; CRuby with
  bootsnap does 2.7 G user instructions per `rails runner 1`, we did 7.9 G eagerly.

## Decision

1. Lazy defs (crates/jdruby-lower `lower_def`, crates/jdruby-interp `resolve_stub`):
   a required file is lowered with every def body as a stub (meta: name, line,
   parameters); the first call lowers the def's source slice into its own small
   program/module and rewrites the stub `IFunc` in place. `JDRUBY_LAZY_DEF=0`: eager.
   `JDRUBY_LAZY_CHECK=1` compares each lazy lowering with the eager one (abort on
   difference). Installed files (paths with /gems/, /stdlib, /lib/ruby/) are re-read
   from disk for the slice, with a size + mtime check (changed file -> RuntimeError at
   the first call, never wrong code); other files keep their source in memory.
2. Per-file HIR cache (`~/.cache/jdruby-hir/<fnv(key)>.hir`, crates/jdruby driver.rs
   `lower_required_cached`, serializer crates/jdruby-ir/src/ser.rs): the load-time
   program + stub table. Key = serializer version, binary identity, frozen-string
   default, size, absolute path; then mtime (hit) or content hash (hit on equal hash).
   cg25: the file NAME is the hash of the whole key, so several binaries sharing a
   cache directory no longer overwrite each other's entries (before: a boot after
   another worker's binary ran was cold: 1,640 rewrites).
3. Per-def cache (cg25, `.defs` side files, `JDRUBY_DEF_CACHE=0`): the program of each
   lazily lowered def is appended to a side file named by the source identity
   (`hir_cache_key` + mtime, or content hash for in-memory sources); records carry an
   FNV checksum, a torn record ends the scan. A warm boot reads no sources and lowers
   no defs (Rails: 931 source re-reads and 2,544 slice parses -> 0).
4. Caps: `JDRUBY_HIR_CACHE_MB` (256) for .hir + .defs together, oldest pruned.
   `JDRUBY_HIR_CACHE=0` turns all on-disk HIR caching off.

## Consequences

* ~1 KB per lowered method stays as its own module; no cross-method inlining between
  lazily lowered methods of one file (tier-2 units are per def).
* Every new HIR field must be serialized and bump `ser::VERSION` (cg25: v3 for
  `Inst::Regexp.site`).
* Evals (`class_eval` strings) are lowered every run (not cached): visible in boot
  profiles as `Lower::def` under `eval_hook`.
