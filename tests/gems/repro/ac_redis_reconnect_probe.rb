# Probe: ActionCable redis adapter after CLIENT KILL TYPE pubsub resubscribes
# (actioncable redis_test test_reconnections). RUBYOPT=-r tests/gems/rails_suite/fake_redis.rb
require "action_cable"
require "action_cable/subscription_adapter/redis"
require "logger"
require "active_support/all"
server = ActionCable::Server::Base.new
server.config.cable = { adapter: "redis", driver: "ruby", url: ENV["REDIS_URL"] }.with_indifferent_access
server.config.logger = Logger.new($stderr, level: :debug)
ad = server.config.pubsub_adapter.new(server)
q = Queue.new
ad.subscribe("channel", ->(m) { q << m }, -> { $stderr.puts "on_success" })
sleep 0.5
ad.broadcast("channel", "hello")
p q.pop(timeout: 3)
r = Redis.new(url: ENV["REDIS_URL"], driver: :ruby)
p r.client("kill", "type", "pubsub")
10.times { break if r.pubsub("numsub", "channel").last > 0; sleep 0.3 }
p r.pubsub("numsub", "channel")
ad.broadcast("channel", "again")
p q.pop(timeout: 3)
