# activemodel validator.rb: `class BlockValidator < EachValidator` while validator.rb is
# itself being loaded through the autoload registered for its sibling EachValidator,
# nested in another autoload (Model) that requires a file by absolute path.
require "rubygems"
$LOAD_PATH.unshift File.join(__dir__, "autoload_self")
module AM
  autoload :Model, "am_model"
  autoload :API, "am_api"
  autoload :Vs, "am_vs"
  autoload :Validator, "am_validator"
  autoload :EachValidator, "am_validator"
  autoload :BlockValidator, "am_validator"
end
p AM::Model, AM::BlockValidator.superclass
