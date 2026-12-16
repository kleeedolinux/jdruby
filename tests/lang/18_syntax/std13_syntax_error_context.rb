# probe of the SyntaxError context-line format (reference vs jdruby)
["a\nb\nc\nd = )\ne\nf\ng\n", "a\nb = )\nc\nd\ne\nf = )\ng\nh\n", "a = )\nb\n", "x(\n\n\n"].each do |src|
  begin
    eval(src, nil, "t.rb", 1)
  rescue SyntaxError => e
    puts e.message, "--"
  end
end
begin
  eval("  foo(1, 2", nil, "u.rb", 10)
rescue SyntaxError => e
  puts e.message, "--"
end
