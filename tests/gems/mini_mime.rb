require "mini_mime"
p MiniMime.lookup_by_filename("a.json")&.content_type
p MiniMime.lookup_by_extension("png")&.content_type
p MiniMime.lookup_by_content_type("text/html")&.extension
