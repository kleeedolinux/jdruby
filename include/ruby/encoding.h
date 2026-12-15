/* JDRuby: encodings. JDRuby strings carry one of ASCII-8BIT (index 0),
 * UTF-8 (1) and US-ASCII (2), the same indexes as CRuby. */
#ifndef RUBY_ENCODING_H
#define RUBY_ENCODING_H 1
#include "ruby/ruby.h"
#ifdef __cplusplus
extern "C" {
#endif

typedef struct rb_jd_encoding {
    const char *name;
    int min_enc_len;
    int max_enc_len;
    int index;
    int ascii_compat;
} rb_encoding;
typedef rb_encoding OnigEncodingType;
typedef unsigned char OnigUChar;
typedef unsigned int OnigCodePoint;
typedef OnigUChar UChar;

enum ruby_preserved_encindex {
    RUBY_ENCINDEX_ASCII_8BIT = 0, RUBY_ENCINDEX_UTF_8 = 1, RUBY_ENCINDEX_US_ASCII = 2,
    RUBY_ENCINDEX_BUILTIN_MAX = 3
};
#define ENCINDEX_ASCII_8BIT RUBY_ENCINDEX_ASCII_8BIT
#define ENCINDEX_BINARY RUBY_ENCINDEX_ASCII_8BIT
#define ENCINDEX_UTF_8 RUBY_ENCINDEX_UTF_8
#define ENCINDEX_US_ASCII RUBY_ENCINDEX_US_ASCII
#define RUBY_ENCODING_INLINE_MAX 127
#define ENCODING_INLINE_MAX RUBY_ENCODING_INLINE_MAX
#define ENCODING_SHIFT 22
#define ENCODING_MASK 0
#define ENC_CODERANGE_UNKNOWN 0
#define ENC_CODERANGE_7BIT ((int)(1 << 20))
#define ENC_CODERANGE_VALID ((int)(2 << 20))
#define ENC_CODERANGE_BROKEN ((int)(3 << 20))
#define ENC_CODERANGE_MASK ((int)(3 << 20))
#define RUBY_ENC_CODERANGE_UNKNOWN ENC_CODERANGE_UNKNOWN
#define RUBY_ENC_CODERANGE_7BIT ENC_CODERANGE_7BIT
#define RUBY_ENC_CODERANGE_VALID ENC_CODERANGE_VALID
#define RUBY_ENC_CODERANGE_BROKEN ENC_CODERANGE_BROKEN
#define ECONV_INVALID_REPLACE 0x2
#define ECONV_UNDEF_REPLACE 0x20
#define ECONV_XML_TEXT_DECORATOR 0x4000
#define ECONV_XML_ATTR_CONTENT_DECORATOR 0x8000
#define ECONV_UNIVERSAL_NEWLINE_DECORATOR 0x100

int rb_enc_find_index(const char *);
int rb_enc_alias(const char *, const char *);
rb_encoding *rb_enc_find(const char *);
rb_encoding *rb_enc_from_index(int);
int rb_enc_to_index(rb_encoding *);
rb_encoding *rb_utf8_encoding(void);
rb_encoding *rb_ascii8bit_encoding(void);
rb_encoding *rb_usascii_encoding(void);
int rb_utf8_encindex(void);
int rb_ascii8bit_encindex(void);
int rb_usascii_encindex(void);
rb_encoding *rb_locale_encoding(void);
rb_encoding *rb_filesystem_encoding(void);
rb_encoding *rb_default_external_encoding(void);
rb_encoding *rb_default_internal_encoding(void);
int rb_locale_encindex(void);
int rb_filesystem_encindex(void);
VALUE rb_enc_from_encoding(rb_encoding *);
VALUE rb_enc_default_external(void);
VALUE rb_enc_default_internal(void);
int rb_to_encoding_index(VALUE);
rb_encoding *rb_to_encoding(VALUE);
rb_encoding *rb_find_encoding(VALUE);
int rb_enc_get_index(VALUE);
rb_encoding *rb_enc_get(VALUE);
void rb_enc_set_index(VALUE, int);
VALUE rb_enc_associate_index(VALUE, int);
VALUE rb_enc_associate(VALUE, rb_encoding *);
void rb_enc_copy(VALUE, VALUE);
rb_encoding *rb_enc_compatible(VALUE, VALUE);
rb_encoding *rb_enc_check(VALUE, VALUE);
int rb_enc_str_coderange(VALUE);
int rb_enc_str_asciionly_p(VALUE);
int rb_enc_mbclen(const char *, const char *, rb_encoding *);
int rb_enc_fast_mbclen(const char *, const char *, rb_encoding *);
int rb_enc_precise_mbclen(const char *, const char *, rb_encoding *);
unsigned int rb_enc_codepoint_len(const char *, const char *, int *, rb_encoding *);
int rb_enc_codelen(int, rb_encoding *);
int rb_enc_mbcput(unsigned int, char *, rb_encoding *);
VALUE rb_enc_uint_chr(unsigned int, rb_encoding *);
long rb_enc_strlen(const char *, const char *, rb_encoding *);
char *rb_enc_nth(const char *, const char *, long, rb_encoding *);
int rb_enc_toupper(int, rb_encoding *);
int rb_enc_tolower(int, rb_encoding *);
VALUE rb_str_encode(VALUE, VALUE, int, VALUE);
VALUE rb_str_conv_enc(VALUE, rb_encoding *, rb_encoding *);
VALUE rb_str_conv_enc_opts(VALUE, rb_encoding *, rb_encoding *, int, VALUE);
VALUE rb_str_export_to_enc(VALUE, rb_encoding *);
VALUE rb_enc_str_new(const char *, long, rb_encoding *);
VALUE rb_enc_str_new_cstr(const char *, rb_encoding *);
VALUE rb_enc_str_new_static(const char *, long, rb_encoding *);
VALUE rb_external_str_new_with_enc(const char *, long, rb_encoding *);
VALUE rb_enc_str_buf_cat(VALUE, const char *, long, rb_encoding *);
VALUE rb_enc_interned_str(const char *, long, rb_encoding *);
VALUE rb_enc_interned_str_cstr(const char *, rb_encoding *);
ID rb_intern3(const char *, long, rb_encoding *);
ID rb_check_id_cstr(const char *, long, rb_encoding *);
VALUE rb_check_symbol_cstr(const char *, long, rb_encoding *);
VALUE rb_obj_encoding(VALUE);
void rb_must_asciicompat(VALUE);
static inline VALUE rb_enc_sprintf(rb_encoding *enc, const char *fmt, ...) {
    va_list ap; va_start(ap, fmt); VALUE s = rb_vsprintf(fmt, ap); va_end(ap);
    return rb_enc_associate(s, enc);
}
static inline VALUE rb_enc_vsprintf(rb_encoding *enc, const char *fmt, va_list ap) {
    return rb_enc_associate(rb_vsprintf(fmt, ap), enc);
}
__attribute__((noreturn)) static inline void rb_enc_raise(rb_encoding *enc, VALUE exc, const char *fmt, ...) {
    va_list ap; va_start(ap, fmt); VALUE s = rb_vsprintf(fmt, ap); va_end(ap);
    rb_jd_raise_str(exc, rb_enc_associate(s, enc));
}

#define rb_enc_name(enc) ((enc)->name)
#define rb_enc_mbminlen(enc) ((enc)->min_enc_len)
#define rb_enc_mbmaxlen(enc) ((enc)->max_enc_len)
#define rb_enc_asciicompat(enc) ((enc)->ascii_compat)
#define rb_enc_dummy_p(enc) 0
#define rb_enc_unicode_p(enc) ((enc)->index == RUBY_ENCINDEX_UTF_8)
#define rb_enc_to_index(enc) rb_enc_to_index(enc)
#define rb_enc_str_asciicompat_p(str) rb_enc_asciicompat(rb_enc_get(str))
#define ENCODING_GET(obj) rb_enc_get_index((VALUE)(obj))
#define ENCODING_GET_INLINED(obj) ENCODING_GET(obj)
#define RB_ENCODING_GET_INLINED(obj) ENCODING_GET(obj)
#define RB_ENCODING_SET_INLINED(obj, i) ENCODING_SET(obj, i)
#define RB_ENCODING_IS_ASCII8BIT(obj) ENCODING_IS_ASCII8BIT(obj)
#define RB_ENC_CODERANGE_SET(obj, cr) ((void)0)
#define RB_ENC_CODERANGE_CLEAR(obj) ((void)0)
#define ENCODING_SET(obj, i) rb_enc_set_index((VALUE)(obj), (i))
#define ENCODING_SET_INLINED(obj, i) ENCODING_SET(obj, i)
#define ENCODING_IS_ASCII8BIT(obj) (ENCODING_GET(obj) == RUBY_ENCINDEX_ASCII_8BIT)
#define ENCODING_CODERANGE_SET(obj, encidx, cr) ENCODING_SET(obj, encidx)
#define ENC_CODERANGE(obj) rb_enc_str_coderange((VALUE)(obj))
#define ENC_CODERANGE_ASCIIONLY(obj) (ENC_CODERANGE(obj) == ENC_CODERANGE_7BIT)
#define ENC_CODERANGE_SET(obj, cr) ((void)0)
#define ENC_CODERANGE_CLEAR(obj) ((void)0)
#define ENC_CODERANGE_AND(a, b) ((a) == ENC_CODERANGE_7BIT ? (b) : (a) == ENC_CODERANGE_VALID ? ((b) == ENC_CODERANGE_7BIT ? ENC_CODERANGE_VALID : (b)) : ENC_CODERANGE_UNKNOWN)
#define ENC_CODERANGE_CLEAN_P(cr) ((cr) == ENC_CODERANGE_7BIT || (cr) == ENC_CODERANGE_VALID)
#define rb_enc_coderange_clean_p(cr) ENC_CODERANGE_CLEAN_P(cr)
#define RB_ENCODING_GET(obj) ENCODING_GET(obj)
#define RB_ENCODING_SET(obj, i) ENCODING_SET(obj, i)
#define RB_ENC_CODERANGE(obj) ENC_CODERANGE(obj)
#define MBCLEN_CHARFOUND_P(ret) (0 < (ret))
#define MBCLEN_CHARFOUND_LEN(ret) (ret)
#define MBCLEN_INVALID_P(ret) ((ret) == -1)
#define MBCLEN_NEEDMORE_P(ret) ((ret) < -1)
#define MBCLEN_NEEDMORE_LEN(ret) (-1 - (ret))
#define ONIGENC_MBCLEN_CHARFOUND_P MBCLEN_CHARFOUND_P
#define ONIGENC_CONSTRUCT_MBCLEN_CHARFOUND(n) (n)
#define rb_enc_isascii(c, enc) ((unsigned int)(c) < 128)
#define rb_enc_isalpha(c, enc) (rb_enc_isascii(c, enc) && isalpha((int)(c)))
#define rb_enc_islower(c, enc) (rb_enc_isascii(c, enc) && islower((int)(c)))
#define rb_enc_isupper(c, enc) (rb_enc_isascii(c, enc) && isupper((int)(c)))
#define rb_enc_ispunct(c, enc) (rb_enc_isascii(c, enc) && ispunct((int)(c)))
#define rb_enc_isalnum(c, enc) (rb_enc_isascii(c, enc) && isalnum((int)(c)))
#define rb_enc_isprint(c, enc) (rb_enc_isascii(c, enc) ? isprint((int)(c)) : 1)
#define rb_enc_isspace(c, enc) (rb_enc_isascii(c, enc) && isspace((int)(c)))
#define rb_enc_isdigit(c, enc) (rb_enc_isascii(c, enc) && isdigit((int)(c)))
#define rb_enc_isxdigit(c, enc) (rb_enc_isascii(c, enc) && isxdigit((int)(c)))
#define rb_enc_mbc_to_codepoint(p, e, enc) rb_enc_codepoint_len((p), (e), 0, (enc))
#define rb_enc_codepoint(p, e, enc) rb_enc_codepoint_len((p), (e), 0, (enc))
#define rb_enc_code_to_mbclen(c, enc) rb_enc_codelen((int)(c), (enc))
#define rb_enc_prev_char(s, p, e, enc) ((char *)rb_enc_left_char_head((s), (p) - 1, (e), (enc)))
static inline char *rb_enc_left_char_head(const char *s, const char *p, const char *e, rb_encoding *enc) {
    (void)e;
    if (enc && enc->index == RUBY_ENCINDEX_UTF_8)
        while (p > s && (((unsigned char)*p) & 0xc0) == 0x80) p--;
    return (char *)p;
}
static inline char *rb_enc_right_char_head(const char *s, const char *p, const char *e, rb_encoding *enc) {
    char *q = rb_enc_left_char_head(s, p, e, enc);
    if (q < p) q += rb_enc_mbclen(q, e, enc);
    return q;
}
#define rb_enc_step_back(s, p, e, n, enc) ((char *)(p) - (n))
#define rb_enc_str_coderange_scan(s, enc) rb_enc_str_coderange(s)
#define rb_enc_asciicompat_str(s) 1
#define rb_enc_fast_mbclen rb_enc_fast_mbclen
#define rb_ascii8bit_appendable_encoding_index(enc, code) (-1)
#define ENC_TO_ENCINDEX(enc) ((enc)->index)
#define rb_enc_mbcput(c, buf, enc) rb_enc_mbcput((unsigned int)(c), (char *)(buf), (enc))
#define rb_enc_from_index(i) rb_enc_from_index(i)

#ifdef __cplusplus
}
#endif
#endif
