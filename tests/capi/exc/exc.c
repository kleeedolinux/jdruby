#include <ruby.h>

static VALUE log_ary;
static void logs(const char *s) { rb_ary_push(log_ary, rb_str_new_cstr(s)); }

static VALUE m_raise(VALUE self, VALUE cls, VALUE msg) {
    rb_raise(cls, "c raised: %" PRIsVALUE " (%d)", msg, 7);
    return Qnil;
}
static VALUE call_it(VALUE blk) { return rb_funcall(blk, rb_intern("call"), 0); }
static VALUE m_protect(VALUE self, VALUE blk) {
    int state = 0;
    VALUE r = rb_protect(call_it, blk, &state);
    VALUE err = rb_errinfo();
    rb_set_errinfo(Qnil);
    return rb_ary_new_from_args(3, r, INT2FIX(state), state == 6 ? rb_obj_class(err) : Qnil);
}
static VALUE m_protect_rethrow(VALUE self, VALUE blk) {
    int state = 0;
    rb_protect(call_it, blk, &state);
    logs("after protect");
    if (state) rb_jump_tag(state);
    return Qtrue;
}
static VALUE rescuer(VALUE data, VALUE exc) {
    logs("rescuer");
    return rb_ary_new_from_args(2, data, rb_funcall(exc, rb_intern("message"), 0));
}
static VALUE m_rescue2(VALUE self, VALUE blk) {
    return rb_rescue2(call_it, blk, rescuer, ID2SYM(rb_intern("data")), rb_eArgError, rb_eTypeError, (VALUE)0);
}
static VALUE m_rescue(VALUE self, VALUE blk) { return rb_rescue(call_it, blk, rescuer, INT2FIX(1)); }
static VALUE ensurer(VALUE data) { logs("ensure ran"); return Qnil; }
static VALUE m_ensure(VALUE self, VALUE blk) { return rb_ensure(call_it, blk, ensurer, Qnil); }
static VALUE yielder(VALUE v) { return rb_yield(v); }
static VALUE m_yield_ensure(VALUE self) { return rb_ensure(yielder, INT2FIX(1), ensurer, Qnil); }
static VALUE m_yield_twice(VALUE self) {
    VALUE a = rb_yield(INT2FIX(1));
    logs("between yields");
    VALUE b = rb_yield(INT2FIX(2));
    return rb_ary_new_from_args(2, a, b);
}
static VALUE each_cb(RB_BLOCK_CALL_FUNC_ARGLIST(x, data)) {
    rb_ary_push(data, x);
    if (x == INT2FIX(3)) rb_iter_break_value(ID2SYM(rb_intern("broke")));
    return Qnil;
}
static VALUE m_iter_break(VALUE self, VALUE ary) {
    VALUE seen = rb_ary_new();
    VALUE r = rb_block_call(ary, rb_intern("each"), 0, NULL, each_cb, seen);
    return rb_ary_new_from_args(2, r, seen);
}
static VALUE raise_cb(RB_BLOCK_CALL_FUNC_ARGLIST(x, data)) {
    if (x == INT2FIX(2)) rb_raise(rb_eRuntimeError, "in block_call cb %ld", FIX2LONG(x));
    return Qnil;
}
static VALUE m_block_raise(VALUE self, VALUE ary) {
    return rb_block_call(ary, rb_intern("each"), 0, NULL, raise_cb, Qnil);
}
static VALUE catch_cb(RB_BLOCK_CALL_FUNC_ARGLIST(tag, data)) {
    logs("in catch");
    rb_throw_obj(tag, data);
    return Qnil;
}
static VALUE m_catch(VALUE self) {
    return rb_catch_obj(ID2SYM(rb_intern("ctag")), catch_cb, INT2FIX(99));
}
static VALUE m_sys_fail(VALUE self) {
    errno = ENOENT;
    rb_sys_fail("some/path");
    return Qnil;
}
static VALUE m_exc_raise(VALUE self, VALUE cls) {
    VALUE e = rb_exc_new_cstr(cls, "custom");
    rb_iv_set(e, "@extra", INT2FIX(5));
    rb_exc_raise(e);
    return Qnil;
}
/* depth-first nesting: C -> Ruby block -> C ... raising at the bottom */
static VALUE m_nest(VALUE self, VALUE depth, VALUE blk) {
    long d = NUM2LONG(depth);
    if (d == 0) rb_raise(rb_eIndexError, "bottom");
    return rb_funcall(blk, rb_intern("call"), 1, LONG2NUM(d - 1));
}
static VALUE nest_body(VALUE args) {
    return m_nest(Qnil, rb_ary_entry(args, 0), rb_ary_entry(args, 1));
}
static VALUE m_nest_protect(VALUE self, VALUE depth, VALUE blk) {
    int state;
    VALUE r = rb_protect(nest_body, rb_ary_new_from_args(2, depth, blk), &state);
    VALUE e = rb_errinfo();
    rb_set_errinfo(Qnil);
    return rb_ary_new_from_args(3, r, INT2FIX(state), NIL_P(e) ? Qnil : rb_funcall(e, rb_intern("message"), 0));
}
static VALUE m_log(VALUE self) {
    VALUE r = log_ary;
    log_ary = rb_ary_new();
    return r;
}
static VALUE m_check_type(VALUE self, VALUE v) {
    Check_Type(v, T_ARRAY);
    return Qtrue;
}
static VALUE m_frozen(VALUE self, VALUE v) {
    rb_check_frozen(v);
    return Qtrue;
}
static VALUE m_funcall_missing(VALUE self, VALUE v) { return rb_funcall(v, rb_intern("no_such_method"), 0); }

void Init_exc(void) {
    VALUE m = rb_define_module("CapiExc");
    log_ary = rb_ary_new();
    rb_gc_register_address(&log_ary);
    rb_define_module_function(m, "raise", m_raise, 2);
    rb_define_module_function(m, "protect", m_protect, 1);
    rb_define_module_function(m, "protect_rethrow", m_protect_rethrow, 1);
    rb_define_module_function(m, "rescue2", m_rescue2, 1);
    rb_define_module_function(m, "rescue", m_rescue, 1);
    rb_define_module_function(m, "ensure", m_ensure, 1);
    rb_define_module_function(m, "yield_ensure", m_yield_ensure, 0);
    rb_define_module_function(m, "yield_twice", m_yield_twice, 0);
    rb_define_module_function(m, "iter_break", m_iter_break, 1);
    rb_define_module_function(m, "block_raise", m_block_raise, 1);
    rb_define_module_function(m, "catch", m_catch, 0);
    rb_define_module_function(m, "sys_fail", m_sys_fail, 0);
    rb_define_module_function(m, "exc_raise", m_exc_raise, 1);
    rb_define_module_function(m, "nest", m_nest, 2);
    rb_define_module_function(m, "nest_protect", m_nest_protect, 2);
    rb_define_module_function(m, "log", m_log, 0);
    rb_define_module_function(m, "check_type", m_check_type, 1);
    rb_define_module_function(m, "frozen", m_frozen, 1);
    rb_define_module_function(m, "funcall_missing", m_funcall_missing, 1);
}
