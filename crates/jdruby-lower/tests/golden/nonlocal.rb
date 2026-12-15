def f
  [1].each { return 2 }
  while true
    begin
      break
    ensure
      g
    end
  end
end
