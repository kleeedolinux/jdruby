class Compat2Slow
  $started << true
  sleep 0.2
  def self.create = :ok
end
