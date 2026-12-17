p Kernel.private_instance_methods.include?(:syscall), Kernel.public_methods(false).include?(:syscall)
p syscall(39) == Process.pid # getpid on x86_64 Linux
p((syscall(0, -1, "", 0) rescue $!.class))
p `echo hi`.encoding
Encoding.default_external = "Shift_JIS"
p `echo hi`.encoding
Encoding.default_external = "UTF-8"
p `printf 'testing\\xEF\\xBF a'`.b
