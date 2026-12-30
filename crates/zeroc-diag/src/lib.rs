//! Compiler diagnostics: source spans and error reporting.

mod error;
mod span;

pub use error::{line_col, render_error, CompileError};
pub use span::Span;

/// Maximum accepted source-file size (4 MiB).
pub const MAX_SOURCE_BYTES: usize = 4 * 1024 * 1024;
