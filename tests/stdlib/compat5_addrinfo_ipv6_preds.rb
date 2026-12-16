# Addrinfo IPv6 scope predicates (IN6_IS_ADDR_*)
require 'socket'
addrs = %w[ff01::1 ff02::1 ff05::1 ff08::1 ff0e::1 fec0::1 fe80::1 fc00::1 fd12::1 ::1.2.3.4 ::1 :: 2001:db8::1 127.0.0.1]
preds = %i[ipv6_mc_nodelocal? ipv6_mc_linklocal? ipv6_mc_sitelocal? ipv6_mc_orglocal? ipv6_mc_global?
           ipv6_sitelocal? ipv6_unique_local? ipv6_v4compat? ipv6_linklocal? ipv6_multicast?]
addrs.each do |a|
  ai = Addrinfo.ip(a)
  puts "#{a}: " + preds.select { |m| ai.public_send(m) }.join(" ")
end
