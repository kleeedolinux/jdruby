# Kernel#system(exception: true) messages: exit status and signal death (process.c)
p system("true", exception: true)
begin
  system("sh", "-c", "exit 3", exception: true)
rescue RuntimeError => e
  p e.message
end
begin
  system("sh -c 'kill -9 $$'", exception: true)
rescue RuntimeError => e
  p e.message
end
p system("sh -c 'kill -9 $$'"), $?.signaled?, $?.termsig
