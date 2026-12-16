class X
  def a1(m, *args, &block)
    r = true
    t = itself { r = false }
    t.__send__(m, *args, &block)
  end
  def a2(m, *args)
    r = true
    t = itself { r = false }
    t.__send__(m, *args)
  end
  def a3(m, *args)
    r = true
    t = itself { r }
    send(m, *args)
  end
  def a4(m, *args)
    pr = proc { |*args| 1 }
    send(m, *args)
  end
end
