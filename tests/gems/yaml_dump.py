# PyYAML side of tools/yaml_compare.sh: same JSON lines as tests/gems/yaml_dump.rb.
# YAML 1.1 resolution like Psych (yes/no/on/off are booleans in PyYAML too), keys that are
# not strings and symbols (":foo" scalars) are tagged the way the Ruby side tags them.
import sys, json, datetime, math, yaml

class L(yaml.SafeLoader):
    pass

def sym_or_str(loader, node):
    v = loader.construct_scalar(node)
    if node.style is None and len(v) > 1 and v.startswith(":") and not v.startswith("::"):
        return "sym:" + v[1:]
    return v

L.add_constructor("tag:yaml.org,2002:str", sym_or_str)
L.add_multi_constructor("!ruby/", lambda l, s, n: "ruby:" + s)

def key(k):
    if isinstance(k, str):
        return k
    if isinstance(k, bool):
        return "TrueClass:true" if k else "FalseClass:false"
    if k is None:
        return "NilClass:"
    if isinstance(k, int):
        return "Integer:%d" % k
    if isinstance(k, float):
        return "Float:%r" % k
    return "%s:%s" % (type(k).__name__, k)

def norm(v):
    if isinstance(v, dict):
        return {key(k): norm(x) for k, x in v.items()}
    if isinstance(v, list):
        return [norm(x) for x in v]
    if isinstance(v, (datetime.date, datetime.datetime)):
        return "time:" + str(v)
    if isinstance(v, float) and (math.isnan(v) or math.isinf(v)):
        return "float:" + ("NaN" if math.isnan(v) else ("Infinity" if v > 0 else "-Infinity"))
    return v

for f in sys.argv[1:]:
    try:
        data = norm(yaml.load(open(f, encoding="utf-8").read(), Loader=L))
    except Exception as e:
        data = {"error": type(e).__name__}
    print(json.dumps([f, data], separators=(",", ":"), ensure_ascii=False))
