require "builder"
x = Builder::XmlMarkup.new(indent: 2)
x.instruct!
x.people { x.person(name: "a&b") { x.age 3; x.note "<hi>" } }
puts x.target!
