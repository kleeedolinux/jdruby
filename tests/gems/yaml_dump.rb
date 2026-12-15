# Prints one JSON line per YAML file given on the command line: [path, data] (or
# [path, {"error": class}]), for tools/yaml_compare.sh (compared with PyYAML on the box,
# since the reference interpreter has no psych). Non-JSON scalars are tagged strings.
require "yaml"
require "json"
require "date"
def norm(v)
  case v
  when Hash then v.to_h { |k, x| [k.is_a?(String) ? k : "#{k.class}:#{k}", norm(x)] }
  when Array then v.map { norm(_1) }
  when Symbol then "sym:#{v}"
  when Date, Time then "time:#{v.to_s}"
  when Float then v.nan? || v.infinite? ? "float:#{v}" : v
  else v
  end
end
ARGV.each do |f|
  data = begin
    norm(YAML.unsafe_load(File.read(f)))
  rescue Exception => e
    { "error" => e.class.name }
  end
  puts JSON.generate([f, data])
end
