/* Debug aid: LD_PRELOAD=bt.so prints a native backtrace on SIGSEGV/SIGABRT.
 * cc -shared -fPIC -o /tmp/bt.so tests/capi/bt_preload.c */
#include <execinfo.h>
#include <signal.h>
#include <unistd.h>
#include <stdlib.h>
static void handler(int sig) {
    void *buf[64];
    int n = backtrace(buf, 64);
    write(2, "\n--- native backtrace ---\n", 26);
    backtrace_symbols_fd(buf, n, 2);
    signal(sig, SIG_DFL);
    raise(sig);
}
__attribute__((constructor)) static void init(void) {
    signal(SIGSEGV, handler);
    signal(SIGABRT, handler);
}
