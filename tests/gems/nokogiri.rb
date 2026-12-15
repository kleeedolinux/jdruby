require "nokogiri"
d = Nokogiri::HTML("<html><body><p class='a'>x</p><p>y</p></body></html>")
p d.css("p").map(&:text), d.at_css(".a")["class"]
x = Nokogiri::XML("<r><i n='1'/><i n='2'/></r>")
p x.xpath("//i/@n").map(&:value)
