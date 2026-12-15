# Proc#binding sees every local of the scopes that created the block, also
# locals the block does not reference (Rails assert_difference / atom_feed).
def helper(&block)
  block.binding.local_variable_get(:xml)
end

def tmpl
  xml = :builder
  helper { |f| f }
end
p tmpl

def referenced
  y = 5
  b = proc { y }
  [b.binding.local_variable_get(:y), b.binding.local_variables.include?(:y)]
end
p referenced

def evals(&blk)
  eval("post + 1", blk.binding)
end

def caller_of_eval
  post = 41
  evals { nil }
end
p caller_of_eval

def nested
  a = 1
  [1].map do |i|
    c = 3
    helper2 { nil }
  end
end

def helper2(&b)
  bb = b.binding
  [bb.local_variable_get(:a), bb.local_variable_get(:i), bb.local_variable_get(:c)]
end
p nested

def setter(&b)
  b.binding.local_variable_set(:z, 9)
end

def sets
  z = 1
  setter { }
  z
end
p sets

def lam_binding
  w = :w
  l = -> { 1 }
  l.binding.local_variable_get(:w)
end
p lam_binding

class C
  class_eval <<~RUBY, "inline", 1
    def _t(local_assigns, output_buffer)
      xml = ::Kernel.const_get(:Object) && :builder
      helper3 do |feed|
        feed
      end
    end
  RUBY
  def helper3(&b) = b.binding.local_variable_get(:xml)
end
p C.new._t({}, nil)
p C.new.public_send(:_t, {}, nil)

# hot loop with an inlined block keeps working
def sum_loop
  s = 0
  i = 0
  while i < 1000
    [1, 2].each { |x| s += x }
    i += 1
  end
  s
end
p sum_loop
