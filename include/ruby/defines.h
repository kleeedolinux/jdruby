#ifndef RUBY_DEFINES_H
#define RUBY_DEFINES_H 1
#include "ruby/config.h"
#include <stddef.h>
#ifndef NORETURN
#define NORETURN(x) __attribute__((__noreturn__)) x
#endif
#ifndef DEPRECATED
#define DEPRECATED(x) x
#endif
#define DEPRECATED_BY(n, x) x
#define DEPRECATED_TYPE(mesg, x) x
#ifndef NOINLINE
#define NOINLINE(x) __attribute__((__noinline__)) x
#endif
#ifndef ALWAYS_INLINE
#define ALWAYS_INLINE(x) __attribute__((__always_inline__)) x
#endif
#define ERRORFUNC(mesg, x) x
#define WARNINGFUNC(mesg, x) x
#define PRINTF_ARGS(decl, string_index, first_to_check) decl
#define RB_UNUSED_VAR(x) x __attribute__((__unused__))
#define MAYBE_UNUSED(x) x __attribute__((__unused__))
#define WARN_UNUSED_RESULT(x) x
#define PUREFUNC(x) x
#define CONSTFUNC(x) x
#define RUBY_ATTR_ALLOC_SIZE(x)
#define RUBY_ATTR_MALLOC
#define RUBY_ATTR_RETURNS_NONNULL
#define RUBY_MBCHAR_MAXSIZE INT_MAX
#define RUBY_FUNCTION_NAME_STRING __func__
#ifndef RUBY_EXTERN
#define RUBY_EXTERN extern
#endif
#ifndef EXTERN
#define EXTERN RUBY_EXTERN
#endif
#ifndef RB_LIKELY
#define RB_LIKELY(x) (__builtin_expect(!!(x), 1))
#define RB_UNLIKELY(x) (__builtin_expect(!!(x), 0))
#endif
#ifndef LIKELY
#define LIKELY(x) RB_LIKELY(x)
#define UNLIKELY(x) RB_UNLIKELY(x)
#endif
#define RBIMPL_ATTR_NORETURN() __attribute__((__noreturn__))
#define RBIMPL_ATTR_MAYBE_UNUSED() __attribute__((__unused__))
#define RBIMPL_ATTR_NONNULL(x)
#define RBIMPL_ATTR_PURE()
#define RBIMPL_ATTR_CONST()
#define RBIMPL_ATTR_ARTIFICIAL()
#define RBIMPL_ATTR_DEPRECATED(x)
#define RBIMPL_ATTR_FORMAT(x, y, z)
#define RBIMPL_ATTR_RETURNS_NONNULL()
#define RBIMPL_ATTR_NODISCARD()
#define RBIMPL_ATTR_NOEXCEPT(x)
#define RBIMPL_ATTR_COLD()
#define RBIMPL_ATTR_WARNING(x)
#define RBIMPL_ATTR_ERROR(x)
#define RBIMPL_HAS_ATTRIBUTE(x) __has_attribute(x)
#define RBIMPL_HAS_BUILTIN(x) __has_builtin(x)
#define RBIMPL_HAS_C_ATTRIBUTE(x) 0
#define RBIMPL_HAS_CPP_ATTRIBUTE(x) 0
#define RBIMPL_HAS_DECLSPEC_ATTRIBUTE(x) 0
#define RBIMPL_HAS_EXTENSION(x) 0
#define RBIMPL_HAS_FEATURE(x) 0
#define RBIMPL_HAS_WARNING(x) 0
#define RBIMPL_COMPILER_SINCE(c, x, y, z) 0
#define RBIMPL_COMPILER_BEFORE(c, x, y, z) 0
#define RBIMPL_COMPILER_IS(c) 0
#define LONG_LONG long long
#define DECIMAL_SIZE_OF_BITS(n) (((n) * 3010 + 9998) / 9999)
#define DECIMAL_SIZE_OF(expr) DECIMAL_SIZE_OF_BITS(sizeof(expr) * CHAR_BIT)
#define RBIMPL_UNREACHABLE() __builtin_unreachable()
#define RBIMPL_UNREACHABLE_RETURN(v) __builtin_unreachable()
#define RBIMPL_ASSERT_OR_ASSUME(x) ((void)0)
#ifndef ASSUME
# define ASSUME(cond) ((void)(cond))
#endif
#define RBIMPL_SYMBOL_EXPORT_BEGIN()
#define RBIMPL_SYMBOL_EXPORT_END()
#define RUBY_ASSERT(x) ((void)0)
#define RUBY_ASSERT_ALWAYS(x) ((void)0)
#define RUBY_ASSERT_WHEN(c, x) ((void)0)
#define RUBY_ASSERT_MESG(x, m) ((void)0)
#define RUBY_DEBUG 0
#define FLUSH_REGISTER_WINDOWS ((void)0)
#define PATH_SEP ":"
#define PATH_SEP_CHAR (PATH_SEP[0])
#define PATH_ENV "PATH"
#define ISASCII(c) ((unsigned char)(c) < 128)
#define ISPRINT(c) isprint((unsigned char)(c))
#define ISGRAPH(c) isgraph((unsigned char)(c))
#define ISSPACE(c) isspace((unsigned char)(c))
#define ISUPPER(c) isupper((unsigned char)(c))
#define ISLOWER(c) islower((unsigned char)(c))
#define ISALNUM(c) isalnum((unsigned char)(c))
#define ISALPHA(c) isalpha((unsigned char)(c))
#define ISDIGIT(c) ((unsigned char)(c) >= 0x30 && (unsigned char)(c) <= 0x39)
#define ISXDIGIT(c) isxdigit((unsigned char)(c))
#define ISBLANK(c) ((c) == 0x20 || (c) == 0x09)
#define ISCNTRL(c) iscntrl((unsigned char)(c))
#define ISPUNCT(c) ispunct((unsigned char)(c))
#define TOUPPER(c) toupper((unsigned char)(c))
#define TOLOWER(c) tolower((unsigned char)(c))
#define rb_isascii(c) ISASCII(c)
#define rb_isspace(c) ISSPACE(c)
#define rb_isdigit(c) ISDIGIT(c)
#define rb_isalpha(c) ISALPHA(c)
#define rb_isalnum(c) ISALNUM(c)
#define rb_isupper(c) ISUPPER(c)
#define rb_islower(c) ISLOWER(c)
#define rb_isxdigit(c) ISXDIGIT(c)
#define rb_isprint(c) ISPRINT(c)
#define rb_isblank(c) ISBLANK(c)
#define rb_iscntrl(c) ISCNTRL(c)
#define rb_ispunct(c) ISPUNCT(c)
#define rb_isgraph(c) ISGRAPH(c)
#define rb_tolower(c) TOLOWER(c)
#define rb_toupper(c) TOUPPER(c)
int st_locale_insensitive_strcasecmp(const char *, const char *);
int st_locale_insensitive_strncasecmp(const char *, const char *, size_t);
#define STRCASECMP(s1, s2) (st_locale_insensitive_strcasecmp((s1), (s2)))
#define STRNCASECMP(s1, s2, n) (st_locale_insensitive_strncasecmp((s1), (s2), (n)))
#define STRTOUL(s, e, b) ruby_strtoul((s), (e), (b))
#define STRINGIZE(expr) STRINGIZE0(expr)
#define STRINGIZE0(expr) #expr
#ifndef _
#define _(args) args
#endif
#ifndef __
#define __(args) args
#endif
#define UNREACHABLE __builtin_unreachable()
#define UNREACHABLE_RETURN(v) __builtin_unreachable()
#define RB_GNUC_EXTENSION __extension__
#define RB_GNUC_EXTENSION_BLOCK(x) __extension__ ({ x; })
#define RUBY_FALLTHROUGH __attribute__((__fallthrough__))
#endif
