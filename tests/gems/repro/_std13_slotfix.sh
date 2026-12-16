#!/usr/bin/env bash
# std13 temporary: fixes cg19's in-progress driver.rs line (literal newline in b'...') in the
# box slot copy only, so the slot builds. Delete once the tree has the fix.
f=crates/jdruby/src/driver.rs
perl -0pi -e 's/join\(&b\x27\n\x27\)/join(&b\x27\\n\x27)/' "$f"
grep -n "inline.join" "$f"
