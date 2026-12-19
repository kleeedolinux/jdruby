/* Native entry points and GVL re-entry on the originating Ruby thread. */
#include <ruby.h>
#include <ruby/thread.h>
#include <errno.h>
#include <poll.h>
#include <unistd.h>

extern int ruby_thread_has_gvl_p(void);
extern int ruby_native_thread_p(void);

struct request {
    VALUE thread;
    VALUE callback;
    int state;
    int calls;
};

static VALUE invoke(VALUE callback) {
    return rb_funcall(callback, rb_intern("call"), 0);
}

static void *with_vm(void *data) {
    struct request *req = data;
    if (!ruby_native_thread_p() || !ruby_thread_has_gvl_p()) return NULL;
    if (rb_thread_current() != req->thread) return NULL;
    rb_thread_schedule();
    rb_gc_start();
    VALUE result = rb_protect(invoke, req->callback, &req->state);
    if (req->state) return NULL;
    ID key = rb_intern("roundtrip");
    rb_thread_local_aset(req->thread, key, result);
    if (rb_thread_local_aref(req->thread, key) != result) return NULL;
    req->calls++;
    return data;
}

static void *without_vm(void *data) {
    if (ruby_thread_has_gvl_p() || !ruby_native_thread_p()) return NULL;
    if (rb_thread_call_with_gvl(with_vm, data) != data) return NULL;
    if (ruby_thread_has_gvl_p()) return NULL;
    return rb_thread_call_with_gvl(with_vm, data);
}

static VALUE roundtrip(VALUE self, VALUE callback, VALUE direct) {
    struct request req = {rb_thread_current(), callback, 0, 0};
    if (RTEST(direct)) {
        rb_thread_call_with_gvl(with_vm, &req);
    } else {
        rb_thread_call_without_gvl(without_vm, &req, NULL, NULL);
    }
    if (req.state) rb_jump_tag(req.state);
    return INT2NUM(req.calls);
}

static VALUE entry(void *data) {
    rb_thread_check_ints();
    return invoke((VALUE)data);
}

static VALUE start(VALUE self, VALUE task) {
    return rb_thread_create(entry, (void *)task);
}

static VALUE alone(VALUE self) {
    return rb_thread_alone() ? Qtrue : Qfalse;
}

static VALUE nap(VALUE self) {
    rb_thread_sleep(4);
    return ID2SYM(rb_intern("awake"));
}

static VALUE wake(VALUE self, VALUE t, VALUE run) {
    return RTEST(run) ? rb_thread_run(t) : rb_thread_wakeup(t);
}

static VALUE ready(VALUE self, VALUE readfd, VALUE writefd) {
    int writable = rb_thread_fd_writable(NUM2INT(writefd));
    int readable = rb_thread_wait_fd(NUM2INT(readfd));
    return rb_ary_new_from_args(2, INT2NUM(writable), INT2NUM(readable));
}

/* The v2 API delays a pending exception until the extension has made its
 * progress visible and called rb_thread_check_ints. */
static void *wait_for_cancel(void *data) {
    int *fds = data;
    struct pollfd poller = {fds[1], POLLIN, 0};
    if (write(fds[0], "r", 1) != 1) return NULL;
    while (poll(&poller, 1, 4000) < 0 && errno == EINTR) {}
    return NULL;
}

static void cancel(void *data) {
    int *fds = data;
    if (write(fds[2], "c", 1) != 1) return;
}

static VALUE deferred(VALUE self, VALUE signal, VALUE reader, VALUE writer) {
    int fds[] = {NUM2INT(signal), NUM2INT(reader), NUM2INT(writer)};
    rb_thread_call_without_gvl2(wait_for_cancel, fds, cancel, fds);
    if (write(fds[0], "d", 1) != 1) rb_sys_fail("write");
    rb_thread_check_ints();
    return Qfalse;
}

void Init_compat13_native(void) {
    VALUE m = rb_define_module("C13Native");
    rb_define_module_function(m, "roundtrip", roundtrip, 2);
    rb_define_module_function(m, "start", start, 1);
    rb_define_module_function(m, "alone", alone, 0);
    rb_define_module_function(m, "nap", nap, 0);
    rb_define_module_function(m, "wake", wake, 2);
    rb_define_module_function(m, "ready", ready, 2);
    rb_define_module_function(m, "deferred", deferred, 3);
}
