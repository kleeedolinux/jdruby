/* Keys can be created before any Ractor has stored its first value. */
#include <ruby.h>
#ifdef HAVE_RUBY_RACTOR_H
#include <ruby/ractor.h>
#endif

static rb_ractor_local_key_t first, second, box_key, number_key;

struct box {
    VALUE item;
};

static void mark_box(void *ptr) {
    rb_gc_mark(((struct box *)ptr)->item);
}

static const struct rb_ractor_local_storage_type box_type = {
    mark_box, ruby_xfree
};

static VALUE assign(VALUE self, VALUE a, VALUE b, VALUE text) {
    struct box *box = rb_ractor_local_storage_ptr(box_key);
    if (!box) {
        box = ALLOC(struct box);
        box->item = rb_str_dup(text);
        rb_ractor_local_storage_ptr_set(box_key, box);
    } else {
        box->item = rb_str_dup(text);
    }
    int *number = rb_ractor_local_storage_ptr(number_key);
    if (!number) {
        number = ALLOC(int);
        *number = 0;
        rb_ractor_local_storage_ptr_set(number_key, number);
    }
    ++*number;
    rb_ractor_local_storage_value_set(first, a);
    rb_ractor_local_storage_value_set(second, b);
    return Qnil;
}

static VALUE state(VALUE self) {
    struct box *box = rb_ractor_local_storage_ptr(box_key);
    int *number = rb_ractor_local_storage_ptr(number_key);
    VALUE value = Qnil;
    bool found = rb_ractor_local_storage_value_lookup(first, &value);
    return rb_ary_new_from_args(6, found ? Qtrue : Qfalse, value,
                                rb_ractor_local_storage_value(first),
                                rb_ractor_local_storage_value(second),
                                box ? box->item : Qnil,
                                number ? INT2NUM(*number) : Qnil);
}

static VALUE shareable(VALUE self, VALUE value) {
    return rb_ractor_shareable_p(value) ? Qtrue : Qfalse;
}

static VALUE make(VALUE self, VALUE value, VALUE copy) {
    return RTEST(copy) ? rb_ractor_make_shareable_copy(value)
                       : rb_ractor_make_shareable(value);
}

static VALUE streams(VALUE self) {
    return rb_ary_new_from_args(3, rb_ractor_stdin(), rb_ractor_stdout(), rb_ractor_stderr());
}

static VALUE process_streams(VALUE self) {
    return rb_ary_new_from_args(3,
                                rb_ractor_stdin() == rb_stdin ? Qtrue : Qfalse,
                                rb_ractor_stdout() == rb_stdout ? Qtrue : Qfalse,
                                rb_ractor_stderr() == rb_stderr ? Qtrue : Qfalse);
}

static VALUE set_streams(VALUE self, VALUE in, VALUE out, VALUE err) {
    rb_ractor_stdin_set(in);
    rb_ractor_stdout_set(out);
    rb_ractor_stderr_set(err);
    return Qnil;
}

static VALUE object_type(VALUE self, VALUE obj) {
    return RB_TYPE_P(obj, T_OBJECT) ? Qtrue : Qfalse;
}

void Init_compat13_ractors(void) {
    rb_ext_ractor_safe(true);
    first = rb_ractor_local_storage_value_newkey();
    second = rb_ractor_local_storage_value_newkey();
    box_key = rb_ractor_local_storage_ptr_newkey(&box_type);
    number_key = rb_ractor_local_storage_ptr_newkey(RB_RACTOR_LOCAL_STORAGE_TYPE_FREE);
    VALUE m = rb_define_module("C13Ractors");
    rb_define_singleton_method(m, "assign", assign, 3);
    rb_define_singleton_method(m, "state", state, 0);
    rb_define_singleton_method(m, "shareable", shareable, 1);
    rb_define_singleton_method(m, "make", make, 2);
    rb_define_singleton_method(m, "streams", streams, 0);
    rb_define_singleton_method(m, "process_streams", process_streams, 0);
    rb_define_singleton_method(m, "set_streams", set_streams, 3);
    rb_define_singleton_method(m, "object_type", object_type, 1);
}
