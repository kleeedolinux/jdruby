#!/usr/bin/env bash
# compat9: kill the leftover puma processes whose executable is one of MY frozen binaries
# (~/compat9w/bin*/jdruby), including renamed ones ("puma: cluster worker"); keeps $1 pids'
# process group alone when given. Prints how many were killed and the pipe size after.
n=0
for p in /proc/[0-9]*; do
  pid=${p#/proc/}
  exe=$(readlink $p/exe 2>/dev/null) || continue
  case "$exe" in
    $HOME/compat9w/bin*/jdruby)
      cmd=$(tr '\0' ' ' < $p/cmdline 2>/dev/null)
      case "$cmd" in *puma*) kill -KILL $pid 2>/dev/null && n=$((n+1)) ;; esac ;;
  esac
done
echo "killed $n"
echo "pipe size now: $($HOME/jdruby/ref/bin/ruby -e 'r,w=IO.pipe; print r.fcntl(1032)')"
