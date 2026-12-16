set -e
source ~/.cargo/env
mkdir -p ~/cmp1/src ~/cmp1/build
cd ~/cmp1/src
[ -d ruby-4.0.9 ] || tar xzf ~/jdruby/ref/src/ruby-4.0.9.tar.gz
cd ~/cmp1/build
~/cmp1/src/ruby-4.0.9/configure --prefix=$HOME/cmp1/ruby --enable-yjit --disable-install-doc
make -j8
make install
~/cmp1/ruby/bin/ruby -v
~/cmp1/ruby/bin/ruby -ryaml -ropenssl -rzlib -e 'puts YAML::VERSION, OpenSSL::OPENSSL_LIBRARY_VERSION, RubyVM::YJIT.enabled?.inspect'
echo BUILD_DONE
