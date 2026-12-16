# SyntaxError#message of eval'd code: prism's "syntax error(s) found" header + annotated
# source lines (actionpack debug_exceptions_test)
["def m; class X; end; end", "1 +", "foo(1, 2", "x = 1\ny = )\n"].each do |src|
  begin
    eval(src, nil, "t.rb", 1)
  rescue SyntaxError => e
    puts e.message
    p e.path
    puts "--"
  end
end
