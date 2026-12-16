#!/usr/bin/perl -0pi
# cg26: rebuilds the pre-cg26 DefIdx (whole side file kept in memory) for A/B runs.
s/struct DefIdx \{\n    file: PathBuf,\n    map: std::collections::HashMap<Vec<u8>, \(usize, usize, u64\)>,\n\}/struct DefIdx {\n    file: PathBuf,\n    data: Vec<u8>,\n    map: std::collections::HashMap<Vec<u8>, (usize, usize, u64)>,\n}/;
s/    map\.shrink_to_fit\(\);\n    DefIdx \{ file, map \}/    DefIdx { file, data, map }/;
s/ix\.map\.get\(&key\)\.and_then\(\|&\(o, n, h\)\| ix\.payload\(o, n, h\)\)/ix.map.get(&key).map(|&(o, n, _)| ix.data[o..o + n].to_vec())/;
