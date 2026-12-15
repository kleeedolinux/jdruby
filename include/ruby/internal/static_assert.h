#ifndef RBIMPL_STATIC_ASSERT_H
#define RBIMPL_STATIC_ASSERT_H
#define RBIMPL_STATIC_ASSERT(name, expr) _Static_assert(expr, #name ": " #expr)
#endif
