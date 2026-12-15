# IO#path of the standard streams is "<STDOUT>" & co (activesupport Logger.logger_outputs_to?
# maps sources through #path; nil for both STDOUT and STDERR made them "equal").
p STDOUT.path, STDERR.path, STDIN.path, IO.new(1).path
require "logger"
p Logger.new(STDOUT).instance_variable_get(:@logdev).dev.path
