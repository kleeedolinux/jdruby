/* A suspended C callback must keep its own error and jump target. */
#include <ruby.h>

static VALUE invoke(VALUE callback) {
    return rb_funcall(callback, rb_intern("call"), 0);
}

static VALUE protected_jump(VALUE self, VALUE callback, VALUE pause) {
    int state = 0;
    VALUE result = rb_protect(invoke, callback, &state);
    if (state) {
        invoke(pause);
        rb_gc_start();
        rb_jump_tag(state);
    }
    return result;
}

void Init_compat13_protected(void) {
    VALUE m = rb_define_module("C13Protected");
    rb_define_module_function(m, "defer", protected_jump, 2);
}
