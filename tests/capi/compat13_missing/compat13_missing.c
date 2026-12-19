#include "ruby.h"

static VALUE fallback(VALUE self, VALUE hash, VALUE value) {
#ifdef ASSUME
    ASSUME(!NIL_P(hash));
#endif
    RHASH_SET_IFNONE(hash, value);
    return hash;
}

static VALUE missing_direct(VALUE self) {
    rb_notimplement();
}

static VALUE as_int(VALUE self, VALUE value) {
    return INT2NUM(rb_long2int(NUM2LONG(value)));
}

void Init_compat13_missing(void) {
    VALUE klass = rb_define_class("C13Missing", rb_cObject);
    rb_define_method(klass, "fallback", fallback, 2);
    rb_define_method(klass, "as_int", as_int, 1);
    rb_define_method(klass, "missing_direct", missing_direct, 0);
    rb_define_method(klass, "missing", RUBY_METHOD_FUNC(rb_f_notimplement), 1);
    rb_define_alias(klass, "also_missing", "missing");
}
