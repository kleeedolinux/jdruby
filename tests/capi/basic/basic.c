#include <ruby.h>
#include <ruby/encoding.h>

static VALUE m_zero(VALUE self) { return rb_str_new_cstr("zero"); }
static VALUE m_one(VALUE self, VALUE a) { return rb_ary_new_from_args(2, self, a); }
static VALUE m_three(VALUE self, VALUE a, VALUE b, VALUE c) { return rb_ary_new_from_args(3, a, b, c); }
static VALUE m_fifteen(VALUE self, VALUE a1, VALUE a2, VALUE a3, VALUE a4, VALUE a5, VALUE a6, VALUE a7,
                       VALUE a8, VALUE a9, VALUE a10, VALUE a11, VALUE a12, VALUE a13, VALUE a14, VALUE a15) {
    return LONG2NUM(NUM2LONG(a1) + NUM2LONG(a15) + NUM2LONG(a8));
}
static VALUE m_var(int argc, VALUE *argv, VALUE self) {
    VALUE r = rb_ary_new();
    for (int i = 0; i < argc; i++) rb_ary_push(r, argv[i]);
    return r;
}
static VALUE m_ary(VALUE self, VALUE args) { return rb_ary_new_from_args(2, INT2FIX(RARRAY_LEN(args)), args); }
static VALUE m_scan(int argc, VALUE *argv, VALUE self) {
    VALUE a, b, rest, c, kw, blk;
    int n = rb_scan_args(argc, argv, "11*1:&", &a, &b, &rest, &c, &kw, &blk);
    return rb_ary_new_from_args(7, INT2FIX(n), a, b, rest, c, kw, NIL_P(blk) ? Qfalse : Qtrue);
}
static VALUE m_kw(int argc, VALUE *argv, VALUE self) {
    VALUE opts = Qnil;
    ID ids[3];
    VALUE vals[3];
    rb_scan_args(argc, argv, "0:", &opts);
    ids[0] = rb_intern("req"); ids[1] = rb_intern("opt"); ids[2] = rb_intern("other");
    rb_get_kwargs(opts, ids, 1, 2, vals);
    return rb_ary_new_from_args(3, vals[0], RB_UNDEF_P(vals[1]) ? ID2SYM(rb_intern("undef")) : vals[1],
                                RB_UNDEF_P(vals[2]) ? ID2SYM(rb_intern("undef")) : vals[2]);
}
static VALUE m_types(VALUE self, VALUE v) {
    return rb_ary_new_from_args(6, INT2FIX(TYPE(v)), RB_TYPE_P(v, T_STRING) ? Qtrue : Qfalse,
                                FIXNUM_P(v) ? Qtrue : Qfalse, SYMBOL_P(v) ? Qtrue : Qfalse,
                                RTEST(v) ? Qtrue : Qfalse, NIL_P(v) ? Qtrue : Qfalse);
}
static VALUE m_strings(VALUE self, VALUE s) {
    VALUE r = rb_str_new("ab\0c", 4);
    rb_str_cat(r, "de", 2);
    rb_str_cat2(r, "fg");
    rb_str_append(r, s);
    VALUE f = rb_sprintf("<%d|%5.2f|%s|%" PRIsVALUE "|%+" PRIsVALUE "|%ld|%c|%x>", 42, 3.14159, "cs", s, s, -7L, 'Z', 255);
    VALUE buf = rb_str_buf_new(10);
    char *p = RSTRING_PTR(buf);
    memcpy(p, "hello", 5);
    rb_str_set_len(buf, 5);
    rb_str_resize(buf, 3);
    VALUE u = rb_utf8_str_new_cstr("h\xc3\xa9llo");
    return rb_ary_new_from_args(8, r, LONG2NUM(RSTRING_LEN(r)), f, buf, u, rb_str_length(u),
                                rb_obj_encoding(u), rb_obj_encoding(rb_str_new_cstr("x")));
}
static VALUE m_strval(VALUE self, VALUE v) {
    StringValue(v);
    return rb_str_new_cstr(StringValueCStr(v));
}
static VALUE m_arrays(VALUE self, VALUE a) {
    VALUE r = rb_ary_new_capa(4);
    long i;
    for (i = 0; i < RARRAY_LEN(a); i++) rb_ary_push(r, rb_ary_entry(a, i));
    rb_ary_store(r, 6, INT2FIX(6));
    rb_ary_unshift(r, ID2SYM(rb_intern("first")));
    VALUE p = rb_ary_pop(r);
    VALUE s = rb_ary_shift(r);
    const VALUE *ptr = RARRAY_CONST_PTR(a);
    VALUE sum = INT2FIX(0);
    for (i = 0; i < RARRAY_LEN(a); i++) if (FIXNUM_P(ptr[i])) sum = LONG2NUM(FIX2LONG(sum) + FIX2LONG(ptr[i]));
    return rb_ary_new_from_args(6, r, p, s, sum, RARRAY_AREF(a, 0), rb_ary_join(a, rb_str_new_cstr("-")));
}
static int hash_iter(VALUE k, VALUE v, VALUE acc) {
    rb_ary_push(acc, rb_ary_new_from_args(2, k, v));
    if (k == ID2SYM(rb_intern("stop"))) return ST_STOP;
    return ST_CONTINUE;
}
static VALUE m_hashes(VALUE self, VALUE h) {
    VALUE r = rb_hash_new();
    rb_hash_aset(r, ID2SYM(rb_intern("a")), INT2FIX(1));
    rb_hash_aset(r, rb_str_new_cstr("b"), INT2FIX(2));
    VALUE acc = rb_ary_new();
    rb_hash_foreach(h, hash_iter, acc);
    return rb_ary_new_from_args(6, r, rb_hash_aref(r, ID2SYM(rb_intern("a"))), rb_hash_lookup2(r, INT2FIX(9), ID2SYM(rb_intern("none"))),
                                acc, rb_hash_size(h), rb_hash_delete(r, ID2SYM(rb_intern("a"))));
}
static VALUE m_nums(VALUE self, VALUE big) {
    VALUE r = rb_ary_new();
    rb_ary_push(r, LONG2NUM(FIXNUM_MAX));
    rb_ary_push(r, LONG2NUM(FIXNUM_MAX + 1));
    rb_ary_push(r, ULONG2NUM(ULONG_MAX));
    rb_ary_push(r, LL2NUM(LLONG_MIN));
    rb_ary_push(r, DBL2NUM(1.5));
    rb_ary_push(r, rb_float_new(1e300 * 10));
    rb_ary_push(r, INT2NUM(NUM2INT(INT2FIX(-5))));
    rb_ary_push(r, DBL2NUM(NUM2DBL(INT2FIX(3))));
    rb_ary_push(r, ULL2NUM(NUM2ULL(big)));
    rb_ary_push(r, rb_cstr2inum("123456789012345678901234567890", 10));
    rb_ary_push(r, rb_Integer(rb_str_new_cstr("0x1f")));
    rb_ary_push(r, rb_big2str(rb_cstr2inum("-98765432109876543210", 10), 16));
    rb_ary_push(r, DBL2NUM(RFLOAT_VALUE(DBL2NUM(2.25))));
    unsigned char buf[16];
    int sign = rb_integer_pack(big, buf, 2, 8, 0, INTEGER_PACK_LITTLE_ENDIAN | INTEGER_PACK_2COMP);
    rb_ary_push(r, INT2FIX(sign));
    rb_ary_push(r, rb_integer_unpack(buf, 2, 8, 0, INTEGER_PACK_LITTLE_ENDIAN | INTEGER_PACK_2COMP));
    rb_ary_push(r, rb_rational_new(INT2FIX(3), INT2FIX(6)));
    rb_ary_push(r, rb_complex_new(INT2FIX(1), INT2FIX(2)));
    return r;
}
static VALUE m_num2int_err(VALUE self, VALUE v) { return INT2NUM(NUM2INT(v)); }
static VALUE m_num2long_err(VALUE self, VALUE v) { return LONG2NUM(NUM2LONG(v)); }
static VALUE m_syms(VALUE self, VALUE s) {
    ID id = rb_intern("hello_sym");
    return rb_ary_new_from_args(5, ID2SYM(id), rb_id2str(id), rb_str_new_cstr(rb_id2name(SYM2ID(s))),
                                ID2SYM(rb_to_id(rb_str_new_cstr("from_str"))), rb_sym2str(s));
}
static VALUE m_call(VALUE self, VALUE obj) {
    VALUE a = rb_funcall(obj, rb_intern("+"), 1, INT2FIX(10));
    VALUE b = rb_funcall(rb_cObject, rb_intern("const_get"), 1, ID2SYM(rb_intern("String")));
    VALUE c = rb_funcallv(rb_str_new_cstr("abc"), rb_intern("upcase"), 0, NULL);
    return rb_ary_new_from_args(4, a, b, c, rb_class_name(rb_obj_class(obj)));
}

void Init_basic(void) {
    VALUE m = rb_define_module("CapiBasic");
    VALUE c = rb_define_class_under(m, "Thing", rb_cObject);
    rb_define_method(c, "zero", m_zero, 0);
    rb_define_method(c, "one", m_one, 1);
    rb_define_method(c, "three", m_three, 3);
    rb_define_method(c, "fifteen", m_fifteen, 15);
    rb_define_method(c, "var", m_var, -1);
    rb_define_method(c, "ary", m_ary, -2);
    rb_define_singleton_method(c, "scan", m_scan, -1);
    rb_define_module_function(m, "kw", m_kw, -1);
    rb_define_module_function(m, "types", m_types, 1);
    rb_define_module_function(m, "strings", m_strings, 1);
    rb_define_module_function(m, "strval", m_strval, 1);
    rb_define_module_function(m, "arrays", m_arrays, 1);
    rb_define_module_function(m, "hashes", m_hashes, 1);
    rb_define_module_function(m, "nums", m_nums, 1);
    rb_define_module_function(m, "num2int", m_num2int_err, 1);
    rb_define_module_function(m, "num2long", m_num2long_err, 1);
    rb_define_module_function(m, "syms", m_syms, 1);
    rb_define_module_function(m, "call", m_call, 1);
    rb_define_const(m, "VERSION", rb_str_new_cstr("1.0"));
    rb_define_private_method(c, "secret", m_zero, 0);
    rb_define_alias(c, "nothing", "zero");
    rb_define_attr(c, "attr", 1, 1);
}
