/* compat7: C methods of two Ruby Threads interleave inside a GVL-released
 * blocking call and then raise (pg async_exec pattern). The raise must unwind
 * the raising Thread's own C frames. */
#include <ruby.h>
#include <ruby/thread.h>
#include <unistd.h>

static void *nap(void *p) {
    usleep((useconds_t)(size_t)p);
    return NULL;
}

/* blocking_raise(usec, msg): block without the GVL, then raise RuntimeError(msg). */
static VALUE blocking_raise(VALUE self, VALUE usec, VALUE msg) {
    rb_thread_call_without_gvl(nap, (void *)(size_t)NUM2LONG(usec), RUBY_UBF_IO, NULL);
    rb_raise(rb_eRuntimeError, "%s", StringValueCStr(msg));
    return Qnil;
}

/* blocking_ok(usec): block without the GVL, then return usec. */
static VALUE blocking_ok(VALUE self, VALUE usec) {
    rb_thread_call_without_gvl(nap, (void *)(size_t)NUM2LONG(usec), RUBY_UBF_IO, NULL);
    return usec;
}

static VALUE protect_body(VALUE arg) {
    return blocking_raise(Qnil, arg, rb_str_new_cstr("protected"));
}

/* protected_raise(usec): rb_protect around a blocking raise; returns the state. */
static VALUE protected_raise(VALUE self, VALUE usec) {
    int state = 0;
    rb_protect(protect_body, usec, &state);
    rb_set_errinfo(Qnil);
    return INT2NUM(state != 0);
}

void Init_compat7_threads(void) {
    VALUE m = rb_define_module("C7T");
    rb_define_module_function(m, "blocking_raise", blocking_raise, 2);
    rb_define_module_function(m, "blocking_ok", blocking_ok, 1);
    rb_define_module_function(m, "protected_raise", protected_raise, 1);
}
