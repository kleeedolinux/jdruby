# frozen_string_literal: true
# Signal.trap delivery for signals sent by other processes (loaded by the first Signal.trap with
# a handler). The OS handler installed by Signal.trap (jdruby-core misc.rs) only writes the
# signal number to a self-pipe; this hidden thread reads it and queues it for the main
# thread, which runs the handler (as CRuby does) at its next interrupt check, so an
# exception from a handler (Interrupt, SystemExit from `exit`) is raised there. The thread
# is not listed by Thread.list.
module JDRuby
  module SignalDispatch
    # (re)started in a forked child by jdruby-core misc.rs signals_after_fork
    def self.start
      @thread = Thread.new do
        io = IO.for_fd(Signal.__jd_sigpipe, autoclose: false)
        loop do
          begin
            bytes = io.readpartial(64)
          rescue EOFError, IOError
            break
          end
          # handlers run on the main thread at its next interrupt check (CRuby runs
          # them on the main thread); jdruby-core misc.rs __jd_queue_main
          bytes.each_byte { |sig| Signal.__jd_queue_main(sig) }
        end
      end
      @thread.report_on_exception = false
      Signal.__jd_hide_thread(@thread)
    end
    start
  end
end
