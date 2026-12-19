# frozen_string_literal: true
# IRB uses RubyVM::InstructionSequence to check a line before evaluation
# on CRuby. Keep the installed gem for the session and use the same Prism
# parser as the JDRuby compiler for that syntax check.
find_irb = lambda do
  dir = $LOAD_PATH.find do |dir|
    file = File.join(dir, "irb.rb")
    File.file?(file) && File.file?(File.join(dir, "irb", "ruby-lex.rb")) && !File.identical?(file, __FILE__)
  end
  File.join(dir, "irb.rb") if dir
end
irb = find_irb.call
if !irb && defined?(Gem) && Gem.try_activate("irb")
  irb = find_irb.call
end
raise LoadError, "cannot load such file -- irb" unless irb
require irb

if defined?(IRB::RubyLex) && !defined?(RubyVM::InstructionSequence) &&
    IRB::RubyLex.respond_to?(:generate_local_variables_assign_code)
  module JDRuby
    module IRBSyntax
      def check_code_syntax(code, local_variables:)
        variables = IRB::RubyLex.generate_local_variables_assign_code(local_variables)
        errors = __jd_parse_errors("#{variables}\n#{code}", "(irb)", 0)
        return :valid if errors.empty?

        # IRB handles other errors using the token stream and open scopes.
        message = errors.first.last
        case message
        when /unexpected (?:keyword_end|'end'|'\.'|tREGEXP_BEG)/
          :unrecoverable_error
        when /unexpected end-of-input|unterminated (?:string|regexp)/
          :recoverable_error
        else
          :other_error
        end
      rescue EncodingError
        :unrecoverable_error
      end
    end
  end
  IRB::RubyLex.prepend(JDRuby::IRBSyntax)
end
