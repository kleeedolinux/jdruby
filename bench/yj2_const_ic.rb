# yj2: scoped/top constant inline cache invalidation (output must match CRuby)
module A; X = 1; module B; Y = 2; end; end
module M; Z = 10; end
class K; end
def sx = A::X
def by = A::B::Y
def top = ::A
def kz = K::Z rescue :nameerr
def any(m) = m::X
r = []
3.times { r << sx << by << top.name << kz }
A.send(:remove_const, :X); A.const_set(:X, 5)
3.times { r << sx }
K.include(M); 3.times { r << kz }
module M; Z = 11; end rescue nil
r << kz
o1 = Module.new; o1.const_set(:X, :o1); o2 = Module.new; o2.const_set(:X, :o2)
4.times { r << any(o1) << any(o2) << any(A) }
class K; def self.const_missing(n) = :missing; end
def kq = K::Q
3.times { r << kq }
K.const_set(:Q, :q); r << kq
A.private_constant :X
begin; sx; r << :noraise; rescue NameError; r << :private; end
A.public_constant :X; r << sx
File.write("/tmp/yj2_al_#{$$}.rb", "module A; AL = :auto; end")
A.autoload :AL, "/tmp/yj2_al_#{$$}.rb"
def al = A::AL
3.times { r << al }
module N; end
module P; def self.const_missing(n) = :pm; end
def ny = N::Y2
r << ny rescue r << :ne
N.const_set(:Y2, 7); 3.times { r << ny }
N.send(:remove_const, :Y2); r << (ny rescue :gone)
Object.const_set(:TOPC, 1); def tc = ::TOPC
3.times { r << tc }
Object.send(:remove_const, :TOPC); r << (tc rescue :gone)
Object.const_set(:TOPC, 2); r << tc
module Outer; end
Object.const_set(:SHADOW, :top)
def os = Outer::SHADOW rescue :ne
def osl = ::SHADOW
3.times { r << os << osl }
File.write("/tmp/yj2_sh_#{$$}.rb", "module Outer; SHADOW = :auto_outer; end")
Outer.autoload :SHADOW, "/tmp/yj2_sh_#{$$}.rb"
3.times { r << os }
GC.start
r << sx << by
r.each_with_index { |x, i| puts "#{i} #{x.inspect}" }
