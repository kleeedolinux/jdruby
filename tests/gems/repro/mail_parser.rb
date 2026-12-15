# mail gem regression (worked for std3 earlier on 2026-12-15): loading the Ragel-generated
# parser mail/parsers/address_lists_parser.rb (33k lines, 1.5 MB, huge array literals and
# one very long method) segfaults in every tier (JDRUBY_TIER=0/1; tier 2 runs out of time).
# Reference: :loaded
require "mail"
require "mail/parsers/address_lists_parser"
p :loaded
