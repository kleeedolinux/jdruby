# -*- coding: us-ascii -*-
# frozen_string_literal: true
# magic comment on line 2 (after a coding line) freezes every literal, no chilled warnings
module Warning
  def self.warn(m, **) = (($w ||= []) << m)
end
Warning[:deprecated] = true
at_exit { p $w }
p "lit".frozen?
s = "abc"
p s.frozen?
p((s << "d" rescue $!.class))
t = "x#{1}y"
p t.frozen?
def m(a = "dflt") = a.frozen?
p m
p [String.new("q").frozen?, "a".dup.frozen?, +"b"].inspect
