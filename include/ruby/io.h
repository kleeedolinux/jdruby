#ifndef RUBY_IO_H
#define RUBY_IO_H 1
#include "ruby/ruby.h"
#include "ruby/encoding.h"
#include <poll.h>
#ifdef __cplusplus
extern "C" {
#endif
#define RB_WAITFD_IN POLLIN
#define RB_WAITFD_PRI POLLPRI
#define RB_WAITFD_OUT POLLOUT
#define RUBY_IO_READABLE RB_WAITFD_IN
#define RUBY_IO_WRITABLE RB_WAITFD_OUT
#define RUBY_IO_PRIORITY RB_WAITFD_PRI
#define FMODE_READABLE 0x0001
#define FMODE_WRITABLE 0x0002
#define FMODE_READWRITE (FMODE_READABLE | FMODE_WRITABLE)
#define FMODE_BINMODE 0x0004
#define FMODE_SYNC 0x0008
#define FMODE_TTY 0x0010
#define FMODE_DUPLEX 0x0020
#define FMODE_APPEND 0x0040
#define FMODE_CREATE 0x0080
#define FMODE_TRUNC 0x0800
#define FMODE_TEXTMODE 0x1000
#define FMODE_EXTERNAL 0x10000
#define FMODE_SETENC_BY_BOM 0x100000
typedef struct rb_io_encoding { rb_encoding *enc; rb_encoding *enc2; int ecflags; VALUE ecopts; } rb_io_encoding;
struct rb_io_encoding;
typedef struct rb_io {
    VALUE self;
    FILE *stdio_file;
    int fd;
    int mode;
    VALUE pathv;
    struct rb_io_encoding encs;
} rb_io_t;
typedef enum { RUBY_IO_READABLE_ = RB_WAITFD_IN } rb_io_event_t;
int rb_io_descriptor(VALUE io);
VALUE rb_io_closed_p(VALUE io);
VALUE rb_io_wait(VALUE io, VALUE events, VALUE timeout);
int rb_io_maybe_wait_readable(int error, VALUE io, VALUE timeout);
int rb_io_maybe_wait_writable(int error, VALUE io, VALUE timeout);
int rb_wait_for_single_fd(int fd, int events, struct timeval *tv);
int rb_io_extract_encoding_option(VALUE opt, rb_encoding **enc_p, rb_encoding **enc2_p, int *fmode_p);
void rb_io_check_initialized(rb_io_t *fptr);
void rb_io_check_closed(rb_io_t *fptr);
void rb_io_check_readable(rb_io_t *fptr);
void rb_io_check_writable(rb_io_t *fptr);
#define rb_io_check_char_readable rb_io_check_readable
#define rb_io_check_byte_readable rb_io_check_readable
void rb_io_set_nonblock(rb_io_t *fptr);
#define rb_io_synchronized(fptr) ((void)0)
/* The IO owns this view. Keep the Ruby object live while using the pointer. */
rb_io_t *rb_jd_io_fptr(VALUE io);
#define RB_IO_POINTER(obj, fp) rb_io_check_closed((fp) = RFILE(rb_io_taint_check(obj))->fptr)
#define GetOpenFile RB_IO_POINTER
#define HAVE_RB_IO_DESCRIPTOR 1
#define HAVE_RB_IO_CLOSED_P 1
#define HAVE_RB_IO_T 1
#ifdef __cplusplus
}
#endif
#endif
