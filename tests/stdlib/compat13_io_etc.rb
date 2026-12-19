require "etc"
require "syslog"

user = Etc.getpwuid
group = Etc.getgrgid
p [Etc.getpwnam(user.name).uid == user.uid, Etc.getgrnam(group.name).gid == group.gid]
p [user.name, user.passwd, user.dir, group.passwd, Etc.uname[:sysname], Etc.confstr(Etc::CS_PATH)].map { |s| s.encoding.name }
p [Etc.nprocessors.positive?, Etc.nprocessors <= Etc.sysconf(Etc::SC_NPROCESSORS_CONF)]

%i[getpwuid getgrgid getpwnam getgrnam].each do |name|
  begin
    Etc.public_send(name, Object.new)
  rescue TypeError => error
    p [name, error.class]
  end
end

begin
  Etc.setgrent
  first = Etc.getgrent
  Etc.setgrent
  p [first.class, first == Etc.getgrent]
ensure
  Etc.endgrent
end
begin
  Etc.group { Etc.group { } }
rescue RuntimeError => error
  p [error.class, Etc.group { |entry| break entry == first }]
end
begin
  Etc.setpwent
  first = Etc.getpwent
  Etc.setpwent
  p [first.class, first == Etc.getpwent]
ensure
  Etc.endpwent
end
IO.pipe { |r, _w| p [r.pathconf(Etc::PC_PIPE_BUF) > 0, Etc.sysconf(Etc::SC_PAGESIZE) > 0] }
p Syslog.method(:reopen) == Syslog.method(:open!)
Syslog.open("compat13") do |log|
  saved = log.mask
  begin
    log.mask = 42.5
    p log.mask
    log.mask = "12"
  rescue TypeError => error
    p [error.class, log.mask]
  ensure
    log.mask = saved
  end
end

[[Process::UID, user.uid, user.name], [Process::GID, group.gid, group.name]].each do |mod, id, name|
  stringlike = Object.new
  stringlike.define_singleton_method(:to_str) { name }
  intlike = Object.new
  intlike.define_singleton_method(:to_int) { id }
  p [mod.rid == id, mod.from_name(name) == id, mod.from_name(id) == id,
     mod.from_name(stringlike) == id, mod.from_name(intlike) == id]
  p [mod.re_exchangeable?, mod.sid_available?, mod.method(:eid=) == mod.method(:grant_privilege)]
  begin
    mod.from_name("missing\0id")
  rescue ArgumentError => e
    p e.class
  end
end
p %i[setuid setgid seteuid setegid setreuid setregid setresuid setresgid].map { |m| Process::Sys.method(m).arity }
