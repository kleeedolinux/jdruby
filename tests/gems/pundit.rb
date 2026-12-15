# pundit: policies, authorize, scopes, NotAuthorizedError
require "pundit"
User = Struct.new(:admin)
Post = Struct.new(:owner) do
  def self.all = [new(1), new(2)]
end
class ApplicationPolicy
  attr_reader :user, :record
  def initialize(u, r) = (@user, @record = u, r)
end
class PostPolicy < ApplicationPolicy
  def update? = user.admin
  class Scope
    def initialize(u, s) = (@u, @s = u, s)
    def resolve = @u.admin ? @s.all : @s.all.first(1)
  end
end
class Ctl
  include Pundit::Authorization
  attr_reader :current_user
  def initialize(u) = @current_user = u
end
p Ctl.new(User.new(true)).send(:authorize, Post.new(1), :update?).class
begin
  Ctl.new(User.new(false)).send(:authorize, Post.new(1), :update?)
rescue Pundit::NotAuthorizedError => e
  p e.class, e.query
end
p Pundit.policy_scope!(User.new(false), Post).size, Pundit.policy(User.new(true), Post.new(1)).update?
