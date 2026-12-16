# JDRuby override of the bundled power_assert gem (decision, chat 25251, option A).
#
# power_assert 3.0.1 needs RubyVM::InstructionSequence (compile/eval/compile_option=),
# which JDRuby does not provide (RubyVM stays undefined, as on JRuby/TruffleRuby).
# On those implementations power_assert raises LoadError while loading; we do the
# same so that callers which rescue LoadError (test-unit's util/backtracefilter.rb
# and assertions.rb) run without power-assert diagrams.
raise LoadError, 'Fully compatible TracePoint API required'
