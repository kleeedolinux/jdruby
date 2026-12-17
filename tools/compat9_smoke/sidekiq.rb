# compat9 gem smoke: Sidekiq jobs in testing mode (fake and inline: no Redis needed)
require "sidekiq"
require "sidekiq/testing"
Sidekiq.default_configuration.logger.level = Logger::WARN
class Job9
  include Sidekiq::Job
  sidekiq_options queue: "low", retry: 2
  OUT = []
  def perform(a, b = 1) = OUT << a * b
end
Sidekiq::Testing.fake! do
  Job9.perform_async(2, 3)
  Job9.set(queue: "high").perform_async(5)
  p Job9.jobs.size, Job9.jobs.map { |j| [j["queue"], j["args"], j["retry"]] }
  Job9.drain
  p Job9.jobs.size, Job9::OUT
end
Sidekiq::Testing.inline! do
  Job9.perform_async(7, 2)
  p Job9::OUT
end
p Sidekiq.dump_json({ "a" => [1, nil] }), Sidekiq.load_json('{"x":1}')
