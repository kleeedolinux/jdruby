#include <ruby.h>

/* A TypedData object that holds VALUEs only in C heap memory: correctness
 * depends on dmark being honoured (run with JDRUBY_GC_STRESS=1). */
typedef struct {
    VALUE items[8];
    int n;
    long counter;
} box_t;

static long freed = 0;
static VALUE g_registered;
static VALUE g_marked;

static void box_mark(void *p) {
    box_t *b = p;
    for (int i = 0; i < b->n; i++) rb_gc_mark(b->items[i]);
}
static void box_free(void *p) { freed++; xfree(p); }
static size_t box_size(const void *p) { return sizeof(box_t); }
static const rb_data_type_t box_type = {
    "CapiData::Box", { box_mark, box_free, box_size, }, 0, 0, RUBY_TYPED_FREE_IMMEDIATELY
};
static const rb_data_type_t sub_type = {
    "CapiData::SubBox", { box_mark, box_free, box_size, }, &box_type, 0, RUBY_TYPED_FREE_IMMEDIATELY
};
static VALUE box_alloc(VALUE klass) {
    box_t *b;
    VALUE obj = TypedData_Make_Struct(klass, box_t, &box_type, b);
    b->n = 0;
    return obj;
}
static VALUE box_init(int argc, VALUE *argv, VALUE self) {
    box_t *b;
    TypedData_Get_Struct(self, box_t, &box_type, b);
    for (int i = 0; i < argc && i < 8; i++) {
        /* fresh strings referenced only from the C struct */
        b->items[b->n++] = rb_str_plus(rb_obj_as_string(argv[i]), rb_str_new_cstr("!"));
    }
    return self;
}
static VALUE box_push(VALUE self, VALUE v) {
    box_t *b;
    TypedData_Get_Struct(self, box_t, &box_type, b);
    if (b->n < 8) b->items[b->n++] = rb_ary_new_from_args(1, v);
    return self;
}
static VALUE box_to_a(VALUE self) {
    box_t *b = rb_check_typeddata(self, &box_type);
    return rb_ary_new_from_values(b->n, b->items);
}
static VALUE box_incr(VALUE self) {
    box_t *b = DATA_PTR(self);
    return LONG2NUM(++b->counter);
}
static VALUE m_freed(VALUE self) { return LONG2NUM(freed); }
static VALUE m_check(VALUE self, VALUE obj) {
    box_t *b = rb_check_typeddata(obj, &box_type);
    return INT2FIX(b->n);
}
static VALUE m_kind(VALUE self, VALUE obj) {
    return rb_ary_new_from_args(3, rb_typeddata_is_kind_of(obj, &box_type) ? Qtrue : Qfalse,
                                RB_TYPE_P(obj, T_DATA) ? Qtrue : Qfalse,
                                (RB_TYPE_P(obj, T_DATA) && RTYPEDDATA_P(obj)) ? rb_str_new_cstr(RTYPEDDATA_TYPE(obj)->wrap_struct_name) : Qnil);
}
static VALUE m_sub_new(VALUE self) {
    box_t *b;
    VALUE o = TypedData_Make_Struct(rb_cObject, box_t, &sub_type, b);
    b->items[0] = rb_str_new_cstr("sub");
    b->n = 1;
    return o;
}

/* legacy Data_Wrap_Struct */
typedef struct { VALUE v; int x; } legacy_t;
static void legacy_mark(legacy_t *p) { rb_gc_mark(p->v); }
static void legacy_free(legacy_t *p) { freed += 100; free(p); }
static VALUE m_legacy(VALUE self, VALUE v) {
    legacy_t *p = malloc(sizeof(legacy_t));
    p->v = rb_str_plus(v, rb_str_new_cstr("?"));
    p->x = 42;
    return Data_Wrap_Struct(rb_cObject, legacy_mark, legacy_free, p);
}
static VALUE m_legacy_get(VALUE self, VALUE obj) {
    legacy_t *p;
    Data_Get_Struct(obj, legacy_t, p);
    return rb_ary_new_from_args(2, p->v, INT2FIX(p->x));
}
static VALUE m_registered(VALUE self) { return rb_ary_new_from_args(2, g_registered, g_marked); }
static VALUE m_stress(VALUE self, VALUE n) {
    /* allocate a lot while holding the only references in C structs */
    VALUE keep = rb_ary_new();
    for (long i = 0; i < NUM2LONG(n); i++) {
        VALUE b = box_alloc(rb_path2class("CapiData::Box"));
        box_t *bp = DATA_PTR(b);
        bp->items[bp->n++] = rb_sprintf("item-%ld", i);
        bp->items[bp->n++] = rb_ary_new_from_args(2, LONG2NUM(i), rb_str_new_cstr("x"));
        if (i % 50 == 0) rb_ary_push(keep, b);
        if (i % 200 == 0) rb_gc();
    }
    rb_gc();
    VALUE out = rb_ary_new();
    for (long i = 0; i < RARRAY_LEN(keep); i++) {
        box_t *bp = DATA_PTR(rb_ary_entry(keep, i));
        rb_ary_push(out, rb_ary_new_from_args(2, bp->items[0], rb_ary_entry(bp->items[1], 0)));
    }
    return out;
}
static VALUE m_guard(VALUE self) {
    VALUE s = rb_str_new_cstr("guarded string");
    char *p = RSTRING_PTR(s);
    for (int i = 0; i < 2000; i++) rb_ary_new_capa(10);
    rb_gc();
    VALUE r = rb_str_new_cstr(p);
    RB_GC_GUARD(s);
    return r;
}

void Init_data(void) {
    VALUE m = rb_define_module("CapiData");
    VALUE c = rb_define_class_under(m, "Box", rb_cObject);
    rb_define_alloc_func(c, box_alloc);
    rb_define_method(c, "initialize", box_init, -1);
    rb_define_method(c, "push", box_push, 1);
    rb_define_method(c, "to_a", box_to_a, 0);
    rb_define_method(c, "incr", box_incr, 0);
    rb_define_module_function(m, "freed", m_freed, 0);
    rb_define_module_function(m, "check", m_check, 1);
    rb_define_module_function(m, "kind", m_kind, 1);
    rb_define_module_function(m, "sub_new", m_sub_new, 0);
    rb_define_module_function(m, "legacy", m_legacy, 1);
    rb_define_module_function(m, "legacy_get", m_legacy_get, 1);
    rb_define_module_function(m, "registered", m_registered, 0);
    rb_define_module_function(m, "stress", m_stress, 1);
    rb_define_module_function(m, "guard", m_guard, 0);
    g_registered = rb_str_plus(rb_str_new_cstr("reg"), rb_str_new_cstr("istered"));
    rb_gc_register_address(&g_registered);
    g_marked = rb_ary_new_from_args(1, rb_str_new_cstr("mark object"));
    rb_gc_register_mark_object(g_marked);
}
