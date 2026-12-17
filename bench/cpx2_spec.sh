#!/usr/bin/env bash
# cpx2: ruby/spec summaries per file, new (default) vs old (kill switches), same binary,
# tier 2 forced early (low thresholds, synchronous compile) so the emitted call paths run.
#   bash bench/cpx2_spec.sh <binary> <out dir> "<old env>" <spec dir> [<spec dir> ...]
# Writes <out>/new.txt and <out>/old.txt ("file summary" lines), <out>/diff.txt, then "done".
B="${1:?binary}"; OUT="${2:?out}"; OLD="${3:-}"; shift 3
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
export JDRUBY_LIB="$SLOT/lib:$HOME/jdruby/stdlib-4.0"
mkdir -p "$OUT/cn" "$OUT/co"; : > "$OUT/progress.log"
cd ~/jdruby/ext/spec || exit 1
find "$@" -name '*_spec.rb' | sort > "$OUT/files.txt"
one() {
  f="$1"; side="$2"; shift 2
  s=$(timeout -s KILL "${TMO:-400}" env JDRUBY_JIT_CALLS=5 JDRUBY_JIT_LOOPS=50 JDRUBY_JIT_SYNC=1 "$@" "$B" ~/jdruby/ext/mspec/bin/mspec-run "$f" 2>&1 \
    | grep -aoE '[0-9]+ examples?, [0-9]+ expectations?, [0-9]+ failures?, [0-9]+ errors?' | tail -1)
  echo "$f ${s:-none}"
}
export -f one; export B TMO
xargs -P "${PAR:-8}" -I{} bash -c "one {} new XDG_CACHE_HOME=$OUT/cn" < "$OUT/files.txt" | sort > "$OUT/new.txt"
echo "new: $(wc -l < "$OUT/new.txt") files" >> "$OUT/progress.log"
xargs -P "${PAR:-8}" -I{} bash -c "one {} old XDG_CACHE_HOME=$OUT/co $OLD" < "$OUT/files.txt" | sort > "$OUT/old.txt"
echo "old: $(wc -l < "$OUT/old.txt") files" >> "$OUT/progress.log"
diff "$OUT/old.txt" "$OUT/new.txt" > "$OUT/diff.txt"
echo "diff lines: $(wc -l < "$OUT/diff.txt")" >> "$OUT/progress.log"
awk '{ex += $(NF-7); f += $(NF-3); e += $(NF-1)} END {print "new totals: " ex " examples " f " F " e " E"}' "$OUT/new.txt" >> "$OUT/progress.log"
rm -rf "$OUT/cn" "$OUT/co"
echo done >> "$OUT/progress.log"
