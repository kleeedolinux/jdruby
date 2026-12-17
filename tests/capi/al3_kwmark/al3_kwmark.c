/* al3: a C method called with keywords (flat keyword form inside JDRuby) must see
 * CRuby's argv: the keywords as one trailing Hash, rb_keyword_given_p true, never
 * an internal marker value. */
#include <ruby.h>

static VALUE show(VALUE v) { return rb_inspect(v); }

/* argc + every argv element + rb_keyword_given_p */
static VALUE raw(int argc, VALUE *argv, VALUE self) {
    VALUE a = rb_ary_new();
    rb_ary_push(a, INT2FIX(argc));
    for (int i = 0; i < argc; i++) rb_ary_push(a, show(argv[i]));
    rb_ary_push(a, rb_keyword_given_p() ? Qtrue : Qfalse);
    return a;
}

/* rb_scan_args "1*:" */
static VALUE scan(int argc, VALUE *argv, VALUE self) {
    VALUE a, rest, opts = Qnil;
    rb_scan_args(argc, argv, "1*:", &a, &rest, &opts);
    return rb_ary_new_from_args(3, a, rest, opts);
}

/* rb_get_kwargs: required :x, optional :y */
static VALUE kwargs(int argc, VALUE *argv, VALUE self) {
    VALUE opts = Qnil, vals[2];
    ID ids[2];
    rb_scan_args(argc, argv, "0:", &opts);
    if (NIL_P(opts)) return Qnil;
    ids[0] = rb_intern("x");
    ids[1] = rb_intern("y");
    vals[1] = Qundef;
    rb_get_kwargs(opts, ids, 1, 1, vals);
    return rb_ary_new_from_args(2, vals[0], vals[1] == Qundef ? ID2SYM(rb_intern("undef")) : vals[1]);
}

/* forwards its args to the block-free Ruby method `m` of the receiver with the
 * caller's keyword status */
static VALUE fwd(int argc, VALUE *argv, VALUE self) {
    return rb_funcallv_kw(self, rb_intern("m"), argc, argv, rb_keyword_given_p());
}

void Init_al3_kwmark(void) {
    VALUE m = rb_define_module("AL3K");
    rb_define_module_function(m, "raw", raw, -1);
    rb_define_module_function(m, "scan", scan, -1);
    rb_define_module_function(m, "kwargs", kwargs, -1);
    VALUE c = rb_define_class("AL3F", rb_cObject);
    rb_define_method(c, "fwd", fwd, -1);
}
