# frozen_string_literal: true

# Kernel methods installed by the driver before the first command-line require.
module Kernel
  def tap
    yield self
    self
  end
end
