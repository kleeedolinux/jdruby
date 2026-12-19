#include "ruby.h"
#include "ruby/io.h"

/* Exercise both the current API and the legacy OpenSSL fallback. Raw
 * RFILE access in CRuby requires a T_FILE and an initialized stream. */
static VALUE c_file_type(VALUE self, VALUE io) {
    if (RB_TYPE_P(io, T_FILE)) return ID2SYM(rb_intern("file"));
    if (RB_TYPE_P(io, T_DATA)) return ID2SYM(rb_intern("data"));
    return Qnil;
}

static VALUE c_status(VALUE self, VALUE io) {
    Check_Type(io, T_FILE);
    rb_io_t *fptr = RFILE(io)->fptr;
    if (!fptr) return Qnil;
    return rb_ary_new_from_args(4,
        rb_io_closed_p(io),
        RFILE(io)->fptr->fd < 0 ? Qtrue : Qfalse,
        fptr->self == io ? Qtrue : Qfalse,
        RFILE(io)->fptr == fptr ? Qtrue : Qfalse);
}

static VALUE c_closed(VALUE self, VALUE io) {
    Check_Type(io, T_FILE);
    return rb_io_closed_p(io);
}

static VALUE c_descriptor(VALUE self, VALUE io) {
    return INT2NUM(rb_io_descriptor(io));
}

static VALUE c_open(VALUE self, VALUE io) {
    Check_Type(io, T_FILE);
    rb_io_t *fptr;
    GetOpenFile(io, fptr);
    return rb_ary_new_from_args(4,
        fptr->fd == rb_io_descriptor(io) ? Qtrue : Qfalse,
        fptr->mode & FMODE_READABLE ? Qtrue : Qfalse,
        fptr->mode & FMODE_WRITABLE ? Qtrue : Qfalse,
        fptr->mode & FMODE_SYNC ? Qtrue : Qfalse);
}

static VALUE c_readable(VALUE self, VALUE io) {
    Check_Type(io, T_FILE);
    rb_io_check_readable(RFILE(io)->fptr);
    return Qtrue;
}

static VALUE c_writable(VALUE self, VALUE io) {
    Check_Type(io, T_FILE);
    rb_io_check_writable(RFILE(io)->fptr);
    return Qtrue;
}

static VALUE c_during(VALUE self, VALUE io) {
    Check_Type(io, T_FILE);
    rb_io_t *fptr;
    GetOpenFile(io, fptr);
    rb_yield(io);
    int closed = fptr->fd < 0;
    int same = fptr == RFILE(io)->fptr && fptr->self == io;
    RB_GC_GUARD(io);
    return rb_ary_new_from_args(2, closed ? Qtrue : Qfalse, same ? Qtrue : Qfalse);
}

static VALUE c_distinct(VALUE self, VALUE a, VALUE b) {
    Check_Type(a, T_FILE);
    Check_Type(b, T_FILE);
    rb_io_t *one = RFILE(a)->fptr;
    rb_io_t *two = RFILE(b)->fptr;
    return one != two && one && two && one->self == a && two->self == b ? Qtrue : Qfalse;
}

void Init_compat13_io(void) {
    VALUE m = rb_define_module("Compat13IO");
    rb_define_singleton_method(m, "type", RUBY_METHOD_FUNC(c_file_type), 1);
    rb_define_singleton_method(m, "status", RUBY_METHOD_FUNC(c_status), 1);
    rb_define_singleton_method(m, "closed?", RUBY_METHOD_FUNC(c_closed), 1);
    rb_define_singleton_method(m, "descriptor", RUBY_METHOD_FUNC(c_descriptor), 1);
    rb_define_singleton_method(m, "open_file", RUBY_METHOD_FUNC(c_open), 1);
    rb_define_singleton_method(m, "readable", RUBY_METHOD_FUNC(c_readable), 1);
    rb_define_singleton_method(m, "writable", RUBY_METHOD_FUNC(c_writable), 1);
    rb_define_singleton_method(m, "during", RUBY_METHOD_FUNC(c_during), 1);
    rb_define_singleton_method(m, "distinct?", RUBY_METHOD_FUNC(c_distinct), 2);
}
