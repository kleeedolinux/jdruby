#include <ruby.h>

static VALUE g_var = Qnil;
static VALUE g_ro;
static VALUE cBase, cDerived, mMix;

static VALUE base_init(int argc, VALUE *argv, VALUE self) {
    rb_iv_set(self, "@args", rb_ary_new_from_values(argc, argv));
    return self;
}
static VALUE base_greet(VALUE self, VALUE who) { return rb_sprintf("base hello %" PRIsVALUE, who); }
static VALUE derived_greet(VALUE self, VALUE who) {
    VALUE s = rb_call_super(1, &who);
    return rb_str_cat2(rb_str_dup(s), " (derived)");
}
static VALUE mix_hi(VALUE self) { return ID2SYM(rb_intern("mixed")); }

static VALUE m_classes(VALUE self) {
    VALUE r = rb_ary_new();
    rb_ary_push(r, rb_class_name(cDerived));
    rb_ary_push(r, rb_class_superclass(cDerived));
    rb_ary_push(r, rb_obj_is_kind_of(rb_class_new_instance(0, NULL, cDerived), cBase));
    rb_ary_push(r, rb_obj_is_instance_of(rb_class_new_instance(0, NULL, cDerived), cBase));
    rb_ary_push(r, rb_path2class("CapiObj::Derived"));
    rb_ary_push(r, rb_mod_include_p(cDerived, mMix));
    rb_ary_push(r, rb_str_new_cstr(rb_class2name(cBase)));
    rb_ary_push(r, rb_str_new_cstr(rb_obj_classname(INT2FIX(1))));
    rb_ary_push(r, rb_class_real(rb_singleton_class(rb_str_new_cstr("x"))));
    rb_ary_push(r, rb_define_class_under(rb_path2class("CapiObj"), "Base", rb_cObject));
    VALUE anon = rb_class_new(cBase);
    rb_ary_push(r, rb_class_superclass(anon));
    rb_ary_push(r, rb_mod_name(anon));
    VALUE mod = rb_define_module_under(rb_path2class("CapiObj"), "Inner");
    rb_ary_push(r, rb_class_name(mod));
    rb_ary_push(r, INT2FIX(rb_method_boundp(cDerived, rb_intern("greet"), 0)));
    rb_ary_push(r, INT2FIX(rb_method_boundp(cDerived, rb_intern("nope"), 0)));
    return r;
}
static VALUE m_superclass_mismatch(VALUE self) {
    return rb_define_class_under(rb_path2class("CapiObj"), "Derived", rb_cString);
}
static VALUE m_new(int argc, VALUE *argv, VALUE self) {
    VALUE o = rb_class_new_instance(argc, argv, cDerived);
    return rb_ary_new_from_args(2, o, rb_iv_get(o, "@args"));
}
static VALUE m_alloc_init(VALUE self) {
    VALUE o = rb_obj_alloc(cDerived);
    VALUE a[2] = { INT2FIX(1), INT2FIX(2) };
    rb_obj_call_init(o, 2, a);
    return rb_iv_get(o, "@args");
}
static VALUE m_consts(VALUE self) {
    VALUE m = rb_path2class("CapiObj");
    rb_const_set(m, rb_intern("SETC"), INT2FIX(5));
    return rb_ary_new_from_args(6, rb_const_get(m, rb_intern("SETC")), INT2FIX(rb_const_defined(m, rb_intern("SETC"))),
                                INT2FIX(rb_const_defined(m, rb_intern("NOPE"))), rb_const_get(rb_cObject, rb_intern("Integer")),
                                rb_const_get_at(m, rb_intern("Derived")), rb_const_get(m, rb_intern("PI_ISH")));
}
static VALUE m_const_missing(VALUE self) { return rb_const_get(rb_path2class("CapiObj"), rb_intern("Missing")); }
static VALUE m_ivars(VALUE self, VALUE o) {
    rb_ivar_set(o, rb_intern("@c_set"), INT2FIX(1));
    rb_iv_set(o, "@iv_set", INT2FIX(2));
    return rb_ary_new_from_args(5, rb_ivar_get(o, rb_intern("@ruby_set")), rb_ivar_get(o, rb_intern("@c_set")),
                                rb_ivar_defined(o, rb_intern("@iv_set")), rb_ivar_defined(o, rb_intern("@none")),
                                rb_attr_get(o, rb_intern("ruby_set")));
}
static VALUE m_cvars(VALUE self) {
    rb_cv_set(cBase, "@@count", INT2FIX(10));
    rb_cvar_set(cBase, rb_intern("@@other"), INT2FIX(11));
    return rb_ary_new_from_args(3, rb_cv_get(cBase, "@@count"), rb_cvar_get(cDerived, rb_intern("@@other")),
                                rb_cvar_defined(cBase, rb_intern("@@count")));
}
static VALUE m_gvars(VALUE self) {
    rb_gv_set("$capi_gv", INT2FIX(42));
    g_var = rb_str_new_cstr("from C");
    return rb_ary_new_from_args(2, rb_gv_get("$capi_gv"), rb_gv_get("$capi_ruby"));
}
static VALUE m_gvar_c(VALUE self) { return g_var; }
static VALUE m_objs(VALUE self, VALUE o) {
    VALUE r = rb_ary_new();
    rb_ary_push(r, rb_inspect(o));
    rb_ary_push(r, rb_obj_as_string(o));
    rb_ary_push(r, rb_equal(o, rb_obj_dup(o)));
    rb_ary_push(r, INT2FIX(rb_eql(INT2FIX(1), INT2FIX(1))));
    rb_ary_push(r, INT2FIX(rb_respond_to(o, rb_intern("upcase"))));
    rb_ary_push(r, rb_obj_frozen_p(o));
    VALUE f = rb_obj_freeze(rb_str_new_cstr("ice"));
    rb_ary_push(r, rb_obj_frozen_p(f));
    rb_ary_push(r, OBJ_FROZEN(f) ? Qtrue : Qfalse);
    rb_ary_push(r, rb_obj_class(rb_obj_clone(o)));
    rb_ary_push(r, rb_class_of(Qnil));
    rb_ary_push(r, rb_class_of(Qtrue));
    rb_ary_push(r, rb_class_of(DBL2NUM(1.5)));
    rb_ary_push(r, rb_class_of(ID2SYM(rb_intern("s"))));
    rb_ary_push(r, rb_funcall(rb_obj_id(o), rb_intern("class"), 0));
    rb_ary_push(r, rb_any_to_s(o) != Qnil ? Qtrue : Qfalse);
    rb_ary_push(r, rb_Array(INT2FIX(1)));
    rb_ary_push(r, rb_String(INT2FIX(12)));
    rb_ary_push(r, rb_Float(rb_str_new_cstr("2.5")));
    rb_ary_push(r, rb_check_string_type(INT2FIX(1)));
    rb_ary_push(r, rb_check_array_type(rb_str_new_cstr("s")));
    rb_ary_push(r, rb_check_hash_type(rb_hash_new()));
    rb_ary_push(r, rb_convert_type(INT2FIX(5), T_STRING, "String", "to_s"));
    return r;
}
static VALUE m_eval(VALUE self, VALUE src) {
    int state = 0;
    VALUE a = rb_eval_string(StringValueCStr(src));
    VALUE b = rb_eval_string_protect("raise 'in eval'", &state);
    rb_set_errinfo(Qnil);
    return rb_ary_new_from_args(3, a, b, INT2FIX(state));
}
static VALUE m_require(VALUE self, VALUE name) { return rb_require(StringValueCStr(name)); }
static VALUE m_struct(VALUE self) {
    VALUE st = rb_struct_define(NULL, "x", "y", NULL);
    VALUE pt = rb_struct_new(st, INT2FIX(1), INT2FIX(2));
    VALUE named = rb_struct_define_under(rb_path2class("CapiObj"), "Pair", "a", "b", NULL);
    return rb_ary_new_from_args(6, rb_struct_aref(pt, INT2FIX(0)), rb_struct_getmember(pt, rb_intern("y")),
                                rb_funcall(pt, rb_intern("members"), 0), rb_class_name(named),
                                rb_struct_aset(pt, INT2FIX(1), INT2FIX(9)), pt);
}
static VALUE m_range(VALUE self, VALUE r) {
    VALUE b, e;
    int excl;
    long beg, len;
    rb_range_values(r, &b, &e, &excl);
    VALUE ok = rb_range_beg_len(r, &beg, &len, 10, 0);
    return rb_ary_new_from_args(6, b, e, INT2FIX(excl), ok, LONG2NUM(beg), LONG2NUM(len));
}
static VALUE m_new_range(VALUE self) { return rb_range_new(INT2FIX(1), INT2FIX(5), 1); }
static VALUE m_time(VALUE self) {
    VALUE t = rb_time_new(1000000000, 500000);
    struct timeval tv = rb_time_timeval(t);
    struct timespec ts = rb_time_timespec(rb_time_nano_new(5, 123));
    return rb_ary_new_from_args(4, rb_funcall(t, rb_intern("to_i"), 0), LONG2NUM(tv.tv_usec), LONG2NUM(ts.tv_sec), LONG2NUM(ts.tv_nsec));
}
static VALUE m_marshal(VALUE self, VALUE v) { return rb_marshal_load(rb_marshal_dump(v, Qnil)); }
static VALUE m_singleton(VALUE self, VALUE o) {
    rb_define_singleton_method(o, "only_me", mix_hi, 0);
    rb_extend_object(o, mMix);
    return rb_funcall(o, rb_intern("only_me"), 0);
}
static VALUE m_undef(VALUE self) {
    rb_undef_method(cDerived, "to_remove");
    return Qnil;
}
static VALUE to_remove(VALUE self) { return Qtrue; }
static VALUE m_warn(VALUE self) {
    rb_warn("capi warning %d", 1);
    rb_warning("verbose only %d", 2);
    return Qnil;
}
static VALUE m_gc(VALUE self) {
    rb_gc();
    rb_gc_start();
    rb_gc_adjust_memory_usage(1024);
    rb_gc_adjust_memory_usage(-1024);
    void *p = xmalloc(100);
    p = xrealloc(p, 200);
    int *ip = ALLOC_N(int, 10);
    REALLOC_N(ip, int, 20);
    ip[19] = 7;
    long v = ip[19];
    xfree(ip);
    xfree(p);
    VALUE tmp;
    char *buf = ALLOCV_N(char, tmp, 64);
    buf[0] = 'z';
    ALLOCV_END(tmp);
    return rb_ary_new_from_args(2, LONG2NUM(v), rb_gc_count() > 0 ? Qtrue : Qfalse);
}

void Init_obj(void) {
    VALUE m = rb_define_module("CapiObj");
    mMix = rb_define_module_under(m, "Mix");
    rb_define_method(mMix, "hi", mix_hi, 0);
    cBase = rb_define_class_under(m, "Base", rb_cObject);
    rb_define_method(cBase, "initialize", base_init, -1);
    rb_define_method(cBase, "greet", base_greet, 1);
    cDerived = rb_define_class_under(m, "Derived", cBase);
    rb_define_method(cDerived, "greet", derived_greet, 1);
    rb_define_method(cDerived, "to_remove", to_remove, 0);
    rb_include_module(cDerived, mMix);
    rb_define_const(m, "PI_ISH", DBL2NUM(3.14));
    rb_define_variable("$capi_c_var", &g_var);
    g_ro = INT2FIX(77);
    rb_define_readonly_variable("$capi_ro", &g_ro);
    rb_define_module_function(m, "classes", m_classes, 0);
    rb_define_module_function(m, "superclass_mismatch", m_superclass_mismatch, 0);
    rb_define_module_function(m, "new", m_new, -1);
    rb_define_module_function(m, "alloc_init", m_alloc_init, 0);
    rb_define_module_function(m, "consts", m_consts, 0);
    rb_define_module_function(m, "const_missing_", m_const_missing, 0);
    rb_define_module_function(m, "ivars", m_ivars, 1);
    rb_define_module_function(m, "cvars", m_cvars, 0);
    rb_define_module_function(m, "gvars", m_gvars, 0);
    rb_define_module_function(m, "gvar_c", m_gvar_c, 0);
    rb_define_module_function(m, "objs", m_objs, 1);
    rb_define_module_function(m, "eval", m_eval, 1);
    rb_define_module_function(m, "require", m_require, 1);
    rb_define_module_function(m, "struct", m_struct, 0);
    rb_define_module_function(m, "range", m_range, 1);
    rb_define_module_function(m, "new_range", m_new_range, 0);
    rb_define_module_function(m, "time", m_time, 0);
    rb_define_module_function(m, "marshal", m_marshal, 1);
    rb_define_module_function(m, "singleton", m_singleton, 1);
    rb_define_module_function(m, "undef", m_undef, 0);
    rb_define_module_function(m, "warn", m_warn, 0);
    rb_define_module_function(m, "gc", m_gc, 0);
}
