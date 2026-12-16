/* compat4: C helper for tests/native/12_foreign_thread.rb: calls an ffi callback from
 * threads the Ruby VM does not know (like libvips worker threads). */
#include <pthread.h>
#include <stdlib.h>

typedef long (*cb_t)(long);
struct job { cb_t cb; long x; long r; };

static void *run(void *p) {
    struct job *j = p;
    j->r = j->cb(j->x);
    return 0;
}

/* one foreign thread; the caller blocks in pthread_join */
long call_in_thread(cb_t cb, long x) {
    pthread_t t;
    struct job j = { cb, x, 0 };
    pthread_create(&t, 0, run, &j);
    pthread_join(t, 0);
    return j.r;
}

/* n foreign threads at once; sum of the results */
long call_in_threads(cb_t cb, long n) {
    pthread_t *t = calloc(n, sizeof *t);
    struct job *j = calloc(n, sizeof *j);
    long sum = 0, i;
    for (i = 0; i < n; i++) {
        j[i].cb = cb;
        j[i].x = i;
        pthread_create(&t[i], 0, run, &j[i]);
    }
    for (i = 0; i < n; i++) {
        pthread_join(t[i], 0);
        sum += j[i].r;
    }
    free(t);
    free(j);
    return sum;
}

/* same-thread call, for comparison */
long call_here(cb_t cb, long x) { return cb(x); }
