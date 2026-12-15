require "mail"
m = Mail.new do
  from "a@example.com"; to "b@example.com"; subject "Hi"
  body "Hello body"
  date Time.utc(2024, 1, 2, 3, 4, 5)
  message_id "<x@example.com>"
end
s = m.to_s
puts s.lines.reject { |l| l =~ /^Mime-Version|^Content-Transfer/ }.join
r = Mail.read_from_string(s)
p r.subject, r.from, r.body.decoded
p Mail::Address.new("Joe <j@x.org>").display_name
