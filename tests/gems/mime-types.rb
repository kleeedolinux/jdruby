# mime-types: registry lookup by extension and content type
require "mime/types"
p MIME::Types.type_for("a.json").map(&:to_s).first
p MIME::Types["text/html"].first.extensions.sort.first(2)
t = MIME::Types["application/pdf"].first
p t.binary?, t.media_type, t.sub_type, t.preferred_extension
p MIME::Types.of("x.png").first.content_type
