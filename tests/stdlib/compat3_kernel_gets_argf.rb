# Kernel#gets reads the files named in ARGV (ARGF), takes gets' arguments and sets $_
require 'tmpdir'
Dir.mktmpdir do |d|
  File.write("#{d}/a.txt", "one\ntwo\n")
  File.write("#{d}/b.txt", "three\n")
  ARGV.replace(["#{d}/a.txt", "#{d}/b.txt"])
  p gets, $_, gets(chomp: true), $_, gets, $., gets
end
