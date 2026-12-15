require "rubygems"
require "active_model"
begin
  p ActiveModel::Model
rescue NameError => e
  puts e.message, e.backtrace.first(12)
end
