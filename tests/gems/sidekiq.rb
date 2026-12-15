# sidekiq: load + job definition + testing mode (no redis server)
require "sidekiq"
require "sidekiq/testing"
Sidekiq.logger.level = :warn
Sidekiq::Testing.fake!
class HardJob
  include Sidekiq::Job
  def perform(a, b) = ($r = a + b)
end
HardJob.perform_async(1, 2)
p HardJob.jobs.size, HardJob.jobs.first["args"]
HardJob.drain
p $r
Sidekiq::Testing.inline! { HardJob.perform_async(3, 4) }
p $r
