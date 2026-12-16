# compat3 debug prelude: log $LOADED_FEATURES entries for my_gem when require('my_gem') is false
module C3ReqDbg
  def require(path)
    r = super
    if path == 'my_gem' && !r
      warn "C3DBG require(my_gem)=false lp=#{$LOAD_PATH.grep(/tmp/).inspect} lf=#{$LOADED_FEATURES.grep(/my_gem/).inspect}"
    end
    r
  end
end
Kernel.prepend(C3ReqDbg)
Object.prepend(C3ReqDbg)
