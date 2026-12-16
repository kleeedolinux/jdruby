/* JDRuby C API: variadic functions, implemented in C on top of the
 * non-variadic entry points exported by jdruby (Rust cannot define C
 * variadic functions on stable). Part 3 of ruby/ruby.h. */
#ifndef RUBY_JD_INLINE_H
#define RUBY_JD_INLINE_H 1
#ifdef __cplusplus
extern "C" {
#endif

/* printf-style formatting with CRuby's PRIsVALUE extension
 * ("%" PRIsVALUE = "%li\v": to_s, or inspect with the '+' flag). */
static inline VALUE rb_jd_vcatf(VALUE str, const char *fmt, va_list ap) {
    const char *p = fmt;
    while (*p) {
        const char *q = strchr(p, '%');
        if (!q) { rb_str_cat(str, p, (long)strlen(p)); break; }
        if (q > p) rb_str_cat(str, p, (long)(q - p));
        p = q + 1;
        if (*p == '%') { rb_str_cat(str, "%", 1); p++; continue; }
        char spec[40];
        size_t n = 0;
        int plus = 0, star_w = 0, star_p = 0, lng = 0;
        spec[n++] = '%';
        while (*p && strchr("-+ #0", *p) && n < 30) { if (*p == '+') plus = 1; spec[n++] = *p++; }
        if (*p == '*') { star_w = 1; spec[n++] = *p++; }
        else while (*p >= '0' && *p <= '9' && n < 30) spec[n++] = *p++;
        if (*p == '.') {
            spec[n++] = *p++;
            if (*p == '*') { star_p = 1; spec[n++] = *p++; }
            else while (*p >= '0' && *p <= '9' && n < 30) spec[n++] = *p++;
        }
        /* length: 1 h, 2 hh, 3 l, 4 ll, 5 z, 6 j, 7 t, 8 L */
        if (*p == 'h') { lng = 1; spec[n++] = *p++; if (*p == 'h') { lng = 2; spec[n++] = *p++; } }
        else if (*p == 'l') { lng = 3; spec[n++] = *p++; if (*p == 'l') { lng = 4; spec[n++] = *p++; } }
        else if (*p == 'q') { lng = 4; spec[n++] = 'l'; spec[n++] = 'l'; p++; }
        else if (*p == 'z') { lng = 5; spec[n++] = *p++; }
        else if (*p == 'j') { lng = 6; spec[n++] = *p++; }
        else if (*p == 't') { lng = 7; spec[n++] = *p++; }
        else if (*p == 'L') { lng = 8; spec[n++] = *p++; }
        char conv = *p ? *p++ : 0;
        spec[n++] = conv;
        spec[n] = 0;
        if (conv == 'i' && lng == 3 && *p == '\v') {
            p++;
            VALUE v = va_arg(ap, VALUE);
            VALUE s = plus ? rb_inspect(v) : rb_obj_as_string(v);
            rb_str_cat(str, RSTRING_PTR(s), RSTRING_LEN(s));
            continue;
        }
        int w = star_w ? va_arg(ap, int) : 0;
        int pr = star_p ? va_arg(ap, int) : 0;
        char sbuf[256];
        char *buf = sbuf;
        int len = 0;
#define RB_JD_FMT(x) do { \
        if (star_w && star_p) len = snprintf(sbuf, sizeof sbuf, spec, w, pr, x); \
        else if (star_w) len = snprintf(sbuf, sizeof sbuf, spec, w, x); \
        else if (star_p) len = snprintf(sbuf, sizeof sbuf, spec, pr, x); \
        else len = snprintf(sbuf, sizeof sbuf, spec, x); \
        if (len >= (int)sizeof sbuf) { buf = (char *)malloc((size_t)len + 1); \
            if (star_w && star_p) snprintf(buf, (size_t)len + 1, spec, w, pr, x); \
            else if (star_w) snprintf(buf, (size_t)len + 1, spec, w, x); \
            else if (star_p) snprintf(buf, (size_t)len + 1, spec, pr, x); \
            else snprintf(buf, (size_t)len + 1, spec, x); } \
    } while (0)
        switch (conv) {
          case 'd': case 'i': case 'o': case 'u': case 'x': case 'X': case 'c':
            switch (lng) {
              case 3: { long x = va_arg(ap, long); RB_JD_FMT(x); break; }
              case 4: { long long x = va_arg(ap, long long); RB_JD_FMT(x); break; }
              case 5: { size_t x = va_arg(ap, size_t); RB_JD_FMT(x); break; }
              case 6: { intmax_t x = va_arg(ap, intmax_t); RB_JD_FMT(x); break; }
              case 7: { ptrdiff_t x = va_arg(ap, ptrdiff_t); RB_JD_FMT(x); break; }
              default: { int x = va_arg(ap, int); RB_JD_FMT(x); break; }
            }
            break;
          case 'e': case 'E': case 'f': case 'F': case 'g': case 'G': case 'a': case 'A':
            if (lng == 8) { long double x = va_arg(ap, long double); RB_JD_FMT(x); }
            else { double x = va_arg(ap, double); RB_JD_FMT(x); }
            /* CRuby's BSD_vfprintf spells non-finite values "Inf"/"NaN" (date_core's
               inspect prints "-Infj"); glibc gives "inf"/"nan" or "INF"/"NAN". */
            for (char *q = buf; len > 0 && *q; q++) {
                if ((q[0] == 'i' || q[0] == 'I') && (q[1] == 'n' || q[1] == 'N') && (q[2] == 'f' || q[2] == 'F')) { q[0] = 'I'; q[1] = 'n'; q[2] = 'f'; break; }
                if ((q[0] == 'n' || q[0] == 'N') && (q[1] == 'a' || q[1] == 'A') && (q[2] == 'n' || q[2] == 'N')) { q[0] = 'N'; q[1] = 'a'; q[2] = 'N'; break; }
            }
            break;
          case 's': {
            const char *x = va_arg(ap, const char *);
            if (!x) x = "(null)";
            if (n == 2) { rb_str_cat(str, x, (long)strlen(x)); continue; }
            RB_JD_FMT(x);
            break;
          }
          case 'p': { void *x = va_arg(ap, void *); RB_JD_FMT(x); break; }
          case 'n': (void)va_arg(ap, int *); continue;
          default: rb_str_cat(str, spec, (long)n); continue;
        }
#undef RB_JD_FMT
        if (len > 0) rb_str_cat(str, buf, len);
        if (buf != sbuf) free(buf);
    }
    return str;
}
static inline VALUE rb_str_vcatf(VALUE str, const char *fmt, va_list ap) { return rb_jd_vcatf(str, fmt, ap); }
static inline VALUE rb_vsprintf(const char *fmt, va_list ap) { return rb_jd_vcatf(rb_utf8_str_new("", 0), fmt, ap); }
static inline VALUE rb_str_catf(VALUE str, const char *fmt, ...) {
    va_list ap; va_start(ap, fmt); rb_jd_vcatf(str, fmt, ap); va_end(ap); return str;
}
static inline VALUE rb_sprintf(const char *fmt, ...) {
    va_list ap; va_start(ap, fmt); VALUE s = rb_vsprintf(fmt, ap); va_end(ap); return s;
}
__attribute__((noreturn)) static inline void rb_raise(VALUE exc, const char *fmt, ...) {
    va_list ap; va_start(ap, fmt); VALUE s = rb_vsprintf(fmt, ap); va_end(ap);
    rb_jd_raise_str(exc, s);
}
__attribute__((noreturn)) static inline void rb_loaderror(const char *fmt, ...) {
    va_list ap; va_start(ap, fmt); VALUE s = rb_vsprintf(fmt, ap); va_end(ap);
    rb_jd_raise_str(rb_eLoadError, s);
}
__attribute__((noreturn)) static inline void rb_name_error(ID name, const char *fmt, ...) {
    va_list ap; va_start(ap, fmt); VALUE s = rb_vsprintf(fmt, ap); va_end(ap);
    rb_jd_name_error_str(name, s);
}
__attribute__((noreturn)) static inline void rb_name_error_str(VALUE name, const char *fmt, ...) {
    va_list ap; va_start(ap, fmt); VALUE s = rb_vsprintf(fmt, ap); va_end(ap);
    rb_jd_name_error_str(rb_to_id(name), s);
}
__attribute__((noreturn)) static inline void rb_frozen_error_raise(VALUE recv, const char *fmt, ...) {
    va_list ap; va_start(ap, fmt); VALUE s = rb_vsprintf(fmt, ap); va_end(ap);
    rb_jd_frozen_error_str(recv, s);
}
__attribute__((noreturn)) static inline void rb_bug(const char *fmt, ...) {
    char buf[1024]; va_list ap; va_start(ap, fmt); vsnprintf(buf, sizeof buf, fmt, ap); va_end(ap);
    rb_jd_bug_str(buf);
}
__attribute__((noreturn)) static inline void rb_fatal(const char *fmt, ...) {
    char buf[1024]; va_list ap; va_start(ap, fmt); vsnprintf(buf, sizeof buf, fmt, ap); va_end(ap);
    rb_jd_fatal_str(buf);
}
static inline void rb_warn(const char *fmt, ...) {
    va_list ap; va_start(ap, fmt); VALUE s = rb_vsprintf(fmt, ap); va_end(ap);
    rb_jd_warn_str(s, 0);
}
static inline void rb_warning(const char *fmt, ...) {
    va_list ap; va_start(ap, fmt); VALUE s = rb_vsprintf(fmt, ap); va_end(ap);
    rb_jd_warn_str(s, 1);
}
#define rb_category_warn(cat, ...) rb_warn(__VA_ARGS__)
#define rb_category_warning(cat, ...) rb_warning(__VA_ARGS__)
#define rb_compile_warn(file, line, ...) rb_warn(__VA_ARGS__)
#define rb_compile_warning(file, line, ...) rb_warning(__VA_ARGS__)
#define rb_enc_warn(enc, ...) rb_warn(__VA_ARGS__)
#define rb_sys_enc_warning(enc, ...) rb_warning(__VA_ARGS__)
#define RB_WARN_CATEGORY_DEPRECATED 1
#define RB_WARN_CATEGORY_EXPERIMENTAL 2
#define RB_WARN_CATEGORY_PERFORMANCE 3
static inline VALUE rb_exc_new_vsprintf_(VALUE cls, const char *fmt, va_list ap) {
    return rb_exc_new_str(cls, rb_vsprintf(fmt, ap));
}

/* calls with a VALUE list */
static inline VALUE rb_funcall(VALUE recv, ID mid, int n, ...) {
    VALUE argv[n > 0 ? n : 1];
    va_list ap; va_start(ap, n);
    for (int i = 0; i < n; i++) argv[i] = va_arg(ap, VALUE);
    va_end(ap);
    return rb_funcallv(recv, mid, n, argv);
}
static inline VALUE rb_yield_values(int n, ...) {
    VALUE argv[n > 0 ? n : 1];
    va_list ap; va_start(ap, n);
    for (int i = 0; i < n; i++) argv[i] = va_arg(ap, VALUE);
    va_end(ap);
    return rb_yield_values2(n, argv);
}
static inline VALUE rb_ary_new_from_args(long n, ...) {
    VALUE argv[n > 0 ? n : 1];
    va_list ap; va_start(ap, n);
    for (long i = 0; i < n; i++) argv[i] = va_arg(ap, VALUE);
    va_end(ap);
    return rb_ary_new_from_values(n, argv);
}
#define rb_ary_new3 rb_ary_new_from_args
static inline VALUE rb_rescue2(VALUE (*b)(VALUE), VALUE d1, VALUE (*r)(VALUE, VALUE), VALUE d2, ...) {
    VALUE cls[32]; int n = 0;
    va_list ap; va_start(ap, d2);
    for (;;) { VALUE c = va_arg(ap, VALUE); if (!c || n == 32) break; cls[n++] = c; }
    va_end(ap);
    return rb_jd_rescue(b, d1, r, d2, cls, n);
}
static inline VALUE rb_jd_struct_members_va(va_list ap) {
    VALUE m = rb_ary_new();
    for (;;) { const char *s = va_arg(ap, const char *); if (!s) break; rb_ary_push(m, ID2SYM(rb_intern(s))); }
    return m;
}
static inline VALUE rb_struct_define(const char *name, ...) {
    va_list ap; va_start(ap, name); VALUE m = rb_jd_struct_members_va(ap); va_end(ap);
    return rb_jd_struct_define(name, m, Qnil);
}
static inline VALUE rb_struct_define_under(VALUE outer, const char *name, ...) {
    va_list ap; va_start(ap, name); VALUE m = rb_jd_struct_members_va(ap); va_end(ap);
    return rb_jd_struct_define(name, m, outer);
}
/* Data.define from C (super: a Data subclass or 0/Qnil = Data) */
static inline VALUE rb_data_define(VALUE super, ...) {
    va_list ap; va_start(ap, super); VALUE m = rb_jd_struct_members_va(ap); va_end(ap);
    return rb_jd_data_define(super, m);
}
static inline VALUE rb_struct_new(VALUE klass, ...) {
    long n = RARRAY_LEN(rb_struct_s_members(klass));
    VALUE argv[n > 0 ? n : 1];
    va_list ap; va_start(ap, klass);
    for (long i = 0; i < n; i++) argv[i] = va_arg(ap, VALUE);
    va_end(ap);
    return rb_struct_new_from(klass, (int)n, argv);
}

/* rb_scan_args: "<lead><opt>*<trail>:&" */
static inline int rb_jd_scan_digit(const char **p) {
    if (**p >= '0' && **p <= '9') return *(*p)++ - '0';
    return -1;
}
static inline int rb_jd_scan_args_va(int kw_flag, int argc, const VALUE *argv, const char *fmt, va_list ap) {
    const char *p = fmt;
    int n_lead = 0, n_opt = 0, n_trail = 0, f_var = 0, f_hash = 0, f_block = 0, d;
    if ((d = rb_jd_scan_digit(&p)) >= 0) { n_lead = d; if ((d = rb_jd_scan_digit(&p)) >= 0) n_opt = d; }
    if (*p == '*') { f_var = 1; p++; }
    if ((d = rb_jd_scan_digit(&p)) >= 0) n_trail = d;
    if (*p == ':') { f_hash = 1; p++; }
    if (*p == '&') { f_block = 1; p++; }
    VALUE hash = Qnil;
    int n_mand = n_lead + n_trail;
    if (f_hash && argc > 0) {
        VALUE h = rb_jd_scan_kw(argc, argv, kw_flag);
        if (!NIL_P(h) && argc - 1 >= n_mand) { hash = h; argc--; }
    }
    if (argc < n_mand || (!f_var && argc > n_mand + n_opt))
        rb_error_arity(argc, n_mand, f_var ? -1 : n_mand + n_opt);
    int i = 0;
    for (int j = 0; j < n_lead; j++) { VALUE *v = va_arg(ap, VALUE *); if (v) *v = argv[i]; i++; }
    for (int j = 0; j < n_opt; j++) {
        VALUE *v = va_arg(ap, VALUE *);
        if (argc - i > n_trail) { if (v) *v = argv[i]; i++; } else if (v) *v = Qnil;
    }
    if (f_var) {
        int n = argc - i - n_trail;
        VALUE *v = va_arg(ap, VALUE *);
        if (n > 0) { if (v) *v = rb_ary_new_from_values(n, argv + i); i += n; }
        else if (v) *v = rb_ary_new();
    }
    for (int j = 0; j < n_trail; j++) { VALUE *v = va_arg(ap, VALUE *); if (v) *v = argv[i]; i++; }
    if (f_hash) { VALUE *v = va_arg(ap, VALUE *); if (v) *v = hash; }
    if (f_block) { VALUE *v = va_arg(ap, VALUE *); if (v) *v = rb_block_given_p() ? rb_block_proc() : Qnil; }
    return argc;
}
static inline int rb_scan_args(int argc, const VALUE *argv, const char *fmt, ...) {
    va_list ap; va_start(ap, fmt); int r = rb_jd_scan_args_va(0, argc, argv, fmt, ap); va_end(ap); return r;
}
static inline int rb_scan_args_kw(int kw_flag, int argc, const VALUE *argv, const char *fmt, ...) {
    va_list ap; va_start(ap, fmt); int r = rb_jd_scan_args_va(kw_flag, argc, argv, fmt, ap); va_end(ap); return r;
}

#ifdef __cplusplus
}
#endif
#endif
