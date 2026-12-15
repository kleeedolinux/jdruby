gem "bigdecimal"
require "bigdecimal"
require "bigdecimal/util"
p BigDecimal("1.1") + BigDecimal("2.2"), (BigDecimal("1") / 3).round(10).to_s, "0.5".to_d.to_s
