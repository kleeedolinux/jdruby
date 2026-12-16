# frozen_string_literal: true
# String literals in a hot loop: hash keys, comparisons, method arguments.
# Frozen literals (one interned object per literal); twin: fstr_plain.rb.

def tag(kind, name) = kind == "user" ? name.size : 0

def bench(n)
  h = { "alpha" => 1, "beta" => 2, "gamma" => 3 }
  s = 0
  i = 0
  while i < n
    s += h["alpha"] + h["gamma"]
    s += 1 if "beta" == "beta"
    s += tag("user", "bob")
    i += 1
  end
  s
end

p bench(5_000_000)
