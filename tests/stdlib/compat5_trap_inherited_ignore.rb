# A signal ignored by the parent (nohup) is reported as "IGNORE" by the child's first trap
exe = File.readlink("/proc/self/exe")
old = trap(:HUP, "IGNORE")
p old
code = 'p trap(:HUP, "DEFAULT"); p trap(:HUP, "DEFAULT"); p trap(:USR1, "DEFAULT"); p trap(:INT, "IGNORE")'
r, w = IO.pipe
pid = spawn(exe, "-e", code, out: w)
w.close
Process.wait(pid)
puts r.read
p trap(:HUP, old)
r, w = IO.pipe
pid = spawn(exe, "-e", code, out: w)
w.close
Process.wait(pid)
puts r.read
