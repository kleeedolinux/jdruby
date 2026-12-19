begin
  eval("return 123")
  p :unexpected
ensure
  p :returned
end
