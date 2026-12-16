/* compat7: String buffers handed to C are NUL-terminated; RSTRING_PTR never writes
 * (pg-style: write past len, re-read RSTRING_PTR, then set the length). */
#include <ruby.h>
#include <string.h>

/* write "abc" after len, re-read RSTRING_PTR (must not clobber), set_len */
static VALUE pg_style(VALUE self, VALUE base) {
    VALUE s = rb_str_dup(base);
    long len = RSTRING_LEN(s);
    rb_str_modify_expand(s, 16);
    char *p = RSTRING_PTR(s);
    memcpy(p + len, "abc", 3);
    char *q = RSTRING_PTR(s); /* re-read: pg PG_RB_STR_ENSURE_CAPA */
    long off = (long)(q - p);
    q[len + 3] = 'd';
    (void)RSTRING_PTR(s);
    rb_str_set_len(s, len + 4);
    return rb_ary_new_from_args(3, s, LONG2NUM(off), INT2NUM(RSTRING_PTR(s)[RSTRING_LEN(s)]));
}

/* every String returned to C is terminated at len */
static VALUE term_at_len(VALUE self, VALUE s) {
    const char *p = RSTRING_PTR(s);
    return INT2NUM(p[RSTRING_LEN(s)] == 0);
}

static VALUE cstr(VALUE self, VALUE s) {
    const char *p = StringValueCStr(s);
    return rb_ary_new_from_args(2, LONG2NUM((long)strlen(p)), rb_str_new_cstr(p));
}

static VALUE resize(VALUE self, VALUE s, VALUE n) {
    rb_str_resize(s, NUM2LONG(n));
    return rb_ary_new_from_args(2, LONG2NUM(RSTRING_LEN(s)), INT2NUM(RSTRING_PTR(s)[RSTRING_LEN(s)] == 0));
}

static VALUE set_len(VALUE self, VALUE s, VALUE n) {
    rb_str_modify(s);
    rb_str_set_len(s, NUM2LONG(n));
    return INT2NUM(RSTRING_PTR(s)[RSTRING_LEN(s)] == 0);
}

/* fill the whole capacity, then set_len(capacity): still terminated */
static VALUE fill_capa(VALUE self) {
    VALUE s = rb_str_buf_new(10);
    long cap = (long)rb_str_capacity(s);
    memset(RSTRING_PTR(s), 'x', cap);
    rb_str_set_len(s, cap);
    return rb_ary_new_from_args(2, INT2NUM(RSTRING_LEN(s) == cap), INT2NUM(RSTRING_PTR(s)[cap] == 0));
}

/* modify_expand: write past len, set_len, grow far, write again (bytes beyond len do
 * not survive a growth in CRuby: only up to len is defined) */
static VALUE expand_keeps(VALUE self) {
    VALUE s = rb_str_new_cstr("hi");
    rb_str_modify_expand(s, 3);
    memcpy(RSTRING_PTR(s) + 2, "123", 3);
    rb_str_set_len(s, 5);
    rb_str_modify_expand(s, 4000);
    memset(RSTRING_PTR(s) + 5, 'z', 4000);
    rb_str_set_len(s, 4005);
    return rb_ary_new_from_args(3, rb_str_substr(s, 0, 7), LONG2NUM(RSTRING_LEN(s)), INT2NUM(RSTRING_PTR(s)[4005] == 0));
}

/* escape into a fresh buffer like PG::Connection#escape_string */
static VALUE escape(VALUE self, VALUE in) {
    long n = RSTRING_LEN(in);
    VALUE out = rb_str_new(NULL, n * 2);
    const char *a = RSTRING_PTR(in);
    char *b = RSTRING_PTR(out);
    long k = 0;
    for (long i = 0; i < n; i++) {
        if (a[i] == '\'') b[k++] = '\'';
        b[k++] = a[i];
    }
    rb_str_set_len(out, k);
    return rb_ary_new_from_args(2, out, INT2NUM(RSTRING_PTR(out)[k] == 0));
}

void Init_compat7_strterm(void) {
    VALUE m = rb_define_module("C7S");
    rb_define_module_function(m, "pg_style", pg_style, 1);
    rb_define_module_function(m, "term_at_len", term_at_len, 1);
    rb_define_module_function(m, "cstr", cstr, 1);
    rb_define_module_function(m, "resize", resize, 2);
    rb_define_module_function(m, "set_len", set_len, 2);
    rb_define_module_function(m, "fill_capa", fill_capa, 0);
    rb_define_module_function(m, "expand_keeps", expand_keeps, 0);
    rb_define_module_function(m, "escape", escape, 1);
}
