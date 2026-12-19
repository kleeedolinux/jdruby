# Gem ladder status (jdruby vs CRuby 4.0.9 reference)

## Threads in native extensions

Ruby runs on the VM thread. `rb_thread_create` schedules the C entry point on a
Ruby Thread. A blocking `rb_thread_call_without_gvl` runs on a native worker while
other Ruby threads continue. Call `rb_thread_call_with_gvl` to run Ruby code from
that worker. The VM services the callback in the originating Ruby thread and
fiber, including its local variables and exception handlers.

On cancellation the VM requests unblocking and waits for the worker before
unwinding the caller's C stack. `RUBY_UBF_IO` can interrupt a blocking syscall on
Linux when the VM owns its reserved signal. A callback that ignores interruption
or has no unblock function can delay shutdown. Provide an unblock function
when the extension must wake a wait that retries interrupted syscalls.
`rb_thread_call_without_gvl2` lets the extension record progress before calling
`rb_thread_check_ints`.

Ractor-local C keys keep Ruby values and native pointers separate for each
Ractor. Pointer mark callbacks must visit every retained Ruby reference.
The last pointer for each key is released by its free callback when the
storage is collected. See [Ractor isolation limits](../docs/ractors.md#native-extensions)
before exposing an extension to several Ractors.

Run `tests/capi/run.sh path/to/jdruby compat7_threads compat13_interrupt compat13_native compat13_protected compat13_ractors`
to compare these calls against CRuby. The tests include an interrupted
`epoll_wait`, concurrent callbacks, GC between `rb_protect` and `rb_jump_tag`,
shared access to native storage by threads in the same Ractor, standard
stream reassignment and the type reported by C after a move.

## Running the gem ladder

Run on the box with `tools/gemtest.sh <gem> [version]` (one gem) or
`tools/gem_ladder.sh <name> <gem>...` (a list, from a private snapshot, detached; summary in
`~/jdruby/gems-test/<name>.log`). One-off reproducers: `tests/gems/repro/<name>.rb`, run with
`tools/gem_repro.sh <name>` (jdruby and reference side by side).

## How the comparison works (read before trusting a MATCH)

- One test home `~/jdruby/gems-test/home` (GEM_HOME = GEM_PATH; nothing system-wide, nothing in
  the reference's dirs). jdruby installs from rubygems.org with `tests/gems/gem.rb` (the `gem`
  command; the reference install has no `bin/gem`).
- The reference build on the box has **no openssl and no psych** (no libssl/libyaml headers),
  so it cannot `gem install` at all. It uses the files jdruby installed and builds native
  extensions itself (`tests/gems/ref_build_ext.rb`, RubyGems' own builder) into
  `extensions/x86_64-linux/...`, next to jdruby's `extensions/x86_64-unknown/...`.
  `install_extension_in_lib` is off for both, so the shared gem dirs hold no `.so`.
- Reference smoke runs get `-I tests/gems/refshim`: a psych stub (any YAML use raises) and a
  pure-Ruby openssl subset (Digest/HMAC/PKCS5/Random, **no Cipher**), so gems that merely
  require yaml/openssl load. Where a smoke needs Cipher or YAML, only jdruby's output exists:
  marked "jd only" below, checked by hand / against Python `cryptography`.
- jdruby runs at `-O0` (`JOPT`, default). Subprocesses that gems spawn (extconf.rb) run at the
  default `-O2`, because jdruby reads neither RUBYOPT nor an opt-level env var (asked cg5).
- `JDRUBY_LIB=<checkout>/lib:~/jdruby/stdlib-4.0` is set explicitly: the built-in load path
  points into `~/jdruby/<slot>`, which every `tools/box.sh` call deletes and re-extracts, so
  runs without it fail at random with "cannot load such file -- rubygems".

## Timings

- 2026-12-15 late (std4, tiered default: main script compiled or interpreted, required code
  interpreted and promoted when hot): activesupport smoke 0.68 s (reference 0.54 s),
  tests/gems/rails.rb up to its first failure 0.99 s, rails_ar.rb 0.81 s, `gem env` 0.19 s.
- Earlier (std3, eager LLVM at -O0): `gem install <pure gem>` 18-35 s, native gems through
  mkmf 27-72 s (sqlite3 amalgamation 224 s, prism 81 s), smoke scripts 3-16 s.

## Results (2026-12-15, re-measured by std4 with tools/gem_ladder.sh l3)

| gem | version | install | require | smoke vs reference | first blocking error (reproducer) | owner |
|---|---|---|---|---|---|---|
| minitest | 6.1.0 | ok | ok | MATCH (real test file: pass/fail/error/skip, seed 42) | - | - |
| thor | 1.5.0 | ok | ok | MATCH | - | - |
| i18n | 1.15.2 | ok | ok | MATCH (std4, after RUBY_ENGINE="ruby") | - | - |
| concurrent-ruby | 1.3.8 | ok | ok | MATCH (std4) | - | - |
| zeitwerk | 2.8.3 | ok | ok | MATCH (std4: setup, inflection, eager_load; plus jd-checked implicit/explicit namespaces, on_load, reload, unload) | - (needed Module#const_added, Set#replace) | - |
| tzinfo | 2.0.6 | ok | ok | MATCH (std4) | - | - |
| mustermann | 4.0.1 | ok | ok | MATCH (std5, after ruby2_keywords) | - | - |
| rack-session | 2.1.2 | ok | ok | jd only: `"n=1"`, `"n=2"` (cookie encrypted with our AES-256-GCM, decrypted back); reference lacks Cipher | - | - |
| webrick | 1.9.2 | ok | ok | MATCH (std5 smoke: mount_proc over a real socket, 200 + 404) | - | - |
| rackup | 2.3.1 | ok | ok | MATCH (std4) | - | - |
| sinatra | 4.2.2 | ok | ok | MATCH (std5: MockRequest 200/params/404 + the same app over a real socket via Puma::Server) | - (ruby2_keywords, define_method super fixed) | - |
| builder | 3.3.0 | ok | ok | MATCH | - | - |
| erubi | 1.13.1 | ok | ok | MATCH | - | - |
| mini_mime | 1.1.5 | ok | ok | MATCH | - | - |
| mail | 2.9.1 | ok | ok | jd only, correct (std6, via tests/gems/rails.rb ActionMailer: multipart text+html, attachment, RFC 2047 subject, :test delivery) | - (big array literal fixed by cg9) | - |
| activesupport | 8.1.4.1 | ok | ok | MATCH for the first 17 lines (durations, inflections, Time.zone, HWIA, callbacks, notifications, MemoryStore, deep_symbolize_keys); last line `to_fs(:delimited)` jd only (`"1,234,567"`, correct; the reference cannot read the i18n YAML) | - | - |
| activemodel | 8.1.4.1 | ok | ok | jd only, correct: `true`, `false`, `["Name can't be blank", "Age must be greater than 0"]` (reference needs YAML for the i18n messages) | - (autoload + class keyword fixed, repro/am_real.rb) | - |
| bundler | 4.1.2 (gem) / 4.0.20 (stdlib) | ok | ok | MATCH for tests/gems/bundler.rb (install --local, lock, Bundler.reset!, bundler/setup, require); jd only tests/gems/bundler_net.rb: `bundle install` from rubygems.org into BUNDLE_PATH (rack 3.2.9, puma 8.2.0 + nio4r native), `bundle exec jdruby -e` and `Bundler.require` all rc=0 | - (std5: default bundler gemspec + exe in lib/jdruby/gems via lib/rubygems/defaults/operating_system.rb) | - |
| msgpack | 1.8.7 | ok (mkmf) | ok | MATCH | - | - |
| bcrypt | 3.1.22 | ok (mkmf) | ok | MATCH | - | - |
| racc | 1.8.1 | ok (mkmf, cparse) | ok | MATCH | - | - |
| strscan (gem) | 3.2.0 | ok (mkmf) | ok | MATCH (std4; gem's strscan.rb needs the private scan_base10_integer/scan_base16_integer, added to strscan.rs) | - | - |
| nio4r | 2.7.5 | ok (mkmf) | ok | MATCH (after GetOpenFile/RB_IO_POINTER in include/ruby/io.h) | - | - |
| websocket-driver | 0.9.2 | ok (mkmf) | ok | MATCH (std5) | - (Struct.new(nil) fixed) | - |
| puma | 8.2.0 | ok (mkmf) | ok | jd: serves Rails and Sinatra over real sockets (rails.rb, sinatra.rb); tests/gems/puma.rb not re-run by std5 | - | - |
| bigdecimal | 4.1.4 | ok (mkmf) | ok | MATCH | - | - |
| date | 3.7.0 | ok (mkmf) | ok | MATCH (after RUBY_ATOMIC_* in include/ruby/atomic.h) | - | - |
| json | 3.3.0 | ok (mkmf) | ok | MATCH | - | - |
| sqlite3 | 2.10.2 | ok (mkmf + mini_portile2, vendored amalgamation; 224 s) | ok | jd only: `[[1, "x"], [2, "y"]]`, `2` (reference build of the ext fails: no psych for mini_portile2 at that time; gemtest now passes RUBYLIB=refshim) | needed `rb_pid_t`, `INTEGER_PACK_NATIVE_BYTE_ORDER` (fixed in include/) | - |
| nokogiri | 1.19.7 | ok (mkmf + mini_portile2, vendored libxml2 2.13.9/libxslt; 150-190 s) | ok | jd only: css/xpath results correct; the libxml2 version warning is gone (std4: libLLVM pulls the system libxml2 into the process; extensions are now dlopen'ed with RTLD_DEEPBIND so nokogiri binds its own static copy, jdruby-capi lib.rs load_extension) | - | - |
| prism | 2.3.0 | ok (mkmf, 81 s; needed `rb_get_path`, `rb_str_encode_ospath`, `ruby_version[]` in jdruby-capi/include) | ok | jd only (actionview picks Prism over Ripper) | - | - |
| rails | 8.1.4.1 (+ railties, actionpack, rbs 4.3.0, erb 6.1.0, prism 2.3.0, ...) | ok | ok | jd only (reference cannot load actionpack: no nokogiri ext / psych): tests/gems/rails.rb 21/22 steps ok, rails_ar.rb 13/13 ok | see "Rails" below: ActionMailer (mail segfault, cg9); `rails new` (String#dump, spec4) | cg9/spec4 |
| dotenv | latest | ok | ok | MATCH (std5) | - | - |
| rake | 13.3.1 | ok | ok | MATCH (std5: deps, args, file task) | - | - |
| httparty | latest | ok | ok | MATCH (std5, in-process TCP server) | - | - |
| redis | latest | ok | ok | MATCH (std5: RESP3 encoding, CannotConnect without a server) | - | - |
| oj | latest | ok (mkmf) | ok | MATCH (std5) | - | - |
| sidekiq | 8.1.8 | ok | ok | MATCH (std5: Testing fake!/drain/inline!) | - (needed Ractor: lib/jdruby/ractor.rb) | - |
| rspec (core/expectations/support) | 3.13.x | ok | ok | jd only, correct: pass/fail/raise_error/compound/pending, exit 1 for the intended failure (reference cannot load it here) | - (needed obj.singleton_class metaclass chain, Ripper.sexp -> nil) | - |
| devise | latest | ok | ok | jd only, correct: `true`, `false`, `false` (AR model, bcrypt password, validatable) | - | - |
| ffi | 1.17.99 (default gem) | ok: built in (lib/jdruby/gems/specifications/default/ffi-1.17.99.gemspec), Bundler resolves `ffi` to it and builds nothing | ok | jd (std7): tests/gems/ffi_lib.rb 8 of 8 (attach_function, typedef, qsort callback, Struct size/offset_of, ManagedStruct, AutoPointer, errno), also with JDRUBY_GC_STRESS=1 | the real gem's C ext is not built: since std8 a RubyGems pre/post-install hook (lib/rubygems/defaults/operating_system.rb) clears the extensions of any real ffi gem and makes its lib/ffi.rb forward to the built-in, so a lockfile pinning ffi 1.17.2 installs and runs (tests/gems/ffi_pinned.sh: PASS); ffi_lib now also tries `lib<name>` like ffi's map_library_name (ruby-vips' "vips.so.42") | - |
| nokogiri HTML smoke | 1.19.7 | ok | ok | jd only, correct (css, xpath, attributes) | - | - |
| pry | latest | ok | ok | MATCH (std6: Pry.new with StringIO in/out, eval with binding locals, `ls -l`, `show-source`) | - | - |
| parser (+ ast) | 3.3.x | ok | ok | MATCH (std6: parse, AST walk, TreeRewriter, `AST::Sexp`, SyntaxError; only the stderr/stdout interleaving of the diagnostic differs) | - | - |
| mime-types | latest | ok | ok | MATCH (std6) | - | - |
| multi_json | latest | ok | ok | MATCH (std6: adapter, symbolize_keys, pretty, ParseError, `use(:json_gem)`) | - | - |
| rack-test | latest | ok | ok | MATCH (std6: get/post, cookies, follow_redirect!) | - | - |
| factory_bot | latest | ok | ok | MATCH (std6: sequences, traits, associations, attributes_for, build_list, create) | - | - |
| graphql | latest | ok | ok | MATCH (std6: object type, arguments, mutation, error message, `to_definition`) | - | - |
| unicode-display_width | latest | ok | ok | MATCH (std6: CJK, emoji ZWJ, ambiguous width, combining marks) | - | - |
| tzinfo-data | latest | ok | ok | MATCH (std6: Ruby data source, Europe/Berlin across DST) | - | - |
| connection_pool | 2.5.5 / latest | ok | ok | MATCH (std6: threads, TimeoutError, `wrap`) | - | - |
| addressable + public_suffix | latest | ok | ok | DIFF: `normalize` of `ç` gives `%C3` instead of `%C3%A7`; templates, join, extract, public_suffix all match | regexp on a BINARY string matches a whole UTF-8 char instead of a byte (repro/binary_gsub.rb) | spec4 |
| aws-sdk-core | 3.276.0 | ok | ok | jd only (reference: no openssl SSL constants): SigV4 `authorization` header, empty-body sha256 `e3b0c442...` (correct), credentials, partitions, Aws::Json | - (needed OpenSSL::PKey constants: lib/openssl.rb skeleton) | - |
| jwt | 3.4.0 | ok | ok | jd only, correct: the HS256 token matches Python hmac/sha256, plus decode, VerificationError, ExpiredSignature, `none` (the reference has no OpenSSL::PKey) | - (PKey skeleton; RSA/EC keys raise PKeyError) | - |
| pundit | latest | ok | ok | DIFF: `NotAuthorizedError#query` is nil (`raise E, query: q` drops the braceless Hash message, repro/raise_kwargs_message.rb); authorize/policy/policy_scope! match | raise kwargs | spec4 |
| redis-client | 0.32.0 | ok | ok | jd (std7): PING/SET/GET/INCR, `pipelined` (`["v", 3]`) and the connection_pool part (`[1, 2, 3, 4]`) all work against the in-test stub server | fixed (io.rs): a write to a socket threw away its read-ahead buffer, so the stub server lost the second pipelined command (repro/socket_buffered_thread.rb) | - |
| bootsnap | 1.27.0 | ok (mkmf, after `DLEXT`/`DLEXT_MAXLEN` in include/ruby/config.h) | ok | jd only: setup with the load path cache + iseq/yaml compile caches, require through the cache, YAML.load_file (the reference has no psych). The iseq cache is a no-op under jdruby (no iseqs), which is acceptable | - | - |
| faker | 3.8.0 | ok | ok | jd only (the reference cannot read faker's YAML locales): seeded values are plausible, the de locale works; 5.8 s (large YAML) | - | - |
| faraday | 2.16.0 | ok | ok | **MATCH** (after spec4's Struct subclass fix) | - | - |
| rubocop | 1.93.0 | ok | ok | jd only, correct offenses for the test file (FrozenStringLiteralComment, SpaceInsideParens x2, MethodParameterName, SpaceAroundOperators, RedundantReturn); the reference has no psych | - (String#dump by spec4; `[Float::INFINITY, 0].sum` was NaN, fixed by std6 in array.rs: repro/range_minmax_sum.rb) | - |
| listen | 3.10.1 | ok (rb-inotify 0.11.1 over the built-in ffi) | - | jd (std7): tests/gems/listen_inotify.rb: Linux adapter, a file created in the watched directory reaches the callback (`listen ok ["a.txt"]`) | fixed: Kernel#select was missing, FFI::Struct#size, false deadlock with timeout 0.6.1 (repro/timeout_gem_queue_pop.rb) | - |
| ethon | 0.19.2 | ok (libcurl 8.5.0 is on the box) | - | jd (std7): tests/gems/ethon.rb: GET to a forked local server gives `[200, "hello", :ok]` (the server cannot be an in-process thread: curl_easy_perform blocks in C and jdruby threads are green) | needed in ffi.rb: bitmask, ffi_lib alternatives, enclosing-module types in layouts, platform typedefs (time_t...), varargs (type, value) pairs with library callbacks, AutoPointer#initialize | - |
| debug | 1.11.2 | ok (mkmf, after ruby/debug.h debug inspector in jdruby-capi debug.rs) | (loaded by Rails apps' Gemfile, require "debug/prelude") | not smoked | - | - |
| pg | 1.7.1 | **fails**: extconf.rb finds no libpq (no headers/packages on the box, not installable here) | - | - | blocker: libpq | - |

## Gems (compat11, 2026-12-17, final binary ~/compat11w/bin4 c4026768, logs ~/compat11w/logs/final-4)

- redis-server CAN be built without sudo: redis 8.12.2 from download.redis.io built with
  `make BUILD_TLS=no MALLOC=libc` in ~/compat11w/redis-src (only the redisearch module fails;
  the server builds). `tools/compat11_redis_smoke.sh` starts it on port 28501, runs
  redis-client 0.31 (call/pipelined/multi), redis 6.1 and sidekiq 8.1.8 (perform_async +
  Sidekiq::Queue) under CRuby (~/cmp1) and jdruby, stops it: SAME (pipe size 8192). The gems'
  own suites were not run against it (redis-client's needs toxiproxy and several servers).
- rspec-support EncodedString cause fixed in the core: "\x80" is invalid Emacs-Mule now
  (string.rs MbKind::EmacsMule; valid_encoding?, scrub, encode(invalid: :replace)). The
  rspec-support suite itself was not rerun.
- Symbol#to_proc#parameters is [[:req], [:rest]] (proc_.rs); visibility already matched.
- Not done: TLS session resumption in lib/openssl.rb (puma ssl_session 8 E), sqlite3's
  TracePoint :c_call failure.

## Gem suites + Rails (compat10, 2026-12-17, final binary ~/compat10w/bin5 15664fdf, logs ~/compat10w/logs/final-5)

One frozen binary for every row (`tools/compat10_final.sh 5 <test_ractor.rb>`; gem home
~/compat9w/gems; CRuby side ~/cmp1 as before). Pipe size of a fresh pipe is recorded beside the
fork/pipe suites (`pipe_size=`): it fell from 65536 to 8192 during this run (other processes
on the box), so the puma/rspec-core rows below are NOT comparable with 64 KiB runs.

| suite | CRuby 4.0.9 | compat9 bin4 | compat10 bin5 | note |
|---|---|---|---|---|
| nokogiri | 1 F 4 E | 2 F 0 E | 2 F 0 E | jd-only: html4 SAX `Parser::ENCODINGS` deprecation warning (deprecated constant reached through a subclass: fixed in the tree after bin5, runtime entry.rs) |
| oj (SEED=7) | 30 F 18 E | 31 F 19 E | 31 F 19 E | test_range_object: oj's test helper keys on the first word of RUBY_DESCRIPTION ("jdruby"), jdruby's Oj output equals CRuby's (naming question for the lead) |
| sqlite3 | 0 F | 1 F | 1 F | (unchanged) |
| bcrypt / rake / dry-types / minitest | 0 | 0 | 0 | - |
| msgpack | 475 ex 13 F | 473 ex 13 F | 473 ex 13 F | (unchanged) |
| rspec-support / -expectations / -mocks | 0 / 0 / 2 F | 1 / 0 / 2 | 1 / 0 / 2 | rspec-support: EncodedString with Emacs-Mule ("\x80" counts as valid in jdruby) |
| rspec-core | timeout (rc 124, 1129 ex at kill) | timeout | timeout (both sides) | pipe_size 8192 at start, 65536 at end: not comparable |
| nio4r x3 | 112 ex 0 F | = | = | - |
| puma (68 files) | see log | as compat9 | same rows as compat9 except test_puma_server 1 F (test_request_body_wait: 702 ms < 900 ms under load 15-18) and test_integration_pumactl 2 F (control_unparsed_request in development: passed on rerun; prune_bundler 1 F as before) | pipe_size 65536 at start, 8192 at end |
| puma test_integration_ssl_session | 0 | 8 E | 8 E | no TLS session resumption in lib/openssl.rb / tls.rs (open) |
| Rails 12 components (sqlite3) | - | AS 1F, AV 12E, AP 3F/3E, AC 1E, AR 0F/2E, RT 1F, AST 1E, ATX 12E | same | identical rows (rails-suite-c10f5) |
| activerecord PostgreSQL | 0 | 0F 1E | 0F 1E (56 files, 776 runs) | range_test RubyVM::AbstractSyntaxTree (unchanged) |
| sinatra v4.2.2 own suite | 986 runs 0 F 3 E | not run | 993 runs 0 F 3 E | see below |
| bootstraptest test_ractor (tools/compat7_btest.rb) | 115/154 | 77/154 | 77/154 | Ractor isolation work not done this round |

Gate on bin5: conform 288/288 at tiers 0/1/2 and with JDRUBY_GC_STRESS=1 at tiers 1/2, stdlib
206/206, native 26/26, capi 13/13, openssl 13, gem_rails_app cold and warm fails: 0. Crash
campaign app_flow 100: 0 bad, 0 crashes (load 14).

Real test suites run this round: sinatra v4.2.2 (`tools/compat10_gem_suite.sh`, test/*_test.rb
without the integration tests, which need sinatra-contrib's runner; rack-protection/lib and
mustermann 3.1.1 on both sides): CRuby 986 runs 0 F 3 E 3 skips, jdruby 993 runs 0 F 3 E 3
skips (the same 3 errors: Minitest::Mock / stub not loaded; jdruby runs 7 more tests because
its gem home has one more template engine). With jdruby's default gem home (mustermann 4.0.1)
3 CompileTest cases differ: that is mustermann 4.0 vs 3.1 (jdruby with 3.1.1 raises the same
CompileErrors as CRuby). Not runnable on the box: sidekiq and redis-client suites (no
redis-server), rubocop's spec suite (spec_helper needs the `mcp` gem, in neither gem home),
devise's suite (needs its Rails test app bundle).

## Gem suites + Rails (compat9, 2026-12-17, final binary ~/compat9w/bin4 e56cb573, logs ~/compat9w/logs/final-4)

One frozen binary for every row (`tools/compat9_final.sh 4`; gem home ~/compat9w/gems, a copy
of compat8's; an earlier full run on bin2, logs final-2, gave the same rows except where
noted). Gate on bin4: conform 281/281 x3 tiers, stdlib 201/201, native 26/26, capi 13/13,
openssl 13, rails app fails 0 (cold + warm also on the slot build right after the version
change). Crash campaign app_flow 80 at P5: 0 bad, 0 crashes (bin2: same). bootstraptest
test_ractor.rb: CRuby 115-116/154 (varies run to run), JDRuby **77/154** (compat8 72).

Fork/pipe suites: the box's user ubuntu is over fs.pipe-user-pages-soft (~3700 pipe fds,
mostly stale puma test servers of earlier workers, list in chat 26471), so new pipes get
8 KiB (F_GETPIPE_SZ), not 64 KiB; the final records the size next to each run (puma, rspec:
8192). rspec-core's in_sub_process deadlocks on 8 KiB pipes (child blocks writing a ~13 KB
Marshal'd exception while the parent waitpids): CRuby 4.0.9 hangs the same way, so rspec-core
is only comparable on a 64 KiB run.

| gem / suite | CRuby | compat8 bin6 | **compat9 bin4** | cause of the difference |
|---|---|---|---|---|
| msgpack | 475 ex 13 F | 473 ex 16 F | 473 ex **13 F** | al3's fstring unification (26370) fixed the 3 interned-key cases |
| nokogiri | 1 F 4 E | 2 F 0 E | 2 F 0 E | (unchanged) |
| bcrypt / rake / dry-types / minitest | 0 | 0 | 0 | - |
| oj (SEED=7) | 30 F 18 E | 31 F 19 E | 31 F 19 E | (unchanged, see compat5) |
| sqlite3 | 0 F | 1 F | 1 F | TracePoint :c_call from a C-called initialize (runtime) |
| rspec-support / -expectations / -mocks | 0 / 0 / 2 F | 1 / 0 / 2 | 1 / 0 / 2 | EncodedString split (open) |
| rspec-core | 19 F at timeout (8 KiB pipes) | timeout | timeout (8 KiB pipes) | environment (pipe size), not comparable this run |
| nio4r x3 | 112 ex 0 F | = | = | - |
| puma test_puma_server | 0 | 0 | 0 | - |
| puma test_integration_cluster | 3 F 2 E (bin2 run); no summary (bin4 run) | 3 F 1 E | no summary (both runs) | the prune_bundler worker cannot resolve rake-compiler in ~/compat9w/gems (environment); not comparable this round |
| puma test_integration_ssl_session | 0 | 8 E | 8 E | lib/openssl.rb has no TLS session cache: session_new_cb never fires, ssl_client waits on its Queue |
| Rails 12 components (sqlite3) | see compat7 | AS 1F, AV 12E, AP 3F/3E, AC 1E, AR 0F/2E, RT 1F, AST 1E, ATX 12E | same, except AR 1F/2E on bin4 (0F/2E on bin2) | RubyVM-only tests as in compat8; the AR failure is secure_password_test's timing case (passes on bin2, flaky as compat8 noted) |
| activerecord PostgreSQL | 0 | 0F 1E | 0F 1E (bin2 and bin4) | range_test uses RubyVM::AbstractSyntaxTree directly (unchanged) |

Gems never run before (smoke scripts tools/compat9_smoke/<gem>.rb, `tools/compat9_smoke.sh
<jdruby>`: same output as CRuby 4.0.9 = SAME; gem home ~/compat9w/gemsx installed by CRuby's
gem): sinatra 4.2 (Rack::Test routes/params/halt/erb/404) SAME; sorbet-runtime (sig checks,
T::Struct, T::Enum, T.let/cast errors) SAME; simplecov 1.3 (line coverage of a loaded file)
SAME after the Coverage lines-array fix; rubocop 1.93 (offenses in emacs format + -a
autocorrect) SAME; redis-client 0.32 (RESP3 against an in-process fake server: no redis-server
on the box) SAME; sidekiq 8.1 (Testing fake!/inline!, drain, json) SAME; devise 5.0 (loads on
Rails, bcrypt Encryptor digest/compare, friendly_token) SAME. propshaft, importmap-rails and
turbo-rails run inside gem_rails_app (rails new with propshaft + importmap): fails 0. Their own
test suites were not run.

## Gem suites + Rails (compat8, 2026-12-17, final binary ~/compat8w/bin6, logs ~/compat8w/logs/final-6)

One frozen binary for every row (`tools/compat8_final.sh 6`; gem home ~/compat8w/gems).
Gate on it: conform 273/273 x3 tiers, stdlib 182/182, native 26/26, capi 12/12, openssl
13, rails app fails 0. Crash campaign app_flow 300 at P6: 0 bad, 0 crashes (load 25-48).

| gem / suite | CRuby | compat7 bin4 | **compat8 bin6** | cause of the difference |
|---|---|---|---|---|
| nokogiri | 1 F 4 E | 2 F 0 E | 2 F 0 E | (unchanged) |
| bcrypt / rake / dry-types / minitest | 0 | 0 | 0 | - |
| msgpack | 475 ex 13 F | 473 ex 13 F | 473 ex **16 F** | NEW, not compat8: al3's `"lit".freeze` lowering does not share the fstring table (unpacker_spec 746/765/790, chat 26366/26394) |
| oj (SEED=7) | 30 F 18 E | 31 F 19 E | 31 F 19 E | engine checks / Data via RSTRUCT_SET (see compat5) |
| sqlite3 | 0 F | 1 F | 1 F | TracePoint :c_call from a C-called initialize (runtime) |
| rspec-support / -expectations / -mocks | 0 / 0 / 2 F | 1 / 0 / 2 | 1 / 0 / 2 | EncodedString split (open) |
| rspec-core | 38 F | 34 F | **timeout** | forked child of snippet_extractor_spec "end-less method definition" (in_sub_process) never exits: it polls with the result pipes open while the parent waitpids. compat7 bin4 hangs the same way when that file runs alone (`tools/compat8_rspec_one.sh`), its full run happened to pass: open, not a compat8 regression |
| nio4r x3 | 112 ex 0 F | = | = | - |
| puma test_puma_server | 0 | 1 F | **0** | IO.pipe(binmode:) fixed; request_body_wait timing passed this run |
| puma test_integration_cluster | no summary | no summary | 3 F 1 E | runs to the end now |
| puma test_integration_ssl_session | 0 | 8 E | 8 E | open (timeouts) |
| Rails 12 components (sqlite3) | see compat7 | AS 1F, AV 12E, AP 3F/3E, AC 1E, AR 1F/2E, RT 1F, AST 1E, ATX 12E | same except **AR 0F/2E** | JDRuby-only: RubyVM (AV render_test 12E, AP exception_wrapper + render_template, AS test_case_test 1F; fail the same way on JRuby), secure_password timing (passed this run) |
| activerecord PostgreSQL | 0 | 0F 1E | 0F 1E | range_test uses RubyVM::AbstractSyntaxTree directly |

Fixed this round (each with a tests/stdlib/compat8_* or tests/lang/compat8_* case, == CRuby):
IO.write/binwrite options + open_args, crlf/cr write decorators, write("") on a read-only
file, Errno::EPIPE with signo on STDOUT (process ends by SIGPIPE when uncaught), IO#pwrite,
#advise, #pread, #set_encoding_by_bom, #each_codepoint, IO.pipe encodings/binmode,
set_encoding checks, getc/readchar for multibyte external + internal encodings, IO#reopen
(to_io, closed, position, close-on-exec, append), IO.read open_args, lineno checks; File
path functions keep the path's encoding, ASCII-incompatible path -> CompatibilityError;
Dir#fileno/Dir.fchdir/Dir#seek; IO.popen subclass/encodings/option checks, spawn checks;
sprintf %s with binary arguments, %c in non-UTF-8 formats, precision too big; IBM437
transcoder, EUC-JP JIS X 0212 encoding; String#inspect `\x{A4A2}`; String#scan's `$~` for a
String pattern; Time sub-ns in `-` and round/floor/ceil; String selector ranges, to_f
`1.e-2`, chomp on UTF-16/32, scrub! on frozen; unpack X*/@/B/H; Ractor `move: true` ->
Ractor::MovedObject. bootstraptest/test_ractor.rb: CRuby 115/154, JDRuby 72/154 (was 70).

## Gem suites + fixes (compat6, 2026-12-16, final binary ~/compat6w/bin9)

Private gem home `~/compat6w/gems` (copy of the shared home, extensions rebuilt with the
frozen binary and its headers: `tools/compat6_home.sh <frozen dir> <gem...>`); the shared
home is only read. Runners: `tools/compat6_gem.sh` / `tools/compat6_ladder.sh` (as
compat2/compat5, private home, `CRX=` extra args for the CRuby side only),
`tools/compat6_rspecmono.sh` (rspec/rspec monorepo at tag rspec-core-v3.13.7 in
~/compat6w/src/rspec: the per-repo tags are gone upstream, the monorepo tags are
`rspec-<component>-v3.13.x`), `tools/compat6_puma.sh` (puma v8.2.0 test files one by one),
`tools/compat6_rspec.sh` (one gem's rspec suite). Every fix has a test under tests/stdlib,
tests/lang, tests/openssl or tests/capi named compat6_*. Results: see the report table in the
compat6 handback (chat #reports); summary below.

| suite | CRuby 4.0.9 | JDRuby before | JDRuby (compat6) | causes fixed (test) |
|---|---|---|---|---|
| nio4r 2.7.5 | 112 ex, 0 F, 2 pending | hang (compat5) | 112 ex, 0 F, 2 pending | extension rebuilt against the new header; IO#read(n)/readpartial/read_nonblock no read-ahead (compat6_io_read_no_readahead); SSLContext min/max_version honoured, TLS reads never cross a record (openssl/compat6_tls12_idle) |
| rspec-expectations | 2456 ex, 0 F | never run | 2456 ex, 0 F | clone copies singleton prepends + ivars and re-owns singleton methods (lang/compat6_clone_singleton_included); UTF-16/32 String#inspect (compat6_inspect_utf16) |
| rspec-support / -mocks / -core | 0 / 2 / 34 F | never run | see report | `ruby -I a:b`, `--disable=gem`, `-e code -- args`, frozen singleton class checks, alias owner, vcall NameError through method_missing super, String#succ carry, IO#reopen(io) class+sync, uninitialized gvar warning, TracePoint vs stubbed Thread.current |
| puma 8.2.0 (own tests) | see report | many files failed to load | see report | Timeout = CRuby's timeout.rb + interrupt checks; gems activate after -I; SignalException exit by signal, $! in at_exit; File.write perm:; SIGPWR; OS thread names; blocking socket writes in the scheduler; OpenSSL cipher names, client certificates + auto chain |

`lib/jdruby/gems/specifications/default/` now lists 29 pure-Ruby CRuby default gems + date +
stringio (tools/compat6_default_specs.rb): bundled gems depending on them (net-ftp,
prime, ...) activate again under the new stdlib layout.

## Gem suites (compat5, 2026-12-16)

Frozen final binary: ~/jdruby/compat5-bin4 (md5 fc0ab56b, `cargo build --release -p jdruby` of
the shared tree in slot compat5, frozen by `tools/compat5_freeze.sh 4`, which also copies `shim/`).
Runner: `tools/compat5_ladder.sh <jdruby> [gem...]` (CRuby side now has its own gem dir on
GEM_PATH: the bundled test-unit/minitest were hidden before) and `tools/compat5_gems_slot.sh`
(same, slot binary, prints the JDRuby-only failures). minitest/rspec seed fixed (`SEED=7`):
oj's result depends on test order. CRuby gems added to ~/cmp1/gems: oj 3.17.8, bcrypt 3.1.22,
json 3.3.1, tilt, mustermann, rack-protection, dry-struct, minitest-stub-const.

| gem | CRuby 4.0.9 | JDRuby before | **JDRuby now** | JDRuby-only now / cause fixed |
|---|---|---|---|---|
| test-unit 3.7.5 (own suite) | 476 tests, 0 F | did not load (power_assert: RubyVM) | **476, 0 F** | lib/power_assert.rb raises LoadError (decision 25251 A); fixed on the way: `Encoding.compatible?("", Encoding)` segfault, `File.open(encoding: "bom\|utf-8")`, `Integer#/` frame in ZeroDivisionError backtraces, `$!` after a caught throw |
| rake 13.3.1 (test-unit) | 598 tests, 0 F | not run | **598, 0 F** | - |
| concurrent-ruby 1.3.8 | 2743 ex, 18 F (seeds 1, 13829) | full suite hung after Promise #flat_map | **2743 ex, 19-21 F, no hang** (seeds 1, 2, 13829) | Map in a Ractor (single Ractor, design). Hang cause: `$!` was shared by all green threads/fibers: a rescued RSpec ExpectationNotMetError leaked into the Promise thread, `flat_map { fail }` re-raised it (not a StandardError), Promise#wait never returned (fiber.rs Saved.errinfo, stdlib/compat5_errinfo_restore.rb); MutableStruct/SettableStruct initialize_copy: clone copies the singleton class before initialize_copy (kernel.rs obj_copy, stdlib/compat5_clone_singleton_before_init_copy.rb) |
| faraday 2.16.0 | 1213 ex, 129 F (env) | 120 F (5 JDRuby-only) | **1213 ex, 129 F, 0 JDRuby-only** | ssl verify_hostname=false was not honoured (tls.rs OsslVerify, tests/gems/repro/compat5_ssl_verify_hostname.rb, needs a CRuby with openssl); the 17 "without adapter" fail on both (spec state) |
| msgpack 1.8.7 | 475 ex, 13 F | not run | **473 ex, 13 F, 0 JDRuby-only** (2 examples guarded out) | IO reads used UTF-8 instead of Encoding.default_external (io.rs enc_for, stdlib/compat5_io_default_external.rb); rb_*interned_str* now the fstring (String#-@); rb_id2str kept no encoding; memsize_of typed data = slot + dsize; GzipWriter#flush(FINISH)+close wrote a 2nd final block (lib/zlib.rb, stdlib/compat5_gzip_flush_finish.rb) |
| sqlite3 2.10.2 | 417 runs, 0 F | not run | **417 runs, 2 F** (13 skips: RUBY_ENGINE checks) | fixed: rb_iv_get/rb_iv_set prefixed '@' (aggregators, 13 E), ObjectSpace.dump "struct", column/type name dedup. Open: TracePoint :c_call from C-called initialize (1 F), test_step_does_not_allocate (GC.stat allocation count, 1 F) |
| oj 3.17.8 | 798 runs, 30 F, 18 E (SEED=7) | not run | **798 runs, 31 F, 20 E** | open: Range dumped as "^u" struct (= CRuby; the test expects "^O" when RUBY_DESCRIPTION is not "ruby": engine check, 3), Data via RSTRUCT_SET (no []=, 1). Fixed: Range/Data through rb_struct_aref/size/members, Time.utc Rational usec below 1 ns (time.rs, stdlib/compat5_time_usec_rational.rb), rb_enc_str_asciionly_p false for UTF-16/32 |
| bcrypt 3.1.22 | 39 ex, 0 F | not run | **39 ex, 0 F** | - |
| dry-types 1.9.2 | 1272 ex, 0 F | not run | 1272 ex, 1 F (bin4) | Kernel#Hash TypeError text: fixed after bin4 (kernel.rs k_hash, stdlib/compat5_kernel_hash_error.rb) |
| nio4r 2.7.5 | 112 ex, 0 F | not run | **hangs** (killed) | fixed: SSLSocket#write_nonblock was a blocking write (tls.rs t_write nonblock, FdIo MSG_DONTWAIT). Open: ByteBuffer#read_from blocks in read(2) in the full suite only: `rb_io_set_nonblock` was a no-op macro (now a function in jdruby-capi misc.rs + include/ruby/io.h), but the shared gem's extension was rebuilt meanwhile by another worker's binary with the old header: not re-verified |
| nokogiri 1.19.7 | harness: clone lib needs the native gem layout | not run | 2965 runs, 3 F, 114 E (no CRuby column) | not classified |
| sinatra 4.2.2, json 3.3.1, puma 8.2.0, bootsnap 1.27.0 | harness errors on both sides (load paths of the clone) | - | - | not run successfully |

## Rails suites rerun (compat5, c5a = ~/jdruby/compat5-bin4, 2026-12-16)

`JD=~/jdruby/compat5-bin4/jdruby TMO=400 tools/gem_rails_all.sh c5a <all 12 components>`
(results ~/jdruby/rails-suite-c5a). CRuby column: `tools/compat5_rails_cruby.sh c5a` runs every
JDRuby-failing file under ~/cmp1 (after `bundle install` of tests/gems/rails_suite/Gemfile into
~/cmp1/gems: capybara & co were missing). PostgreSQL adapter files are not in the selection
(sqlite3 only, as before).

| component | F/E c4t (bin13) | **F/E c5a (bin4)** | CRuby on the same files | JDRuby-only remaining (cause) |
|---|---|---|---|---|
| activesupport | 1/1 | 1/9 | 0/0 | json/encoding_test 8 E: NEW regression of the lazy-&blk change (yj6 lane: `Kernel#__jd_outer_blk` not found on a BasicObject receiver; tests/stdlib_pending/compat5_lazy_blk_basicobject.rb, chat 25356); safe_buffer 1 E (`$~` via block.binding.eval: tests/stdlib_pending/compat5_backref_via_binding.rb, fix shape in chat 25334); test_case 1 F (RubyVM::InstructionSequence) |
| activemodel | 0/0 | 0/0 | - | - |
| activejob | 0/0 (+1) | 0/0 (+1 no summary) | no summary | exceptions_test (sneakers gem, env) |
| actionview | 1/12 | 1/12 | render 0/12, dependency_tracker 0/0 | dependency_tracker 1 F (Ripper); render_test 12 E also on CRuby |
| actionpack | 3/3 | 3/3 | render_template 0/0, exception_wrapper 1/0 | RubyVM::AbstractSyntaxTree / error_highlight spot (c) |
| actionmailer | 0/0 | 0/0 | - | - |
| actioncable | 0/1 | 0/1 | 0/1 | javascript_package (yarn, env, same on CRuby) |
| activerecord | 1/4 | **0/2** | 0/1 + 0/1 | none: connection_pool 2 E fixed (sched.rs sched_join: abort_on_exception exception raised twice; stdlib/compat5_abort_on_exception_join.rb); reload_models + registration fail on CRuby too in this harness (NO_FORK) |
| railties | 1/0 | 1/0 (+1 timeout) | plugin_generator 7/2, plugin_test_runner 0/11 | none beyond CRuby's own failures (plugin_test_runner times out on JDRuby, errors on CRuby) |
| activestorage | 0/1 | 0/1 | 0/1 | javascript_package (env) |
| actiontext | not run | 0/92 | CRuby harness: bundle misses gems (no summary) | fixed after bin4: dup of a dup'ed C typed-data object (jdruby-capi data.rs CData.klass: "can't dup Nokogiri::HTML5::Document", 60+ E) and rb_enc_str_buf_cat kept BINARY (nokogiri html_standard_serialize, 12 E): content/plain_text/attachment/model tests 0 E on the slot binary; left: javascript_importmap_tags missing (importmap-rails not in the suite bundle, env), system tests (selenium/Chrome, env) |
| actionmailbox | not run | 0/0 | - | - |

## Gem suites (compat3, 2026-12-16)

Runner: `tools/compat3_ladder.sh <frozen jdruby> [gem...]` (logs `$GEMLOG`, default
~/jdruby/compat3-gems): it copies `tools/gem_suite_compat2.sh` into the log dir first (slot
re-uploads replace tools/ mid-run), uses the frozen binary's `lib/` (`ROOT_LIB`), and adds
per-gem harness fixes: `-rbundler` for tzinfo (its test_utils refuses to run without
Bundler), `-rbundler/setup` for i18n (Gemfile pins minitest 5), the split lib dirs of
concurrent-ruby. Installed into BOTH ~/cmp1/gems and ~/jdruby/gems-test/home: minitest-mock,
minitest 5.27.0, minitest-reporters, dry-types 1.9.2 (+deps), ice_nine, timecop; into
~/cmp1/gems only (jdruby's home had them): tzinfo-data 1.2026.6, faraday-net_http 3.5.0,
pry; into ~/jdruby/gems-test/home only: ruby2_keywords.

| gem | CRuby 4.0.9 | jdruby before (compat2) | jdruby now (compat3-bin9; mail, faraday: bin12) | cause of the JDRuby-only failures (fixed: test) |
|---|---|---|---|---|
| thor 1.5.0 | 910 ex, 0 F | did not load | **910 ex, 0 F** | rspec-mocks lost FileUtils.chmod_R: `module_function :x` singleton copy had the module as owner (lang/compat3_module_function_owner.rb); Kernel#open dispatched a redefinable File.open (stdlib/compat3_fileutils_open_time.rb) |
| tzinfo 2.0.6 | 1825 runs, 4 F, 22 E | did not load | **1825 runs, 4 F, 22 E** (identical) | Time subclass `+`/`-`/round returned the subclass (compat3_fileutils_open_time.rb); remaining 4 F + 22 E fail on CRuby too |
| zeitwerk 2.8.3 | 528 tests, 0 F | did not load | **528 tests, 2 F** (bin6: 7 F; with `#:` checks on: +17 E) | RBS `#:` signatures were enforced in gem code (cg26: now opt-in `# jdruby: typed`); `$LOADED_FEATURES` got a file before it ran (stdlib/compat3_loaded_features_order.rb); a lexical-scope autoload that does not define the constant ended the lookup (core/module/autoload_spec +5). Open: realpath vs expanded path in `$LOADED_FEATURES` (stdlib_pending/compat3_require_symlink.rb), private constant via zeitwerk |
| mail 2.9.1 | 1837 ex, 0 F | 1837 ex, 28 F | **1837 ex, 0 F** (bin9: 2 F) | unpack('M') soft break `=\r\n` (compat3_pack_m.rb); regexp on ISO-8859-*/Windows-125x strings stopped after a high byte (compat3_regex_latin1.rb); `""`+UTF-16/32/ISO-2022-JP encoding negotiation (compat3_gsub_result_enc.rb); unpack('u') did not stop at `end` (compat3_unpack_u.rb); ASCII regexp on Windows-31J matched half characters (compat3_regex_sjis_subject.rb) |
| faraday 2.16.0 | 1213 ex, 130 F (env: proxy/SSL/net) | did not load | **1213 ex, 120 F, 0 JDRuby-only** (bin9: 134 F, 4 JDRuby-only; one Rust panic fixed) | string class_eval/module_eval/instance_eval did not see the caller's locals (lang/compat3_class_eval_string_locals.rb); gsub zero-width step past a broken trailing char panicked (compat3_regex_wide_string.rb); Shift_JIS escape (compat3_regex_sjis_subject.rb) |
| i18n 1.15.2 | 1607 runs, 0 F | did not load | does not start | environment: ~/jdruby/stdlib-4.0 has the bundled gems flattened in (minitest 6 plugins are found next to the activated minitest 5): repro tests/gems/repro/compat3_i18n_run.sh, question to main (chat 25081) |
| dry-struct 1.8.1 | 233 ex, 1 F | did not load | hangs (killed at 900 s) | WeakRef never died (ObjectSpace::WeakMap was a strong Hash: fixed, compat3_weakmap.rb); anonymous classes are never collected (compile_spec loops): GC/runtime, chat 25088 |
| concurrent-ruby 1.3.8 | 2743 ex, 18 F, 13 pending | did not load | full suite killed at 900 s; per file (tests/gems/repro/compat3_concurrent_each.sh, 60 s each): 76 of 82 files exit 0 | synchronization_spec hangs: no time slice in tiers 0/1 for a thread spinning in a block loop (tests/gems/repro/compat3_tight_loop_preempt.rb, chat 25108, interp owners); monotonic_time unknown unit (fixed: compat3_dup_clock_units.rb); Map in a Ractor 1 F, Mutable/SettableStruct synchronize mock 2 F, lock_local_var / channel integration not classified |

## Gem suites (compat4, 2026-12-16)

Runners: `tools/compat3_ladder.sh` (gems above) and `tools/compat4_ladder.sh` (new gems) on frozen
binaries made by `tools/compat4_freeze_run.sh N [spec-tag]` (~/jdruby/compat4-binN: binary + lib +
tools + tests + include; gate = `tools/compat4_gate.sh`, run inside the frozen dir; the crash
campaign writes to `$D/campaign`, not the shared ~/jdruby/campaign/app_flow, which two
concurrent campaigns had wiped for each other). One Rails test file:
`tools/compat4_rails_one.sh <jdruby|ruby> <component> <file> [args]` (`PRE=-r...` for jdruby).

| gem | CRuby 4.0.9 | jdruby before (compat3) | jdruby now (compat4) | cause fixed (test) |
|---|---|---|---|---|
| dry-struct 1.8.1 | 233 ex, 1 F | hangs (900 s) | **233 ex, 1 F** (bin5, bin7) | anonymous classes never collected: the superclass's `subclasses` list was traced strongly; now weak (runtime class.rs registry of ClassData + weak callback, obj.rs fin_class, vm.rs bootstrap) (stdlib/compat4_weakref_class.rb, also GC_STRESS+VERIFY) |
| i18n 1.15.2 | 1607 runs, 0 F | does not start | **1607 runs, 0 F** under the new stdlib layout (bind mount, see below) | bundled gems installed as gems (tools/stdlib_sync.sh, lib/rubygems/defaults/operating_system.rb); eval of a non-UTF-8 String uses its encoding as source encoding (core kernel.rs eval_string; stdlib/compat4_eval_source_encoding.rb) |
| zeitwerk 2.8.3 | 528 tests, 0 F | 2 F | **528 tests, 0 F** (bin5) | a constant made private by its autoload: qualified reference raises (entry.rs const_get_from_slow; stdlib/compat4_autoload_private.rb); `$LOADED_FEATURES` keeps the expanded path of absolute/`./` requires, realpath stays the dedup key (entry.rs shown_path/load_feature_as/SHOWN), `canon` caches directory realpaths only for installed dirs (stale after rm_rf + symlink re-create) (stdlib/compat4_require_symlink.rb) |
| thor 1.5.0, mail 2.9.1 | 910/0, 1837/0 | same | **same** (bin5) | - |
| ruby-vips 2.3.0 (+ libvips 8.15) | 123 ex, 0 F | 117/117 + 6 aborts | **123 ex, 0 F** | callbacks from libvips worker threads: jdruby-native lib.rs `foreign` (a foreign OS thread borrows the VM while the VM thread is in a `blocking: true` call; GC-registered for the duration) (tests/native/12_foreign_thread.rb + compat4_foreign_cb.c) |
| concurrent-ruby 1.3.8 | 2743 ex, 18 F, 13 pending (2 min 49 s) | full suite killed at 900 s | **full suite still hangs** (bin7 at 900 s, bin9 at 3000 s): always after `Concurrent::Promise #flat_map` (~2770 output lines, seed-independent), the VM thread idle in the scheduler's poll(2) with every green thread blocked; promise_spec alone passes (160/0, seeds 1, 2, 13829) | time slice: timer thread sets ThreadHead::interrupt bit 1 every 100 ms, polled at loop back edges and block yields (sched.rs, entry.rs jd_rt_poll, call.rs yield_) (lang/compat4_tight_loop_preempt.rb); Mutex ownership per Fiber (conc.rs; stdlib/compat4_mutex_per_fiber.rb: lock_local_var_spec) |
| rack 3.2.9 | 1213 runs, 0 F, 1 E | never run | **1213 runs, 0 F, 1 E** (identical) | - |
| rack-test 2.2.0 | 290 runs, 0 F | never run | 290 runs, 1 F (bin9); fixed after bin9, single test passes | ObjectSpace.define_finalizer/undefine_finalizer were no-ops: real finalizers (core misc.rs `fin`: weak table + weak callback, procs run after GC.start and at exit after at_exit handlers) (stdlib/compat4_finalizer.rb, compat4_tempfile_gc.rb, also GC_STRESS+VERIFY; core/objectspace/define_finalizer_spec 11 F -> 7 F) |
| tzinfo 2.0.6, faraday 2.16.0 | 1825/4 F/22 E; 1213/130 F | same; 120 F | tzinfo identical; faraday 118 F (bin9, 0 JDRuby-only) | - |
| rspec-core/-expectations/-mocks | - | - | not run: the old per-repo tags (v3.13.x) are gone upstream (rspec moved to a monorepo); harness entries in tools/compat4_ladder.sh need the monorepo | - |

Per-file concurrent-ruby (bin5, 60 s each, tests/gems/repro/compat3_concurrent_each.sh): 76 of 81
files exit 0; non-zero: lock_local_var (fixed since), channel/integration 18 F, map 1 F,
mutable_struct 1 F, settable_struct 1 F (not classified).

Stdlib layout (task: bundled gems flattened into ~/jdruby/stdlib-4.0): the new
`tools/stdlib_sync.sh` installs the bundled gems without a C extension under
`<stdlib>/gems/4.0.0/{gems,specifications}` and lib/rubygems/defaults/operating_system.rb puts
that dir on `Gem.default_path`; a plain `require "minitest"` then boots RubyGems lazily and
activates the gem, and a Gemfile pinning another minitest/rake/test-unit wins. Synced to
~/jdruby/stdlib-4.0c4 and tested through `tools/compat4_newstd.sh` (private mount namespace
binding it over ~/jdruby/stdlib-4.0). The shared ~/jdruby/stdlib-4.0 is NOT switched yet
(waits for main, chat 25138). test-unit does not load in either layout: power_assert needs
`RubyVM::InstructionSequence.compile` (JDRuby has no RubyVM; main's call).

Other fixes found on the way (tests == CRuby): eval backtrace labels = the caller's label, no
`in '?'` frame for string instance_eval/class_eval (runtime exc.rs; stdlib/compat4_eval_backtrace_label.rb);
String#split(//) per character in Windows-31J/EUC-JP (string.rs; stdlib/compat4_split_mbc.rb);
String#-@ keeps the encoding of 7-bit strings and rb_str_conv_enc re-tags 7-bit strings as
CRuby (string.rs, jdruby-capi string.rs; stdlib/compat4_fstring_encoding.rb: activerecord
base_test 196/0 == CRuby, was respect_internal_encoding 1 F); IO#external_encoding /
internal_encoding / set_encoding per rb_io_ext_int_to_encs (io.rs; stdlib/compat4_io_encodings.rb:
core/io/set_encoding_spec 40 F + 3 E -> 8 F + 2 E, internal_encoding_spec 0 F); Time.new /
Time.utc / Time.local keep a Rational or Float second exactly (time.rs from_civil; date_core's
DateTime#to_time: activesupport time_travel_test 1 F -> 0 F; stdlib/compat4_time_new_rational_sec.rb).

Time slice and loading: no time-slice switch while any require/autoload runs (sched.rs
sched_tick_slow: `autoloads_active() || features_loading()`): with preemption on, app_flow under
load had 2 of 80 runs where a second puma thread got NameError for an autoloaded ActiveRecord
constant (bin12); loads switch only where they block, as before the time slice.

Rails silent files (c3r): activesupport testing/event_reporter_assertions_test and actionpack
journey/nodes/symbol_test print no summary on CRuby either (identical); activejob
cases/exceptions_test fails to load on CRuby too (sneakers gem not installed: env).
activerecord connection_pool_test: 1 F + 1 E remain (JDRuby only): a ThreadError raised and
rescued in test_connection_pool_stat's thread resurfaces in a later test of the same minitest
worker thread without any :raise event (stale pending exception; debug helper
tests/gems/repro/compat4_cp_debug.rb; not reproduced standalone in
stdlib/compat4_thread_exc_after_join.rb).

## Rails suites rerun (compat4, c4t = ~/jdruby/compat4-bin13, 2026-12-16)

`JD=~/jdruby/compat4-bin13/jdruby tools/gem_rails_all.sh c4t` (results ~/jdruby/rails-suite-c4t;
box load ~45 during the run). bin13 = final bin15 minus the const_get_lexical autoload-race fix
and the O(1) define_finalizer (activerecord secure_password_test, a timing test, failed on bin13
because define_finalizer searched its whole table: 10/0 on the slot binary with the fix, twice).

| component | F/E c3r | F/E c4r (bin9) | **F/E c4t (bin13)** | remaining (a env / b JDRuby / c CRuby internals) |
|---|---|---|---|---|
| activesupport | 5/2 (+1 no summary) | 3/1 | **1/1** (+1 no summary, same on CRuby) | c: test_case 1 F; b: safe_buffer 1 E (`$~` through a block's binding). Fixed: time_with_zone/duration (compat3), descendants_tracker (classes now collectable), time_travel (Time.new Rational sec); evented_file_update_checker test_can_be_garbage_collected failed in c4r and passes in c4t (cause not investigated; bin13 adds finalizers) |
| activemodel | 0/0 | 0/0 | **0/0** | - |
| activejob | 0/0 (+1) | 0/0 (+1) | **0/0** (+1 no summary: exceptions_test, sneakers gem missing, same on CRuby) | a |
| actionview | 1/12 | 1/12 | **1/12** | c: render_test 12 E (RubyVM::AbstractSyntaxTree), dependency_tracker 1 F (Ripper) |
| actionpack | 5/4 (+1) | 3/3 | **3/3** (+1 no summary, same on CRuby) | c: exception_wrapper 2 F + 3 E, render_template 1 F (AST / spot). Fixed: debug_exceptions 3 F (cg27: SyntaxError backtrace_locations) |
| actionmailer | 0/0 | 0/0 | **0/0** | - |
| actioncable | 0/1 | 0/1 | **0/1** | a: javascript_package (no yarn) |
| activerecord | 0/5 | 0/4 | **1/4** (secure_password: fixed in bin15) | b: connection_pool 2 E (a ThreadError rescued in one test resurfaces later in the same worker thread); a: reload_models + registration (NO_FORK). Fixed: base respect_internal_encoding (String#-@ per encoding, rb_str_conv_enc) |
| railties | 1/0 | 1/0 | **1/0** | c: plugin shebang |
| activestorage | 0/1 | 0/1 | **0/1** | a: javascript_package (no yarn) |
| **total** | **12/25** (3 silent) | **8/22** | **7/22** (6/22 with bin15's secure_password fix) | |

## Rails suites rerun (compat3, c3r = ~/jdruby/compat3-bin10, 2026-12-16)

`JD=~/jdruby/compat3-bin10/jdruby tools/gem_rails_all.sh c3r` (private Rails copy in
~/jdruby/snap-c3r, results ~/jdruby/rails-suite-c3r). Ran while other jobs loaded the box.

| component | F/E c1d | **F/E c3r** | remaining, by class (a env / b JDRuby / c CRuby internals) |
|---|---|---|---|
| activesupport | 12/1 | **5/2** (+1 file no summary) | b: time_with_zone 2 F (to_r Integer, Float sub-ns) and duration 1 E: FIXED after c3r (time.rs, run1: 0 F / 0 E); b: descendants_tracker + evented_file_update_checker 2 F (GC does not collect classes, chat 25088); b: safe_buffer 1 E ($~ through a block's binding); c: test_case 1 F (+3 skips); event_reporter_assertions_test no summary (not investigated) |
| activemodel | 0/0 | **0/0** | - |
| activejob | 0/0 | **0/0** (+1 file no summary: exceptions_test, not investigated) | - |
| actionview | 3/12 | **1/12** | Shift_JIS 2 F fixed (since compat1); c: render_test 12 E (RubyVM::AbstractSyntaxTree); b: dependency_tracker 1 F (Ripper) |
| actionpack | 3/3 | **5/4** (+1 no summary: journey symbol_test) | b, NEW: debug_exceptions 3 F = eval SyntaxError has backtrace_locations nil since cg26's driver.rs raise_syntax_error (regression from compat2-bin5: 0 F; chat 25109); c: exception_wrapper 4 E + 1 F, render_template 1 F (AST / spot) |
| actionmailer | 0/0 | **0/0** | - |
| actioncable | 0/1 | **0/1** | a: javascript_package (no yarn) |
| activerecord | 1/2 | **0/5** | base respect_internal_encoding: was 1 F, c3r 1 E (Regexp.union of EUC-JP strings: FIXED after c3r, regexp.rs), now 1 F again (sqlite3 column names not converted to default_internal for some columns); b: connection_pool 2 E (also on compat2-bin5: thread ownership/timeout, not mine); a: reload_models + registration 2 E (NO_FORK harness) |
| railties | 2/0 | **1/0** | c: plugin shebang 1 F |
| activestorage | 0/1 | **0/1** | a: javascript_package (no yarn) |
| **total** | **21/20** | **12/25** (3 files without summary) | after c3r (single-file runs on the slot binary): AS time_with_zone 0 F, duration 0 E, AR base 1 F (was 1 E) |

## Gem suites (compat2, 2026-12-16)

Runner: `tools/gem_suite_compat2.sh <name> <git url> <tag> <minitest|rspec> [glob] [-I dirs]`
(clone once into ~/jdruby/ext/<name>, private copy per run, CRuby 4.0.9 ~/cmp1 vs jdruby;
logs ~/jdruby/compat2-gems); batch `tools/compat2_ladder.sh <frozen jdruby>`.
Installed by compat2 into BOTH ~/cmp1/gems and ~/jdruby/gems-test/home (pure Ruby, with
~/cmp1/ruby/bin/gem): minitest-focus, simplecov (+docile, simplecov-html,
simplecov_json_formatter), warning, rspec-benchmark (+deps), mocha 2.1.0 and latest,
test_declarative, webmock (+addressable, crack, hashdiff), dry-monads, minitest-proveit,
coveralls_reborn (+deps).

| gem | CRuby 4.0.9 | jdruby | note |
|---|---|---|---|
| mail 2.9.1 | 1837 examples, 0 failures | bin3: did not load (net/imap Regexp.union of /n regexps); **bin5: 1837 examples, 28 failures** | load fixed (regexp.rs re_fixed, union, BINARY to_s/source); 28 F not classified |
| zeitwerk, tzinfo, i18n, thor, dry-struct, faraday, concurrent-ruby | do not load on either side | same | missing dev deps (installed since) / bundler-only harness (tzinfo, i18n) / extra -I (concurrent-ruby-edge); not rerun |

## Rails suites + ladder (compat1, 2026-12-15 late)

Environment changes on the box (apt, by compat1): ffmpeg, poppler-utils, mupdf-tools,
libvips-dev + libvips-tools, sqlite3. Harness changes: `tools/gem_rails_all.sh` copies the
Rails checkout into the snapshot (`snap-<tag>/rails`): two runs on one checkout share sqlite
files and railties tmp (that is what corrupted std14f and compat1's first run c1as: AR
199/1058 "database is locked", "Couldn't find"); novips.rb is only loaded when libvips is
absent; `tools/gem_rails_suite.sh` puts a `ruby` -> jdruby link first on PATH (railties runs
`exe/rails`, shebang `ruby`; the box's `ruby` is the system 3.2); rails_suite/Gemfile gets
`rubocop` + `rubocop-rails-omakase` (upstream group :rubocop; generated apps' bin/rubocop
needs it in the bundle).

Later additions (compat1): PostgreSQL 16 + libpq-dev (role `ubuntu`, databases
activerecord_unittest and activerecord_unittest2), gems pg 1.7.1, google-cloud-storage 1.63.1
(+ deps), minitest-global_expectations in the gem test home; rails_suite/Gemfile has `pg` and
`google-cloud-storage` as upstream does.

Runs (`tools/gem_rails_all.sh <tag>`, one component at a time, private Rails copy): c1b =
~/jdruby/compat1-bin/jdruby (vips fix, before the Gemfile/PATH/pg changes); **c1d =
~/jdruby/compat1-bin5/jdruby, final** (all fixes below except print/ENV/Fiber#inspect/waitpid,
which landed after it and do not touch these suites' failures).

| component | F/E start (task brief) | F/E std14e | F/E c1b | **F/E c1d** | remaining in c1d, by class (a env / b JDRuby / c CRuby internals) |
|---|---|---|---|---|---|
| activesupport | 17/3 | 13/1 | 12/1 | **12/1** | b: backtrace_cleaner 8 F (call frame line = receiver's first line instead of the message's line: cg24, tests/gems/repro/compat1_call_line_multiline_recv.rb); b: time_with_zone xmlschema(12) 1 F (Time keeps whole ns, CRuby a Rational sub-ns part: time.rs design, not done); b: descendants_tracker + evented_file_update_checker 2 F (objects not collected by GC.start: rt); b: safe_buffer 1 E (`$~` set through a block's binding: cg); c: test_case nested assertions 1 F (RubyVM::InstructionSequence); b: parallelization_test timeout, no summary (forked child keeps the parent's green threads alive: its DRb.stop_service unlinks the parent's socket; obj2 asked for sched_after_fork, tests/gems/repro/compat1_fork_threads_dead.rb) |
| activemodel | 0/0 | 0/0 | - | **0/0** | - |
| activejob | 0/0 | 0/0 | - | **0/0** | - |
| actionview | 3/12 | 3/12 | 3/12 | **3/12** | c: render_test 12 E (RubyVM::AbstractSyntaxTree in Template#spot); b: Shift_JIS 2 F (valid_encoding? too lenient for Shift_JIS: string.rs, obj2, tests/gems/repro/compat1_sjis_valid.rb); b: dependency_tracker 1 F (Ripper not implemented) |
| actionpack | 5/5 | 3/3 | 3/3 | **3/3** | c: exception_wrapper 2 E + 1 F, render_template excerpt 1 F (RubyVM::AbstractSyntaxTree / error_highlight spot); b: exception_wrapper line 0 1 E (`class_eval src, file, 0` reported as line 1: cg); b: nil_backtrace_locations 1 F (eval SyntaxError must have backtrace_locations nil: driver.rs, cg24/cg25, tests/gems/repro/compat1_eval_syntaxerror_locations.rb) |
| actionmailer | 0/0 | 0/0 | - | **0/0** | - |
| actioncable | 8/14 | 0/14 | 0/14 | **0/1** | a: javascript_package 1 E (no yarn). The 13 postgresql adapter E pass now (PostgreSQL + pg + C-API rb_io_wait) |
| activerecord | 7/41 | 2/5 | 1/3 | **1/2** | b: base respect_internal_encoding 1 F (C API models only UTF-8/US-ASCII/BINARY: capi string.rs); a: reload_models + registration 2 E (NO_FORK=1 harness; pass with fork) |
| railties | 17/1 | 6/1 | 6/1 | **2/0** | c: plugin shebang 1 F (`#!/usr/bin/env jdruby` from RbConfig ruby_install_name); b: plugin_test_runner -w 1 F (verbose parse warnings never printed: lower lib.rs:218, cg24, tests/gems/repro/compat1_verbose_parse_warnings.sh). Fixed: bin/rubocop 2 F (rubocop in the bundle + Marshal.load(io) stream fix for rubocop's parallel mode), "new --help inside an app" (ruby on PATH), app:update -d postgresql 1 E (pg) |
| activestorage | 33/83 | 32/83 | 0/6 | **0/1** | a: javascript_package 1 E (no yarn) |
| **total** | **90/159** | 59/119 | - | **21/20** | of these 41: b (JDRuby) 19 (AS 12, AV 3, AP 2, AR 1, RT 1; plus the parallelization_test file that times out without a summary), c 18 (AS 1, AV 12, AP 4, RT 1), a 4 (AC 1, AR 2, AST 1) |

activestorage went from 115 to 1 and actioncable from 14 to 1 by installing the tools /
PostgreSQL and fixing jdruby-native (ruby-vips) and the C-API waits. Zero (b) in
activesupport/actionview/actionpack is NOT reached: every remaining (b) there is in another
owner's area (cg24/cg25 lowering + driver, obj2 runtime/string.rs, rt GC) or the Time design.

Gem ladder additions:

| gem | version | result | notes |
|---|---|---|---|
| ruby-vips + libvips 8.15 | 2.3.0 | **own suite 117/117 == CRuby** (`tools/gem_vips_spec.sh`); 6 of 123 abort | before: every `Vips::Image` call failed (Native.read_field nil). Fixed: struct-pointer callback args/returns built with cls.new(ptr) (jdruby-native ptr.rs `box_typed`), ffi `Pointer.new(type, addr)` + `type_size`, `FFI::Type::*` real type objects (POINTER.size 8; was Symbol#size 7 -> misaligned char** walk -> SEGV), `Pointer.new(ptr)` keeps the size, ffi's get_/put_/read_/write_ and *_array_of_* accessors for every scalar type. The 6: SourceCustom/TargetCustom callbacks invoked from a libvips worker thread (JDGC "allocation from a thread that is not registered"; tests/gems/repro/compat1_vips_foreign_thread_cb.rb, asked main/obj2/rt20) |
| ffi surface vs real ffi | 1.17 | tests/native/11_ffi_compat.rb expected = output of the real ffi gem on CRuby 4.0.9 | qsort with Struct.ptr comparator, Type objects, typed accessors, char** walk |
| rack | 3.2.9 | **own suite 1213 runs: jdruby 1 F / 1 E, CRuby 0 F / 1 E** (`tools/compat1_rack_files.sh`, one process per spec file; clone ~/jdruby/ext/rack at v3.2.9; needs minitest-global_expectations) | the common E: spec_utils cookie key (test passes an Array to assert_raises, fails on CRuby too). Remaining F: method_override invalid UTF-8 (String#upcase must raise "input string invalid": string.rs, obj2, tests/gems/repro/compat1_casemap_invalid.rb). Fixed for it: zlib streaming (deflater), FIFO writes from a thread (multipart hang), File#chown (sendfile 4 E) |
| pg | 1.7.1 (libpq 16) | connect/exec/LISTEN-NOTIFY across threads == CRuby (tests/gems/repro/compat1_pg_connect.rb, compat1_pg_notify_threads.rb) | IO::WRITABLE + IO#wait(events, timeout); C-API rb_io_wait & co. wait in the scheduler |
| parallel (process mode) | 2.3.0 | MATCH (tests/gems/repro/compat1_parallel_fork.rb) | Marshal.load(io) read the whole stream: worker deadlock; rubocop's default parallel run hung |

## Gem ladder (std12, 2026-12-15)

`tools/gem_ladder.sh std12 ...` (installs latest from rubygems.org into the shared home) then
`NOINSTALL=1 tools/gemtest.sh <gem>` re-runs; reference = ~/jdruby/ref/bin/ruby (CRuby 4.0,
no psych, no nokogiri/sqlite3 extension). NOTE: never run the ladder while a Rails suite runs
from the same gem home: the nokogiri reinstall made the first std12a run lose nokogiri
("extensions are not built") and every Rails file failed to load.

| gem | version | result | notes / reduction |
|---|---|---|---|
| devise | 5.0.4 | jd ok, ref cannot load rails (ref env) | load + model smoke prints the expected values under jdruby |
| sidekiq | 8.1.8 | MATCH | Testing fake!/inline! |
| sinatra + rack-test | latest | MATCH / MATCH | |
| rspec (core+expectations) | 3.13.x | **MATCH** (was DIFF) | rspec-support Source#ast -> lib/ripper.rb mixed stdlib prism.rb with the prism-2.3.0 gem (Prism::Source.for ArgumentError); fixed by the default-gem spec lib/jdruby/gems/specifications/default/prism-1.8.2.gemspec + lib/ripper.rb loading the translation layer from the loaded prism copy; smoke tests/gems/rspec.rb lacked `require "stringio"` (ref failed too) |
| rake | 13.4.2 | MATCH | |
| minitest | 6.1.0 | MATCH | |
| thor | 1.5.0 | MATCH | |
| faraday | latest | MATCH | |
| webmock (+ faraday, net/http) | 5.1.0 | MATCH | new smoke tests/gems/webmock.rb |
| graphql | latest | MATCH | |
| dry-struct + dry-validation | 1.8.1 + 1.12.0 | jd correct; ref cannot (dry-schema loads its YAML messages, ref has no psych) | new smoke tests/gems/dry-validation.rb; dry-struct part (coercion, Struct::Error message) identical up to the point the ref stops |
| hanami-router | 3.0.2 | MATCH | new smoke tests/gems/hanami-router.rb (root, params, splat, redirect, path helper) |
| nokogiri | 1.19.7 | jd ok; ref has no built extension | |
| oj / msgpack | latest | MATCH / MATCH | |
| prawn | 2.5.0 | **MATCH** (PDF size + SHA-256 equal) | the Windows-1252 Regexp fix holds |
| rubocop on lib/ | 1.93.0 | finishes: 6.3 s wall, 499 MB RSS, 1163 offenses in 30 files | the earlier ">300 s" is not reproduced (no hang); ref cannot run rubocop (no psych), so offenses are not compared |
| puma under load | 8.2.0 | MATCH default tier (0.6 s) and JDRUBY_TIER=2 (13.4 s vs 0.6 s: LLVM compile cost, sent to cg16) | tests/gems/puma_load.rb: 800/800 keep-alive, 50/50 fresh |

## Rails suites (std14, 2026-12-15)

Runs (all `tools/gem_rails_all.sh <tag>` on the box, one process per file, 300 s per file):
std14a = first attempt on the shared tree of ~19:10: aborted, ~40% of all activesupport files
died with SIGSEGV (rt17's lazy unaging, fixed by rt17 at 19:20; run deleted). std14b = shared
tree of ~19:40 (before any std14 fix). std14c = after the first fixes, but its tree had cg22's
new lazy lowering, which broke files that chdir (AV digestor 41 E, railties 38 E; fixed by
cg22 in driver.rs relower_for). std14d = aborted after actioncable (superseded). std14e =
binary ~/jdruby/std14-final/bin/jdruby (all fixes up to the ENV.to_hash one). std14f = final
binary ~/jdruby/std14-final2/bin/jdruby (also glob, signals, Hash#dup/replace, popen close);
only its rows up to actioncable are valid (AS 12/1, AM 0/0, AJ 0/0, AV 3/12, AP 3/3, AMail 0/0,
AC 0/14): activerecord/railties/activestorage ran concurrently with compat1's c1as on the same
Rails checkout (shared sqlite files) and after libvips was installed (see compat1 section).

Harness changes (Rails files untouched):
- activerecord glob = upstream `rake test:sqlite3` selection (activerecord/Rakefile:154: every
  `test/cases/**` file except `adapters/` and `encryption/performance`, plus
  `adapters/sqlite3/**`). The old glob also ran adapters/mysql2, trilogy and postgresql files
  under sqlite3 (36 E + 4 F that upstream never runs): std13b's 7/41 is 3/5 on the same binary.
- actioncable: `tests/gems/rails_suite/cable_gems.rb` activates websocket-driver 0.8.0 (the
  version upstream's Gemfile.lock pins; installed into the shared gem home). 0.9.2 rejects the
  handshake of the tests' Rack::MockRequest connections (no Sec-WebSocket-Version), so
  channel/stream 3 F, connection/stream 2 F, base 2 F, authorization 1 F and the
  client_socket_test timeout fail on any Ruby with 0.9.2.
- tests/gems/rails_suite/Gemfile: `redis` (upstream has it; cache_store_setting_test 2 E) and
  the websocket-driver pin. redis_cache_store_test now loads and skips (no server).
- Nothing was installed system-wide: ffmpeg, poppler-utils, mupdf-tools, libvips, sqlite3 and
  redis-server are available as apt packages on the box, but installing them was asked of
  main (chat 24352/24371) and not answered, so those rows stay environment.

| component | F/E std13b | F/E std14b (new AR glob) | F/E std14e |
|---|---|---|---|
| activesupport | 17/3 | 15/3 | 13/1 |
| activemodel | 0/0 | 0/0 | 0/0 |
| activejob | 0/0 | 0/0 | 0/0 |
| actionview | 3/12 | 3/12 | 3/12 |
| actionpack | 5/5 | 3/3 | 3/3 |
| actionmailer | 0/0 | 0/0 | 0/0 |
| actioncable | 8/14 | 8/14 | 0/14 |
| activerecord sqlite3 | 7/41 (old glob) | 3/5 | 2/5 |
| railties generators | 17/1 | 17/1 | 6/1 |
| activestorage | 33/83 | 33/83 | 32/83 |
| **total** | **90/159 = 249** | **82/121 = 203** | **59/119 = 178** |

std14f (final binary) was still running at hand-over (~/jdruby/rails-suite-std14f/totals.txt on
the box); its first 7 components equal std14e except activesupport 12/1. Note: compat1 installed
libvips/ffmpeg/poppler/mupdf on the box while std14f ran, so its activestorage row is not
comparable.

Fixed this round (each with a test whose output matches the reference CRuby 4.0.9):

| root cause | Rails F/E | where | test |
|---|---|---|---|
| Thread#status was "run" for a killed thread running its ensure (CRuby "aborting"; AR rolls back on it) | AR 1 (transactions rollback_when_thread_killed) | jdruby-core conc.rs `t_status_v` | tests/lang/05_exceptions/std14_thread_status_aborting.rb |
| String#== asked only the method table for #to_str, not a Ruby-level respond_to? (AS DeprecatedConstantProxy) | AS 1 (deprecation) | string.rs `s_eq` + `rb_respond_to` | tests/lang/00_basics/std14_string_eq_to_str_proxy.rb |
| Local Time offset computed at read time: Time.local in `with_env_tz` read after TZ was restored gave the new zone (CRuby fixes the fields at creation / first use) | AS 1 (time_with_zone to_time) | time.rs `TimeData::loc`, `fix_local` | tests/lang/17_ruby4/std14_env_tz_runtime.rb |
| String#grapheme_clusters: own simplified rules (no Indic marks, no GB9c conjuncts) | AS 1 (multibyte grapheme length, seen in std13b) | string.rs `s_graphemes` (Oniguruma \X + GB9c) | tests/lang/00_basics/std14_grapheme_indic.rb |
| File.expand_path/join/basename/... accepted a NUL byte (CRuby ArgumentError) | AST 1 (disk_service null byte) | io.rs `path_arg` | tests/stdlib/std14_expand_path_nul.rb |
| ENV.replace/update/merge!/clear/delete_if/select!/... changed only the ENV Hash, not the process environment (children kept the old env; Bundler.with_unbundled_env uses ENV.replace) | railties (see below) | misc.rs `env_sync` | tests/stdlib/std14_env_replace_child.rb |
| Method#arity ignored optional keywords (`def m(a, k: nil)` gave 1, CRuby -2), so deprecation warnings never got `category:` | - (cg22 report) | proc_.rs `me_arity`, kernel.rs `warn_deprecated` | tests/lang/02_methods/std14_arity_optional_kw.rb, tests/lang/00_basics/std14_chilled_warn_category.rb |
| Hash#transform_keys! built a new hash: `break` left the receiver untouched (rt18 report, ruby/spec) | - | hash.rs `h_transform_keys_bang` | tests/lang/09_hash/std14_transform_keys_bang.rb |
| ENV.to_hash returned ENV itself: Bundler.with_env (`backup = ENV.to_hash; ENV.replace(env); ...; ENV.replace(backup)`) lost the environment for good once ENV.replace really worked | railties 11 (plugin/scaffold tests: `bundle exec` without BUNDLE_GEMFILE) | misc.rs ENV `to_hash` | tests/stdlib/std14_env_replace_child.rb |
| StringIO.new ignored Integer modes, IO::TRUNC/APPEND, mode:/binmode:/textmode: keywords and their conflicts | - (ruby/spec library/stringio initialize 13 -> 4 F, open 9 -> 4, reopen 9 -> 2) | stringio.rs `s_init` (io.rs `mode_arg`) | tests/stdlib/std14_stringio_modes.rb |
| Dir.glob stat'ed every directory entry (no d_type), expanded `a/**/*.{rb,erb}` into one tree walk per alternative and deduplicated with Vec::contains | perf (Rails dev-mode file watcher, perf1 item 5): 53-match app glob 0.475 -> 0.139 ms (CRuby 0.363); order now as CRuby | io.rs `list_dir_typed`, `glob`, `glob_rec` | tests/stdlib/std14_glob_types.rb |
| Signal.trap only recorded the handler: a signal from another process killed the process with the default action (`rails server` ignored INT/TERM) | defect (perf1) | misc.rs `os_trap` + lib/jdruby/signals.rb (self-pipe, hidden dispatcher thread; handler exceptions re-raised in the main thread); process.rs `self_signal` forwards to the main thread | tests/stdlib/std14_trap_external.rb, tests/stdlib/std14_trap_while_blocked.rb, tests/gems/repro/std14_rails_server_sigint.sh |
| IO#close of IO.popen raised ECHILD when the child was already reaped | - | io.rs `io_close` | tests/stdlib/std14_trap_external.rb |
| Hash#dup grew the copy by doubling and rehashed it in initialize_copy; Hash#replace kept the receiver's compare_by_identity (obj1 report) | - | kernel.rs `obj_copy`, hash.rs `h_replace_with` | tests/lang/09_hash/std14_hash_dup_replace.rb |

Every remaining failure/error of std14c, by cause (a = environment, b = JDRuby bug,
c = test depends on CRuby internals):

| component | F/E | class | cause | owner / repro |
|---|---|---|---|---|
| activesupport backtrace_cleaner | 8 F | b | Kernel#send, BasicObject#__send__ and Proc#call push a backtrace frame (CRuby pushes none) | runtime exc.rs (rt17/obj1, chat 24383/24581), tests/gems/repro/std14_send_call_frames.rb |
| activesupport callbacks tidy_call_stack | 1 F | b | same (extra `Kernel#send` lines) | as above |
| activesupport time_with_zone xmlschema | 1 F | b | Time keeps whole nanoseconds; CRuby keeps a Rational sub-nanosecond part | design (std13) |
| activesupport descendants_tracker, evented_file_update_checker | 2 F | b | objects not collected by GC.start (conservative stack / GC timing) | rt |
| activesupport safe_buffer | 1 E | b | `$~` set through a block's binding (gsub with block) | cg (std13) |
| activesupport test_case | 1 F | c | assert_no_changes message uses RubyVM::InstructionSequence.of | - |
| activesupport parallelization_test | timeout (no summary) | b | fork + DRb Parallelization: dead worker not noticed, shutdown hangs | not analysed further |
| activesupport event_reporter_assertions_test | no summary (rc 0) | c | file requires active_support/test_case without autorun: runs nothing standalone on CRuby too | harness |
| actionview render_test | 12 E | c | ActionView::Template#spot calls RubyVM::AbstractSyntaxTree unguarded | - |
| actionview render_test Shift_JIS | 2 F | b | template with invalid Shift_JIS: error message text differs (not analysed) | - |
| actionview dependency_tracker | 1 F | b | Ripper is not implemented (lib/ripper.rb raises NotImplementedError; RipperTracker gets no AST) | - |
| actionpack exception_wrapper | 2 E + 1 F | c | RubyVM::AbstractSyntaxTree (SourceMapLocation#spot), error_highlight spot | - |
| actionpack exception_wrapper line 0 | 1 E | b | `class_eval src, file, 0`: line 0 reported as 1 | cg (IR u32 lines, std13) |
| actionpack exception_wrapper nil_backtrace_locations | 1 F | b | not analysed | - |
| actionpack render_template excerpt | 1 F | c | 500 page because ActionView::Template#spot hits RubyVM | - |
| actioncable postgresql adapter | 13 E | a | no `pg` gem / PostgreSQL server (libpq missing on the box) | - |
| actioncable javascript_package, activestorage javascript_package | 2 E | a | no `yarn` | - |
| activerecord sqlite_rake | 1 F + 2 E | a | no `sqlite3` command-line tool | apt sqlite3 |
| activerecord reload_models, registration | 2 E | a (harness) | NO_FORK=1 subprocess isolation keeps the main thread's connection (both pass with fork) | tools/gem_rails_suite.sh NO_FORK |
| activerecord multi_db | 1 E | a | no `pg` gem | - |
| activerecord base respect_internal_encoding | 1 F | b | the C API models only UTF-8/US-ASCII/BINARY: sqlite3 cannot transcode to EUC-JP | jdruby-capi string.rs (std13) |
| railties plugin/app shebang | 1 F | c | generated binstubs say `#!/usr/bin/env jdruby` (RbConfig ruby_install_name) | - |
| railties generated app/plugin `bin/rubocop` | 2 F | b | bin/rubocop in the generated app exits 1 (not analysed) | - |
| railties plugin_test_runner warnings | 1 F | b | `ruby -w` parse warnings ("assigned but unused variable") are not emitted | syntax |
| railties app_generator usage / "inside another app" / app:update hyphenated | 2 F + 1 E | b | not analysed | - |
| activestorage | 32 F + 82 E | a | no libvips (variants, image analyzer), ffmpeg/ffprobe (video/audio analyzers, previews), poppler pdftoppm / mupdf mutool (PDF previews), google-cloud-storage gem (GCS 5 E) | apt ffmpeg poppler-utils mupdf-tools libvips |

Non-environment (b + c) in std14e: activesupport 14, actionview 15, actionpack 6, activerecord 1,
railties 7 = 43 F+E (target was <= 60). Environment: actioncable 14, activerecord 6,
activestorage 115.

## Rails suites (std13, 2026-12-15)

Runs: std13a = `tools/gem_rails_all.sh std13a` on the tree as handed over (before any std13
fix); std13b = the same on the std13 binary (actioncable now with
`tests/gems/rails_suite/fake_redis.rb`, the dalli gem installed in the gem home).

| component | F/E std13a | F/E std13b | after (re-run files, final binary) |
|---|---|---|---|
| activesupport | 21/7 | 17/3 | file_store, memory_store (dalli in Gemfile), isolated_execution_state -> 0 |
| activemodel | 0/0 | 0/0 | |
| activejob | 0/0 | 0/0 | |
| actionview | 22/13 | 3/12 | |
| actionpack | 5/5 | 5/5 (snapshot before the AP fixes) | debug_exceptions 3 -> 0, exception_wrapper 1/5 -> 2/4 before the location-parser fix (Windows path then fixed in isolation) |
| actionmailer | 0/0 | 0/0 | |
| actioncable | 28/14 | 8/14 | |
| activerecord sqlite3 | 15/46 | 7/41 | |
| railties generators | 16/3 | 17/1 | not analysed |
| activestorage | 34/83 | 33/83 | |
| **total** | **141/171 = 312** | **90/159 = 249** | |

Fixed this round (repro / test compared with the reference CRuby 4.0):

| root cause | F/E | where fixed | test |
|---|---|---|---|
| Enumerator::Lazy#next: "uninitialized enumerator" (Lazy payload is not an Enum) | AV 1 (capybara Result#each) | jdruby-core enumerator.rs `uninit`, `ext_body` | tests/lang/10_range_enumerable/std13_lazy_select_next.rb |
| module_eval(src, file, 0): line 0 clamped to 1 before parsing | AV 14 (render_test 12, controller render 2) | jdruby-syntax lib.rs `parse_with` + jdruby-lower lib.rs `lower` (0 kept for eval) | tests/lang/05_exceptions/std13_eval_lineno0.rb |
| Struct member accessor called through an alias read the wrong member (`alias_method :secret?, :secret`) | AV 5 (form_helper 4, form_with 1) | struct_.rs `current_name` uses orig_name | tests/lang/04_classes_modules/std13_struct_alias_accessor.rb |
| `# frozen_string_literal` after a coding line: non-UTF-8 source literals were chilled then force_encoding'd -> warnings | RT ~10 | jdruby-lower lower.rs StringNode (fstring.dup.force_encoding) | tests/lang/00_basics/std13_fsl_line2.rb |
| Class#dup lost the singleton class (Struct `self.[]`) | AS 2 | module.rs `module_dup` | tests/lang/04_classes_modules/std13_class_dup_singleton.rb |
| enum_for(:m, k: v) + with_index/each_with_object/to_a dropped keywords | AR 2 (batches) | enumerator.rs `iter_src` | tests/lang/10_range_enumerable/std13_enum_for_kwargs.rb |
| UTF-16/32 regexps (Regexp.new(utf16 src, FIXEDENCODING)) never matched; split with an incompatible String separator | AS 1 (blank?), AST 1 | regexp.rs `compile_wide` (Onigmo UTF-16/32), string.rs `s_split` enc_check | tests/lang/14_regexp/std13_utf16_regexp.rb |
| `__dir__` computed from a relative path at call time (ENOENT after chdir) | RT 2 | jdruby-lower lower.rs (`__dir__` resolved at load) | tests/gems/repro/dir_absolute.rb |
| StringIO#reopen(other) copied state instead of sharing it | - | stringio.rs `link` | tests/stdlib/std13_stringio_reopen.rb |
| `Klass::X` found a prepended module's X before the class's own | AS 2 (concerning prepend) | jdruby-runtime class.rs `const_chain` (+ entry.rs const_get_in) | tests/lang/04_classes_modules/std13_module_reopen_scope.rb |
| Hash#[]= copied String-subclass keys to plain Strings (Arel SqlLiteral, to_param) | AS 1, AR 2 | jdruby-runtime hash.rs insert | tests/lang/09_hash/std13_string_subclass_key.rb |
| Thread#[] not fiber-local; Fiber storage not inherited by Fiber.new / Enumerator#next | AS 1-3 (isolated_execution_state, event_reporter) | conc.rs `tlocals`, `fiber_inherit_storage` | tests/lang/10_range_enumerable/std13_enum_next_fiber.rb |
| `super` into BasicObject#method_missing said "undefined method" for a private method | AR 3 (attribute_methods) | kernel.rs BasicObject#method_missing | tests/lang/02_methods/std13_private_nomethod_msg.rb |
| Hash#== ignored respond_to_missing?(:to_hash) (delegate_missing_to) | AR 4 (encryption Message#==) | hash.rs `h_eq` | tests/lang/09_hash/std13_hash_eq_to_hash.rb |
| Kernel.open / Kernel.test not module functions (AR DelegateCache checks Kernel.respond_to?) | AR 1 (relation with private Kernel method) | io.rs (`def_mf`) | tests/lang/04_classes_modules/std13_singleton_added_kernel.rb |
| Builtin Kernel#warn parameters lacked `category:` -> prism polyfill prepended anonymous modules | AR 1 (no_anonymous_modules) | proc_.rs `m_parameters` | tests/lang/02_methods/std13_kernel_warn_params.rb |
| `yield` in a class body of eval'd code was a runtime LocalJumpError, not "Invalid yield" | AP 1 | jdruby-lower lower.rs YieldNode | tests/lang/05_exceptions/std13_eval_invalid_yield.rb |
| raise(E, msg, [strings]) kept backtrace_locations (parsed "c:/x.rb:27" as path "c") | AP 1-2 | kernel.rs raise -> set_backtrace | tests/lang/05_exceptions/std13_backtrace_locations_strings.rb |
| SyntaxError message lacked prism's "syntax error(s) found" + annotated lines | AP 3 (debug_exceptions) | jdruby-syntax lib.rs `format_prism_errors` | tests/lang/18_syntax/std13_syntax_error_{message,context}.rb |
| rb_default_internal_encoding always NULL; rb_to_encoding_index(Encoding object) | (AR base 1 still open, see below) | jdruby-capi string.rs | tests/gems/repro/sqlite_internal_encoding.rb |
| Environment: no redis-server (actioncable redis adapter) | AC 20 | in-process RESP2/3 fake `tests/gems/rails_suite/fake_redis.rb` (RUBYOPT, REDIS_URL; Rails files unchanged) | redis_test 25 runs 0 F |
| Environment: dalli gem not installed (cache store behaviors `require "dalli"`) | AS 2 | dalli 5.5.1 installed in the gem home (memcached tests skip: no server; a memcached fake was not needed for these 2) | |

Time + ActiveSupport::Duration (std12's time.rs change) checked inside ActiveSupport:
tests/gems/repro/time_plus_duration.rb gives the CRuby results (the reference itself cannot load
ActiveSupport here: no psych).

ActiveStorage image analyzers: not attempted (they call ruby-vips/mini_magick `Image.new`
directly; a pure-Ruby header reader would have to replace the gems' classes, i.e. a fake image
library, which the suite does not accept without patching its test helper).

Still open (std13b, not environment): AS backtrace_cleaner 8 + callbacks 1 (frames, cg19),
time_with_zone 2 (sub-ns Time: design; to_time TZ offset: unreduced), multibyte grapheme 1,
safe_buffer $~ via block binding 1 (cg19), deprecation 1, test_case 1, descendants/evented 2
(GC-timed, rt16); AV render_test 2 F Shift_JIS + 12 E RubyVM (accepted), dependency_tracker 1;
AP exception_wrapper: RubyVM/error_highlight 3 (accepted), eval line 0 kept as 1 (IR u32 lines,
cg19), nil_backtrace_locations 1, render_template 1; AC stream/connection 8 (rt16); AR base
internal encoding 1 (capi models 3 encodings, std13); railties 18 and AR remainder: not
re-classified this round.

## Rails suites (std12, 2026-12-15)

Run std12a: `tools/gem_rails_all.sh std12a` on the tree with rt13's write-barrier fix (aging
survivors), before any std12 fix. "after" = the same files re-run on the std12 binary
(targeted re-runs; the full final run std12b is reported in the final report).

| component | F/E std11a | no sum std11a | F/E std12a | no sum std12a | std12 fixes re-measured (files re-run) |
|---|---|---|---|---|---|
| activesupport | 41/9 | 5 | 28/7 | 3 (redis env, parallelization timeout, event_reporter_assertions rc=0) | logger_test 1 -> 0, time_with_zone 3 -> 2, time_zone 1 -> 0 |
| activemodel | 0/0 | 0 | 0/0 | 0 | |
| activejob | 0/0 | 2 | 0/0 | 1 | |
| actionview | 38/12 | 1 | 22/12 | 1 | test_case_test no-sum -> 51 runs 0/1 |
| actionpack | 10/6 | 11 | 5/5 | 7 | integration, rack_cache, 4 system_testing files: no-sum -> 144 runs 0/0 |
| actionmailer | 0/0 | 0 | 0/0 | 0 | |
| actioncable | 25/14 | 3 | 28/14 | 2 | client_test no-sum -> 8 runs 0/0 |
| activerecord sqlite3 | 17/87 | 61 (57 SEGV) | 17/51 | 5 (2 SEGV) | extension 2 -> 0, marshal_serialization 3 -> 0, yaml_column 2 -> 0 |
| railties generators | 8/23 | 3 | 15/7 | 0 | app_generator 8 -> 5 |
| activestorage | 34/79 | 8 | 34/83 | 0 | |
| **total** | **173/230 = 403** | **94** | **149/179 = 328** | **19** | |

Final full run std12b (std12 binary minus the last time.rs fix): AS 20/7 (4 no-sum: redis env,
parallelization timeout, event_reporter_assertions, evented_file_update_checker SEGV once),
AM 0/0, AJ 0/0, AV 22/14 (date_helper 1 E = Time + Duration, fixed afterwards in time.rs by
accepting #to_r objects; test_case 1 E "uninitialized enumerator"), AP 5/5 (1 no-sum), AMa 0/0,
AC 28/14 (1 no-sum), AR 15/46 (1 no-sum: reaper_test SEGV), RT 15/3, AST 34/83:
**total 139/172 = 311, 8 no-summary** (std11a 403 + 94 no-sum).

SEGV signal for rt14/cg16: activerecord reaper_test crashes 3/4 runs default tier, 3/4 with
JDRUBY_GC_YOUNG_INC=0, 3/4 JDRUBY_TIER=1 and 0/4 JDRUBY_TIER=0 (baseline tier, not the young
collection); base_test 0/4 default, 1/4 YOUNG_INC=0.

Causes of the 328 std12a F/E (counts from causes.sh; causes.sh prints 2 more lines than the
AR summary counts):

| root cause | count | component | owner | repro / status |
|---|---|---|---|---|
| Environment: no libvips/ffmpeg/poppler/mupdf/GCS (AST), no redis server/pg/yarn (AC), no mysql2/trilogy/pg/sqlite3 CLI (AR), no dalli (AS) | ~196 (AST 116, AC 34, AR 46, AS 2) | | box | see the environment list below |
| `RubyVM` / error_highlight not booted (ActionView::Template#spot, ExceptionWrapper) | 15 (AV 12, AP 3) | AV, AP | decision: accepted | |
| eval/module_eval lineno <= 0 -> Template::Error#line_number off (render_test 12, controller render 2) | 14 | AV | cg16/spec10 | tests/gems/repro/module_eval_lineno0.rb |
| frozen_string_literal on line 2 after a coding line: literals frozen AND chilled -> "literal string will be frozen" warnings in child output | 9 (+ noise everywhere) | railties | spec10 | tests/gems/repro/chilled_default_arg.rb (chat 24136) |
| Backtrace frames/lines (BacktraceCleaner 8, Kernel#send frame in callbacks 1) | 9 | AS | cg16 | chat 24042 |
| AC stream/connection: event-loop thread closes the hijack IO before the test writes (scheduling) | 8 | AC | rt14 | tests/gems/repro/ac_stream_probe.rb (chat 24150) |
| bin/rails app:update: Gemfile lacked actionmailbox/actiontext (LoadError) | 5 | railties | std12 | FIXED: tests/gems/rails_suite/Gemfile |
| Marshal: 'e' records not written, marshal_dump object registered as nil during its own load | 5 | AR | std12 | FIXED: marshal.rs extended()/'U'; tests/stdlib/marshal_extended.rb |
| Object.const_get("") returns Object | 4 | AS | spec10 | tests/gems/repro/as_core_misc2.rb |
| Time: + non-Numeric, %Z/isdst with a timezone object | 3 | AS | std12 | FIXED: time.rs; tests/stdlib/time_as_misc.rb |
| SyntaxError message lacks prism's "syntax errors found" header | 3 | AP | spec10 | debug_exceptions_test |
| NoMethodError message for private methods ("private method 'x' called") | 3 | AR attribute_methods | spec10 | |
| sqlite3 CLI missing (structure dump/load) | 3 | AR | box | |
| Class#dup of a Struct class loses redefined singleton [] | 2 | AS | spec10 | tests/gems/repro/class_dup_singleton.rb |
| enum_for(**kw) re-call loses keywords | 2 | AR batches | spec10 | tests/gems/repro/enum_for_kwargs.rb |
| UTF-16 vs Regexp/split (blank?, DiskService InvalidKeyError) | 2 | AS, AST | spec10 | tests/gems/repro/utf16_regexp_split.rb |
| __dir__ realpath computed at run time (fails after chdir) | 2 | railties | spec10 | tests/gems/repro/dir_absolute.rb |
| Psych.parse(non-String) NoMethodError instead of TypeError | 2 | AR yaml_column | std12 | FIXED: psych.rs |
| Thread#kill rollback (transactions) + follow-up | 2 | AR | rt14 | chat 24150 |
| GC-timed tests (descendants of collected classes, EventedFileUpdateChecker collected) | 2 | AS | rt14 | |
| Logger.logger_outputs_to? (STDOUT.path was nil) | 1 | AS | std12 | FIXED: io.rs; tests/stdlib/io_std_path.rb |
| Time + Float below 1 ns (TimeData is sec+nsec) | 1 | AS | std12 (design) | open |
| Enumerator#next fiber-locals, grapheme clusters (Devanagari), $~ via block binding | 3 | AS | spec10/cg16 | std11 rows |
| shebang `#!/usr/bin/env jdruby` in generated bin/ (test expects ruby) | 1 | railties | accepted | |
| Unreduced: AS concerning 2, to_time 1, hash to_param 1, deprecation 1, test_case 1, event_reporter 2; AV form_helper 5, Shift_JIS 2, dependency_tracker 1; AP exception_wrapper 3, render_template 1; AR encryption Message#== 4, relations 3, leaked connections 2, BusyException 1; RT rubocop 2, assets.rb 1, engine runner 1, plugin Bukkits 2 | 37 | | - | not yet reduced |

Coverage: ~132-135 non-environment F/E, ~98 classified (~73%), below the 95% target; the
unreduced row (37) is the next step.

Environment-blocked, and whether a pure-Ruby/Rust path exists (no system package installed):
- activestorage analyzers/variants (libvips, ~60): image dimensions could come from a pure-Ruby
  header reader (PNG/JPEG/GIF sizes) only for the analyzer tests; variants/transform need a real
  image library: no.
- activestorage previewers (poppler `pdftoppm`, `mutool`, ffmpeg, ~35): no.
- activestorage GCS (5): needs the google-cloud-storage gem + credentials; a fake would be test-only.
- actioncable redis adapter (20): could run against an in-process RESP fake server (redis-client
  speaks plain TCP); postgresql adapter (13): needs pg + a server: no; javascript package (yarn): no.
- activerecord mysql2/trilogy/postgresql rake tests (~42): need the adapters' gems + servers: no;
  sqlite3 CLI (3): no.
- activesupport dalli (2): an in-process memcached-protocol fake is possible (text protocol).

## Rails suites: cause table (std11, 2026-12-15)

Run: `tools/gem_rails_all.sh std11a` (snapshot of the ~15:00 box-time tree + binary, with
lib/ripper.rb on Prism and `gem "prism"` in tests/gems/rails_suite/Gemfile). Group failures with
`bash tests/gems/rails_suite/causes.sh ~/jdruby/rails-suite-std11a/<component>`.
"no sum" = files that printed no minitest summary (mostly SEGV, rc=139).

| component | F/E before (last report) | F/E std11a | no sum | F/E after later fixes (re-run files only) |
|---|---|---|---|---|
| activesupport | 46/12 | 41/9 | 5 | time fixes: time_local_dst (not re-run as a suite) |
| activemodel | 0/1 | 0/0 | 0 | |
| activejob | 0/0 | 0/0 | 2 | |
| actionview | 37/39 | 38/12 | 1 | render_test 30/12 -> 14/12 (DidYouMean) |
| actionpack | 10/7 | 10/6 | 11 | base/helper/required_params/routing 5/1 -> 0/0 |
| actionmailer | 0/0 | 0/0 | 0 | |
| actioncable | 28/14 | 25/14 | 3 | |
| activerecord sqlite3 | 25/51 | 17/87 | 61 (57 SEGV) | |
| railties generators | 16/7 | 8/23 | 3 (SEGV) | |
| activestorage | 34/83 | 34/79 | 8 | |
| **total** | | **173/230 = 403** | **94** | |

Causes of the 403 std11a failures+errors (counts from causes.sh):

| root cause | count | component(s) | owner | repro / status |
|---|---|---|---|---|
| Environment: no libvips/ImageMagick, ffmpeg, poppler/mupdf, GCS gem (activestorage); no redis server, no pg gem, no yarn (actioncable); no mysql2/trilogy/pg (AR rake tests); no dalli (AS) | ~180 (AST ~105, AC 34, AR ~41, AS 2) | activestorage, actioncable, activerecord, activesupport | none (box) | not fixable without system packages |
| GC: a remembered Hash holds a dead young ref (`JDGC check: precise reference ... is not an object`, HashData::trace from young_remset) -> heap corruption: transaction stack holding Strings/Regexps (`undefined method 'joinable?'/'open?'/'final?'`), children killed by SIGSEGV (railties `Command failed with exit 0: bundle` = signal death), and SEGV of whole files | 55 F/E + most of the 94 no-summary files | activerecord 40, railties ~15, + crashes in AR 57, AP 4, AV 1, AC 1, RT 3, AST 4 | rt13 | chat 24000/24017; box logs ~/jdruby/std11-crash/*.log; loop command in msg 24017 |
| DidYouMean not loaded (CRuby boots it; Rails' error classes include DidYouMean::Correctable only if defined) | 21 (AV 16, AP 5) + AR 1 | actionview, actionpack, activerecord | std11 | FIXED: autoload in crates/jdruby-core/src/misc.rs (re-measured above) |
| `RubyVM` undefined (ActionView::Template#spot / ExceptionWrapper) | 14 (AV 12, AP 2) | actionview, actionpack | decision: stays undefined | accepted difference |
| module_eval/eval lineno <= 0 clamped -> Template::Error#line_number off by one | 12 | actionview render_test | spec9 / cg15 | tests/gems/repro/module_eval_lineno0.rb (msg 24006) |
| Ripper stub (`Ripper is not available`) | 27 before -> 0 | actionview dependency_tracker | std11 | FIXED: lib/ripper.rb = Prism::Translation::Ripper when prism loads; 1 F left (layout standalone) |
| Backtrace line numbers / frames differ (BacktraceCleaner) | 8 | activesupport | cg15 | test/backtrace_cleaner_test.rb |
| Time.local in DST gap/overlap, Time.new(String, precision:) | 4 | activesupport time_ext, time_travel | std11 | FIXED: crates/jdruby-core/src/time.rs, tests/stdlib/time_local_dst.rb |
| Small core-class gaps: Regexp#to_s single group (2), LoadError#path (1), Rational#<=> without coerce (1), $~ via block.binding in super (1) | 5 | activesupport | spec9 (1-3), cg15 (4) | tests/gems/repro/as_core_misc.rb (msg 24010) |
| Enumerator#next without a fiber (Fiber.current / fiber-locals leak) | 3 | activesupport | spec9 | tests/gems/repro/enum_next_fiber_current.rb (msg 24009) |
| Unclassified (AS ~20: ordered_options, HWIA Proc#inspect, inflector/string_ext NameError, time_with_zone, multibyte, event_reporter...; AV form_helper 5, Shift_JIS 2; AP debug_exceptions 4; AC connection mocks 5; AR ~20: batches with_index, Encryption::Message#inspect, time_precision, marshal, leaked connections; RT rubocop 2, shebang 1) | ~80 | all | - | not yet reduced |

Coverage of the classified rows: ~320 of 403 (~80%), below the 90% target: the unclassified row
is the next step. The two actionview files that segfaulted for cg14: polymorphic_routes_test 3/20
SEGV (default), 2/20 GC-check aborts; test_case_test 0/20 default, 1/20 GC-check abort (same
signature as the GC row).

## OpenSSL + Rails suites (std9, 2026-12-15)

OpenSSL PKey (RSA/EC P-256,P-384/Ed25519), X509, ASN1, BN, ChaCha20-Poly1305, scrypt, TLS
server: tests/openssl/*.rb 5/5 identical to /usr/bin/ruby (OpenSSL 3.0.13), TLS interop
jdruby<->CRuby both directions EC + RSA (tests/openssl/_cross.sh). jwt 3.4.0 RS*/PS*/ES*/JWK
(tests/gems/jwt_pkey.rb) MATCH vs /usr/bin/ruby. ruby/spec library/openssl 115 -> 158 of 168.
`Rails.application.credentials` round trip: new step in tools/gem_rails_new.sh, ok.
Gems: kramdown, rouge, roda MATCH; sequel+sqlite3 jd correct (ref cannot load sqlite3);
prawn DIFF (Regexp on Windows-1252 source, repro regexp_windows1252.rb, spec7).

Rails suites, snapshot std9b (before = std8 s8f):

| component | F before | E before | F after | E after |
|---|---|---|---|---|
| activesupport | 48 | 17 | 46 | 12 |
| activemodel | 0 | 1 | 0 | 1 |
| activejob | 0 | 0 | 0 | 0 |
| actionview | 37 | 63 | 37 | 42 |
| actionpack | 10 | 7 | 10 | 7 |
| actionmailer | 0 | 0 | 0 | 0 |
| actioncable | 28 | 14 | 28 | 14 |
| activerecord sqlite3 | 26 | 102 | 25 | 51 |
| railties generators | 16 | 7 | 16 | 7 |
| activestorage | 34 | 84 | 34 | 83 (RSA errors gone; 5 GCS need google-cloud-storage gem; rest libvips etc.) |

## Rails test suites (std8, 2026-12-15)

Harness: `tools/gem_rails_all.sh <tag> [component...]` (snapshot of tree + binary, detached,
per component `tools/gem_rails_suite.sh`; activerecord = sqlite3 files without arel,
ARCONN=sqlite3; railties = test/generators with -rbundler/setup; activestorage with
tests/gems/rails_suite/novips.rb because the box has no libvips). gem_rails_suite.sh now puts
`jdruby` and wrapped `bundle`/`rails`/`rake` on PATH (shared binstubs carry deleted slots'
shebangs). "before" = std7's numbers; "after" = snapshot s8f (10:00).

| component | runs | F before | E before | F after | E after |
|---|---|---|---|---|---|
| activesupport | 4762 | 125 | 51 | 48 | 17 |
| activemodel | 1100 | 7 | 3 | 0 | 1 |
| activejob | 213 | 2 | 1 | 0 | 0 |
| actionview | 3154 | 37 | 64 | 37 | 63 |
| actionpack | 3994 | 10 | 98 | 10 | 7 |
| actionmailer | 268 | 0 | 0 | 0 | 0 |
| actioncable | 221 | 28 | 14 | 28 | 14 |
| activerecord sqlite3 | 8756 | 57 | 111 | 26 | 102 |
| railties generators | 749 -> 823 | 12 | 52 | 16 | 7 |
| activestorage | 634 | - | - | 34 | 84 (about 70 need libvips/ImageMagick/poppler/ffmpeg, 5 OpenSSL::PKey::RSA) |
| total without activestorage | | 278 | 394 | 165 | 211 (672 -> 376, -44 %) |

Root causes fixed by std8 (repro in tests/gems/repro/): Module#const_get(name, false) skipped
pending autoloads (autoload_override.rb, zw_ns.rb: Zeitwerk explicit namespaces, solid_cache);
define_method(name, Mod.instance_method(name)) into a non-including class kept the module as
owner so `super` failed (extend_array_super.rb, bootsnap); define_method'd methods had a nil
source_location (Rails reporter crash); stdlib json not registered as a default gem, so a second
generator.so got loaded (json_string_subclass_dump.rb; lib/jdruby/gems/specifications/default/
json-2.18.0.gemspec); Time#== did not dispatch to a redefined <=> (message_*_metadata 21 F);
Time zone objects (Time#zone returns it, + / change recompute the offset) and Time.local's
isdst argument (time_zone_object.rb); Time field "argument out of range" messages; Process._fork
(fork_tracker 7 F); StringIO#read(len, outbuf) and frozen-source set_encoding
(stringio_read_outbuf.rb, stringio_frozen_set_encoding.rb); Zlib CRC/length errors; webmock in
the suite Gemfile; ffi_lib "lib" prefix (ruby-vips LoadError message). Also spec6's include fix
(actionpack -91 E).

Open, routed: block.binding does not see unreferenced locals (block_binding_local.rb: ~35
activerecord assert_difference E + 16 actionview E; cg11/main); Regexp \b and POSIX brackets
ASCII-only (regexp_unicode_word_boundary.rb; spec7); unpack1("m0") not strict
(base64_strict_invalid.rb; spec7); backtrace line numbers off by 2 (backtrace_cleaner 8 F;
spec7); isolation-test fork children SIGSEGV (activesupport ~18 E; cg11); Queue#pop in a Fiber
in a Thread = false deadlock (fiber_sleep_in_thread.rb; rt10). Environment: actionview Ripper
tracker 27 E (no Prism C ext), RubyVM::AbstractSyntaxTree 12 E, activestorage previewers/
variants (no libvips/ImageMagick/poppler/ffmpeg), mysql2/trilogy/postgres adapters, redis.

Also: full `tools/gem_rails_new.sh full` passes 10/10 steps, 6 runs, no crash (needed the capi
TracePoint API for bindex/web-console); tests/gems/ffi_pinned.sh PASS; tests/gems/puma_load.rb
(8 threads x 100 keep-alive requests + 50 fresh, puma 4 threads) all correct, 0.69 s default tier
(JDRUBY_TIER=2: ~60 s, spent compiling at require time); selenium-webdriver 4.55.0 and
web-console 4.3.0 load (tests/gems/selenium_webconsole_load.rb; bindex gives no bindings: the
debug inspector returns nil frame bindings); rubocop --only Lint on lib/ did not finish in 300 s
with its parallel workers (not reduced); sidekiq/pg/mysql2 not run (no redis-server, libpq,
libmysqlclient on the box).

## Rails test suites (std7, 2026-12-15)

Harness `tools/gem_rails_suite.sh <component> [glob]` (one process per file, TMO per file),
reduced Gemfile tests/gems/rails_suite/Gemfile (now also activejob/activerecord/actionmailer/
actioncable/activestorage, sqlite3, listen, propshaft, image_processing). "A" = snapshot of
08:10 (cache coder Marshal fix, ffi default gem); "B" = 08:50 (+ Time usec argument,
socket read-ahead, timeout deadlock, Kernel#select, StringIO encodings, ErrorHighlight stub,
WeakMap#each_*). "C" = after Time#<=>/== fallback to `other <=> self`, measured per file only.

| component | files | runs | assertions | failures | errors | no summary | when |
|---|---|---|---|---|---|---|---|
| activesupport (std6) | 170 | 4762 | 17169 | 160 | 94 | 3 | before |
| activesupport | 170 | 4762 | 17356 | 162 | 58 | 3 | A |
| activesupport | 170 | 4762 | 17462 | 125 | 51 | 3 | B |
| activesupport C: time_zone_test 20 -> 3 F, time_with_zone_test 12 -> 3 F, time_ext_test 30 -> 10 F | | | | | | | C |
| activemodel (std6) | 58 | 1100 | 5098 | 7 | 6 | 0 | before |
| activemodel | 58 | 1100 | 5101 | 7 | 3 | 0 | B |
| activejob | 24 | 213 | 507 | 8 | 1 | 1 | A |
| activejob | 24 | 213 | 507 | 2 | 1 | 1 | B |
| actionview | 64 | 3154 | 6827 | 37 | 64 | 1 | A |
| actionpack | 173 | 3994 | 18613 | 10 | 151 | 7 | A |
| actionpack | 173 | 3994 | 19010 | 10 | 98 | 7 | B |
| actionmailer | 17 | 268 | 748 | 0 | 0 | 0 | A |
| actioncable | 32 | 221 | 586 | 28 | 14 | 2 | A (33 of the 42 are the redis/postgresql subscription adapters: no servers) |
| activerecord sqlite3, without arel | 368 | 8756 | 30577 | 57 | 111 | 0 | A (incl. 4 F + 36 E in mysql2/trilogy/postgresql adapter files: gems/servers absent) |
| activerecord arel (all files in one process, like its Rakefile) | 59 | 772 | 1301 | 1 | 1 | - | A |
| railties test/generators/*_test.rb | 37 | 749 | 5999 | 12 | 52 | 2 | A |
| activestorage | 50 | - | - | - | - | 50 | not measured: the dummy app needed propshaft + image_processing (added to the Gemfile); it now stops in railties configuration.rb:174 `load_defaults`: `undefined method 'analysis=' for nil` (not reduced); under the harness from a snapshot every file fails earlier with `cannot load such file -- test_helper` (not understood) |

Per-file arel runs give 247 false errors (`Arel::Nodes::ActiveModel`): arel's test files only
work when loaded together (as `rake test:arel` does), so arel is counted from the group run.

Top causes (count, owner, reproducer):
- actionpack 84 E: `include M` re-inserts a module that is already an ancestor, so
  rails-dom-testing's `document_root_element` (raises NotImplementedError) beats
  ActionController::TestCase::Behavior's. spec6. repro/include_already_included.rb.
- activesupport 36 E + activemodel 1 E + actionpack (debug_exceptions): isolation-test children
  (fork) crash with SIGABRT/SIGSEGV in tier 2; JDRUBY_TIER=0 passes json_gem_encoding_test
  57/57. cg10 (fork with a JIT/compile thread). repro/fork_child_exit_crash.rb (does not
  reproduce alone) + the command in chat 23601.
- activemodel 7 F: Kernel#dup skips a user-defined initialize_dup. spec6. repro/initialize_dup.rb.
- actionpack 46 E: `ErrorHighlight` was not defined (CRuby boots with it). **Fixed**: stand-in
  lib/jdruby/error_highlight.rb, autoloaded (spot returns nil: no RubyVM::AbstractSyntaxTree).
- actionpack 16 E: Rack::Lint "rack.input does not have ASCII-8BIT external encoding":
  StringIO#external_encoding was nil. **Fixed** (stringio.rs: external_encoding, set_encoding,
  binmode). library/stringio ruby/spec 494 -> 519 of 703.
- activesupport/activejob time: `Time.utc/local(..., usec)` ignored the 7th argument (stdlib
  Time.xmlschema/iso8601 lost fractions). **Fixed** (time.rs add_usec_arg). Time#<=>/== with a
  non-Time (ActiveSupport::TimeWithZone) returned nil/false. **Fixed** (time.rs time_invcmp).
- activesupport 3 E cache_coder_test "marshal data too short": Marshal.dump wrote no
  `:encoding "<name>"` ivar for non-UTF-8/ASCII/BINARY strings (Windows-1252). **Fixed**
  (marshal.rs write_enc); output byte-identical to CRuby. repro/marshal_too_short*.rb.
- activesupport 12 + 9 F message_verifier/encryptor metadata (Time comes back as a String with
  JSON serializers: not understood yet), json_decoding 8, backtrace_cleaner 8, fork_tracker 7
  (no fork in that file's mode), inflector 9: not worked on.
- activejob 1 E: `wrong argument type JSON/Generator/State (expected JSON/Generator/State)`: two
  json generator extensions (gem json-3.3.0 and stdlib) loaded in one process. std7 (capi
  rb_check_typeddata), not reduced.
- activerecord: ~35 E fixture accessors (`post`, `topic`, `firm`, `author`) missing in
  association tests (not reduced), UnboundMethod#super_method missing (4, spec6), WeakMap#each_key
  (4, **fixed**), ObjectSpace.each_object unsupported (1).

## Rails (std6, 2026-12-15 late)

- tests/gems/rails.rb: **24/24 ok** (fails: 0). The mail gem loads again (cg9 fixed the
  >= 65536-element array literal). The ActionMailer step now uses a named mailer with a
  multipart text+html body, a UTF-8 attachment and a UTF-8 subject: `multipart? true`, 2 parts,
  `["note.txt"]`, text/html bodies decoded, RFC 2047 encoded subject, `deliver_now` puts 1 mail
  into `deliveries` with `multipart/mixed`. (The old anonymous `Class.new(ActionMailer::Base)`
  step failed with MissingTemplate `anonymous/welcome`, because the mailer name was memoized
  before `const_set`. The test was wrong, not jdruby.) New steps: **ActionCable** (channel class,
  `action_methods`, async adapter `ActionCable::SubscriptionAdapter::Async`) and
  **ActiveStorage** DiskService (upload with an MD5 checksum, `exist?`, `download`,
  `download_chunk`, `delete`). Action Text: skipped.
- `rails new` flow: run it with `tools/gem_rails_new.sh minimal|full` (logs in
  `~/jdruby/railsnew/logs-<kind>/`). See "rails new flow" below for each step's result.
- Rails' own test suites: `tools/gem_rails_suite.sh <component>` (clone of rails v8.1.4.1 in
  `~/jdruby/ext/rails`, reduced Gemfile `tests/gems/rails_suite/Gemfile`, one process per test
  file, `PARALLEL_WORKERS=1`, timeout 240 s per file). See "Rails test suites" below.

### Bundler as a daily driver (std6, tests/gems/bundler_daily.rb, jd only)

The Gemfile has rubygems.org gems, a `path:` gem, a `git:` gem (a local repo; git 2.x is on the
box), a `:test` group, and an `optional: true` group excluded with BUNDLE_WITHOUT. Every step has
rc=0. Times on the box:
`install` 1.30 s, `install` again with the Gemfile.lock present 0.17 s, `BUNDLE_FROZEN=true install`
0.17 s, `bundle exec rake hi` 0.24 s (`[:path, :git]`), `bundle exec rspec` 0.25 s (`1 example,
0 failures`), `bundle binstubs rake` + `bin/rake hi` 0.09 s, `bundle update rack` (3.1.8 -> 3.2.9)
1.06 s, **`require "bundler/setup"` 0.048 s** (whole `-e` 0.07 s). Binstubs are
`#!/usr/bin/env jdruby`, so jdruby must be on PATH. Bundler only loads executables in-process
for `ruby`/`jruby`/`truffleruby` shebangs, so `bundle exec <bin>` forks a new jdruby.
RubyGems boot (20-run mean, `jdruby -e 1`): `--disable-gems` 12.0 ms, `--enable-gems` 23.4 ms,
default (lazy) 12.3 ms; CRuby 4.0.9: 6.9 ms / 41.5 ms (default on). Recommended to main: boot it
eagerly by default (chat 23415).

### rails new flow (std6, `tools/gem_rails_new.sh`)

`minimal` (`rails new demo-minimal --minimal --skip-bundle --skip-git`): **every step ok**:
rails new 0.3 s, `bundle install` 6.4 s (70 gems, including the `debug` gem's C ext), `bin/rails
about` (Rails 8.1.4.1, sqlite3 adapter), `bin/rails routes`, `bin/rails runner 'puts Rails.env'`
-> `development`, `generate scaffold Post title:string body:text`, `db:migrate`, routes show
`posts#index`, `bin/rails test` -> `7 runs, 11 assertions, 0 failures, 0 errors, 0 skips`,
`bin/rails server` (puma) answers `GET /posts` 200, `POST /posts` (CSRF token + session cookie)
302 -> `/posts/1`, `GET /posts/1` 200 with the body. (`/posts.json` is a 406 in a minimal app:
there is no jbuilder there, same as CRuby.)
Fixed on the way (std6): `$LOAD_PATH.resolve_feature_path` (RubyGems binstubs),
`Kernel#__dir__` inside `eval(src, b, file)` (Bundler gemspecs), `RUBY_REVISION`, `Time#utc` on
a frozen UTC Time, the debug inspector C API (`ruby/debug.h`, the `debug` gem), and the following
three with a repro each:
- `Object.const_get("A::B::C")` no longer falls back to Object after the first segment
  (`generate scaffold`, repro/const_get_path.rb).
- `Kernel#load` searches `$LOAD_PATH` for names with any extension (`db:migrate` loads
  `active_record/railties/databases.rake`).
- `rails new` itself needed spec4's String#dump fix.
Open, intermittent: about 1 run in 3 of `bundle install`/`bundle lock` in a fresh app SEGVs in
`find_method` (a garbage class pointer) or raises NoMethodError on a confused object. This is a
GC suspect, sent to rt9 (chat 23486). `gem_rails_new.sh` callers retry.

`full` (default `rails new`: propshaft + importmap, no node): `rails new` ok; `bundle install`
**aborts** inside the JIT (`LLVM ERROR: Instruction Combining did not reach a fixpoint`, rc 134)
while installing bindex/ffi. Sent to cg9 (chat 23525). After that, the `ffi` gem's own C ext does
not build (see ffi below), and web-console/selenium need it.

### Rails test suites (std6; activesupport + activemodel at v8.1.4.1)

Run: `JD=<bin> TMO=240 tools/gem_rails_suite.sh activesupport|activemodel`. The summary is in
`~/jdruby/rails-suite/<c>/summary.txt` (one line per file: rc, runs, assertions, failures, errors,
skips).

| component | files | runs | assertions | failures | errors | skips | files without a summary |
|---|---|---|---|---|---|---|---|
| activesupport (first run, 07:00) | 170 | 4672 | 15987 | 202 | 179 | 5 | 4: redis_cache_store_test (no redis gem), multibyte_chars_test (Rust panic: `"x".rjust` with no args, spec4), parallelization_test (timeout, fork), event_reporter_assertions_test |
| activesupport (after std6 fixes, 08:00) | 170 | 4762 | 17169 | 160 | 94 | 4 | 3: redis_cache_store_test, parallelization_test (timeout), event_reporter_assertions_test (rc 0 but no summary line) |
| activemodel (first run) | 58 | 1100 | 5103 | 7 | 1 | 0 | 0 |
| activemodel (after std6 fixes, 07:50) | 58 | 1100 | 5098 | 7 | 6 | 0 | 0 |

Remaining errors after the fixes (94): 29 are gems that are not installed (listen 27, dalli 2), 3 are
marshal data too short, and the rest are single cases. Top causes in the first activesupport run, and what was done about each:
- 56 errors: FrozenError on msgpack's registry Hash, plus 6 SystemStackError in
  `MessagePack::Factory#freeze`. Cause: `rb_obj_freeze` dispatched to the Ruby-level `freeze`,
  and msgpack's C `freeze` calls `rb_obj_freeze(self)`, so it recursed. **Fixed** (capi
  object.rs: rb_obj_freeze sets the flag; rb_obj_dup/rb_obj_clone call Kernel#dup/clone
  itself). message_pack/cache_serializer_test went from 28 errors to 0.
- 13 errors: `ArgumentError: timezone objects are not supported yet`. **Fixed** (time.rs:
  `Time.at/new/now(in: zone)`, `getlocal(zone)`, `localtime(zone)` with TZInfo/AS zone objects).
  The Time gets the zone's offset at that instant (the zone object itself is not kept).
- ~120 time failures: `ENV["TZ"] = ...` did not reach localtime_r. **Fixed** (misc.rs: tzset
  after ENV TZ changes). time_ext/time_with_zone/time_zone/date_time/date tests went from 84
  failures + 41 errors to 84 failures + 0 errors, with more assertions run. The remaining time
  failures are DST edge cases (`change`/`advance` around the end of DST, `seconds_until_end_of_day`).
- 27 + 2 errors: the `listen` and `dalli` gems are not installed (environment).
- 3 errors: cache_coder_test `marshal data too short` (some ENTRIES value; not reduced yet).
- Smaller ones: string_ext (squish of unicode spaces, titleize of `é`, constantize edge cases),
  message_verifier/encryptor metadata (12 + 9), json decoding (8), backtrace_cleaner (8),
  fork_tracker (7, no fork).

## Rails (std5, 2026-12-15: no workarounds)

tests/gems/rails.rb: one app (ActionController::Base + API controllers, views, mailer, job) run
through `Rack::MockRequest` and puma. Every step below prints `ok` today (21 of 22):
require rails + railties, application, controllers, `initialize!`, routes, `GET /hello` (200
JSON, query param), `GET /items/42` (path param), `GET /nope` (404), `GET /boom` (500),
`POST /items` (JSON body, strong params -> `{"got":{"name":"n1"}}`), `GET /pages` (layout +
`content_for`, partial collection, helper, ERB block, `link_to`, i18n from YAML), `GET /go`
(302 redirect), CookieStore session over two requests (`n=1`, `n=2`) + cookies, CSRF
(`protect_from_forgery with: :exception`: no token 422, token + session 200), I18n locale
YAML (en/de), `Rails.cache` memory store, `Rails.logger` (BroadcastLogger), ActiveJob inline,
runner-style (`Rails.env`, `Rails.root`), the same app over puma answering a real HTTP request.
Last step **ActionMailer**: the process segfaults loading the mail gem (array literal >= 65536
elements, repro/big_array_literal.rb) - cg9. `RAILS_DEBUG=1` makes errors propagate.

tests/gems/rails_ar.rb (sqlite3): migrations (Schema.define, a Migration class + add_column),
CRUD, `find_by`, `where`/`pluck`/`count`, scopes, `order`/`limit`/`offset`, validations
(presence, length messages), callbacks (before_save, after_create), has_many/belongs_to
(+ dependent destroy), `joins`/`includes`/`left_joins.group.count`, transactions (Rollback,
RecordInvalid rolls back), `update_all`/`sum`/`maximum`/`average`, a second (file) database
via an abstract class: **13/13 ok** (jd only; the values were checked by hand against AR's
documented behaviour, the reference cannot load AR here: no Cipher).

`rails new demo --minimal --skip-bundle --skip-git`: `rails --version` -> `Rails 8.1.4.1`
(needed method_added for alias_method, fixed); generation runs and creates Gemfile, app/,
bin/, config/... up to config/environments/development.rb, then dies: the template's literal
`#{2.days.to_i}` is interpolated because String#dump does not escape `#{` (ERB builds its source
with dump) - spec4, repro/escaped_interp.rb. `bin/rails routes` / `bin/rails server` not reached.

## Rails history (std4)

Minimal single-file app: `Rails::Application` subclass (api_only, eager_load false,
secret_key_base set, hosts cleared), `HelloController < ActionController::API` with
`render json:` / `render plain:`, `routes.draw`, `Rails.application.initialize!`, three requests
through `Rack::MockRequest`. Each step prints `ok <step>` or `FAIL <step>`.

- `gem install rails` into the test home: **works** under jdruby (all 8.1.4.1 gems, native
  deps nokogiri, erb, rbs, io-console, date, bigdecimal, racc, json built through lib/mkmf.rb).
- Steps (std4, 2026-12-15, tiered default binary): `ok require rails`, `ok require
  action_controller/railtie`, `ok define application`, `ok define controller`, then
  **FAIL initialize!**: `ArgumentError: wrong number of arguments (given 2, expected 1;
  required keyword: header)` in actionpack middleware/request_id.rb:25, built by
  middleware/stack.rb:44 `klass.new(app, *args)` where `args` was captured by
  `ruby2_keywords def use(klass, *args)` (stack.rb:161). `ruby2_keywords` is a no-op in
  jdruby (module.rs:645, proc_.rs:398): reproducer `tools/gem_repro.sh ruby2_keywords`
  (reference `[:ok, "X-Request-Id"]`). Needs a Hash flag, a method flag, bind_args and the
  splat call path (runtime + core): asked rt7/spec3 (chat 23075, 23123).
- Fixed on the way (std4): autoload + `class X` (pending exception leaked from a swallowed
  const_missing, entry.rs `autoload_load`), per-ancestor constant/autoload order
  (`Engine::Configuration` resolved to the loaded `Railtie::Configuration` instead of
  Engine's own autoload), `Module#const_added`, `Thread.each_caller_location`, prism ext
  (actionview requires prism or ripper; there is no ripper).
- Behind ruby2_keywords (measured with a test-side workaround that passes the captured
  Hash as keywords, DIAGNOSTIC ONLY: tests/gems/repro/rails_ahead*.rb):
  - `initialize!`, `routes`, `GET /hello` (200, `{"hello":"world","n":"3"}`, application/json)
    and `GET /items/42` (200, `id=42`) through Rack::MockRequest all **work**;
  - `GET /nope` (404) fails: `Exception#backtrace_locations` returns Strings, so
    ActionDispatch::ExceptionWrapper#build_backtrace calls `base_label` on a String
    (repro/backtrace_locations.rb) - spec3;
  - the same app **served by puma** answers a real HTTP request (200, `{"hello":"puma"}`,
    repro/rails_ahead_puma.rb);
  - ActionView: `render inline:` with ERB (`2-y`) and a template file with ivars, a block
    and `link_to` render correctly; ActiveJob `perform_later` with the inline adapter runs
    (repro/rails_ahead_view.rb).
- ActiveRecord + sqlite3 (tests/gems/rails_ar.rb, no workaround needed): `require
  "active_record"`, in-memory connection, a migration (`create_table` with timestamps),
  `create!`, `find` **work**; first failure `Relation#where(...).count`: `Kernel#__callee__`
  missing (query_methods.rb:815; repro/callee.rb) - spec3.
- `rails new`: not attempted (blocked on the above).
- The reference cannot run the Rails smoke either on this box (no openssl/psych build); the
  comparison target is the documented Rails behaviour of each step.

## Changes made for the ladder (std3)

- lib/mkmf.rb (new), lib/rbconfig.rb (mkmf keys, `RbConfig.expand` now updates in place like
  CRuby), lib/etc.rb (new), lib/openssl.rb + openssl.rs (Cipher, pure-Rust AES).
- include/: ruby/atomic.h (RUBY_ATOMIC_*), ruby/vm.h (ruby_vm_t, ruby_vm_at_exit), ruby/io.h
  (GetOpenFile/RB_IO_POINTER), ruby/st.h (st_strcasecmp), ruby/ruby.h (ruby_snprintf, rb_pid_t),
  ruby/jd_api.h (INTEGER_PACK_NATIVE_BYTE_ORDER), ruby/internal/*.h stubs; jdruby-capi misc.rs:
  rb_jd_io_fptr, ruby_vm_at_exit/ruby_vm_destruct, rb_array_len, ruby_malloc_size_overflow.
- conc.rs: Thread#kill/#raise interrupt blocked threads (rt6's sched_interrupt), SystemExit in a
  thread is re-raised in the main thread; sys.rs fd waits on sched_wait_fd.

## Changes made (std4, 2026-12-15)

- Autoload/constants (runtime entry.rs/class.rs, now std4's): `autoload_load` (Kernel#require
  through the main object so RubyGems/zeitwerk see it; a constant whose autoload is running
  or whose feature is provided/being required counts as undefined, so `class X` in that file
  defines it), per-ancestor own-constant-then-autoload order in `const_get_in`, re-check after
  an autoload that defined the constant elsewhere in the chain, `const_set` settles the
  autoload, loading-feature table + failed require un-provides, `defined?`/`const_defined?`
  honour pending/in-progress autoloads, block-form instance_eval/class_eval crefs skipped for
  constants (`const_cref`), `Module#const_added` (before `inherited`), Module#autoload
  checks (name, to_path, empty, frozen, defined wins), `autoload?`, `remove_const` of an
  autoload. ruby/spec: core/module/autoload 41 -> 71/89, language/constants 51 -> 75/100,
  core/kernel/autoload 17 -> 19/27, core/module/const_added 0 -> 13/14, remove_const 11 -> 12/12.
- RubyGems lazy boot (entry.rs `rubygems_boot`, `set_gems_disabled`; CLI half by cg6): a
  require that finds no file boots RubyGems once and retries through its Kernel#require.
- `RUBY_ENGINE = "ruby"`, `RUBY_ENGINE_VERSION = "4.0.0"`, `JDRUBY_VERSION = "0.1.0"`.
- Library: Thread.each_caller_location, Thread.list (registry), Thread.exit/Thread.kill,
  Thread#fetch arity; Set#replace; StringIO#initialize returns self, ungetc past end;
  StringScanner scan_base10/16_integer, `[]` out of range; Socket.getifaddrs (Ifaddr);
  `rb_thread_call_without_gvl` runs the function on a helper OS thread while the Ruby thread
  waits in the scheduler (puma's nio4r reactor froze every green thread); extensions loaded
  with RTLD_DEEPBIND; C API `rb_get_path`, `rb_str_encode_ospath`, `ruby_version[]` & co
  (prism); lib/: ARGF, io/console, objspace, coverage, ripper (stub), RbConfig autoload.
- Harness: gemtest.sh ignores the reference's "Ignoring <gem> because its extensions are not
  built" lines; gem_ladder.sh snapshots the binary too; tools/yaml_compare.sh (Psych vs
  PyYAML on every .yml in the gem home: 62/63 identical, the one difference is Psych's
  documented `false` for an empty document).

## Open requests to other workers

## Changes made (std5, 2026-12-15)

- ruby2_keywords, complete: runtime crates/jdruby-runtime/src/call.rs (`FL_RUBY2_KW` header bit
  on Hash / method entry / Proc, plus a per-FuncMeta registry so aliases and dup'ed procs share
  the flag; `r2k_mark` in `invoke`/`call_proc_full` turns keywords into a flagged Hash copy,
  `r2k_splat` in `send_flags`/`super_call`/`yield_frame` passes a trailing flagged Hash of a
  splat as keywords again, as an unflagged copy); Ruby API in crates/jdruby-core/src/r2k.rs
  (Module#ruby2_keywords with CRuby's warnings and NameError, Proc#ruby2_keywords, main's
  ruby2_keywords, Hash.ruby2_keywords_hash? / Hash.ruby2_keywords_hash). ruby/spec module/proc/
  hash/main ruby2_keywords + language/keyword_arguments: 19/57 -> 57/57 in tiers 0/1/2 and
  with JDRUBY_GC_STRESS=1. Extra checks: repro/ruby2_keywords_more.rb (= reference).
- alias/alias_method fire method_added (class.rs alias_method); `defined?(Mod::X)` no longer
  falls back to Object (class.rs const_defined_scoped); "already initialized constant" /
  "previous definition" warnings for `X = v` (entry.rs const_redefine_warn); the singleton
  class of a plain object is an instance of its class's metaclass (class.rs
  singleton_class_of); Ractor (lib/jdruby/ractor.rb, autoloaded); default bundler gemspec
  (lib/rubygems/defaults/operating_system.rb, lib/jdruby/gems); Ripper.sexp returns nil.
- New smokes: webrick, dotenv, rake, rspec, faraday, httparty, redis, oj, ffi, sidekiq,
  devise, rubocop, bundler_net; rails.rb and rails_ar.rb rewritten step by step.

- cg9: array literal >= 65536 elements segfaults (mail / ActionMailer; repro/big_array_literal.rb).
- spec4: String#dump does not escape `#{` (rubocop, `rails new`; repro/escaped_interp.rb);
  Struct subclass `.new(:a) do ... end` (faraday; repro/struct_subclass_new.rb); Module#const_set
  should call entry.rs const_redefine_warn; standalone ActionView html_escape loop
  (repro/av_partial.rb, repro/erb_util_loop.rb: Method#owner/super_method of a `private`
  copy differ from CRuby).
- Done since std4: ruby2_keywords (std5), backtrace_locations, __callee__,
  Binding#source_location, define_method + super, Struct.new(nil), Module subclass .new,
  Hash#to_proc (spec3/spec4).
- Done since std3: Regexp#named_captures, /n regexp, Errno::ENOTSUP (spec2/spec3), RUBYOPT/
  RUBYLIB and tiered default (cg6), RUBY_ENGINE and lazy RubyGems boot (main/std4).
