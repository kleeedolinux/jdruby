# bootsnap: setup with load path cache + compile cache in a temp dir, then require a file twice
require "bootsnap"
require "tmpdir"
dir = Dir.mktmpdir
File.write("#{dir}/bsx.rb", "BSX = 1 + 1\n")
$LOAD_PATH.unshift(dir)
Bootsnap.setup(cache_dir: "#{dir}/cache", development_mode: false, load_path_cache: true,
               compile_cache_iseq: true, compile_cache_yaml: true, compile_cache_json: true)
require "bsx"
p BSX, Bootsnap::LoadPathCache.enabled?
p Bootsnap::CompileCache::ISeq.respond_to?(:install!)
require "yaml"
File.write("#{dir}/a.yml", "a: 1\n")
p YAML.load_file("#{dir}/a.yml")
