require "openssl"
def walk(m, seen = {})
  return if seen[m]
  seen[m] = true
  m.constants.sort.each do |c|
    v = m.const_get(c) rescue next
    next unless v.is_a?(Module) && v.name.to_s.start_with?("OpenSSL")
    ms = v.instance_methods(false).sort
    ss = v.singleton_methods(false).sort
    puts "#{v.name} i=#{ms.size} s=#{ss.size}"
    walk(v, seen)
  end
end
walk(OpenSSL)
