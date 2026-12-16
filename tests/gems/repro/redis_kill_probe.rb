# Probe: a subscribed redis connection killed by CLIENT KILL TYPE pubsub must raise a
# connection error in the subscriber thread (actioncable redis_test test_reconnections).
# Run with RUBYOPT=-r tests/gems/rails_suite/fake_redis.rb and the gem home.
require "redis"
sub = Redis.new(url: ENV["REDIS_URL"], driver: :ruby)
t = Thread.new do
  sub.without_reconnect do
    sub.subscribe("ch") do |on|
      on.subscribe { |c, n| puts "subscribed #{c} #{n}" }
      on.message { |c, m| puts "msg #{c} #{m}" }
    end
  end
  :returned
rescue => e
  "#{e.class}: #{e.message}"
end
r = Redis.new(url: ENV["REDIS_URL"], driver: :ruby)
sleep 0.3
p r.publish("ch", "hello")
sleep 0.2
p r.pubsub("numsub", "ch")
p r.client("kill", "type", "pubsub")
p t.join(5)&.value
