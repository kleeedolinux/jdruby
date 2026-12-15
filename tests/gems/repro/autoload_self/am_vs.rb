module AM
  module Vs; end
  module V; end
end
Dir[File.expand_path("am_abs*.rb", __dir__)].each { |file| require file }
