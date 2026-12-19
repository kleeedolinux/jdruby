/* nio4r wraps epoll_wait with RUBY_UBF_IO. Keep the stack arguments live
 * until rb_thread_call_without_gvl and any non-local exit have completed. */
#include <ruby.h>
#include <ruby/thread.h>
#include <sys/epoll.h>
#include <poll.h>
#include <unistd.h>
#include <errno.h>

struct poll_args {
    int fd;
    int ready;
    int delay;
};

static void *wait_for_events(void *data) {
    struct poll_args *args = data;
    struct epoll_event event;
    if (write(args->ready, "x", 1) != 1) return NULL;
    /* The parent may already have requested unblocking before syscall
     * entry. No arbitrary deadline should be needed for the interrupt. */
    if (args->delay) usleep(40000);
    epoll_wait(args->fd, &event, 1, 4000);
    return NULL;
}

static VALUE wait_io(VALUE self, VALUE fd, VALUE ready, VALUE delay) {
    struct poll_args args = {NUM2INT(fd), NUM2INT(ready), RTEST(delay)};
    rb_thread_call_without_gvl(wait_for_events, &args, RUBY_UBF_IO, NULL);
    return Qfalse;
}

static VALUE make_epoll(VALUE self) {
    int fd = epoll_create1(EPOLL_CLOEXEC);
    if (fd < 0) rb_sys_fail("epoll_create1");
    return INT2NUM(fd);
}

static void *read_one(void *data) {
    int *fds = data;
    struct pollfd waiter = {fds[0], POLLIN, 0};
    if (write(fds[1], "r", 1) != 1) return NULL;
    while (poll(&waiter, 1, 4000) < 0 && errno == EINTR) {}
    return NULL;
}

static VALUE wait_custom(VALUE self, VALUE fd, VALUE ready) {
    int fds[] = {NUM2INT(fd), NUM2INT(ready)};
    rb_thread_call_without_gvl(read_one, fds, NULL, NULL);
    return Qfalse;
}

void Init_compat13_interrupt(void) {
    VALUE m = rb_define_module("C13Interrupt");
    rb_define_module_function(m, "make_epoll", make_epoll, 0);
    rb_define_module_function(m, "wait_io", wait_io, 3);
    rb_define_module_function(m, "wait_custom", wait_custom, 2);
}
