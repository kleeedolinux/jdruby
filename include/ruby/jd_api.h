/* JDRuby C API: function declarations (part 2 of ruby/ruby.h). */
#ifndef RUBY_JD_API_H
#define RUBY_JD_API_H 1
#ifdef __cplusplus
extern "C" {
#endif

#ifndef RUBY_ST_H
typedef uintptr_t st_data_t;
typedef st_data_t st_index_t;
#endif

/* ---- strings (cont.) ---- */
st_index_t rb_str_hash(VALUE);
VALUE rb_str_equal(VALUE, VALUE);
int rb_str_cmp(VALUE, VALUE);
VALUE rb_str_inspect(VALUE);
VALUE rb_str_dump(VALUE);
VALUE rb_str_split(VALUE, const char *);
VALUE rb_str_intern(VALUE);
VALUE rb_str_to_str(VALUE);
VALUE rb_get_path(VALUE);
VALUE rb_str_encode_ospath(VALUE);
VALUE rb_str_scrub(VALUE, VALUE);
VALUE rb_str_succ(VALUE);
VALUE rb_str_ellipsize(VALUE, long);
VALUE rb_obj_as_string(VALUE);
VALUE rb_string_value(volatile VALUE *);
char *rb_string_value_ptr(volatile VALUE *);
char *rb_string_value_cstr(volatile VALUE *);
VALUE rb_check_string_type(VALUE);
VALUE rb_String(VALUE);
VALUE rb_fstring(VALUE);
VALUE rb_str_to_interned_str(VALUE);
VALUE rb_interned_str(const char *, long);
VALUE rb_interned_str_cstr(const char *);
VALUE rb_str_export(VALUE);
VALUE rb_str_export_locale(VALUE);
st_index_t rb_memhash(const void *, long);
int rb_memcicmp(const void *, const void *, long);
VALUE rb_str_valid_encoding_p(VALUE);
#define StringValue(v) rb_string_value(&(v))
#define StringValuePtr(v) rb_string_value_ptr(&(v))
#define StringValueCStr(v) rb_string_value_cstr(&(v))
#define SafeStringValue(v) StringValue(v)
#define ExportStringValue(v) do { StringValue(v); (v) = rb_str_export(v); } while (0)
#define FilePathValue(v) StringValue(v)
#define FilePathStringValue(v) StringValue(v)
#define rb_str_new2 rb_str_new_cstr
#define rb_str_new3 rb_str_new_shared
#define rb_str_new4 rb_str_new_frozen
#define rb_str_new5 rb_str_new_with_class
#define rb_tainted_str_new rb_str_new
#define rb_tainted_str_new2 rb_str_new_cstr
#define rb_str_buf_new2 rb_str_buf_new_cstr
#define rb_usascii_str_new2 rb_usascii_str_new_cstr
#define rb_str_dup_frozen rb_str_new_frozen
#define rb_str_new_lit(str) rb_str_new_static((str), (long)(sizeof(str) - 1))
#define rb_str_new_literal(str) rb_str_new_lit(str)
#define rb_usascii_str_new_lit(str) rb_usascii_str_new_static((str), (long)(sizeof(str) - 1))
#define rb_usascii_str_new_literal(str) rb_usascii_str_new_lit(str)
#define rb_utf8_str_new_lit(str) rb_utf8_str_new_static((str), (long)(sizeof(str) - 1))
#define rb_utf8_str_new_literal(str) rb_utf8_str_new_lit(str)
#define rb_str_cat_lit(str, lit) rb_str_cat((str), (lit), (long)(sizeof(lit) - 1))
#define rb_str_cat_literal(str, lit) rb_str_cat_lit(str, lit)
#define rb_fstring_lit(str) rb_fstring(rb_str_new_lit(str))
#define rb_fstring_cstr(str) rb_fstring(rb_str_new_cstr(str))
#define rb_str_new_cstr_static rb_str_new_cstr
#define rb_strlen_lit(str) ((sizeof(str "") / sizeof(str ""[0])) - 1)
#define RB_ST2FIX(h) LONG2FIX((long)(h))
#define ST2FIX(h) RB_ST2FIX(h)
unsigned long ruby_strtoul(const char *, char **, int);
unsigned long ruby_scan_digits(const char *, ssize_t, int, size_t *, int *);
void rb_copy_generic_ivar(VALUE, VALUE);
void rb_match_busy(VALUE);
VALUE rb_str_format(int, const VALUE *, VALUE);
__attribute__((noreturn)) void rb_eof_error(void);
struct RTypedData { void *data; const rb_data_type_t *type; };
struct RData { void *data; const rb_data_type_t *jd_type; RUBY_DATA_FUNC dmark; RUBY_DATA_FUNC dfree; };
void *rb_jd_data_struct(VALUE);
#define RTYPEDDATA(obj) ((struct RTypedData *)rb_jd_data_struct((VALUE)(obj)))
#define RDATA(obj) ((struct RData *)rb_jd_data_struct((VALUE)(obj)))

/* ---- symbols / IDs ---- */
ID rb_intern(const char *);
ID rb_intern2(const char *, long);
ID rb_intern_str(VALUE);
const char *rb_id2name(ID);
VALUE rb_id2str(ID);
VALUE rb_sym2str(VALUE);
VALUE rb_id2sym(ID);
ID rb_sym2id(VALUE);
ID rb_to_id(VALUE);
VALUE rb_to_symbol(VALUE);
ID rb_check_id(volatile VALUE *);
VALUE rb_check_symbol(volatile VALUE *);
VALUE rb_sym_all_symbols(void);
VALUE rb_sym_to_s(VALUE);
int rb_is_const_id(ID);
int rb_is_instance_id(ID);
int rb_is_class_id(ID);
int rb_is_global_id(ID);
int rb_is_local_id(ID);
int rb_is_attrset_id(ID);
ID rb_id_attrset(ID);

/* ---- arrays ---- */
long rb_jd_rarray_len(VALUE);
VALUE *rb_jd_rarray_ptr(VALUE);
VALUE rb_jd_rarray_aref(VALUE, long);
void rb_jd_rarray_aset(VALUE, long, VALUE);
#define RARRAY_LEN(a) rb_jd_rarray_len((VALUE)(a))
#define RARRAY_LENINT(a) rb_long2int(RARRAY_LEN(a))
#define RARRAY_PTR(a) rb_jd_rarray_ptr((VALUE)(a))
#define RARRAY_CONST_PTR(a) ((const VALUE *)rb_jd_rarray_ptr((VALUE)(a)))
#define RARRAY_CONST_PTR_TRANSIENT(a) RARRAY_CONST_PTR(a)
#define RARRAY_AREF(a, i) rb_jd_rarray_aref((VALUE)(a), (long)(i))
#define RARRAY_ASET(a, i, v) rb_jd_rarray_aset((VALUE)(a), (long)(i), (VALUE)(v))
#define RARRAY_PTR_USE(ary, ptr_name, expr) do { VALUE *ptr_name = rb_jd_rarray_ptr(ary); expr; } while (0)
#define RARRAY_PTR_USE_TRANSIENT RARRAY_PTR_USE
#define RARRAY_EMBED_LEN_MAX 3
VALUE rb_ary_new(void);
VALUE rb_ary_new_capa(long);
VALUE rb_ary_new_from_values(long, const VALUE *);
VALUE rb_ary_tmp_new(long);
VALUE rb_ary_hidden_new(long);
VALUE rb_assoc_new(VALUE, VALUE);
VALUE rb_ary_push(VALUE, VALUE);
VALUE rb_ary_cat(VALUE, const VALUE *, long);
VALUE rb_ary_pop(VALUE);
VALUE rb_ary_shift(VALUE);
VALUE rb_ary_unshift(VALUE, VALUE);
void rb_ary_store(VALUE, long, VALUE);
VALUE rb_ary_entry(VALUE, long);
VALUE rb_ary_aref(int, const VALUE *, VALUE);
VALUE rb_ary_dup(VALUE);
VALUE rb_ary_resurrect(VALUE);
VALUE rb_ary_clear(VALUE);
VALUE rb_ary_concat(VALUE, VALUE);
VALUE rb_ary_plus(VALUE, VALUE);
VALUE rb_ary_join(VALUE, VALUE);
VALUE rb_ary_reverse(VALUE);
VALUE rb_ary_rotate(VALUE, long);
VALUE rb_ary_includes(VALUE, VALUE);
VALUE rb_ary_delete(VALUE, VALUE);
VALUE rb_ary_delete_at(VALUE, long);
VALUE rb_ary_to_ary(VALUE);
VALUE rb_ary_to_s(VALUE);
VALUE rb_ary_subseq(VALUE, long, long);
VALUE rb_ary_freeze(VALUE);
VALUE rb_ary_sort(VALUE);
VALUE rb_ary_sort_bang(VALUE);
VALUE rb_ary_resize(VALUE, long);
VALUE rb_ary_replace(VALUE, VALUE);
VALUE rb_ary_last(int, const VALUE *, VALUE);
VALUE rb_ary_assoc(VALUE, VALUE);
VALUE rb_ary_rassoc(VALUE, VALUE);
VALUE rb_ary_cmp(VALUE, VALUE);
VALUE rb_ary_each(VALUE);
VALUE rb_ary_shared_with_p(VALUE, VALUE);
void rb_ary_detransient(VALUE);
VALUE *rb_ary_ptr_use_start(VALUE);
void rb_ary_ptr_use_end(VALUE);
VALUE rb_check_array_type(VALUE);
VALUE rb_Array(VALUE);
#define rb_ary_new2 rb_ary_new_capa
#define rb_ary_new4 rb_ary_new_from_values

/* ---- hashes ---- */
VALUE rb_hash_new(void);
VALUE rb_hash_new_capa(long);
VALUE rb_ident_hash_new(void);
VALUE rb_hash_aref(VALUE, VALUE);
VALUE rb_hash_aset(VALUE, VALUE, VALUE);
VALUE rb_hash_lookup(VALUE, VALUE);
VALUE rb_hash_lookup2(VALUE, VALUE, VALUE);
VALUE rb_hash_fetch(VALUE, VALUE);
VALUE rb_hash_delete(VALUE, VALUE);
VALUE rb_hash_delete_if(VALUE);
VALUE rb_hash_clear(VALUE);
VALUE rb_hash_size(VALUE);
size_t rb_hash_size_num(VALUE);
VALUE rb_hash_keys(VALUE);
VALUE rb_hash_values(VALUE);
VALUE rb_hash_has_key(VALUE, VALUE);
VALUE rb_hash_dup(VALUE);
VALUE rb_hash_freeze(VALUE);
VALUE rb_hash_set_ifnone(VALUE, VALUE);
void rb_hash_bulk_insert(long, const VALUE *, VALUE);
void rb_hash_foreach(VALUE, int (*)(VALUE, VALUE, VALUE), VALUE);
VALUE rb_check_hash_type(VALUE);
VALUE rb_Hash(VALUE);
VALUE rb_to_hash_type(VALUE);
VALUE rb_hash(VALUE);
st_index_t rb_hash_start(st_index_t);
st_index_t rb_hash_uint(st_index_t, st_index_t);
st_index_t rb_hash_uint32(st_index_t, uint32_t);
st_index_t rb_hash_end(st_index_t);
VALUE rb_env_clear(void);
#define RHASH_SIZE(h) rb_hash_size_num(h)
#define RHASH_EMPTY_P(h) (RHASH_SIZE(h) == 0)
#define RHASH_SET_IFNONE(h, ifnone) rb_hash_set_ifnone((VALUE)(h), (ifnone))
#define RHASH_TBL(h) ((void *)0)
#define rb_hash_update_by(a, b, f) rb_funcall((a), rb_intern("update"), 1, (b))

/* ---- classes / modules / methods ---- */
VALUE rb_define_class(const char *, VALUE);
VALUE rb_define_class_under(VALUE, const char *, VALUE);
VALUE rb_define_class_id_under(VALUE, ID, VALUE);
VALUE rb_define_class_id(ID, VALUE);
VALUE rb_define_module(const char *);
VALUE rb_define_module_under(VALUE, const char *);
VALUE rb_define_module_id_under(VALUE, ID);
VALUE rb_define_module_id(ID);
VALUE rb_class_new(VALUE);
VALUE rb_module_new(void);
VALUE rb_class_inherited(VALUE, VALUE);
void rb_include_module(VALUE, VALUE);
void rb_extend_object(VALUE, VALUE);
void rb_prepend_module(VALUE, VALUE);
VALUE rb_singleton_class(VALUE);
VALUE rb_class_name(VALUE);
VALUE rb_class_path(VALUE);
VALUE rb_class_path_cached(VALUE);
VALUE rb_mod_name(VALUE);
const char *rb_class2name(VALUE);
const char *rb_obj_classname(VALUE);
VALUE rb_class_superclass(VALUE);
VALUE rb_class_get_superclass(VALUE);
VALUE rb_class_real(VALUE);
VALUE rb_obj_class(VALUE);
VALUE rb_mod_ancestors(VALUE);
VALUE rb_class_inherited_p(VALUE, VALUE);
VALUE rb_mod_include_p(VALUE, VALUE);
VALUE rb_path2class(const char *);
VALUE rb_path_to_class(VALUE);
void rb_define_method(VALUE, const char *, VALUE (*)(ANYARGS), int);
void rb_define_method_id(VALUE, ID, VALUE (*)(ANYARGS), int);
void rb_define_private_method(VALUE, const char *, VALUE (*)(ANYARGS), int);
void rb_define_protected_method(VALUE, const char *, VALUE (*)(ANYARGS), int);
void rb_define_singleton_method(VALUE, const char *, VALUE (*)(ANYARGS), int);
void rb_define_module_function(VALUE, const char *, VALUE (*)(ANYARGS), int);
void rb_define_global_function(const char *, VALUE (*)(ANYARGS), int);
void rb_undef_method(VALUE, const char *);
void rb_undef(VALUE, ID);
void rb_define_alias(VALUE, const char *, const char *);
void rb_alias(VALUE, ID, ID);
void rb_attr(VALUE, ID, int, int, int);
void rb_define_attr(VALUE, const char *, int, int);
void rb_define_alloc_func(VALUE, rb_alloc_func_t *);
void rb_undef_alloc_func(VALUE);
rb_alloc_func_t *rb_get_alloc_func(VALUE);
int rb_method_boundp(VALUE, ID, int);
int rb_obj_method_arity(VALUE, ID);
int rb_mod_method_arity(VALUE, ID);
#define rb_define_private_method_id(k, id, f, n) rb_define_method_id(k, id, f, n)

/* ---- constants and variables ---- */
VALUE rb_const_get(VALUE, ID);
VALUE rb_const_get_at(VALUE, ID);
VALUE rb_const_get_from(VALUE, ID);
void rb_const_set(VALUE, ID, VALUE);
int rb_const_defined(VALUE, ID);
int rb_const_defined_at(VALUE, ID);
int rb_const_defined_from(VALUE, ID);
VALUE rb_const_remove(VALUE, ID);
void rb_define_const(VALUE, const char *, VALUE);
void rb_define_global_const(const char *, VALUE);
void rb_deprecate_constant(VALUE, const char *);
VALUE rb_ivar_get(VALUE, ID);
VALUE rb_ivar_set(VALUE, ID, VALUE);
VALUE rb_ivar_defined(VALUE, ID);
void rb_ivar_foreach(VALUE, int (*)(ID, VALUE, st_data_t), st_data_t);
st_index_t rb_ivar_count(VALUE);
VALUE rb_attr_get(VALUE, ID);
VALUE rb_iv_get(VALUE, const char *);
VALUE rb_iv_set(VALUE, const char *, VALUE);
VALUE rb_obj_instance_variables(VALUE);
VALUE rb_obj_remove_instance_variable(VALUE, VALUE);
VALUE rb_cvar_get(VALUE, ID);
void rb_cvar_set(VALUE, ID, VALUE);
VALUE rb_cvar_defined(VALUE, ID);
VALUE rb_cv_get(VALUE, const char *);
void rb_cv_set(VALUE, const char *, VALUE);
void rb_define_class_variable(VALUE, const char *, VALUE);
VALUE rb_gv_get(const char *);
VALUE rb_gv_set(const char *, VALUE);
VALUE rb_gvar_get(ID);
VALUE rb_gvar_set(ID, VALUE);
void rb_define_variable(const char *, VALUE *);
void rb_define_readonly_variable(const char *, const VALUE *);
void rb_define_hooked_variable(const char *, VALUE *, VALUE (*)(ANYARGS), void (*)(ANYARGS));
void rb_define_virtual_variable(const char *, VALUE (*)(ANYARGS), void (*)(ANYARGS));

/* ---- calls / blocks ---- */
VALUE rb_funcallv(VALUE, ID, int, const VALUE *);
VALUE rb_funcallv_kw(VALUE, ID, int, const VALUE *, int);
VALUE rb_funcallv_public(VALUE, ID, int, const VALUE *);
VALUE rb_funcallv_public_kw(VALUE, ID, int, const VALUE *, int);
VALUE rb_funcall_with_block(VALUE, ID, int, const VALUE *, VALUE);
VALUE rb_funcall_with_block_kw(VALUE, ID, int, const VALUE *, VALUE, int);
VALUE rb_funcall_passing_block(VALUE, ID, int, const VALUE *);
VALUE rb_funcall_passing_block_kw(VALUE, ID, int, const VALUE *, int);
VALUE rb_apply(VALUE, ID, VALUE);
VALUE rb_check_funcall(VALUE, ID, int, const VALUE *);
VALUE rb_call_super(int, const VALUE *);
VALUE rb_call_super_kw(int, const VALUE *, int);
VALUE rb_current_receiver(void);
void rb_obj_call_init(VALUE, int, const VALUE *);
void rb_obj_call_init_kw(VALUE, int, const VALUE *, int);
VALUE rb_class_new_instance(int, const VALUE *, VALUE);
VALUE rb_class_new_instance_kw(int, const VALUE *, VALUE, int);
VALUE rb_class_new_instance_pass_kw(int, const VALUE *, VALUE);
VALUE rb_obj_alloc(VALUE);
int rb_keyword_given_p(void);
int rb_block_given_p(void);
void rb_need_block(void);
VALUE rb_block_proc(void);
VALUE rb_block_lambda(void);
VALUE rb_yield(VALUE);
VALUE rb_yield_values2(int, const VALUE *);
VALUE rb_yield_values_kw(int, const VALUE *, int);
VALUE rb_yield_splat(VALUE);
VALUE rb_yield_block(RB_BLOCK_CALL_FUNC_ARGLIST(yielded_arg, callback_arg));
VALUE rb_proc_new(rb_block_call_func_t, VALUE);
VALUE rb_func_lambda_new(rb_block_call_func_t, VALUE, int, int);
VALUE rb_block_call(VALUE, ID, int, const VALUE *, rb_block_call_func_t, VALUE);
VALUE rb_block_call_kw(VALUE, ID, int, const VALUE *, rb_block_call_func_t, VALUE, int);
VALUE rb_each(VALUE);
VALUE rb_iterate(VALUE (*)(VALUE), VALUE, rb_block_call_func_t, VALUE);
__attribute__((noreturn)) void rb_iter_break(void);
__attribute__((noreturn)) void rb_iter_break_value(VALUE);
VALUE rb_proc_call(VALUE, VALUE);
VALUE rb_proc_call_kw(VALUE, VALUE, int);
VALUE rb_proc_call_with_block(VALUE, int, const VALUE *, VALUE);
VALUE rb_proc_call_with_block_kw(VALUE, int, const VALUE *, VALUE, int);
int rb_proc_arity(VALUE);
VALUE rb_proc_lambda_p(VALUE);
VALUE rb_obj_is_proc(VALUE);
VALUE rb_obj_is_method(VALUE);
VALUE rb_method_call(int, const VALUE *, VALUE);
VALUE rb_obj_method(VALUE, VALUE);
VALUE rb_obj_instance_eval(int, const VALUE *, VALUE);
VALUE rb_obj_instance_exec(int, const VALUE *, VALUE);
VALUE rb_mod_module_eval(int, const VALUE *, VALUE);
ID rb_frame_this_func(void);
ID rb_frame_callee(void);
const char *rb_sourcefile(void);
int rb_sourceline(void);
void rb_set_end_proc(void (*)(VALUE), VALUE);
VALUE rb_exec_recursive(VALUE (*)(VALUE, VALUE, int), VALUE, VALUE);
VALUE rb_exec_recursive_paired(VALUE (*)(VALUE, VALUE, int), VALUE, VALUE, VALUE);
VALUE rb_eval_string(const char *);
VALUE rb_eval_string_protect(const char *, int *);
VALUE rb_require(const char *);
VALUE rb_require_string(VALUE);
VALUE rb_f_require(VALUE, VALUE);
void rb_provide(const char *);
int rb_provided(const char *);
int rb_feature_provided(const char *, const char **);
#define RB_PASS_KEYWORDS 1
#define RB_NO_KEYWORDS 0
#define RB_PASS_CALLED_KEYWORDS rb_keyword_given_p()
#define RB_SCAN_ARGS_PASS_CALLED_KEYWORDS 0
#define RB_SCAN_ARGS_KEYWORDS 1
#define RB_SCAN_ARGS_LAST_HASH_KEYWORDS 3
#define rb_funcall2 rb_funcallv
#define rb_funcall3 rb_funcallv_public
#define rb_iterator_p() rb_block_given_p()
#define RETURN_ENUMERATOR(obj, argc, argv) do { if (!rb_block_given_p()) \
    return rb_enumeratorize((obj), ID2SYM(rb_frame_this_func()), (argc), (argv)); } while (0)
#define RETURN_SIZED_ENUMERATOR(obj, argc, argv, size_fn) RETURN_ENUMERATOR(obj, argc, argv)
#define RETURN_SIZED_ENUMERATOR_KW(obj, argc, argv, size_fn, kw) RETURN_ENUMERATOR(obj, argc, argv)
#define RETURN_ENUMERATOR_KW(obj, argc, argv, kw) RETURN_ENUMERATOR(obj, argc, argv)
VALUE rb_enumeratorize(VALUE, VALUE, int, const VALUE *);
VALUE rb_enumeratorize_with_size(VALUE, VALUE, int, const VALUE *, VALUE (*)(ANYARGS));
VALUE rb_enumeratorize_with_size_kw(VALUE, VALUE, int, const VALUE *, VALUE (*)(ANYARGS), int);

/* ---- exceptions / control flow ---- */
VALUE rb_protect(VALUE (*)(VALUE), VALUE, int *);
__attribute__((noreturn)) void rb_jump_tag(int);
VALUE rb_errinfo(void);
void rb_set_errinfo(VALUE);
VALUE rb_ensure(VALUE (*)(VALUE), VALUE, VALUE (*)(VALUE), VALUE);
VALUE rb_rescue(VALUE (*)(VALUE), VALUE, VALUE (*)(VALUE, VALUE), VALUE);
VALUE rb_jd_rescue(VALUE (*)(VALUE), VALUE, VALUE (*)(VALUE, VALUE), VALUE, const VALUE *, int);
__attribute__((noreturn)) void rb_throw(const char *, VALUE);
__attribute__((noreturn)) void rb_throw_obj(VALUE, VALUE);
VALUE rb_catch(const char *, rb_block_call_func_t, VALUE);
VALUE rb_catch_obj(VALUE, rb_block_call_func_t, VALUE);
__attribute__((noreturn)) void rb_exc_raise(VALUE);
__attribute__((noreturn)) void rb_exc_fatal(VALUE);
__attribute__((noreturn)) void rb_jd_raise_str(VALUE, VALUE);
VALUE rb_exc_new(VALUE, const char *, long);
VALUE rb_exc_new_cstr(VALUE, const char *);
VALUE rb_exc_new_str(VALUE, VALUE);
#define rb_exc_new2 rb_exc_new_cstr
#define rb_exc_new3 rb_exc_new_str
VALUE rb_syserr_new(int, const char *);
VALUE rb_syserr_new_str(int, VALUE);
__attribute__((noreturn)) void rb_syserr_fail(int, const char *);
__attribute__((noreturn)) void rb_syserr_fail_str(int, VALUE);
__attribute__((noreturn)) void rb_sys_fail(const char *);
__attribute__((noreturn)) void rb_sys_fail_str(VALUE);
__attribute__((noreturn)) void rb_mod_sys_fail(VALUE, const char *);
__attribute__((noreturn)) void rb_mod_syserr_fail(VALUE, int, const char *);
__attribute__((noreturn)) void rb_readwrite_sys_fail(int, const char *);
__attribute__((noreturn)) void rb_readwrite_syserr_fail(int, int, const char *);
__attribute__((noreturn)) void rb_notimplement(void);
__attribute__((noreturn)) VALUE rb_f_notimplement(int argc, const VALUE *argv, VALUE obj, VALUE marker);
__attribute__((noreturn)) void rb_error_arity(int, int, int);
__attribute__((noreturn)) void rb_error_frozen(const char *);
__attribute__((noreturn)) void rb_error_frozen_object(VALUE);
__attribute__((noreturn)) void rb_jd_bug_str(const char *);
__attribute__((noreturn)) void rb_jd_fatal_str(const char *);
__attribute__((noreturn)) void rb_jd_name_error_str(ID, VALUE);
__attribute__((noreturn)) void rb_jd_frozen_error_str(VALUE, VALUE);
__attribute__((noreturn)) void rb_exit(int);
__attribute__((noreturn)) void rb_interrupt(void);
__attribute__((noreturn)) void rb_num_zerodiv(void);
__attribute__((noreturn)) void rb_cmperr(VALUE, VALUE);
void rb_jd_warn_str(VALUE, int);
const char *rb_jd_strerror(int);
void rb_check_frozen(VALUE);
VALUE rb_make_exception(int, const VALUE *);
void rb_backtrace(void);
VALUE rb_make_backtrace(void);
#define rb_sys_warning rb_warning
#define rb_check_arity(argc, min, max) do { int rb_ca_ = (argc); \
    if (rb_ca_ < (min) || ((max) != -1 && rb_ca_ > (max))) rb_error_arity(rb_ca_, (min), (max)); } while (0)
#define UNLIMITED_ARGUMENTS (-1)
#define RUBY_UNLIMITED_ARGUMENTS (-1)
int rb_get_kwargs(VALUE, const ID *, int, int, VALUE *);
VALUE rb_extract_keywords(VALUE *);
VALUE rb_jd_scan_kw(int, const VALUE *, int);

/* ---- objects ---- */
VALUE rb_obj_is_kind_of(VALUE, VALUE);
VALUE rb_obj_is_instance_of(VALUE, VALUE);
int rb_respond_to(VALUE, ID);
int rb_obj_respond_to(VALUE, ID, int);
VALUE rb_obj_freeze(VALUE);
VALUE rb_obj_frozen_p(VALUE);
VALUE rb_obj_dup(VALUE);
VALUE rb_obj_clone(VALUE);
VALUE rb_obj_init_copy(VALUE, VALUE);
VALUE rb_inspect(VALUE);
VALUE rb_any_to_s(VALUE);
VALUE rb_obj_id(VALUE);
VALUE rb_memory_id(VALUE);
VALUE rb_equal(VALUE, VALUE);
int rb_eql(VALUE, VALUE);
VALUE rb_obj_equal(VALUE, VALUE);
VALUE rb_obj_setup(VALUE, VALUE, VALUE);
VALUE rb_convert_type(VALUE, int, const char *, const char *);
VALUE rb_check_convert_type(VALUE, int, const char *, const char *);
VALUE rb_obj_is_fiber(VALUE);
VALUE rb_obj_encoding(VALUE);
void rb_p(VALUE);
#define rb_obj_instance_variables rb_obj_instance_variables

/* ---- numerics ---- */
VALUE rb_Integer(VALUE);
VALUE rb_Float(VALUE);
VALUE rb_to_int(VALUE);
VALUE rb_check_to_int(VALUE);
VALUE rb_check_to_integer(VALUE, const char *);
VALUE rb_to_float(VALUE);
VALUE rb_check_to_float(VALUE);
VALUE rb_cstr2inum(const char *, int);
VALUE rb_str2inum(VALUE, int);
VALUE rb_cstr_to_inum(const char *, int, int);
VALUE rb_str_to_inum(VALUE, int, int);
double rb_cstr_to_dbl(const char *, int);
double rb_str_to_dbl(VALUE, int);
VALUE rb_dbl2big(double);
double rb_big2dbl(VALUE);
long rb_big2long(VALUE);
unsigned long rb_big2ulong(VALUE);
long long rb_big2ll(VALUE);
unsigned long long rb_big2ull(VALUE);
VALUE rb_big2str(VALUE, int);
VALUE rb_fix2str(VALUE, int);
VALUE rb_int2str(VALUE, int);
VALUE rb_big_cmp(VALUE, VALUE);
VALUE rb_big_eq(VALUE, VALUE);
VALUE rb_big_plus(VALUE, VALUE);
VALUE rb_big_minus(VALUE, VALUE);
VALUE rb_big_mul(VALUE, VALUE);
VALUE rb_big_div(VALUE, VALUE);
VALUE rb_big_modulo(VALUE, VALUE);
VALUE rb_big_pow(VALUE, VALUE);
VALUE rb_big_and(VALUE, VALUE);
VALUE rb_big_or(VALUE, VALUE);
VALUE rb_big_xor(VALUE, VALUE);
VALUE rb_big_lshift(VALUE, VALUE);
VALUE rb_big_rshift(VALUE, VALUE);
VALUE rb_big_norm(VALUE);
VALUE rb_big_new(size_t, int);
int rb_big_sign(VALUE);
void rb_big_2comp(VALUE);
VALUE rb_int_positive_pow(long, unsigned long);
VALUE rb_int_plus(VALUE, VALUE);
VALUE rb_int_minus(VALUE, VALUE);
VALUE rb_int_mul(VALUE, VALUE);
VALUE rb_int_div(VALUE, VALUE);
VALUE rb_int_modulo(VALUE, VALUE);
VALUE rb_int_pow(VALUE, VALUE);
VALUE rb_int_idiv(VALUE, VALUE);
VALUE rb_int_lshift(VALUE, VALUE);
VALUE rb_int_and(VALUE, VALUE);
VALUE rb_int_cmp(VALUE, VALUE);
VALUE rb_int_equal(VALUE, VALUE);
VALUE rb_float_plus(VALUE, VALUE);
VALUE rb_float_minus(VALUE, VALUE);
VALUE rb_float_mul(VALUE, VALUE);
VALUE rb_float_div(VALUE, VALUE);
VALUE rb_float_pow(VALUE, VALUE);
VALUE rb_flo_is_infinite_p(VALUE);
size_t rb_absint_size(VALUE, int *);
int rb_absint_singlebit_p(VALUE);
int rb_integer_pack(VALUE, void *, size_t, size_t, size_t, int);
VALUE rb_integer_unpack(const void *, size_t, size_t, size_t, int);
void rb_big_pack(VALUE, unsigned long *, long);
VALUE rb_big_unpack(unsigned long *, long);
VALUE rb_num_coerce_bin(VALUE, VALUE, ID);
VALUE rb_num_coerce_cmp(VALUE, VALUE, ID);
VALUE rb_num_coerce_relop(VALUE, VALUE, ID);
int rb_cmpint(VALUE, VALUE, VALUE);
VALUE rb_rational_new(VALUE, VALUE);
VALUE rb_rational_raw(VALUE, VALUE);
VALUE rb_Rational(VALUE, VALUE);
VALUE rb_rational_num(VALUE);
VALUE rb_rational_den(VALUE);
VALUE rb_flt_rationalize(VALUE);
VALUE rb_flt_rationalize_with_prec(VALUE, VALUE);
VALUE rb_complex_new(VALUE, VALUE);
VALUE rb_complex_raw(VALUE, VALUE);
VALUE rb_Complex(VALUE, VALUE);
VALUE rb_complex_real(VALUE);
VALUE rb_complex_imag(VALUE);
#define rb_rational_new1(x) rb_rational_new((x), INT2FIX(1))
#define rb_rational_new2(x, y) rb_rational_new((x), (y))
#define rb_Rational1(x) rb_Rational((x), INT2FIX(1))
#define rb_Rational2(x, y) rb_Rational((x), (y))
#define rb_complex_new1(x) rb_complex_new((x), INT2FIX(0))
#define rb_complex_new2(x, y) rb_complex_new((x), (y))
#define rb_Complex1(x) rb_Complex((x), INT2FIX(0))
#define rb_Complex2(x, y) rb_Complex((x), (y))
#define rb_big2str0 rb_big2str
#define INTEGER_PACK_MSWORD_FIRST 0x01
#define INTEGER_PACK_LSWORD_FIRST 0x02
#define INTEGER_PACK_MSBYTE_FIRST 0x10
#define INTEGER_PACK_LSBYTE_FIRST 0x20
#define INTEGER_PACK_NATIVE 0x40
#define INTEGER_PACK_NATIVE_BYTE_ORDER INTEGER_PACK_NATIVE /* CRuby name */
#define INTEGER_PACK_2COMP 0x80
#define INTEGER_PACK_FORCE_BIGNUM 0x100
#define INTEGER_PACK_NEGATIVE 0x200
#define INTEGER_PACK_FORCE_GENERIC_IMPLEMENTATION 0x400
#define INTEGER_PACK_LITTLE_ENDIAN (INTEGER_PACK_LSWORD_FIRST | INTEGER_PACK_LSBYTE_FIRST)
#define INTEGER_PACK_BIG_ENDIAN (INTEGER_PACK_MSWORD_FIRST | INTEGER_PACK_MSBYTE_FIRST)
#define RBIGNUM_SIGN(b) rb_big_sign(b)
#define RBIGNUM_POSITIVE_P(b) (RBIGNUM_SIGN(b) != 0)
#define RBIGNUM_NEGATIVE_P(b) (RBIGNUM_SIGN(b) == 0)
#define rb_big_negative_p(b) RBIGNUM_NEGATIVE_P(b)

/* ---- threads / GVL ---- */
VALUE rb_thread_current(void);
VALUE rb_thread_main(void);
VALUE rb_thread_local_aref(VALUE, ID);
VALUE rb_thread_local_aset(VALUE, ID, VALUE);
void rb_thread_schedule(void);
void rb_thread_check_ints(void);
int rb_thread_interrupted(VALUE);
int rb_thread_alone(void);
int rb_thread_wait_fd(int);
int rb_thread_fd_writable(int);
void rb_thread_sleep(int);
VALUE rb_thread_run(VALUE);
VALUE rb_thread_wakeup(VALUE);
VALUE rb_thread_create(VALUE (*)(void *), void *);
VALUE rb_mutex_new(void);
VALUE rb_mutex_lock(VALUE);
VALUE rb_mutex_unlock(VALUE);
VALUE rb_mutex_trylock(VALUE);
VALUE rb_mutex_locked_p(VALUE);
VALUE rb_mutex_sleep(VALUE, VALUE);
VALUE rb_mutex_synchronize(VALUE, VALUE (*)(VALUE), VALUE);
void rb_ext_ractor_safe(bool);
#define RB_EXT_RACTOR_SAFE(f) rb_ext_ractor_safe(f)
#define HAVE_RB_EXT_RACTOR_SAFE 1
bool rb_ractor_main_p_(void);
bool rb_ractor_shareable_p(VALUE);
VALUE rb_ractor_make_shareable(VALUE);
VALUE rb_ractor_make_shareable_copy(VALUE);
VALUE rb_ractor_stdin(void);
VALUE rb_ractor_stdout(void);
VALUE rb_ractor_stderr(void);
#define rb_ractor_main_p() rb_ractor_main_p_()
#define RB_OBJ_SHAREABLE_P(obj) rb_ractor_shareable_p(obj)

/* ---- IO and misc ---- */
VALUE rb_io_write(VALUE, VALUE);
VALUE rb_io_puts(int, const VALUE *, VALUE);
VALUE rb_io_print(int, const VALUE *, VALUE);
VALUE rb_io_printf(int, const VALUE *, VALUE);
VALUE rb_io_flush(VALUE);
VALUE rb_io_close(VALUE);
VALUE rb_io_gets(VALUE);
VALUE rb_io_getbyte(VALUE);
VALUE rb_io_ungetc(VALUE, VALUE);
VALUE rb_io_ungetbyte(VALUE, VALUE);
VALUE rb_io_binmode(VALUE);
VALUE rb_io_addstr(VALUE, VALUE);
VALUE rb_io_get_io(VALUE);
VALUE rb_io_check_io(VALUE);
VALUE rb_io_taint_check(VALUE);
int rb_io_descriptor(VALUE);
struct rb_io;
struct RFile { struct rb_io *fptr; };
struct RFile *rb_jd_rfile(VALUE);
#define RFILE(obj) rb_jd_rfile((VALUE)(obj))
int rb_cloexec_open(const char *, int, mode_t);
int rb_cloexec_dup(int);
int rb_cloexec_pipe(int *);
void rb_fd_fix_cloexec(int);
void rb_update_max_fd(int);
int rb_reserved_fd_p(int);
void rb_write_error2(const char *, long);
void rb_write_error(const char *);
VALUE rb_lastline_get(void);
void rb_lastline_set(VALUE);
VALUE rb_backref_get(void);
void rb_backref_set(VALUE);
VALUE rb_get_argv(void);
int rb_opts_exception_p(VALUE, int);
VALUE rb_time_new(time_t, long);
VALUE rb_time_nano_new(time_t, long);
VALUE rb_time_timespec_new(const struct timespec *, int);
VALUE rb_time_num_new(VALUE, VALUE);
struct timeval rb_time_interval(VALUE);
struct timeval rb_time_timeval(VALUE);
struct timespec rb_time_timespec(VALUE);
struct timespec rb_time_timespec_interval(VALUE);
VALUE rb_time_utc_offset(VALUE);
void rb_thread_wait_for(struct timeval);
VALUE rb_jd_struct_define(const char *, VALUE, VALUE);
VALUE rb_jd_data_define(VALUE super, VALUE members);
VALUE rb_struct_new_from(VALUE, int, const VALUE *);
VALUE rb_struct_alloc(VALUE, VALUE);
VALUE rb_struct_aref(VALUE, VALUE);
VALUE rb_struct_aset(VALUE, VALUE, VALUE);
VALUE rb_struct_getmember(VALUE, ID);
VALUE rb_struct_members(VALUE);
VALUE rb_struct_s_members(VALUE);
VALUE rb_struct_size(VALUE);
VALUE rb_range_new(VALUE, VALUE, int);
int rb_range_values(VALUE, VALUE *, VALUE *, int *);
VALUE rb_range_beg_len(VALUE, long *, long *, long, int);
VALUE rb_marshal_dump(VALUE, VALUE);
VALUE rb_marshal_load(VALUE);
void rb_marshal_define_compat(VALUE, VALUE, VALUE (*)(VALUE), VALUE (*)(VALUE, VALUE));
VALUE rb_f_sprintf(int, const VALUE *);
VALUE rb_reg_new_str(VALUE, int);
VALUE rb_reg_new(const char *, long, int);
VALUE rb_reg_regcomp(VALUE);
VALUE rb_reg_match(VALUE, VALUE);
VALUE rb_reg_nth_match(int, VALUE);
VALUE rb_reg_last_match(VALUE);
int rb_reg_backref_number(VALUE, VALUE);
int rb_reg_options(VALUE);
VALUE rb_jd_ruby_verbose(void);
VALUE rb_jd_ruby_debug(void);
VALUE *rb_jd_ruby_verbose_ptr(void);
VALUE *rb_jd_ruby_debug_ptr(void);
#define ruby_verbose (*rb_jd_ruby_verbose_ptr())
#define ruby_debug (*rb_jd_ruby_debug_ptr())
#define RTEST_VERBOSE() RTEST(ruby_verbose)
char *ruby_strdup(const char *);
#undef strdup
#define strdup(s) ruby_strdup(s)
#define RSTRUCT_LEN(st) NUM2LONG(rb_struct_size(st))
#define RSTRUCT_PTR(st) (rb_notimplement(), (VALUE *)0)
#define RSTRUCT_GET(st, idx) rb_struct_aref((st), INT2NUM(idx))
#define RSTRUCT_SET(st, idx, v) rb_struct_aset((st), INT2NUM(idx), (v))
#define RUBY_INIT_STACK
#define ruby_init_stack(addr) ((void)0)

/* ---- builtin classes / modules ---- */
#define RUBY_EXTERN extern
RUBY_EXTERN VALUE rb_mKernel, rb_mComparable, rb_mEnumerable, rb_mMath, rb_mGC, rb_mProcess, rb_mErrno,
    rb_mMarshal, rb_mFileTest, rb_mWaitReadable, rb_mWaitWritable;
RUBY_EXTERN VALUE rb_cBasicObject, rb_cObject, rb_cModule, rb_cClass, rb_cNilClass, rb_cTrueClass,
    rb_cFalseClass, rb_cNumeric, rb_cInteger, rb_cFloat, rb_cRational, rb_cComplex, rb_cString, rb_cSymbol,
    rb_cArray, rb_cHash, rb_cRange, rb_cProc, rb_cMethod, rb_cUnboundMethod, rb_cStruct, rb_cRegexp,
    rb_cMatch, rb_cTime, rb_cIO, rb_cFile, rb_cDir, rb_cEnumerator, rb_cEncoding, rb_cBinding, rb_cThread,
    rb_cRandom, rb_cSet, rb_cStat, rb_cData;
RUBY_EXTERN VALUE rb_eException, rb_eNoMemError, rb_eScriptError, rb_eLoadError, rb_eNotImpError,
    rb_eSyntaxError, rb_eSecurityError, rb_eSignal, rb_eInterrupt, rb_eSystemExit, rb_eSysStackError,
    rb_eStandardError, rb_eArgError, rb_eEncodingError, rb_eEncCompatError, rb_eFiberError, rb_eIOError,
    rb_eEOFError, rb_eIndexError, rb_eKeyError, rb_eStopIteration, rb_eLocalJumpError, rb_eNameError,
    rb_eNoMethodError, rb_eRangeError, rb_eFloatDomainError, rb_eRegexpError, rb_eRuntimeError,
    rb_eFrozenError, rb_eSystemCallError, rb_eThreadError, rb_eTypeError, rb_eZeroDivError,
    rb_eNoMatchingPatternError, rb_eNoMatchingPatternKeyError, rb_eMathDomainError, rb_eFatal,
    rb_eIOTimeoutError;
RUBY_EXTERN VALUE rb_stdin, rb_stdout, rb_stderr, rb_fs, rb_output_fs, rb_rs, rb_default_rs, rb_output_rs, rb_argv0;
#define rb_cFixnum rb_cInteger
#define rb_cBignum rb_cInteger
#define rb_eDomainError rb_eMathDomainError

#ifdef __cplusplus
}
#endif
#endif
