# frozen_string_literal: true
# fcntl for jdruby: CRuby's ext/fcntl is a C extension that only defines constants.
# Values are the Linux (x86_64/aarch64) ones, identical to CRuby 4.0's Fcntl 1.3.0 there.
module Fcntl
  VERSION = "1.3.0"
  F_DUPFD = 0
  F_GETFD = 1
  F_SETFD = 2
  F_GETFL = 3
  F_SETFL = 4
  F_GETLK = 5
  F_SETLK = 6
  F_SETLKW = 7
  F_SETPIPE_SZ = 1031
  F_GETPIPE_SZ = 1032
  FD_CLOEXEC = 1
  F_RDLCK = 0
  F_WRLCK = 1
  F_UNLCK = 2
  O_RDONLY = 0
  O_WRONLY = 1
  O_RDWR = 2
  O_ACCMODE = 3
  O_CREAT = 64
  O_EXCL = 128
  O_NOCTTY = 256
  O_TRUNC = 512
  O_APPEND = 1024
  O_NONBLOCK = 2048
  O_NDELAY = 2048
end
