# DIAGNOSTIC ONLY: tests/gems/rails.rb with a test-side workaround for the missing
# ruby2_keywords (a trailing Hash captured by `ruby2_keywords def use(klass, *args)` is
# passed back as keywords), to find the blockers behind it. Not a pass criterion.
require "rails"
require "action_controller/railtie"
module R2KW
  def build(app)
    a = args
    if a.last.is_a?(Hash) && !a.last.empty? && a.last.keys.all?(Symbol)
      klass.new(app, *a[0...-1], **a.last, &block)
    else
      super
    end
  end
end
ActionDispatch::MiddlewareStack::Middleware.prepend(R2KW)
load File.join(__dir__, "..", "rails.rb")
