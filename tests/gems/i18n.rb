require "i18n"
I18n.available_locales = [:en, :pt]
I18n.backend.store_translations(:en, greet: "Hello %{name}", apples: { one: "1 apple", other: "%{count} apples" })
I18n.backend.store_translations(:pt, greet: "Olá %{name}")
puts I18n.t(:greet, name: "x")
puts I18n.t(:apples, count: 1), I18n.t(:apples, count: 5)
I18n.with_locale(:pt) { puts I18n.t(:greet, name: "y") }
puts I18n.t(:missing)
p I18n.exists?(:greet), I18n.locale
puts I18n.transliterate("Ærøskøbing")
