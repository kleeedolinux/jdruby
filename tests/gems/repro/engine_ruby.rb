# Experiment for the RUBY_ENGINE question: does RUBY_ENGINE == "ruby" unblock
# concurrent-ruby users (i18n, tzinfo) under jdruby? (the reference prints the same)
Object.send(:remove_const, :RUBY_ENGINE)
RUBY_ENGINE = "ruby"
require "rubygems"
require "i18n"
I18n.backend.store_translations(:en, greet: "Hello %{name}")
puts I18n.t(:greet, name: "x")
require "tzinfo"
p TZInfo::Timezone.get("America/New_York").utc_to_local(Time.utc(2024, 7, 1, 12)).to_s
require "strscan"
p StringScanner.new("ab").scan(/a/)
