# actionview atom_feed_helper: block.binding.local_variable_get(:xml) where xml is a local
# of the method that created the block (a compiled template method). CRuby: :builder x3
def helper(&block)
  block.binding.local_variable_get(:xml)
end
def tmpl
  xml = :builder
  helper { |f| f }
end
p tmpl
class C
  class_eval <<~RUBY, "inline", 1
    def _t(local_assigns, output_buffer)
      xml = ::Kernel.const_get(:Object) && :builder
      helper2 do |feed|
        feed
      end
    end
  RUBY
  def helper2(&b) = b.binding.local_variable_get(:xml)
end
p C.new._t({}, nil)
p C.new.public_send(:_t, {}, nil)
