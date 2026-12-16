r2 = {}.compare_by_identity
src = {"a" => 1}
p src.compare_by_identity?
r2.replace(src)
p r2.compare_by_identity?
r3 = {q: 1}
id = {}.compare_by_identity
id["x"] = 1
r3.replace(id)
p r3.compare_by_identity?, r3.size
