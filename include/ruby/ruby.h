/* JDRuby C extension API (CRuby 4.0 compatible names and signatures).
 *
 * VALUE uses CRuby's tagging (Qfalse 0, Qnil 4, Qtrue 0x14, Qundef 0x24,
 * fixnums, flonums, static symbols), so the immediate-value macros below are
 * the same inline C as CRuby's. Heap object layouts are NOT CRuby's: every
 * macro that would read object internals (RSTRING_PTR, RARRAY_LEN,
 * RBASIC_CLASS, DATA_PTR, ...) calls a function exported by the jdruby
 * executable (crates/jdruby-capi). ID is the Symbol VALUE itself, so
 * ID2SYM/SYM2ID are identities.
 */
#ifndef RUBY_RUBY_H
#define RUBY_RUBY_H 1
#define RUBY_JDRUBY 1
#define RUBY_INTEGER_UNIFICATION 1

#include "ruby/config.h"
#include "ruby/defines.h"
#include <stddef.h>
#include <stdint.h>
#include <inttypes.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <errno.h>
#include <ctype.h>
#include <alloca.h>
#include <sys/types.h>
#include <unistd.h>
#include <stdbool.h>
#include <math.h>
#include <time.h>
#include <sys/time.h>
#include "ruby/version.h"

/* CRuby declares ruby_snprintf/ruby_vsnprintf in ruby/ruby.h (date_core uses them
   without ruby/util.h); jdruby maps them to libc, as ruby/util.h does. */
#ifndef ruby_snprintf
#define ruby_snprintf snprintf
#define ruby_vsnprintf vsnprintf
#endif
/* process id types (CRuby: ruby/internal/config.h via configure) */
#ifndef rb_pid_t
#define rb_pid_t pid_t
#define rb_uid_t uid_t
#define rb_gid_t gid_t
#endif

#ifdef __cplusplus
extern "C" {
#endif

typedef uintptr_t VALUE;
typedef uintptr_t ID;
typedef intptr_t SIGNED_VALUE;
#define SIZEOF_VALUE SIZEOF_VOIDP
#define RUBY_SIZEOF_VALUE SIZEOF_VOIDP
#define PRI_VALUE_PREFIX "l"
#define RUBY_PRI_VALUE_MARK "\v"
#define PRIsVALUE PRI_VALUE_PREFIX "i" RUBY_PRI_VALUE_MARK
#define PRIdVALUE PRIdPTR
#define PRIxVALUE PRIxPTR
#define PRIuVALUE PRIuPTR
#define PRI_SIZE_PREFIX "z"
#define PRIuSIZE "zu"
#define PRIdSIZE "zd"

#ifndef ANYARGS
# ifdef __cplusplus
#  define ANYARGS ...
# else
#  define ANYARGS
# endif
#endif
#define RUBY_METHOD_FUNC(func) ((VALUE (*)(ANYARGS))(func))
typedef VALUE rb_block_call_func(VALUE yielded_arg, VALUE callback_arg, int argc, const VALUE *argv, VALUE blockarg);
typedef rb_block_call_func *rb_block_call_func_t;
#define RB_BLOCK_CALL_FUNC_ARGLIST(yielded_arg, callback_arg) \
    VALUE yielded_arg, VALUE callback_arg, int argc, const VALUE *argv, VALUE blockarg
typedef VALUE rb_alloc_func_t(VALUE klass);
typedef void (*RUBY_DATA_FUNC)(void *);

/* ---- special constants ---------------------------------------------------- */
#define RUBY_Qfalse ((VALUE)0x00)
#define RUBY_Qnil   ((VALUE)0x04)
#define RUBY_Qtrue  ((VALUE)0x14)
#define RUBY_Qundef ((VALUE)0x24)
#define Qfalse RUBY_Qfalse
#define Qnil   RUBY_Qnil
#define Qtrue  RUBY_Qtrue
#define Qundef RUBY_Qundef
#define RUBY_IMMEDIATE_MASK 0x07
#define RUBY_FIXNUM_FLAG    0x01
#define RUBY_FLONUM_MASK    0x03
#define RUBY_FLONUM_FLAG    0x02
#define RUBY_SYMBOL_FLAG    0x0c
#define RUBY_SPECIAL_SHIFT  8
#define IMMEDIATE_MASK RUBY_IMMEDIATE_MASK
#define FIXNUM_FLAG RUBY_FIXNUM_FLAG
#define FLONUM_MASK RUBY_FLONUM_MASK
#define FLONUM_FLAG RUBY_FLONUM_FLAG
#define SYMBOL_FLAG RUBY_SYMBOL_FLAG

#define RB_TEST(v) (((VALUE)(v) & ~RUBY_Qnil) != 0)
#define RTEST(v) RB_TEST(v)
#define RB_NIL_P(v) ((VALUE)(v) == RUBY_Qnil)
#define NIL_P(v) RB_NIL_P(v)
#define RB_UNDEF_P(v) ((VALUE)(v) == RUBY_Qundef)
#define UNDEF_P(v) RB_UNDEF_P(v)
#define RB_NIL_OR_UNDEF_P(v) (RB_NIL_P(v) || RB_UNDEF_P(v))
#define NIL_OR_UNDEF_P(v) RB_NIL_OR_UNDEF_P(v)
#define RB_FIXNUM_P(f) ((((SIGNED_VALUE)(f)) & RUBY_FIXNUM_FLAG) != 0)
#define FIXNUM_P(f) RB_FIXNUM_P(f)
#define RB_FLONUM_P(x) ((((VALUE)(x)) & RUBY_FLONUM_MASK) == RUBY_FLONUM_FLAG)
#define FLONUM_P(x) RB_FLONUM_P(x)
#define RB_STATIC_SYM_P(x) ((((VALUE)(x)) & 0xff) == RUBY_SYMBOL_FLAG)
#define STATIC_SYM_P(x) RB_STATIC_SYM_P(x)
#define RB_IMMEDIATE_P(x) (((VALUE)(x)) & RUBY_IMMEDIATE_MASK)
#define IMMEDIATE_P(x) RB_IMMEDIATE_P(x)
#define RB_SPECIAL_CONST_P(x) (RB_IMMEDIATE_P(x) || ((VALUE)(x)) == RUBY_Qfalse)
#define SPECIAL_CONST_P(x) RB_SPECIAL_CONST_P(x)
#define rb_special_const_p(x) (RB_SPECIAL_CONST_P(x) ? Qtrue : Qfalse)

/* ---- fixnums ---------------------------------------------------------------------- */
#define RUBY_FIXNUM_MAX (LONG_MAX >> 1)
#define RUBY_FIXNUM_MIN (LONG_MIN >> 1)
#define FIXNUM_MAX RUBY_FIXNUM_MAX
#define FIXNUM_MIN RUBY_FIXNUM_MIN
#define RB_INT2FIX(i) ((VALUE)(((VALUE)(i)) << 1 | RUBY_FIXNUM_FLAG))
#define INT2FIX(i) RB_INT2FIX(i)
#define LONG2FIX(i) RB_INT2FIX(i)
#define rb_fix_new(v) RB_INT2FIX(v)
#define RB_FIX2LONG(x) ((long)(((SIGNED_VALUE)(x)) >> 1))
#define FIX2LONG(x) RB_FIX2LONG(x)
#define RB_FIX2ULONG(x) ((unsigned long)RB_FIX2LONG(x))
#define FIX2ULONG(x) RB_FIX2ULONG(x)
#define FIX2INT(x) ((int)rb_fix2int((VALUE)(x)))
#define FIX2UINT(x) ((unsigned int)rb_fix2uint((VALUE)(x)))
#define FIX2SHORT(x) (rb_fix2short((VALUE)(x)))
#define RB_POSFIXABLE(f) ((f) < RUBY_FIXNUM_MAX + 1)
#define RB_NEGFIXABLE(f) ((f) >= RUBY_FIXNUM_MIN)
#define RB_FIXABLE(f) (RB_POSFIXABLE(f) && RB_NEGFIXABLE(f))
#define POSFIXABLE(f) RB_POSFIXABLE(f)
#define NEGFIXABLE(f) RB_NEGFIXABLE(f)
#define FIXABLE(f) RB_FIXABLE(f)

/* ---- symbols / IDs ---------------------------------------------------------------- */
#define RB_ID2SYM(id) ((ID)(id) < 0x100 ? rb_id2sym((ID)(id)) : (VALUE)(id))
#define ID2SYM(id) RB_ID2SYM(id)
#define RB_SYM2ID(s) rb_sym2id(s)
#define SYM2ID(s) RB_SYM2ID(s)
#define rb_intern_const(s) rb_intern(s)
#define CONST_ID(var, str) do { (var) = rb_intern(str); } while (0)
#define CONST_ID_CACHE(result, str) { static ID rb_intern_id_cache; if (!rb_intern_id_cache) rb_intern_id_cache = rb_intern(str); result rb_intern_id_cache; }

/* ---- types ---------------------------------------------------------------------- */
enum ruby_value_type {
    RUBY_T_NONE = 0x00, RUBY_T_OBJECT = 0x01, RUBY_T_CLASS = 0x02, RUBY_T_MODULE = 0x03,
    RUBY_T_FLOAT = 0x04, RUBY_T_STRING = 0x05, RUBY_T_REGEXP = 0x06, RUBY_T_ARRAY = 0x07,
    RUBY_T_HASH = 0x08, RUBY_T_STRUCT = 0x09, RUBY_T_BIGNUM = 0x0a, RUBY_T_FILE = 0x0b,
    RUBY_T_DATA = 0x0c, RUBY_T_MATCH = 0x0d, RUBY_T_COMPLEX = 0x0e, RUBY_T_RATIONAL = 0x0f,
    RUBY_T_NIL = 0x11, RUBY_T_TRUE = 0x12, RUBY_T_FALSE = 0x13, RUBY_T_SYMBOL = 0x14,
    RUBY_T_FIXNUM = 0x15, RUBY_T_UNDEF = 0x16, RUBY_T_IMEMO = 0x1a, RUBY_T_NODE = 0x1b,
    RUBY_T_ICLASS = 0x1c, RUBY_T_ZOMBIE = 0x1d, RUBY_T_MOVED = 0x1e, RUBY_T_MASK = 0x1f
};
#define T_NONE RUBY_T_NONE
#define T_OBJECT RUBY_T_OBJECT
#define T_CLASS RUBY_T_CLASS
#define T_MODULE RUBY_T_MODULE
#define T_FLOAT RUBY_T_FLOAT
#define T_STRING RUBY_T_STRING
#define T_REGEXP RUBY_T_REGEXP
#define T_ARRAY RUBY_T_ARRAY
#define T_HASH RUBY_T_HASH
#define T_STRUCT RUBY_T_STRUCT
#define T_BIGNUM RUBY_T_BIGNUM
#define T_FILE RUBY_T_FILE
#define T_DATA RUBY_T_DATA
#define T_MATCH RUBY_T_MATCH
#define T_COMPLEX RUBY_T_COMPLEX
#define T_RATIONAL RUBY_T_RATIONAL
#define T_NIL RUBY_T_NIL
#define T_TRUE RUBY_T_TRUE
#define T_FALSE RUBY_T_FALSE
#define T_SYMBOL RUBY_T_SYMBOL
#define T_FIXNUM RUBY_T_FIXNUM
#define T_UNDEF RUBY_T_UNDEF
#define T_IMEMO RUBY_T_IMEMO
#define T_NODE RUBY_T_NODE
#define T_ICLASS RUBY_T_ICLASS
#define T_ZOMBIE RUBY_T_ZOMBIE
#define T_MOVED RUBY_T_MOVED
#define T_MASK RUBY_T_MASK

int rb_type(VALUE obj);
void rb_check_type(VALUE obj, int t);
__attribute__((noreturn)) void rb_unexpected_type(VALUE obj, int t);
#define RB_BUILTIN_TYPE(x) rb_type((VALUE)(x))
#define BUILTIN_TYPE(x) RB_BUILTIN_TYPE(x)
#define rb_type_p(obj, t) RB_TYPE_P(obj, t)
#define TYPE(x) rb_type((VALUE)(x))
#define RB_DYNAMIC_SYM_P(x) (!RB_SPECIAL_CONST_P(x) && rb_type((VALUE)(x)) == RUBY_T_SYMBOL)
#define DYNAMIC_SYM_P(x) RB_DYNAMIC_SYM_P(x)
#define RB_SYMBOL_P(x) (RB_STATIC_SYM_P(x) || RB_DYNAMIC_SYM_P(x))
#define SYMBOL_P(x) RB_SYMBOL_P(x)
static inline int rb_jd_type_p(VALUE obj, int t) {
    switch (t) {
      case RUBY_T_NIL: return obj == RUBY_Qnil;
      case RUBY_T_TRUE: return obj == RUBY_Qtrue;
      case RUBY_T_FALSE: return obj == RUBY_Qfalse;
      case RUBY_T_UNDEF: return obj == RUBY_Qundef;
      case RUBY_T_FIXNUM: return RB_FIXNUM_P(obj);
      case RUBY_T_SYMBOL: if (RB_STATIC_SYM_P(obj)) return 1; break;
      case RUBY_T_FLOAT: if (RB_FLONUM_P(obj)) return 1; break;
      default: break;
    }
    if (RB_SPECIAL_CONST_P(obj)) return 0;
    return rb_type(obj) == t;
}
#define RB_TYPE_P(obj, t) rb_jd_type_p((VALUE)(obj), (t))
#define Check_Type(v, t) rb_check_type((VALUE)(v), (t))
#define RB_FLOAT_TYPE_P(obj) RB_TYPE_P(obj, RUBY_T_FLOAT)
#define RB_INTEGER_TYPE_P(obj) (RB_FIXNUM_P(obj) || RB_TYPE_P(obj, RUBY_T_BIGNUM))
#define rb_integer_type_p(obj) RB_INTEGER_TYPE_P(obj)
#define RB_BIGNUM_TYPE_P(obj) RB_TYPE_P(obj, RUBY_T_BIGNUM)

VALUE rb_class_of(VALUE obj);
VALUE rb_jd_rbasic_class(VALUE obj);
#define CLASS_OF(v) rb_class_of((VALUE)(v))
#define RBASIC_CLASS(obj) rb_jd_rbasic_class((VALUE)(obj))

/* ---- flags (approximation: frozen state is real, user flags are kept in a side table) */
int rb_jd_obj_frozen(VALUE obj);
void rb_obj_freeze_inline(VALUE obj);
#define RUBY_FL_FREEZE ((VALUE)1 << 11)
#define RUBY_FL_USHIFT 12
#define RUBY_FL_USER_N(n) ((VALUE)1 << (RUBY_FL_USHIFT + (n)))
#define FL_USHIFT RUBY_FL_USHIFT
#define FL_USER0 RUBY_FL_USER_N(0)
#define FL_USER1 RUBY_FL_USER_N(1)
#define FL_USER2 RUBY_FL_USER_N(2)
#define FL_USER3 RUBY_FL_USER_N(3)
#define FL_USER4 RUBY_FL_USER_N(4)
#define FL_USER5 RUBY_FL_USER_N(5)
#define FL_USER6 RUBY_FL_USER_N(6)
#define FL_USER7 RUBY_FL_USER_N(7)
#define FL_USER8 RUBY_FL_USER_N(8)
#define FL_USER9 RUBY_FL_USER_N(9)
#define FL_USER10 RUBY_FL_USER_N(10)
#define FL_USER11 RUBY_FL_USER_N(11)
#define FL_USER12 RUBY_FL_USER_N(12)
#define FL_USER13 RUBY_FL_USER_N(13)
#define FL_USER14 RUBY_FL_USER_N(14)
#define FL_USER15 RUBY_FL_USER_N(15)
#define FL_USER16 RUBY_FL_USER_N(16)
#define FL_USER17 RUBY_FL_USER_N(17)
#define FL_USER18 RUBY_FL_USER_N(18)
#define FL_USER19 RUBY_FL_USER_N(19)
#define FL_FREEZE RUBY_FL_FREEZE
#define FL_EXIVAR ((VALUE)0)
#define FL_TAINT ((VALUE)0)
#define FL_WB_PROTECTED ((VALUE)1 << 5)
#define FL_PROMOTED ((VALUE)0)
#define FL_FINALIZE ((VALUE)1 << 7)
#define FL_SINGLETON FL_USER1
VALUE rb_jd_fl_test(VALUE obj, VALUE f);
void rb_jd_fl_set(VALUE obj, VALUE f);
void rb_jd_fl_unset(VALUE obj, VALUE f);
#define RB_FL_ABLE(x) (!RB_SPECIAL_CONST_P(x))
#define FL_ABLE(x) RB_FL_ABLE(x)
#define RB_FL_TEST(x, f) (RB_FL_ABLE(x) ? rb_jd_fl_test((VALUE)(x), (VALUE)(f)) : 0)
#define RB_FL_TEST_RAW(x, f) rb_jd_fl_test((VALUE)(x), (VALUE)(f))
#define RB_FL_ANY(x, f) (RB_FL_TEST(x, f) != 0)
#define RB_FL_ALL(x, f) (RB_FL_TEST(x, f) == (f))
#define RB_FL_SET(x, f) do { if (RB_FL_ABLE(x)) rb_jd_fl_set((VALUE)(x), (VALUE)(f)); } while (0)
#define RB_FL_UNSET(x, f) do { if (RB_FL_ABLE(x)) rb_jd_fl_unset((VALUE)(x), (VALUE)(f)); } while (0)
#define RB_FL_SET_RAW(x, f) rb_jd_fl_set((VALUE)(x), (VALUE)(f))
#define RB_FL_UNSET_RAW(x, f) rb_jd_fl_unset((VALUE)(x), (VALUE)(f))
#define FL_TEST(x, f) RB_FL_TEST(x, f)
#define FL_TEST_RAW(x, f) RB_FL_TEST_RAW(x, f)
#define FL_ANY(x, f) RB_FL_ANY(x, f)
#define FL_ALL(x, f) RB_FL_ALL(x, f)
#define FL_SET(x, f) RB_FL_SET(x, f)
#define FL_UNSET(x, f) RB_FL_UNSET(x, f)
#define FL_SET_RAW(x, f) RB_FL_SET_RAW(x, f)
#define FL_UNSET_RAW(x, f) RB_FL_UNSET_RAW(x, f)
#define RB_OBJ_FROZEN(x) rb_jd_obj_frozen((VALUE)(x))
#define RB_OBJ_FROZEN_RAW(x) rb_jd_obj_frozen((VALUE)(x))
#define OBJ_FROZEN(x) RB_OBJ_FROZEN(x)
#define OBJ_FROZEN_RAW(x) RB_OBJ_FROZEN(x)
#define RB_OBJ_FREEZE(x) rb_obj_freeze_inline((VALUE)(x))
#define OBJ_FREEZE(x) RB_OBJ_FREEZE(x)
#define OBJ_FREEZE_RAW(x) RB_OBJ_FREEZE(x)
#define OBJ_TAINT(x) ((void)0)
#define OBJ_TAINTED(x) 0
#define OBJ_UNTRUST(x) ((void)0)
#define OBJ_UNTRUSTED(x) 0
#define OBJ_INFECT(x, s) ((void)0)
#define OBJ_TAINTABLE(x) 0
#define OBJ_PROMOTED(x) 0
#define OBJ_WB_UNPROTECT(x) rb_gc_writebarrier_unprotect(x)
#define RB_OBJ_WB_UNPROTECT(x) rb_gc_writebarrier_unprotect(x)
#define rb_check_frozen_inline(x) rb_check_frozen(x)
#define rb_check_trusted(x) ((void)0)

/* ---- numeric conversion ----------------------------------------------------------- */
long rb_num2long(VALUE);
unsigned long rb_num2ulong(VALUE);
long rb_num2int(VALUE);
__attribute__((noreturn)) void rb_out_of_int(SIGNED_VALUE);
long rb_fix2int(VALUE);
unsigned long rb_num2uint(VALUE);
unsigned long rb_fix2uint(VALUE);
short rb_num2short(VALUE);
unsigned short rb_num2ushort(VALUE);
short rb_fix2short(VALUE);
long long rb_num2ll(VALUE);
unsigned long long rb_num2ull(VALUE);
double rb_num2dbl(VALUE);
char rb_num2chr_inline(VALUE);
VALUE rb_int2big(intptr_t);
VALUE rb_uint2big(uintptr_t);
VALUE rb_int2inum(intptr_t);
VALUE rb_uint2inum(uintptr_t);
VALUE rb_ll2inum(long long);
VALUE rb_ull2inum(unsigned long long);
VALUE rb_float_new(double);
VALUE rb_float_new_in_heap(double);
double rb_float_value(VALUE);

static inline long rb_num2long_inline(VALUE x) { return RB_FIXNUM_P(x) ? RB_FIX2LONG(x) : rb_num2long(x); }
static inline unsigned long rb_num2ulong_inline(VALUE x) { return RB_FIXNUM_P(x) ? RB_FIX2ULONG(x) : rb_num2ulong(x); }
static inline int rb_num2int_inline(VALUE x) {
    if (RB_FIXNUM_P(x)) { long l = RB_FIX2LONG(x); if (l >= INT_MIN && l <= INT_MAX) return (int)l; }
    return (int)rb_num2int(x);
}
static inline VALUE rb_long2num_inline(long v) { return RB_FIXABLE(v) ? RB_INT2FIX(v) : rb_int2big(v); }
static inline VALUE rb_ulong2num_inline(unsigned long v) { return RB_POSFIXABLE(v) ? RB_INT2FIX(v) : rb_uint2big(v); }
static inline VALUE rb_int2num_inline(int v) { return RB_INT2FIX(v); }
static inline VALUE rb_uint2num_inline(unsigned int v) { return RB_INT2FIX(v); }
static inline int rb_long2int_inline(long n) {
    if (n < INT_MIN || n > INT_MAX) rb_out_of_int(n);
    return (int)n;
}
#define rb_long2int(n) rb_long2int_inline(n)
#define RB_NUM2LONG(x) rb_num2long_inline((VALUE)(x))
#define NUM2LONG(x) RB_NUM2LONG(x)
#define RB_NUM2ULONG(x) rb_num2ulong_inline((VALUE)(x))
#define NUM2ULONG(x) RB_NUM2ULONG(x)
#define RB_NUM2INT(x) rb_num2int_inline((VALUE)(x))
#define NUM2INT(x) RB_NUM2INT(x)
#define NUM2UINT(x) ((unsigned int)rb_num2uint((VALUE)(x)))
#define NUM2SHORT(x) rb_num2short((VALUE)(x))
#define NUM2USHORT(x) rb_num2ushort((VALUE)(x))
#define NUM2LL(x) (RB_FIXNUM_P(x) ? (long long)RB_FIX2LONG(x) : rb_num2ll((VALUE)(x)))
#define NUM2ULL(x) rb_num2ull((VALUE)(x))
#define RB_NUM2LL(x) NUM2LL(x)
#define RB_NUM2ULL(x) NUM2ULL(x)
#define NUM2SIZET(x) ((size_t)NUM2ULONG(x))
#define NUM2SSIZET(x) ((ssize_t)NUM2LONG(x))
#define NUM2OFFT(x) ((off_t)NUM2LL(x))
#define NUM2PIDT(x) ((pid_t)NUM2INT(x))
#define NUM2UIDT(x) ((uid_t)NUM2UINT(x))
#define NUM2GIDT(x) ((gid_t)NUM2UINT(x))
#define NUM2MODET(x) ((mode_t)NUM2UINT(x))
#define NUM2DEVT(x) ((dev_t)NUM2ULL(x))
#define NUM2TIMET(x) ((time_t)NUM2LONG(x))
#define NUM2DBL(x) rb_num2dbl((VALUE)(x))
#define RB_NUM2DBL(x) NUM2DBL(x)
#define NUM2CHR(x) rb_num2chr_inline((VALUE)(x))
#define RB_NUM2CHR(x) NUM2CHR(x)
#define CHR2FIX(x) RB_INT2FIX((long)((x) & 0xff))
#define RB_CHR2FIX(x) CHR2FIX(x)
#define RB_LONG2NUM(x) rb_long2num_inline(x)
#define LONG2NUM(x) RB_LONG2NUM(x)
#define RB_ULONG2NUM(x) rb_ulong2num_inline(x)
#define ULONG2NUM(x) RB_ULONG2NUM(x)
#define RB_INT2NUM(x) rb_int2num_inline(x)
#define INT2NUM(x) RB_INT2NUM(x)
#define RB_UINT2NUM(x) rb_uint2num_inline(x)
#define UINT2NUM(x) RB_UINT2NUM(x)
#define LL2NUM(x) rb_ll2inum(x)
#define ULL2NUM(x) rb_ull2inum(x)
#define RB_LL2NUM(x) LL2NUM(x)
#define RB_ULL2NUM(x) ULL2NUM(x)
#define SIZET2NUM(x) ULONG2NUM(x)
#define SSIZET2NUM(x) LONG2NUM(x)
#define OFFT2NUM(x) LL2NUM(x)
#define PIDT2NUM(x) INT2NUM(x)
#define UIDT2NUM(x) UINT2NUM(x)
#define GIDT2NUM(x) UINT2NUM(x)
#define MODET2NUM(x) UINT2NUM(x)
#define DEVT2NUM(x) ULL2NUM(x)
#define TIMET2NUM(x) LONG2NUM(x)
#define INT2BOOL(x) ((x) ? Qtrue : Qfalse)
#define RB_INT2BOOL(x) INT2BOOL(x)
#define DBL2NUM(x) rb_float_new(x)
#define RFLOAT_VALUE(v) rb_float_value(v)
#define RB_FLOAT_VALUE(v) rb_float_value(v)
#define rb_int_new(v) rb_int2inum(v)
#define rb_uint_new(v) rb_uint2inum(v)
#define rb_ll2num(v) rb_ll2inum(v)
#define FIXNUM_ZERO_P(x) ((x) == INT2FIX(0))

/* ---- memory ------------------------------------------------------------------------ */
void *ruby_xmalloc(size_t);
void *ruby_xmalloc2(size_t, size_t);
void *ruby_xcalloc(size_t, size_t);
void *ruby_xrealloc(void *, size_t);
void *ruby_xrealloc2(void *, size_t, size_t);
void ruby_xfree(void *);
#define xmalloc ruby_xmalloc
#define xmalloc2 ruby_xmalloc2
#define xcalloc ruby_xcalloc
#define xrealloc ruby_xrealloc
#define xrealloc2 ruby_xrealloc2
#define xfree ruby_xfree
#define RB_ALLOC_N(type, n) ((type *)ruby_xmalloc2((n), sizeof(type)))
#define RB_ALLOC(type) ((type *)ruby_xmalloc(sizeof(type)))
#define RB_ZALLOC_N(type, n) ((type *)ruby_xcalloc((n), sizeof(type)))
#define RB_ZALLOC(type) (RB_ZALLOC_N(type, 1))
#define RB_REALLOC_N(var, type, n) ((var) = (type *)ruby_xrealloc2((void *)(var), (n), sizeof(type)))
#define ALLOC_N RB_ALLOC_N
#define ALLOC RB_ALLOC
#define ZALLOC_N RB_ZALLOC_N
#define ZALLOC RB_ZALLOC
#define REALLOC_N RB_REALLOC_N
#define ALLOCA_N(type, n) ((type *)alloca(sizeof(type) * (n)))
void *rb_alloc_tmp_buffer(volatile VALUE *store, long len);
void *rb_alloc_tmp_buffer_with_count(volatile VALUE *store, size_t len, size_t count);
void rb_free_tmp_buffer(volatile VALUE *store);
#define RB_ALLOCV(v, n) rb_alloc_tmp_buffer(&(v), (n))
#define RB_ALLOCV_N(type, v, n) ((type *)rb_alloc_tmp_buffer_with_count(&(v), sizeof(type) * (n), (n)))
#define RB_ALLOCV_END(v) rb_free_tmp_buffer(&(v))
#define ALLOCV RB_ALLOCV
#define ALLOCV_N RB_ALLOCV_N
#define ALLOCV_END RB_ALLOCV_END
#define MEMZERO(p, type, n) memset((p), 0, sizeof(type) * (size_t)(n))
#define MEMCPY(p1, p2, type, n) memcpy((p1), (p2), sizeof(type) * (size_t)(n))
#define MEMMOVE(p1, p2, type, n) memmove((p1), (p2), sizeof(type) * (size_t)(n))
#define MEMCMP(p1, p2, type, n) memcmp((p1), (p2), sizeof(type) * (size_t)(n))
void rb_memerror(void) __attribute__((noreturn));

/* ---- GC ------------------------------------------------------------------------------ */
void rb_gc_register_address(VALUE *);
int ruby_stack_check(void);
void rb_gc_unregister_address(VALUE *);
void rb_global_variable(VALUE *);
void rb_gc_register_mark_object(VALUE);
void rb_gc_mark(VALUE);
void rb_gc_mark_movable(VALUE);
void rb_gc_mark_maybe(VALUE);
void rb_gc_mark_locations(const VALUE *, const VALUE *);
void rb_mark_tbl(void *);
void rb_mark_hash(void *);
void rb_mark_set(void *);
VALUE rb_gc_location(VALUE);
void rb_gc(void);
VALUE rb_gc_start(void);
VALUE rb_gc_enable(void);
VALUE rb_gc_disable(void);
size_t rb_gc_count(void);
int rb_during_gc(void);
void rb_gc_adjust_memory_usage(ssize_t);
void rb_gc_writebarrier(VALUE a, VALUE b);
void rb_gc_writebarrier_unprotect(VALUE obj);
void rb_gc_writebarrier_remember(VALUE obj);
VALUE rb_obj_hide(VALUE);
VALUE rb_obj_reveal(VALUE, VALUE);
volatile VALUE *rb_gc_guarded_ptr(volatile VALUE *ptr);
volatile VALUE *rb_gc_guarded_ptr_val(volatile VALUE *ptr, VALUE val);
#define RB_GC_GUARD(v) \
    (*__extension__ ({ volatile VALUE *rb_gc_guarded_ptr = &(v); __asm__("" : : "m"(rb_gc_guarded_ptr)); rb_gc_guarded_ptr; }))
static inline VALUE rb_jd_obj_write(VALUE a, VALUE *slot, VALUE b) { *slot = b; rb_gc_writebarrier(a, b); return a; }
#define RB_OBJ_WRITE(a, slot, b) rb_jd_obj_write((VALUE)(a), (VALUE *)(slot), (VALUE)(b))
#define RB_OBJ_WRITTEN(a, oldv, b) (rb_gc_writebarrier((VALUE)(a), (VALUE)(b)), (VALUE)(a))
#define OBJ_WRITE RB_OBJ_WRITE
#define OBJ_WRITTEN RB_OBJ_WRITTEN
#define rb_data_object_get rb_jd_data_get

/* ---- T_DATA ---------------------------------------------------------------------------- */
#define RUBY_DEFAULT_FREE ((RUBY_DATA_FUNC)-1)
#define RUBY_NEVER_FREE ((RUBY_DATA_FUNC)0)
#define RUBY_TYPED_DEFAULT_FREE RUBY_DEFAULT_FREE
#define RUBY_TYPED_NEVER_FREE RUBY_NEVER_FREE
#define RUBY_TYPED_FREE_IMMEDIATELY 1
#define RUBY_TYPED_EMBEDDABLE 2
#define RUBY_TYPED_FROZEN_SHAREABLE ((VALUE)1 << 11)
#define RUBY_TYPED_FROZEN_SHAREABLE_NO_REC ((VALUE)1 << 13)
#define RUBY_TYPED_WB_PROTECTED ((VALUE)1 << 5)
#define RUBY_TYPED_PROMOTED1 ((VALUE)1 << 4)
#define RUBY_TYPED_DECL_MARKING ((VALUE)1 << 14)
#define RUBY_FL_WB_PROTECTED ((VALUE)1 << 5)
#define RUBY_FL_PROMOTED ((VALUE)0)
typedef struct rb_data_type_struct rb_data_type_t;
struct rb_data_type_struct {
    const char *wrap_struct_name;
    struct {
        RUBY_DATA_FUNC dmark;
        RUBY_DATA_FUNC dfree;
        size_t (*dsize)(const void *);
        RUBY_DATA_FUNC dcompact;
        void *reserved[1];
    } function;
    const rb_data_type_t *parent;
    void *data;
    VALUE flags;
};
#define HAVE_TYPE_RB_DATA_TYPE_T 1
#define HAVE_RB_DATA_TYPE_T_FUNCTION 1
#define HAVE_RB_DATA_TYPE_T_PARENT 1
VALUE rb_data_object_wrap(VALUE klass, void *datap, RUBY_DATA_FUNC dmark, RUBY_DATA_FUNC dfree);
VALUE rb_data_object_zalloc(VALUE klass, size_t size, RUBY_DATA_FUNC dmark, RUBY_DATA_FUNC dfree);
VALUE rb_data_object_make(VALUE klass, RUBY_DATA_FUNC dmark, RUBY_DATA_FUNC dfree, void **datap, size_t size);
VALUE rb_data_typed_object_wrap(VALUE klass, void *datap, const rb_data_type_t *type);
VALUE rb_data_typed_object_zalloc(VALUE klass, size_t size, const rb_data_type_t *type);
VALUE rb_data_typed_object_make(VALUE klass, const rb_data_type_t *type, void **datap, size_t size);
int rb_typeddata_inherited_p(const rb_data_type_t *child, const rb_data_type_t *parent);
int rb_typeddata_is_kind_of(VALUE obj, const rb_data_type_t *data_type);
int rb_jd_typeddata_is_instance_of(VALUE obj, const rb_data_type_t *data_type);
void *rb_check_typeddata(VALUE obj, const rb_data_type_t *data_type);
void **rb_jd_data_ptr_ref(VALUE obj);
const rb_data_type_t *rb_jd_data_type(VALUE obj);
int rb_jd_typeddata_p(VALUE obj);
void *rb_jd_data_get(VALUE obj);
#define rb_data_object_wrap_warning rb_data_object_wrap
#define rb_data_object_alloc rb_data_object_wrap
#define rb_data_typed_object_alloc rb_data_typed_object_wrap
#define DATA_PTR(obj) (*rb_jd_data_ptr_ref((VALUE)(obj)))
#define RTYPEDDATA_DATA(obj) DATA_PTR(obj)
#define RTYPEDDATA_GET_DATA(obj) DATA_PTR(obj)
#define RTYPEDDATA_TYPE(obj) rb_jd_data_type((VALUE)(obj))
#define RTYPEDDATA_P(obj) rb_jd_typeddata_p((VALUE)(obj))
#define RTYPEDDATA_EMBEDDED_P(obj) 0
#define RTYPEDDATA_EMBEDDABLE_P(obj) 0
#define rb_typeddata_is_instance_of(obj, t) rb_jd_typeddata_is_instance_of((VALUE)(obj), (t))
#define TypedData_Wrap_Struct(klass, data_type, sval) rb_data_typed_object_wrap((klass), (sval), (data_type))
#define TypedData_Make_Struct0(result, klass, type, size, data_type, sval) \
    VALUE result = rb_data_typed_object_make((klass), (data_type), (void **)&(sval), (size))
#define TypedData_Make_Struct(klass, type, data_type, sval) \
    rb_data_typed_object_make((klass), (data_type), (void **)&(sval), sizeof(type))
#define TypedData_Get_Struct(obj, type, data_type, sval) \
    ((sval) = (type *)rb_check_typeddata((obj), (data_type)))
#define Data_Wrap_Struct(klass, mark, free, sval) \
    rb_data_object_wrap((klass), (sval), (RUBY_DATA_FUNC)(mark), (RUBY_DATA_FUNC)(free))
#define Data_Make_Struct(klass, type, mark, free, sval) \
    rb_data_object_make((klass), (RUBY_DATA_FUNC)(mark), (RUBY_DATA_FUNC)(free), (void **)&(sval), sizeof(type))
#define Data_Get_Struct(obj, type, sval) ((sval) = (type *)rb_jd_data_get(obj))
#define RUBY_UNTYPED_DATA_FUNC(f) f

/* ---- strings --------------------------------------------------------------------------- */
char *rb_jd_rstring_ptr(VALUE str);
long rb_jd_rstring_len(VALUE str);
#define RSTRING_PTR(str) rb_jd_rstring_ptr((VALUE)(str))
#define RSTRING_LEN(str) rb_jd_rstring_len((VALUE)(str))
#define RSTRING_END(str) (RSTRING_PTR(str) + RSTRING_LEN(str))
#define RSTRING_LENINT(str) rb_long2int(RSTRING_LEN(str))
#define RSTRING_GETMEM(str, ptrvar, lenvar) ((ptrvar) = RSTRING_PTR(str), (lenvar) = RSTRING_LEN(str))
#define RSTRING_EMBED_LEN_MAX 23
VALUE rb_str_new(const char *, long);
VALUE rb_str_new_cstr(const char *);
VALUE rb_str_new_static(const char *, long);
VALUE rb_str_new_shared(VALUE);
VALUE rb_str_new_frozen(VALUE);
VALUE rb_str_new_with_class(VALUE, const char *, long);
VALUE rb_usascii_str_new(const char *, long);
VALUE rb_usascii_str_new_cstr(const char *);
VALUE rb_usascii_str_new_static(const char *, long);
VALUE rb_utf8_str_new(const char *, long);
VALUE rb_utf8_str_new_cstr(const char *);
VALUE rb_utf8_str_new_static(const char *, long);
VALUE rb_external_str_new(const char *, long);
VALUE rb_external_str_new_cstr(const char *);
VALUE rb_locale_str_new(const char *, long);
VALUE rb_locale_str_new_cstr(const char *);
VALUE rb_filesystem_str_new(const char *, long);
VALUE rb_filesystem_str_new_cstr(const char *);
VALUE rb_str_buf_new(long);
VALUE rb_str_buf_new_cstr(const char *);
VALUE rb_str_tmp_new(long);
VALUE rb_str_cat(VALUE, const char *, long);
VALUE rb_str_buf_cat(VALUE, const char *, long);
VALUE rb_str_cat_cstr(VALUE, const char *);
VALUE rb_str_cat2(VALUE, const char *);
VALUE rb_str_buf_cat2(VALUE, const char *);
VALUE rb_str_buf_cat_ascii(VALUE, const char *);
VALUE rb_str_buf_append(VALUE, VALUE);
VALUE rb_str_append(VALUE, VALUE);
VALUE rb_str_concat(VALUE, VALUE);
VALUE rb_str_plus(VALUE, VALUE);
VALUE rb_str_times(VALUE, VALUE);
VALUE rb_str_dup(VALUE);
VALUE rb_str_resurrect(VALUE);
VALUE rb_str_replace(VALUE, VALUE);
VALUE rb_str_resize(VALUE, long);
void rb_str_set_len(VALUE, long);
void rb_str_modify(VALUE);
void rb_str_modify_expand(VALUE, long);
size_t rb_str_capacity(VALUE);
VALUE rb_str_freeze(VALUE);
VALUE rb_str_locktmp(VALUE);
VALUE rb_str_unlocktmp(VALUE);
VALUE rb_str_drop_bytes(VALUE, long);
void rb_str_update(VALUE, long, long, VALUE);
VALUE rb_str_substr(VALUE, long, long);
VALUE rb_str_subseq(VALUE, long, long);
VALUE rb_str_length(VALUE);
long rb_str_strlen(VALUE);

#ifdef __cplusplus
}
#endif

#include "ruby/st.h"
#include "ruby/jd_api.h"
#include "ruby/jd_inline.h"
#include "ruby/intern.h"

#endif /* RUBY_RUBY_H */
