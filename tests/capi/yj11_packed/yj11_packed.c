/* yj11: RARRAY_PTR of a packed (all-fixnum / all-float) Array: reads and
 * writes through the pointer, heap objects stored through it stay alive. */
#include <ruby.h>

static VALUE sum_ptr(VALUE self, VALUE a) {
    const VALUE *p = RARRAY_CONST_PTR(a);
    long n = RARRAY_LEN(a), s = 0;
    for (long i = 0; i < n; i++) s += FIXNUM_P(p[i]) ? FIX2LONG(p[i]) : 1000;
    return LONG2NUM(s);
}

/* stores fresh Strings through RARRAY_PTR, then allocates a lot */
static VALUE fill_strings(VALUE self, VALUE a) {
    long n = RARRAY_LEN(a);
    VALUE *p = RARRAY_PTR(a);
    for (long i = 0; i < n; i++) p[i] = rb_sprintf("s%ld", i);
    for (long i = 0; i < 20000; i++) rb_str_new_cstr("garbage garbage garbage");
    rb_gc_start();
    return a;
}

static VALUE entry_store(VALUE self, VALUE a) {
    VALUE e = rb_ary_entry(a, 1);
    rb_ary_store(a, 0, rb_str_new_cstr("first"));
    rb_ary_push(a, DBL2NUM(2.5));
    rb_gc_start();
    return rb_ary_new_from_args(2, e, a);
}

void Init_yj11_packed(void) {
    VALUE m = rb_define_module("YJ11P");
    rb_define_module_function(m, "sum_ptr", sum_ptr, 1);
    rb_define_module_function(m, "fill_strings", fill_strings, 1);
    rb_define_module_function(m, "entry_store", entry_store, 1);
}
