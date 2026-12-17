#!/usr/bin/env python3
# al3: Step 0 table. python3 bench/al3_table.py JD_OUT_A JD_OUT_B CRUBY_TXT CRUBY_OUT [top]
import re, sys, os

def reqs(d):
    t = open(os.path.join(d, "load.log"), errors="replace").read()
    m = re.findall(r"GET (\d+) POST (\d+)", t)
    return int(m[-1][0]) + int(m[-1][1]) if m else 0

def norm(p):
    p = p.strip()
    for mark in ("/gems/", "/stdlib-4.0/", "/lib/ruby/4.0.0/"):
        i = p.rfind(mark)
        if i >= 0:
            return ("std/" if mark != "/gems/" else "") + p[i + len(mark):].replace("-x86_64-linux-gnu/", "/")
    i = p.find("/app/")
    if i >= 0:
        return p[i + 1:]
    i = p.rfind("/jdruby/al3/lib/")
    if i >= 0:
        return "jdlib/" + p[i + 16:]
    return p

def jd(d):
    t = open(os.path.join(d, "server.log"), errors="replace").read().splitlines()
    kinds, sites, label, sec, unattr = {}, {}, {}, 0, 0
    for l in t:
        if l.startswith("JDGC alloc stats:"):
            m = re.search(r"inline_unattributed=(\d+)", l); unattr = int(m.group(1)) if m else 0
        if l.startswith("JDGC alloc by kind"): sec = 1; continue
        if l.startswith("JDGC alloc by site (top") and "by bytes" in l: sec = 2; continue
        if l.startswith("JDGC alloc by site") and "promoted" in l: sec = 3; continue
        if not l.startswith("  "):
            if sec in (1, 2) and l.strip() and not l.startswith(" "): sec = 0
            continue
        f = l.split()
        if sec == 1 and len(f) >= 5:
            kinds[f[0]] = (int(f[1]), int(f[2]))
        elif sec == 2 and len(f) >= 5:
            n, b = int(f[0]), int(f[1]); txt = " ".join(f[3:-1])
            m = re.match(r"(.*?:\d+)(?: (\[.*\]))?", txt)
            k = norm(m.group(1)) if m else txt
            lab = m.group(2) if m and m.group(2) else ""
            a = sites.get(k, (0, 0)); sites[k] = (a[0] + n, a[1] + b)
            if lab: label.setdefault(k, set()).add(lab)
    return kinds, sites, label, unattr

def cr(path):
    kinds, sites, hdr = {}, {}, ""
    for l in open(path, errors="replace"):
        if l.startswith("window"): hdr = l.strip()
        elif l.startswith("K "):
            _, k, n, b = l.split(None, 3); kinds[k] = (int(n), int(b))
        elif l.startswith("KS ") and os.environ.get("AL3_KIND"):
            _, kk, n, s = l.rstrip("\n").split(" ", 3)
            if kk != os.environ["AL3_KIND"]: continue
            m = re.match(r"(.*):(\d+)$", s)
            k = norm(m.group(1)) + ":" + m.group(2) if m else s
            a = sites.get(k, (0, 0)); sites[k] = (a[0] + int(n), 0)
        elif l.startswith("S ") and not os.environ.get("AL3_KIND"):
            _, n, b, s = l.rstrip("\n").split(" ", 3)
            m = re.match(r"(.*):(\d+)$", s)
            k = norm(m.group(1)) + ":" + m.group(2) if m else s
            a = sites.get(k, (0, 0)); sites[k] = (a[0] + int(n), a[1] + int(b))
    return kinds, sites, hdr

A, B, C, CO = sys.argv[1:5]
top = int(sys.argv[5]) if len(sys.argv) > 5 else 60
na, nb, nc = reqs(A), reqs(B), reqs(CO)
ka, sa, la, ua = jd(A); kb, sb, lb, ub = jd(B)
kc, sc, hdr = cr(C)
dn = nb - na
print(f"requests jd {na} / {nb} (delta {dn}), cruby {nc}; cruby {hdr}")
print(f"jd inline_unattributed per request: {(ub - ua) / dn:.0f}")
def per(x, y, k): return ((y.get(k, (0, 0))[0] - x.get(k, (0, 0))[0]) / dn, (y.get(k, (0, 0))[1] - x.get(k, (0, 0))[1]) / dn)
rows = []
cmap = {"Thread::Backtrace::Location": "Location", "UnboundMethod": "Method"}
ckind = {}
for k, (n, b) in kc.items():
    kk = cmap.get(k, k); a = ckind.get(kk, (0, 0)); ckind[kk] = (a[0] + n, a[1] + b)
for k in set(ka) | set(kb) | set(ckind):
    jo, jb = per(ka, kb, k); co, cb = ckind.get(k, (0, 0))
    rows.append((jo - co / nc, k, jo, jb, co / nc, cb / nc))
rows.sort(reverse=True)
tj = sum(r[2] for r in rows); tc = sum(r[4] for r in rows)
print(f"\nBY KIND (objects/request; bytes/request)   jd total {tj:.0f}  cruby traced {tc:.0f}")
print(f"  {'kind':<12} {'jd_obj':>8} {'jd_B':>9} {'cr_obj':>8} {'cr_B':>9} {'diff':>8}")
for d, k, jo, jb, co, cb in rows:
    print(f"  {k:<12} {jo:8.0f} {jb:9.0f} {co:8.0f} {cb:9.0f} {d:8.0f}")
srows = []
for k in set(sa) | set(sb) | set(sc):
    jo, jb = per(sa, sb, k); co = sc.get(k, (0, 0))[0] / nc
    srows.append((jo - co, k, jo, jb, co))
srows.sort(reverse=True)
print(f"\nBY SITE top {top} by difference (objects/request): diff jd cruby jd_bytes site [jd builtin]")
acc = 0
for d, k, jo, jb, co in srows[:top]:
    acc += d
    lab = " ".join(sorted(lb.get(k, set())))[:60]
    print(f"  {d:7.1f} {jo:7.1f} {co:7.1f} {jb:8.0f} {k} {lab}")
print(f"sum of top {top} differences: {acc:.0f}; all positive: {sum(r[0] for r in srows if r[0] > 0):.0f}; all negative: {sum(r[0] for r in srows if r[0] < 0):.0f}")
fr = {}
for d, k, jo, jb, co in srows:
    f = k.rsplit(":", 1)[0]
    a = fr.get(f, [0, 0, 0]); a[0] += d; a[1] += jo; a[2] += co; fr[f] = a
print(f"\nBY FILE (sites summed: line attribution differs between the two) top {top} by |difference|: diff jd cruby file")
for f, (d, jo, co) in sorted(fr.items(), key=lambda x: -abs(x[1][0]))[:top]:
    print(f"  {d:7.1f} {jo:7.1f} {co:7.1f} {f}")
print(f"\nBY SITE top {top} by jd objects:")
for d, k, jo, jb, co in sorted(srows, key=lambda r: -r[2])[:top]:
    print(f"  {jo:7.1f} {co:7.1f} {d:7.1f} {k} {' '.join(sorted(lb.get(k, set())))[:60]}")
