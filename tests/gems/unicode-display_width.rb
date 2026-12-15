# unicode-display_width: East Asian width, emoji, combining marks, ambiguous width option
require "unicode/display_width"
p Unicode::DisplayWidth.of("abc"), Unicode::DisplayWidth.of("日本語"), Unicode::DisplayWidth.of("é")
p Unicode::DisplayWidth.of("🤾🏽‍♀️"), Unicode::DisplayWidth.of("·", 2), Unicode::DisplayWidth.of("́")
