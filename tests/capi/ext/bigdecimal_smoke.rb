require "bigdecimal"
require "bigdecimal/util"

a = BigDecimal("1.1")
b = BigDecimal("2.2")
p a + b, (a + b).to_s, (a + b) == BigDecimal("3.3")
p BigDecimal("1") / 3
p BigDecimal("123.456").round(2).to_s, BigDecimal("123.456").floor, BigDecimal("123.456").ceil
p BigDecimal("1e-20").to_s, BigDecimal("-0").sign, BigDecimal("Infinity").infinite?, BigDecimal("NaN").nan?
p BigDecimal("12345678901234567890.123456789") * BigDecimal("98765432109876543210.987654321")
p BigDecimal("2").sqrt(30).to_s
p BigDecimal("3.14159").to_f, BigDecimal("42").to_i, BigDecimal("0.1").to_r
p "1.5".to_d, 2.to_d, 0.25.to_d
p BigDecimal("1.23456789").truncate(3).to_s("F")
p BigDecimal("100").exponent, BigDecimal("0.001").exponent, BigDecimal("12.5").precision
p BigDecimal("1") <=> BigDecimal("2"), BigDecimal("5").hash == BigDecimal("5.0").hash
begin
  BigDecimal("abc")
rescue ArgumentError => e
  p e.class
end
p (1..50).reduce(BigDecimal("1")) { |acc, i| acc * i }.to_s
p BigDecimal("10").power(20).to_s
p BigDecimal("-1.5").abs, BigDecimal("7").divmod(BigDecimal("3"))
