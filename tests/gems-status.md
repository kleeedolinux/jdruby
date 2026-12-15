# Gem ladder status (jdruby vs CRuby 4.0.9 reference)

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
