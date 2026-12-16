/* compat6: C-API functions fixed or added by compat5/compat6 without a capi test:
 * rb_iv_get/rb_iv_set, rb_id2str encoding, interned strings, Range and Data/Struct API,
 * typed data dsize (ObjectSpace.memsize_of), rb_enc_str_buf_cat, rb_io_set_nonblock,
 * ruby_stack_check. */
#include <ruby.h>
#include <ruby/encoding.h>
#include <ruby/io.h>
#include <fcntl.h>

static VALUE m_iv(VALUE self, VALUE obj, VALUE val) {
    rb_iv_set(obj, "@c6", val);
    rb_iv_set(obj, "plain", val); /* no '@': hidden from Ruby, as in CRuby */
    return rb_ary_new_from_args(3, rb_iv_get(obj, "@c6"), rb_iv_get(obj, "plain"), rb_iv_get(obj, "@missing"));
}

static VALUE m_id2str(VALUE self, VALUE sym) {
    VALUE s = rb_id2str(SYM2ID(sym));
    return rb_ary_new_from_args(3, s, rb_str_new_cstr(rb_enc_name(rb_enc_get(s))), RB_OBJ_FROZEN(s) ? Qtrue : Qfalse);
}

static VALUE m_interned(VALUE self, VALUE str) {
    VALUE a = rb_str_to_interned_str(str);
    VALUE b = rb_interned_str(RSTRING_PTR(str), RSTRING_LEN(str));
    VALUE c = rb_interned_str_cstr("c6lit");
    VALUE d = rb_interned_str_cstr("c6lit");
    return rb_ary_new_from_args(6, a, RB_OBJ_FROZEN(a) ? Qtrue : Qfalse, rb_equal(a, b),
                                RB_OBJ_FROZEN(b) ? Qtrue : Qfalse, c, c == d ? Qtrue : Qfalse);
}

static VALUE m_range(VALUE self, VALUE lo, VALUE hi, VALUE excl) {
    VALUE r = rb_range_new(lo, hi, RTEST(excl));
    VALUE b, e;
    int x = 0;
    int ok = rb_range_values(r, &b, &e, &x);
    long beg = 0, len = 0;
    VALUE bl = rb_range_beg_len(r, &beg, &len, 10, 0);
    return rb_ary_new_from_args(6, r, ok ? Qtrue : Qfalse, b, e, x ? Qtrue : Qfalse,
                                RTEST(bl) ? rb_ary_new_from_args(2, LONG2NUM(beg), LONG2NUM(len)) : bl);
}

static VALUE m_range_values_other(VALUE self, VALUE obj) {
    VALUE b = Qnil, e = Qnil;
    int x = 0;
    int ok = rb_range_values(obj, &b, &e, &x);
    return rb_ary_new_from_args(4, ok ? Qtrue : Qfalse, b, e, x ? Qtrue : Qfalse);
}

static VALUE m_struct(VALUE self, VALUE st) {
    long nmem = RARRAY_LEN(rb_struct_members(st));
    VALUE first = rb_struct_aref(st, INT2FIX(0));
    rb_struct_aset(st, INT2FIX(1), rb_str_new_cstr("set"));
    return rb_ary_new_from_args(4, LONG2NUM(nmem), first, rb_struct_getmember(st, rb_intern("b")), rb_struct_size(st));
}

static VALUE m_data_define(VALUE self) {
    VALUE klass = rb_data_define(0, "x", "y", NULL);
    VALUE obj = rb_funcall(klass, rb_intern("new"), 2, INT2FIX(1), INT2FIX(2));
    /* oj's Data loader: allocate, fill the slots with RSTRUCT_SET, then freeze */
    VALUE raw = rb_obj_alloc(klass);
    RSTRUCT_SET(raw, 0, rb_str_new_cstr("via RSTRUCT_SET"));
    RSTRUCT_SET(raw, 1, INT2FIX(7));
    rb_obj_freeze(raw);
    return rb_ary_new_from_args(5, rb_funcall(klass, rb_intern("members"), 0), obj,
                                rb_struct_aref(obj, INT2FIX(1)), raw, RSTRUCT_GET(raw, 0));
}

static size_t c6_dsize(const void *p) { return 4096; }
static const rb_data_type_t c6_type = {
    "compat6_blob", {0, RUBY_TYPED_DEFAULT_FREE, c6_dsize,}, 0, 0, RUBY_TYPED_FREE_IMMEDIATELY,
};
static VALUE m_blob(VALUE self) {
    void *p = ruby_xmalloc(16);
    return TypedData_Wrap_Struct(rb_cObject, &c6_type, p);
}

static VALUE m_buf_cat(VALUE self, VALUE str, VALUE enc_name) {
    rb_encoding *enc = rb_enc_find(StringValueCStr(enc_name));
    const char *u = "\xc3\xa9t\xc3\xa9";
    VALUE r = rb_enc_str_buf_cat(str, u, 5, enc);
    return rb_ary_new_from_args(3, r, rb_str_new_cstr(rb_enc_name(rb_enc_get(r))), r == str ? Qtrue : Qfalse);
}

static VALUE m_nonblock(VALUE self, VALUE io) {
    rb_io_t *fptr;
    GetOpenFile(io, fptr);
    int fd = rb_io_descriptor(io);
    fcntl(fd, F_SETFL, fcntl(fd, F_GETFL) & ~O_NONBLOCK); /* CRuby pipes start nonblocking, jdruby's do not */
    int before = fcntl(fd, F_GETFL) & O_NONBLOCK ? 1 : 0;
    rb_io_set_nonblock(fptr);
    int after = fcntl(fd, F_GETFL) & O_NONBLOCK ? 1 : 0;
    return rb_ary_new_from_args(2, INT2FIX(before), INT2FIX(after));
}

/* pg's PG_RB_STR_ENSURE_CAPA pattern: write past the length into the capacity, ask
 * RSTRING_PTR again for an offset, grow, then set the length */
static VALUE m_write_past_len(VALUE self) {
    VALUE str = rb_str_new(NULL, 0);
    char *cur = RSTRING_PTR(str);
    char *end = cur + rb_str_capacity(str);
    const char *src = "{1.23,3.45}";
    for (const char *c = src; *c; c++) {
        if (cur + 1 >= end) {
            long curr_len = cur - RSTRING_PTR(str);
            long curr_capa = rb_str_capacity(str);
            rb_str_set_len(str, curr_len);
            rb_str_modify_expand(str, (curr_len + 1) * 2 - curr_capa);
            cur = RSTRING_PTR(str) + curr_len;
            end = RSTRING_PTR(str) + rb_str_capacity(str);
        }
        long off = cur - RSTRING_PTR(str); /* RSTRING_PTR again, with bytes past len */
        cur = RSTRING_PTR(str) + off;
        *cur++ = *c;
    }
    rb_str_set_len(str, cur - RSTRING_PTR(str));
    return str;
}

static VALUE m_stack_check(VALUE self) {
    return ruby_stack_check() ? Qtrue : Qfalse;
}

void Init_compat6_backfill(void) {
    VALUE m = rb_define_module("C6");
    rb_define_module_function(m, "iv", m_iv, 2);
    rb_define_module_function(m, "id2str", m_id2str, 1);
    rb_define_module_function(m, "interned", m_interned, 1);
    rb_define_module_function(m, "range", m_range, 3);
    rb_define_module_function(m, "range_values_other", m_range_values_other, 1);
    rb_define_module_function(m, "struct", m_struct, 1);
    rb_define_module_function(m, "data_define", m_data_define, 0);
    rb_define_module_function(m, "blob", m_blob, 0);
    rb_define_module_function(m, "buf_cat", m_buf_cat, 2);
    rb_define_module_function(m, "nonblock", m_nonblock, 1);
    rb_define_module_function(m, "stack_check", m_stack_check, 0);
    rb_define_module_function(m, "write_past_len", m_write_past_len, 0);
}
