#!/usr/bin/env bash
# Tries `require "<lib>"` for each stdlib name under jdruby and prints ok / the
# first error line.   tools/stdlib_probe.sh <jdruby> [lib...]
JD="${1:?jdruby binary}"; shift
LIBS="${*:-set json optparse time date securerandom digest base64 erb fileutils tempfile tmpdir pathname pp prettyprint forwardable delegate singleton observer ostruct logger benchmark timeout shellwords uri socket open3 strscan stringio zlib yaml psych bigdecimal io/console etc monitor weakref objspace English abbrev find ripper prism coverage rbconfig net/http cgi digest/md5 digest/sha1 digest/sha2 tsort racc}"
for l in $LIBS; do
  out=$(timeout 60 "$JD" -e "require '$l'; puts :ok" 2>&1 | tail -n 4 | tr '\n' ' ')
  printf '%-14s %s\n' "$l" "${out:0:220}"
done
