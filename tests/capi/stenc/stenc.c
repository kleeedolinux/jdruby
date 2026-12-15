#include <ruby.h>
#include <ruby/encoding.h>
#include <ruby/st.h>
#include <ruby/thread.h>
#include <ruby/util.h>

static int collect(st_data_t k, st_data_t v, st_data_t arg) {
    rb_ary_push((VALUE)arg, rb_ary_new_from_args(2, LONG2NUM((long)k), LONG2NUM((long)v)));
    return k == 3 ? ST_DELETE : ST_CONTINUE;
}
static int upd(st_data_t *key, st_data_t *value, st_data_t arg, int existing) {
    *value = existing ? *value + 100 : 1;
    return ST_CONTINUE;
}
static VALUE m_st(VALUE self) {
    st_table *t = st_init_numtable();
    for (long i = 1; i <= 5; i++) st_insert(t, (st_data_t)i, (st_data_t)(i * i));
    st_data_t v = 0;
    int found = st_lookup(t, 4, &v);
    int missing = st_lookup(t, 40, &v);
    VALUE acc = rb_ary_new();
    st_foreach(t, collect, (st_data_t)acc);
    st_data_t k = 2, dv;
    int del = st_delete(t, &k, &dv);
    st_update(t, 1, upd, 0);
    st_update(t, 77, upd, 0);
    st_data_t v1, v77;
    st_lookup(t, 1, &v1);
    st_lookup(t, 77, &v77);
    VALUE r = rb_ary_new_from_args(8, INT2FIX(found), INT2FIX(missing), acc, INT2FIX(del), LONG2NUM((long)dv),
                                   LONG2NUM((long)t->num_entries), LONG2NUM((long)v1), LONG2NUM((long)v77));
    st_free_table(t);
    st_table *s = st_init_strtable();
    st_insert(s, (st_data_t)"alpha", 1);
    st_insert(s, (st_data_t)"beta", 2);
    char key[8] = "alpha";
    st_data_t sv = 0;
    st_lookup(s, (st_data_t)key, &sv);
    rb_ary_push(r, LONG2NUM((long)sv));
    st_free_table(s);
    return r;
}
static VALUE m_enc(VALUE self, VALUE s) {
    rb_encoding *e = rb_enc_get(s);
    VALUE r = rb_ary_new();
    rb_ary_push(r, rb_str_new_cstr(rb_enc_name(e)));
    rb_ary_push(r, INT2FIX(rb_enc_mbmaxlen(e)));
    rb_ary_push(r, INT2FIX(rb_enc_get_index(s) == rb_utf8_encindex()));
    rb_ary_push(r, LONG2NUM(rb_enc_strlen(RSTRING_PTR(s), RSTRING_END(s), e)));
    rb_ary_push(r, INT2FIX(ENC_CODERANGE(s) == ENC_CODERANGE_7BIT));
    rb_ary_push(r, INT2FIX(rb_enc_str_asciionly_p(s)));
    int len;
    unsigned int c = rb_enc_codepoint_len(RSTRING_PTR(s), RSTRING_END(s), &len, e);
    rb_ary_push(r, rb_ary_new_from_args(2, UINT2NUM(c), INT2FIX(len)));
    rb_ary_push(r, INT2FIX(rb_enc_precise_mbclen(RSTRING_PTR(s), RSTRING_END(s), e)));
    VALUE b = rb_str_dup(s);
    rb_enc_associate(b, rb_ascii8bit_encoding());
    rb_ary_push(r, rb_obj_encoding(b));
    rb_ary_push(r, rb_enc_from_encoding(rb_usascii_encoding()));
    rb_ary_push(r, rb_enc_str_new("caf\xc3\xa9", 5, rb_utf8_encoding()));
    rb_ary_push(r, rb_enc_uint_chr(0x263a, rb_utf8_encoding()));
    rb_ary_push(r, INT2FIX(rb_enc_find_index("utf-8")));
    rb_ary_push(r, INT2FIX(rb_enc_find_index("no-such-enc")));
    rb_ary_push(r, rb_str_new_cstr(rb_enc_name(rb_to_encoding(rb_str_new_cstr("BINARY")))));
    rb_ary_push(r, rb_enc_associate_index(rb_str_new_cstr("x"), rb_usascii_encindex()));
    rb_ary_push(r, rb_str_new_cstr(rb_enc_name(rb_enc_compatible(s, rb_usascii_str_new_cstr("a")))));
    rb_ary_push(r, rb_str_conv_enc(rb_utf8_str_new_cstr("abc"), rb_utf8_encoding(), rb_usascii_encoding()));
    rb_ary_push(r, rb_str_export_to_enc(rb_utf8_str_new_cstr("x"), rb_utf8_encoding()));
    return r;
}
static VALUE m_enc_check(VALUE self, VALUE a, VALUE b) {
    return rb_str_new_cstr(rb_enc_name(rb_enc_check(a, b)));
}
static void *nogvl_work(void *p) {
    long *n = p;
    long s = 0;
    for (long i = 0; i < *n; i++) s += i;
    *n = s;
    return p;
}
static VALUE m_nogvl(VALUE self, VALUE n) {
    long v = NUM2LONG(n);
    rb_thread_call_without_gvl(nogvl_work, &v, RUBY_UBF_IO, NULL);
    return LONG2NUM(v);
}
static VALUE locked(VALUE m) { return rb_mutex_locked_p(m); }
static VALUE m_mutex(VALUE self) {
    VALUE m = rb_mutex_new();
    VALUE in = rb_mutex_synchronize(m, locked, m);
    return rb_ary_new_from_args(2, in, rb_mutex_locked_p(m));
}
static VALUE m_util(VALUE self) {
    size_t len;
    unsigned long h = ruby_scan_hex("1fz", 3, &len);
    unsigned long o = ruby_scan_oct("17", 2, &len);
    char *d = ruby_strdup("dup");
    VALUE s = rb_str_new_cstr(d);
    xfree(d);
    return rb_ary_new_from_args(4, ULONG2NUM(h), ULONG2NUM(o), s, DBL2NUM(ruby_strtod("2.5e3", NULL)));
}
static VALUE m_thread_local(VALUE self) {
    VALUE t = rb_thread_current();
    rb_thread_local_aset(t, rb_intern("capi_tl"), INT2FIX(3));
    return rb_thread_local_aref(t, rb_intern("capi_tl"));
}

void Init_stenc(void) {
    VALUE m = rb_define_module("CapiStEnc");
    rb_define_module_function(m, "st", m_st, 0);
    rb_define_module_function(m, "enc", m_enc, 1);
    rb_define_module_function(m, "enc_check", m_enc_check, 2);
    rb_define_module_function(m, "nogvl", m_nogvl, 1);
    rb_define_module_function(m, "mutex", m_mutex, 0);
    rb_define_module_function(m, "util", m_util, 0);
    rb_define_module_function(m, "thread_local", m_thread_local, 0);
}
