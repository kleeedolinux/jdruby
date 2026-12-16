require_relative "util"

class Greeter
  include Util
  def initialize(name) = @name = name
  def hello = "hello #{shout(@name)} from #{File.basename(__dir__)}"
  def factor = 3
end
