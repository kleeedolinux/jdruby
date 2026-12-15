/* JDRuby: st_table (insertion-ordered word hash table). */
#ifndef RUBY_ST_H
#define RUBY_ST_H 1
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
#ifndef RUBY_JD_API_H
typedef uintptr_t st_data_t;
typedef st_data_t st_index_t;
#endif
#define ST_DATA_T_DEFINED
typedef int st_compare_func(st_data_t, st_data_t);
typedef st_index_t st_hash_func(st_data_t);
typedef char st_check_for_sizeof_st_index_t[sizeof(st_index_t) == sizeof(void *) ? 1 : -1];
struct st_hash_type {
    int (*compare)(st_data_t, st_data_t);
    st_index_t (*hash)(st_data_t);
};
typedef struct st_table {
    const struct st_hash_type *type;
    st_index_t num_entries;
    void *jd_impl;
} st_table;
#define ST_INDEX_BITS (SIZEOF_ST_INDEX_T * CHAR_BIT)
#define SIZEOF_ST_INDEX_T 8
enum st_retval { ST_CONTINUE, ST_STOP, ST_DELETE, ST_CHECK, ST_REPLACE };
typedef int st_foreach_callback_func(st_data_t, st_data_t, st_data_t);
typedef int st_update_callback_func(st_data_t *key, st_data_t *value, st_data_t arg, int existing);
typedef int st_foreach_check_callback_func(st_data_t, st_data_t, st_data_t, int);
extern const struct st_hash_type st_hashtype_num;
st_table *st_init_table(const struct st_hash_type *);
st_table *st_init_table_with_size(const struct st_hash_type *, st_index_t);
st_table *st_init_numtable(void);
st_table *st_init_numtable_with_size(st_index_t);
st_table *st_init_strtable(void);
st_table *st_init_strtable_with_size(st_index_t);
st_table *st_init_strcasetable(void);
st_table *st_init_strcasetable_with_size(st_index_t);
void st_free_table(st_table *);
size_t st_memsize(const st_table *);
void st_clear(st_table *);
st_table *st_copy(st_table *);
int st_lookup(st_table *, st_data_t, st_data_t *);
int st_get_key(st_table *, st_data_t, st_data_t *);
int st_is_member(st_table *, st_data_t);
int st_insert(st_table *, st_data_t, st_data_t);
int st_insert2(st_table *, st_data_t, st_data_t, st_data_t (*)(st_data_t));
void st_add_direct(st_table *, st_data_t, st_data_t);
int st_delete(st_table *, st_data_t *, st_data_t *);
int st_delete_safe(st_table *, st_data_t *, st_data_t *, st_data_t);
int st_shift(st_table *, st_data_t *, st_data_t *);
int st_update(st_table *, st_data_t, st_update_callback_func *, st_data_t);
int st_foreach(st_table *, st_foreach_callback_func *, st_data_t);
void st_foreach_safe(st_table *, st_foreach_callback_func *, st_data_t);
int st_foreach_check(st_table *, st_foreach_check_callback_func *, st_data_t, st_data_t);
st_index_t st_keys(st_table *, st_data_t *, st_index_t);
st_index_t st_values(st_table *, st_data_t *, st_index_t);
int st_numcmp(st_data_t, st_data_t);
st_index_t st_numhash(st_data_t);
st_index_t st_hash(const void *, size_t, st_index_t);
st_index_t st_hash_start(st_index_t);
#define st_is_member(table, key) st_lookup((table), (key), (st_data_t *)0)
#define st_free_table_ st_free_table
#define rb_st_init_numtable st_init_numtable
#define rb_st_init_strtable st_init_strtable
#define rb_st_lookup st_lookup
#define rb_st_insert st_insert
#define rb_st_free_table st_free_table
#define rb_st_foreach st_foreach
/* CRuby names (st_locale_insensitive_* are declared in ruby/defines.h, defined in jdruby-capi) */
#define st_strcasecmp st_locale_insensitive_strcasecmp
#define st_strncasecmp st_locale_insensitive_strncasecmp
#ifdef __cplusplus
}
#endif
#endif
