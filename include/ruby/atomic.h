#ifndef RUBY_ATOMIC_H
#define RUBY_ATOMIC_H 1
/* ruby/atomic.h: CRuby's RUBY_ATOMIC_* API on GCC/Clang __atomic builtins
   (sequentially consistent, as CRuby's own GCC branch). The CAS forms return the
   previous value, like CRuby's. */
#include "ruby/ruby.h"

typedef unsigned int rb_atomic_t;

#define RBIMPL_ATOMIC_CAS_(var, oldval, newval) \
    __extension__({ __typeof__(*(var)) jd_old_ = (oldval); \
        __atomic_compare_exchange_n((var), &jd_old_, (newval), 0, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST); jd_old_; })

#define RUBY_ATOMIC_FETCH_ADD(var, val) __atomic_fetch_add(&(var), (val), __ATOMIC_SEQ_CST)
#define RUBY_ATOMIC_FETCH_SUB(var, val) __atomic_fetch_sub(&(var), (val), __ATOMIC_SEQ_CST)
#define RUBY_ATOMIC_OR(var, val) ((void)__atomic_fetch_or(&(var), (val), __ATOMIC_SEQ_CST))
#define RUBY_ATOMIC_EXCHANGE(var, val) __atomic_exchange_n(&(var), (val), __ATOMIC_SEQ_CST)
#define RUBY_ATOMIC_CAS(var, oldval, newval) RBIMPL_ATOMIC_CAS_(&(var), (oldval), (newval))
#define RUBY_ATOMIC_LOAD(var) __atomic_load_n(&(var), __ATOMIC_SEQ_CST)
#define RUBY_ATOMIC_SET(var, val) __atomic_store_n(&(var), (val), __ATOMIC_SEQ_CST)
#define RUBY_ATOMIC_ADD(var, val) ((void)RUBY_ATOMIC_FETCH_ADD(var, val))
#define RUBY_ATOMIC_SUB(var, val) ((void)RUBY_ATOMIC_FETCH_SUB(var, val))
#define RUBY_ATOMIC_INC(var) RUBY_ATOMIC_ADD(var, 1)
#define RUBY_ATOMIC_DEC(var) RUBY_ATOMIC_SUB(var, 1)

#define RUBY_ATOMIC_SIZE_FETCH_ADD(var, val) RUBY_ATOMIC_FETCH_ADD(var, val)
#define RUBY_ATOMIC_SIZE_INC(var) RUBY_ATOMIC_INC(var)
#define RUBY_ATOMIC_SIZE_DEC(var) RUBY_ATOMIC_DEC(var)
#define RUBY_ATOMIC_SIZE_EXCHANGE(var, val) RUBY_ATOMIC_EXCHANGE(var, val)
#define RUBY_ATOMIC_SIZE_CAS(var, oldval, newval) RUBY_ATOMIC_CAS(var, oldval, newval)
#define RUBY_ATOMIC_SIZE_ADD(var, val) RUBY_ATOMIC_ADD(var, val)
#define RUBY_ATOMIC_SIZE_SUB(var, val) RUBY_ATOMIC_SUB(var, val)
#define RUBY_ATOMIC_SIZE_LOAD(var) RUBY_ATOMIC_LOAD(var)
#define RUBY_ATOMIC_SIZE_SET(var, val) RUBY_ATOMIC_SET(var, val)

#define RUBY_ATOMIC_PTR_EXCHANGE(var, val) RUBY_ATOMIC_EXCHANGE(var, val)
#define RUBY_ATOMIC_PTR_CAS(var, oldval, newval) RUBY_ATOMIC_CAS(var, oldval, newval)
#define RUBY_ATOMIC_PTR_LOAD(var) RUBY_ATOMIC_LOAD(var)
#define RUBY_ATOMIC_PTR_SET(var, val) RUBY_ATOMIC_SET(var, val)

#define RUBY_ATOMIC_VALUE_EXCHANGE(var, val) RUBY_ATOMIC_EXCHANGE(var, val)
#define RUBY_ATOMIC_VALUE_CAS(var, oldval, newval) RUBY_ATOMIC_CAS(var, oldval, newval)
#define RUBY_ATOMIC_VALUE_SET(var, val) RUBY_ATOMIC_SET(var, val)
#define RUBY_ATOMIC_VALUE_LOAD(var) RUBY_ATOMIC_LOAD(var)

#endif
