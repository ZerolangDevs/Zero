//! Callable metadata: builtin functions, `io` API names and arity.

use crate::ast::ZType;

pub const BUILTIN_CALL_RUST: &str = "call_rust";
pub const BUILTIN_CALL_SYS: &str = "call_sys";

/// Standard library `io` functions (only callable after `import io`).
pub const IO_FUNCTIONS: &[&str] = &[
    "print",
    "input_s",
    "input",
    "set_stream",
    "streaming",
    "stop_streaming",
];

/// `import boot` builtins used by the self-hosted compiler. Each entry is
/// `(Zero name, arity, runtime symbol)`. The LLVM backend binds the Zero name
/// to the runtime symbol, while the loader registers it for scope checking.
pub const BOOT_FUNCTIONS: &[(&str, usize, &str)] = &[
    ("argCount", 0, "zero_boot_argc"),
    ("argAt", 1, "zero_boot_arg"),
    ("readFile", 1, "zero_boot_read_file"),
    ("writeFile", 2, "zero_boot_write_file"),
    ("exitProcess", 1, "zero_boot_exit"),
    ("eprint", 1, "zero_boot_eprint"),
    ("listNew", 0, "zero_boot_list_new"),
    ("listPush", 2, "zero_boot_list_push"),
    ("listLen", 1, "zero_boot_list_len"),
    ("listGet", 2, "zero_boot_list_get"),
    ("listSet", 3, "zero_boot_list_set"),
    ("listPop", 1, "zero_boot_list_pop"),
    ("sbNew", 0, "zero_boot_sb_new"),
    ("sbAppend", 2, "zero_boot_sb_append"),
    ("sbAppendInt", 2, "zero_boot_sb_append_int"),
    ("sbFinish", 1, "zero_boot_sb_finish"),
    ("strLen", 1, "zlen"),
    ("strCharAt", 2, "zchar_at"),
    ("strSubstr", 3, "zsubstr"),
    ("strIndexOf", 2, "zindex_of"),
    ("charCodeAt", 2, "zero_boot_char_code_at"),
    ("chr", 1, "zero_boot_chr"),
    ("byteLen", 1, "zero_boot_byte_len"),
    ("byteAt", 2, "zero_boot_byte_at"),
    ("byteSubstr", 3, "zero_boot_byte_substr"),
];

/// Metadata for every callable function known to the compilation unit.
#[derive(Debug, Clone)]
pub struct FnInfo {
    /// Fixed arity. `None` means the arity is unknown (raw `.rs` header) or
    /// variable (`io` functions are checked specially).
    pub arity: Option<usize>,
    /// Declared parameter types (None entry = dynamic).
    pub params: Vec<Option<ZType>>,
}
