/* JDRuby: Regexp C API and the subset of the Onigmo API extensions use
 * (strscan): regions and search/match on a Regexp handle. Matching is
 * delegated to the JDRuby Regexp engine. */
#ifndef RUBY_RE_H
#define RUBY_RE_H 1
#include "ruby/ruby.h"
#include "ruby/encoding.h"
#ifdef __cplusplus
extern "C" {
#endif
typedef ptrdiff_t OnigPosition;
typedef unsigned int OnigOptionType;
typedef struct re_registers {
    int allocated;
    int num_regs;
    OnigPosition *beg;
    OnigPosition *end;
    void *history_root;
} OnigRegion;
typedef struct rb_jd_regex { VALUE re; } regex_t;
typedef regex_t OnigRegexType;
typedef regex_t *OnigRegex;
#define ONIG_OPTION_NONE 0U
#define ONIG_OPTION_IGNORECASE 1U
#define ONIG_OPTION_EXTEND 2U
#define ONIG_OPTION_MULTILINE 4U
#define ONIG_MISMATCH (-1)
#define ONIG_NORMAL 0
#define ONIG_REGION_NOTPOS (-1)
#define ONIG_NREGION 10
#define ONIG_MAX_CAPTURE_GROUP_NUM 32767
#define RE_OPTION_IGNORECASE ONIG_OPTION_IGNORECASE
#define RE_OPTION_EXTENDED ONIG_OPTION_EXTEND
#define RE_OPTION_MULTILINE ONIG_OPTION_MULTILINE
#define onig_foreach_name rb_jd_onig_foreach_name
#define onig_free rb_jd_onig_free
#define onig_match rb_jd_onig_match
#define onig_name_to_backref_number rb_jd_onig_name_to_backref_number
#define onig_number_of_captures rb_jd_onig_number_of_captures
#define onig_number_of_names rb_jd_onig_number_of_names
#define onig_region_clear rb_jd_onig_region_clear
#define onig_region_copy rb_jd_onig_region_copy
#define onig_region_free rb_jd_onig_region_free
#define onig_region_init rb_jd_onig_region_init
#define onig_region_memsize rb_jd_onig_region_memsize
#define onig_region_new rb_jd_onig_region_new
#define onig_region_resize rb_jd_onig_region_resize
#define onig_region_set rb_jd_onig_region_set
#define onig_search rb_jd_onig_search
#define ONIG_REGION_MEMSIZE(r) onig_region_memsize(r)
regex_t *rb_jd_regex_ptr(VALUE re);
#define RREGEXP_PTR(re) rb_jd_regex_ptr(re)
#define RREGEXP_SRC(re) rb_funcall((re), rb_intern("source"), 0)
#define RREGEXP_SRC_PTR(re) RSTRING_PTR(RREGEXP_SRC(re))
#define RREGEXP_SRC_LEN(re) RSTRING_LEN(RREGEXP_SRC(re))
#define RMATCH_REGS(m) rb_jd_match_regs(m)
struct re_registers *rb_jd_match_regs(VALUE match);
OnigPosition rb_reg_onig_match(VALUE re, VALUE str,
                               OnigPosition (*match)(regex_t *reg, VALUE str, struct re_registers *regs, void *args),
                               void *args, struct re_registers *regs);
regex_t *rb_reg_prepare_re(VALUE re, VALUE str);
int rb_reg_region_copy(struct re_registers *to, const struct re_registers *from);
long rb_reg_search(VALUE re, VALUE str, long pos, int reverse);
long rb_memsearch(const void *x, long m, const void *y, long n, rb_encoding *enc);
OnigPosition onig_search(regex_t *reg, const OnigUChar *str, const OnigUChar *end, const OnigUChar *start,
                         const OnigUChar *range, OnigRegion *region, OnigOptionType option);
OnigPosition onig_match(regex_t *reg, const OnigUChar *str, const OnigUChar *end, const OnigUChar *at,
                        OnigRegion *region, OnigOptionType option);
void onig_region_init(OnigRegion *region);
OnigRegion *onig_region_new(void);
void onig_region_free(OnigRegion *region, int free_self);
void onig_region_clear(OnigRegion *region);
int onig_region_resize(OnigRegion *region, int n);
int onig_region_set(OnigRegion *region, int at, int beg, int end);
void onig_region_copy(OnigRegion *to, const OnigRegion *from);
size_t onig_region_memsize(const OnigRegion *region);
void onig_free(regex_t *reg);
int onig_name_to_backref_number(regex_t *reg, const OnigUChar *name, const OnigUChar *name_end, const OnigRegion *region);
int onig_foreach_name(regex_t *reg, int (*func)(const OnigUChar *, const OnigUChar *, int, int *, regex_t *, void *), void *arg);
int onig_number_of_names(const regex_t *reg);
int onig_number_of_captures(const regex_t *reg);
#ifdef __cplusplus
}
#endif
#endif
