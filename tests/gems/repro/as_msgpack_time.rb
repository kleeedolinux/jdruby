# message_verifier/encryptor metadata tests (std7): a Time inside data round-trips through
# ActiveSupport's serializers. Prints the class that comes back for each serializer.
require "active_support"
require "active_support/message_verifier"
require "active_support/core_ext/time"
t = Time.utc(2004)
data = { "a_number" => 123, "a_time" => t, "an_object" => { "key" => "value" } }
%i[marshal json json_allow_marshal message_pack message_pack_allow_marshal].each do |s|
  [true, false].each do |meta|
    ActiveSupport::Messages::Metadata.use_message_serializer_for_metadata = meta
    v = ActiveSupport::MessageVerifier.new("secret", serializer: s)
    m = v.generate(data, purpose: ["x", 1])
    back = v.verified(m, purpose: ["x", 1])
    puts "#{s} meta=#{meta}: #{back && back["a_time"].class}"
  rescue => e
    puts "#{s} meta=#{meta}: #{e.class}: #{e.message[0, 80]}"
  end
end
