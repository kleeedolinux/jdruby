require "rbconfig/sizeof"
p RbConfig::SIZEOF.size, RbConfig::LIMITS.size
p RbConfig::SIZEOF.values_at("void*", "int", "long", "double", "size_t")
p RbConfig::LIMITS.values_at("FIXNUM_MAX", "INT_MIN", "ULONG_MAX", "DBL_MAX")
p RbConfig::LIMITS["FIXNUM_MAX"] == 2**62 - 1
