# pundit: `raise NotAuthorizedError, query: q, record: r` - the braceless hash is the message
# argument, so Klass.exception({query: ..}) -> initialize(options = {}) sees the Hash.
# CRuby: :update? / {query: :update?, record: 1}
class E < StandardError
  attr_reader :query
  def initialize(options = {})
    @query = options[:query] if options.is_a?(Hash)
    @o = options
    super("x")
  end
  attr_reader :o
end
begin
  raise E, query: :update?, record: 1
rescue E => e
  p e.query, e.o
end
