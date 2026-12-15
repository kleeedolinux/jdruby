require "etc"
pw = Etc.getpwuid
p pw.class, pw.uid == Process.uid, pw.name == Etc.getpwnam(pw.name).name, pw.dir.start_with?("/")
p Etc.getgrgid(Process.gid).gid == Process.gid
p Etc.nprocessors.is_a?(Integer) && Etc.nprocessors > 0
p Etc.uname.keys.sort, Etc.uname[:sysname]
p Etc.sysconfdir.is_a?(String), Etc.systmpdir
p Etc.sysconf(Etc::SC_PAGESIZE), Etc.getlogin.is_a?(String)
n = 0; Etc.passwd { |u| n += 1 if u.name == "root" }; p n
begin
  Etc.getpwnam("no-such-user-xyz")
rescue ArgumentError => e
  p e.message
end
