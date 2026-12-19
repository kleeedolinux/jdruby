//! Symbol table. Every symbol is a static (immediate) symbol: `id << 8 | 0x0c`.
//! Names are immortal. Frequently used symbols are predefined with fixed ids
//! (`sym::INITIALIZE`, ...).
use crate::fx::FxHashMap;
use crate::Value;

pub struct SymTable {
    names: Vec<&'static [u8]>,
    map: FxHashMap<&'static [u8], u64>,
    /// non-ASCII symbols whose encoding is not UTF-8 (id -> encoding index)
    encs: FxHashMap<u64, u64>,
}

static mut TABLE: Option<SymTable> = None;

fn table() -> &'static mut SymTable {
    unsafe {
        if TABLE.is_none() {
            let mut t = SymTable { names: Vec::new(), map: FxHashMap::default(), encs: FxHashMap::default() };
            for n in PREDEF {
                t.add(n.as_bytes());
            }
            TABLE = Some(t);
        }
        TABLE.as_mut().unwrap()
    }
}

impl SymTable {
    fn add(&mut self, b: &[u8]) -> u64 {
        if let Some(&id) = self.map.get(b) {
            return id;
        }
        let s: &'static [u8] = Box::leak(b.to_vec().into_boxed_slice());
        let id = self.names.len() as u64;
        self.names.push(s);
        self.map.insert(s, id);
        id
    }
}

/// Interns `name`, returning the Symbol value.
pub fn intern_bytes(b: &[u8]) -> Value {
    // cg27: most runtime interns are `intern("literal")` from builtins on hot
    // paths (1.7% of Rails CPU in SymTable::add). A direct-mapped cache keyed
    // by the caller's (pointer, length) skips the hash; the bytes are always
    // compared, so a reused heap address with other content just misses.
    let key = b.as_ptr() as usize;
    let i = ((key >> 3) ^ (key >> 12) ^ b.len()) & (ICACHE_N - 1);
    let c = unsafe { &mut (*ICACHE.0.get())[i] };
    if c.0 == key && c.1 == b.len() {
        let id = c.2;
        if table().names.get(id as usize).is_some_and(|n| *n == b) {
            return Value::static_sym(id);
        }
    }
    let id = table().add(b);
    *c = (key, b.len(), id);
    Value::static_sym(id)
}
const ICACHE_N: usize = 1024;
struct ICache(std::cell::UnsafeCell<[(usize, usize, u64); ICACHE_N]>);
unsafe impl Sync for ICache {}
static ICACHE: ICache = ICache(std::cell::UnsafeCell::new([(0, 0, 0); ICACHE_N]));
/// Interns `b` in encoding `enc` (an encoding index; 0 = UTF-8). ASCII-only and UTF-8
/// names share the plain symbol; other non-ASCII names are distinct per encoding.
pub fn intern_bytes_enc(b: &[u8], enc: u64) -> Value {
    if enc == crate::ENC_UTF8 || b.is_ascii() {
        return intern_bytes(b);
    }
    intern_encoded_symbol(b, enc)
}
/// Retain the encoding even for 7-bit bytes (e.g. UTF-16BE and dummy encodings).
pub fn intern_encoded_symbol(b: &[u8], enc: u64) -> Value {
    let t = table();
    let mut key = b.to_vec();
    key.extend_from_slice(b"\xff\x00enc");
    key.extend_from_slice(&enc.to_le_bytes());
    if let Some(&id) = t.map.get(key.as_slice()) {
        return Value::static_sym(id);
    }
    let s: &'static [u8] = Box::leak(b.to_vec().into_boxed_slice());
    let k: &'static [u8] = Box::leak(key.into_boxed_slice());
    let id = t.names.len() as u64;
    t.names.push(s);
    t.map.insert(k, id);
    t.encs.insert(id, enc);
    Value::static_sym(id)
}
/// Explicit encoding index of a symbol (None: US-ASCII or UTF-8).
pub fn sym_enc(sym: Value) -> Option<u64> {
    let t = table();
    if t.encs.is_empty() {
        return None;
    }
    t.encs.get(&sym.sym_id()).copied()
}
#[inline]
pub fn intern(s: &str) -> Value {
    intern_bytes(s.as_bytes())
}
/// Name bytes of a symbol value.
pub fn sym_bytes(sym: Value) -> &'static [u8] {
    table().names.get(sym.sym_id() as usize).copied().unwrap_or(b"?")
}
pub fn sym_str(sym: Value) -> &'static str {
    std::str::from_utf8(sym_bytes(sym)).unwrap_or("?")
}
pub fn sym_count() -> usize {
    table().names.len()
}
/// Returns the symbol if it already exists (no interning).
pub fn sym_lookup(b: &[u8]) -> Option<Value> {
    table().map.get(b).map(|&id| Value::static_sym(id))
}

macro_rules! predef {
    ($($name:ident = $s:expr),* $(,)?) => {
        const PREDEF: &[&str] = &[$($s),*];
        #[allow(non_camel_case_types)]
        #[repr(u64)]
        enum PredefId { $($name),* }
        $(pub const $name: Value = Value::static_sym(PredefId::$name as u64);)*
    };
}

predef! {
    INITIALIZE = "initialize", INITIALIZE_COPY = "initialize_copy", METHOD_MISSING = "method_missing",
    RESPOND_TO = "respond_to?", RESPOND_TO_MISSING = "respond_to_missing?", INSPECT = "inspect",
    TO_S = "to_s", TO_STR = "to_str", TO_A = "to_a", TO_ARY = "to_ary", TO_H = "to_h", TO_HASH = "to_hash",
    TO_I = "to_i", TO_INT = "to_int", TO_F = "to_f", TO_PROC = "to_proc", TO_SYM = "to_sym", CALL = "call",
    EACH = "each", HASH = "hash", EQL = "eql?", EQ = "==", EQQ = "===", NEQ = "!=", NOT = "!", CMP = "<=>",
    PLUS = "+", MINUS = "-", MUL = "*", DIV = "/", MOD = "%", POW = "**", LT = "<", LE = "<=", GT = ">",
    GE = ">=", AREF = "[]", ASET = "[]=", LSHIFT = "<<", RSHIFT = ">>", AND = "&", OR = "|", XOR = "^",
    UMINUS = "-@", UPLUS = "+@", TILDE = "~", MATCH = "=~", COERCE = "coerce", MESSAGE = "message",
    NEW = "new", ALLOCATE = "allocate", INHERITED = "inherited", INCLUDED = "included", EXTENDED = "extended",
    PREPENDED = "prepended", METHOD_ADDED = "method_added", SINGLETON_METHOD_ADDED = "singleton_method_added",
    CONST_MISSING = "const_missing", SUCC = "succ", BACKTRACE = "backtrace", EXCEPTION = "exception",
    FULL_MESSAGE = "full_message", NAME = "name", CLASS = "class", FREEZE = "freeze", DUP = "dup",
    LENGTH = "length", SIZE = "size", KEYS = "keys", BEGIN = "begin", END = "end", OBJECT_ID = "object_id",
    // hidden instance variables (no `@`, invisible to Ruby)
    IV_MESG = "mesg", IV_BT = "bt", IV_CAUSE = "cause", IV_NAME = "name", IV_RECV = "receiver",
    IV_KEY = "key", IV_STATUS = "status", IV_RESULT = "result", IV_ARGS = "args", IV_TAG = "tag",
    IV_VALUE = "value", IV_REASON = "reason", IV_ERRNO = "errno", IV_BTLOC = "bt_locations",
    MAIN_FILE = "main",
}
