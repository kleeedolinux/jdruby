#ifndef RUBY_UTIL_H
#define RUBY_UTIL_H 1
#include "ruby/ruby.h"
#ifdef __cplusplus
extern "C" {
#endif
unsigned long ruby_scan_hex(const char *, size_t, size_t *);
unsigned long ruby_scan_oct(const char *, size_t, size_t *);
unsigned long ruby_strtoul(const char *, char **, int);
double ruby_strtod(const char *, char **);
void ruby_qsort(void *, const size_t, const size_t, int (*)(const void *, const void *, void *), void *);
#define scan_hex(s, l, e) ((int)ruby_scan_hex((s), (l), (e)))
#define scan_oct(s, l, e) ((int)ruby_scan_oct((s), (l), (e)))
#define ruby_snprintf snprintf
#define ruby_vsnprintf vsnprintf
#define ruby_getcwd() getcwd(NULL, 0)
#define qsort_r_ ruby_qsort
#ifdef __cplusplus
}
#endif
#endif
