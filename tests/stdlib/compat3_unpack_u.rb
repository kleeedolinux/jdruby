# unpack('u'): a "`" line ends the data, trailing "end" is ignored (mail x-uuencode)
s = "M2&%P<'D@=&]D87D@9F]R('1O(&)E(&]N92!O9B!P96%C92!A;F0@<V5R96YE\n'('1I;64N\"@``\n`\nend\n"
p s.unpack1("u")
p "#86)C\n".unpack1("u"), "#86)C\n`\nend\n".unpack1("u"), "\n".unpack1("u"), "".unpack1("u")
p ["abc", "x" * 50].map { [_1].pack("u").unpack1("u") }
