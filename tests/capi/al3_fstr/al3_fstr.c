/* al3: C-API interned strings share the frozen-literal fstring table
 * (msgpack freeze: true keys must be equal? to "lit".freeze). */
#include <ruby.h>
#include <ruby/encoding.h>

static VALUE enc_interned(VALUE self, VALUE s) {
    return rb_enc_interned_str(RSTRING_PTR(s), RSTRING_LEN(s), rb_utf8_encoding());
}
static VALUE to_interned(VALUE self, VALUE s) {
    return rb_str_to_interned_str(s);
}

void Init_al3_fstr(void) {
    VALUE m = rb_define_module("AL3FS");
    rb_define_module_function(m, "enc_interned", enc_interned, 1);
    rb_define_module_function(m, "to_interned", to_interned, 1);
}
