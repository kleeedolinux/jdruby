// compat3: the C API sees every encoding, not only UTF-8 / US-ASCII / BINARY
#include <ruby.h>
#include <ruby/encoding.h>

static VALUE enc_info(VALUE self, VALUE str) {
    rb_encoding *e = rb_enc_get(str);
    int idx = rb_enc_get_index(str);
    VALUE a = rb_ary_new();
    rb_ary_push(a, rb_str_new_cstr(rb_enc_name(e)));
    rb_ary_push(a, INT2NUM(rb_enc_mbminlen(e)));
    rb_ary_push(a, INT2NUM(rb_enc_mbmaxlen(e)));
    rb_ary_push(a, rb_enc_asciicompat(e) ? Qtrue : Qfalse);
    rb_ary_push(a, rb_enc_from_encoding(rb_enc_from_index(idx)));
    return a;
}

static VALUE find(VALUE self, VALUE name) {
    int i = rb_enc_find_index(StringValueCStr(name));
    if (i < 0) return Qnil;
    return rb_enc_from_encoding(rb_enc_from_index(i));
}

static VALUE make(VALUE self, VALUE bytes, VALUE name) {
    rb_encoding *e = rb_enc_find(StringValueCStr(name));
    return rb_enc_str_new(RSTRING_PTR(bytes), RSTRING_LEN(bytes), e);
}

static VALUE assoc(VALUE self, VALUE str, VALUE encobj) {
    return rb_enc_associate(rb_str_dup(str), rb_to_encoding(encobj));
}

void Init_encs(void) {
    VALUE m = rb_define_module("Encs");
    rb_define_module_function(m, "info", enc_info, 1);
    rb_define_module_function(m, "find", find, 1);
    rb_define_module_function(m, "make", make, 2);
    rb_define_module_function(m, "assoc", assoc, 2);
}
