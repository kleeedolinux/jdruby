require "websocket/driver"
p WebSocket::Driver.websocket?("HTTP_CONNECTION" => "Upgrade", "HTTP_UPGRADE" => "websocket")
mask = WebSocket::Mask rescue nil
p mask ? mask.mask("abcd".b, "\x01\x02\x03\x04".b).bytes : :no_mask
