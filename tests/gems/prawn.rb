# prawn: a small PDF rendered in memory; the bytes are compared (digest + size)
require "prawn"
pdf = Prawn::Document.new(info: { CreationDate: Time.utc(2024, 1, 1), Producer: "jd" }, compress: true)
pdf.text "Hello from prawn", size: 18
pdf.move_down 10
pdf.text "Second line with <b>inline</b> formatting", inline_format: true
pdf.stroke_rectangle [0, 600], 200, 100
pdf.table([["a", "b"], ["1", "2"]]) if pdf.respond_to?(:table)
pdf.start_new_page
pdf.text "page 2"
s = pdf.render
require "digest"
p s.bytesize, Digest::SHA256.hexdigest(s), s[0, 8]
