require "thor"
class App < Thor
  desc "hello NAME", "say hello"
  method_option :loud, type: :boolean, aliases: "-l"
  def hello(name)
    s = "hello #{name}"
    puts options[:loud] ? s.upcase : s
  end
  desc "add A B", "add"
  def add(a, b) = puts(a.to_i + b.to_i)
  def self.exit_on_failure? = false
end
App.start(%w[hello world])
App.start(%w[hello bob -l])
App.start(%w[add 2 3])
App.start(%w[help hello])
