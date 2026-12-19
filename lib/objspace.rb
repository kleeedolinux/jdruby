# frozen_string_literal: true
require 'objspace.so'

module ObjectSpace
  class << self
    private :_dump, :_dump_all
  end

  module_function

  def __dump_output(output, basename)
    case output
    when :file, nil
      require 'tempfile'
      Tempfile.create([basename, ".json"])
    when :stdout then STDOUT
    when :string then +""
    when IO then output
    else raise ArgumentError, "wrong output option: #{output.inspect}"
    end
  end
  private_class_method :__dump_output

  def dump(obj, output: :string)
    target = __dump_output(output, "rubyobj")
    _dump(obj, target)
    output == :stdout ? nil : target
  end

  def dump_all(output: :file, full: false, since: nil, shapes: true)
    target = __dump_output(output, "rubyheap")
    _dump_all(target, full, since, shapes == true ? 0 : shapes)
    output == :stdout ? nil : target
  end
end
