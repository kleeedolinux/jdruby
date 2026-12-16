# Loaded (RUBYOPT=-r) for the actioncable suite, which runs without bundler/setup: activate the
# websocket-driver version upstream's Gemfile.lock pins (0.8.0). 0.9.x rejects the handshake of
# the test connections (Rack::MockRequest env without Sec-WebSocket-Version), so
# connection/stream, connection/base, connection/authorization and channel/stream tests fail
# on any Ruby with it. Rails files are unchanged.
gem "websocket-driver", "0.8.0"
