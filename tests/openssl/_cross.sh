#!/usr/bin/env bash
# TLS interop: jdruby server <-> reference (/usr/bin/ruby + OpenSSL 3) client, and the reverse.
#   bash tests/openssl/_cross.sh <jdruby>
J="$1"
cd "$(dirname "$0")"
REF=/usr/bin/ruby
rc=0
run() { # server-impl client-impl [rsa]
  local out="/tmp/std9_cross_$$.txt"
  $1 _tls_server.rb 2 $3 > "$out" 2>&1 &
  local pid=$!
  for _ in $(seq 50); do [ -s "$out" ] && break; sleep 0.1; done
  local port; port=$(head -1 "$out")
  local res; res=$(timeout 60 $2 _tls_client.rb "$port" 2>&1)
  wait $pid
  echo "server=$(basename "$1") client=$(basename "$2") ${3:-ec}: $(echo "$res" | tr '\n' '|') server-out: $(tail -n +2 "$out" | tr '\n' '|')"
  case "$res" in *"200 served /verified"*"200 served /unverified"*) ;; *) rc=1 ;; esac
  rm -f "$out"
}
run "$J" "$REF"
run "$REF" "$J"
run "$J" "$J"
run "$J" "$REF" rsa
run "$REF" "$J" rsa
echo "rc=$rc"
exit $rc
