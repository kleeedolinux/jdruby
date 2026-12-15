# railties generator tests: in generated apps (config/boot.rb requires bootsnap/setup)
# erb.rb's literals warn "literal string will be frozen" although erb.rb has
# `# frozen_string_literal: true`. Probe: load a magic-comment file through bootsnap's
# compile cache twice (cold + warm). CRuby: [true, FrozenError] both times, no warning.
require "tmpdir"
require "bootsnap"
Warning[:deprecated] = true
dir = Dir.mktmpdir
f = File.join(dir, "fsl_probe.rb")
File.write(f, "# frozen_string_literal: true\ndef fsl_probe(k: 'kw') = [k.frozen?, (k << 'x' rescue $!.class)]\n")
Bootsnap.setup(cache_dir: File.join(dir, "cache"), development_mode: true, load_path_cache: false,
               compile_cache_iseq: true, compile_cache_yaml: false, compile_cache_json: false)
load f
p fsl_probe
load f
p fsl_probe
