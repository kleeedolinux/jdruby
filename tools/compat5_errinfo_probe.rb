# compat5: rspec helper (-r) printing a leaked $! at the start of every example
RSpec.configure do |c|
  c.before(:each) do |ex|
    warn "ERRINFO-LEAK #{ex.location} #{$!.class}: #{$!.message[0, 80]}" if $!
  end
end
