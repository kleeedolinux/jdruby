#include <ruby.h>

static VALUE m_yield_values(VALUE self) {
    VALUE a = rb_yield_values(2, INT2FIX(1), INT2FIX(2));
    VALUE b = rb_yield_values(0);
    VALUE c = rb_yield(rb_ary_new_from_args(2, INT2FIX(3), INT2FIX(4)));
    VALUE args[3] = { INT2FIX(5), INT2FIX(6), INT2FIX(7) };
    VALUE d = rb_yield_values2(3, args);
    VALUE e = rb_yield_splat(rb_ary_new_from_args(2, INT2FIX(8), INT2FIX(9)));
    return rb_ary_new_from_args(5, a, b, c, d, e);
}
static VALUE m_given(VALUE self) { return rb_block_given_p() ? Qtrue : Qfalse; }
static VALUE m_block_proc(VALUE self) {
    VALUE p = rb_block_proc();
    return rb_ary_new_from_args(3, rb_obj_class(p), rb_proc_call(p, rb_ary_new_from_args(1, INT2FIX(10))),
                                INT2FIX(rb_proc_arity(p)));
}
static VALUE map_cb(RB_BLOCK_CALL_FUNC_ARGLIST(x, data)) {
    return rb_funcall(x, rb_intern("*"), 1, data);
}
static VALUE m_map(VALUE self, VALUE ary, VALUE k) {
    return rb_block_call(ary, rb_intern("map"), 0, NULL, map_cb, k);
}
static VALUE pair_cb(RB_BLOCK_CALL_FUNC_ARGLIST(x, data)) {
    rb_ary_push(data, rb_ary_new_from_args(3, x, INT2FIX(argc), argc > 1 ? argv[1] : Qnil));
    return Qnil;
}
static VALUE m_each_pair(VALUE self, VALUE h) {
    VALUE acc = rb_ary_new();
    rb_block_call(h, rb_intern("each"), 0, NULL, pair_cb, acc);
    VALUE acc2 = rb_ary_new();
    VALUE args[1] = { INT2FIX(2) };
    rb_block_call(rb_ary_new_from_args(4, INT2FIX(1), INT2FIX(2), INT2FIX(3), INT2FIX(4)), rb_intern("each_slice"), 1, args, pair_cb, acc2);
    return rb_ary_new_from_args(2, acc, acc2);
}
static VALUE adder(RB_BLOCK_CALL_FUNC_ARGLIST(x, data)) {
    return rb_funcall(x, rb_intern("+"), 1, data);
}
static VALUE m_proc_new(VALUE self, VALUE n) { return rb_proc_new(adder, n); }
static VALUE m_lambda_info(VALUE self, VALUE p) {
    return rb_ary_new_from_args(3, rb_proc_lambda_p(p), rb_obj_is_proc(p), rb_obj_is_proc(INT2FIX(1)));
}
static VALUE m_pass_block(VALUE self, VALUE ary) {
    return rb_funcall_passing_block(ary, rb_intern("select"), 0, NULL);
}
static VALUE m_with_block(VALUE self, VALUE ary, VALUE blk) {
    return rb_funcall_with_block(ary, rb_intern("map"), 0, NULL, blk);
}
static VALUE m_enum(int argc, VALUE *argv, VALUE self) {
    RETURN_ENUMERATOR(self, argc, argv);
    rb_yield(INT2FIX(1));
    rb_yield(INT2FIX(2));
    return self;
}
static VALUE m_need(VALUE self) { rb_need_block(); return Qtrue; }
static VALUE m_yield_noblock(VALUE self) { return rb_yield(Qnil); }
static VALUE m_kw_given(int argc, VALUE *argv, VALUE self) {
    return rb_ary_new_from_args(2, rb_keyword_given_p() ? Qtrue : Qfalse, INT2FIX(argc));
}
static VALUE m_call_kw(VALUE self, VALUE obj) {
    VALUE h = rb_hash_new();
    rb_hash_aset(h, ID2SYM(rb_intern("k")), INT2FIX(1));
    return rb_funcallv_kw(obj, rb_intern("kwm"), 1, &h, RB_PASS_KEYWORDS);
}
static VALUE m_iterate_each(VALUE self, VALUE obj) { return rb_each(obj); }

void Init_blocks(void) {
    VALUE m = rb_define_module("CapiBlocks");
    rb_define_module_function(m, "yield_values", m_yield_values, 0);
    rb_define_module_function(m, "given", m_given, 0);
    rb_define_module_function(m, "block_proc", m_block_proc, 0);
    rb_define_module_function(m, "map", m_map, 2);
    rb_define_module_function(m, "each_pair", m_each_pair, 1);
    rb_define_module_function(m, "proc_new", m_proc_new, 1);
    rb_define_module_function(m, "lambda_info", m_lambda_info, 1);
    rb_define_module_function(m, "pass_block", m_pass_block, 1);
    rb_define_module_function(m, "with_block", m_with_block, 2);
    rb_define_module_function(m, "need", m_need, 0);
    rb_define_module_function(m, "yield_noblock", m_yield_noblock, 0);
    rb_define_module_function(m, "kw_given", m_kw_given, -1);
    rb_define_module_function(m, "call_kw", m_call_kw, 1);
    rb_define_module_function(m, "iterate_each", m_iterate_each, 1);
    VALUE c = rb_define_class_under(m, "Coll", rb_cObject);
    rb_include_module(c, rb_mEnumerable);
    rb_define_method(c, "each", m_enum, -1);
}
