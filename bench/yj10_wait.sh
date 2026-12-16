#!/usr/bin/env bash
# yj10: wait (bounded) until gate2 has its spec line and bench.py printed its table.
for i in $(seq 1 85); do
  if grep -q '^spec' ~/yj10w/gate2.txt && [ "$(sed -n '/== bench.py/,$p' ~/yj10w/ab.txt | wc -l)" -gt 5 ]; then break; fi
  sleep 20
done
sed -n '/== bench.py/,$p' ~/yj10w/ab.txt
tail -3 ~/yj10w/gate2.txt
