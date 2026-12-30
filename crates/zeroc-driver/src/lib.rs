//! Shared Zero compiler pipeline: analyse a source file, collect errors, and
//! emit code through a backend (Rust source or LLVM IR).
//!
//! This crate is the single place that wires parser -> import loader ->
//! scope analysis -> backend, so the CLI, `-errors` scan and future tools
//! (LSP, formatter, tests) all share one pipeline.

fn read_source_file(input: &Path) -> Result<String, CompileError> {
    use std::io::Read;
    let file = input.display().to_string();
    let mut f = std::fs::File::open(input).map_err(|e| {
        CompileError::new(
            format!("cannot read '{}': {e}", input.display()),
            file.clone(),
        )
    })?;
    if let Ok(meta) = f.metadata() {
        if meta.len() > zeroc_diag::MAX_SOURCE_BYTES as u64 {
            return Err(CompileError::new(
                format!(
                    "source file is too large ({} bytes, maximum {})",
                    meta.len(),
                    zeroc_diag::MAX_SOURCE_BYTES
                ),
                file,
            ));
        }
    }
    let mut bytes = Vec::new();
    f.by_ref()
        .take(zeroc_diag::MAX_SOURCE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| {
            CompileError::new(
                format!("cannot read '{}': {e}", input.display()),
                file.clone(),
            )
        })?;
    if bytes.len() > zeroc_diag::MAX_SOURCE_BYTES {
        return Err(CompileError::new(
            format!(
                "source file is too large ({} bytes, maximum {})",
                bytes.len(),
                zeroc_diag::MAX_SOURCE_BYTES
            ),
            file,
        ));
    }
    String::from_utf8(bytes).map_err(|_| {
        CompileError::new(
            format!(
                "cannot read '{}': stream did not contain valid UTF-8",
                input.display()
            ),
            file,
        )
    })
}
use std::collections::{HashMap, HashSet};
use std::path::Path;

use zeroc_ast as ast;
use zeroc_codegen as codegen;
use zeroc_diag as diag;
use zeroc_import as import;
use zeroc_llvm as llvm;
use zeroc_parser as parser;
use zeroc_scope as scope;

use diag::CompileError;

/// Result of analysing a source file: AST, loaded headers and analyses.
pub struct Analysis {
    pub file: String,
    pub src: String,
    pub program: ast::Program,
    pub loader: import::Loader,
    pub int_fast: HashSet<String>,
}

/// Source text plus every collected error (used by `zero -errors`).
pub struct CheckResult {
    pub src: String,
    pub errors: Vec<CompileError>,
}

/// Analyse a source file (parse -> imports -> scope checks -> int-fast).
/// Returns the first error encountered.
pub fn analyze(input: &Path) -> Result<Analysis, CompileError> {
    let file = input.display().to_string();
    let src = read_source_file(input)?;

    let prog = parser::parse(&src, &file)?;
    if let Some(err) = check_entry(&prog, &file) {
        return Err(err);
    }

    let root = input.parent().unwrap_or(Path::new("."));
    let mut loader = import::Loader::new(root);
    loader.register_main(&prog, &file)?;
    loader.load(&prog, &file)?;

    let fns = &loader.functions;
    let io_imported = loader.io_imported;
    let mut analyzer = scope::ScopeAnalyzer::new(fns, &file, io_imported, loader.sys_imported);
    analyzer.analyze_program(&prog)?;
    for (display, header_prog) in &loader.zero_headers {
        let mut header_analyzer =
            scope::ScopeAnalyzer::new(fns, display, io_imported, loader.sys_imported);
        header_analyzer.analyze_program(header_prog)?;
    }

    let mut all_fns: HashMap<String, &ast::Function> = HashMap::new();
    for f in prog.functions() {
        all_fns.insert(f.name.clone(), f);
    }
    for (_, hp) in &loader.zero_headers {
        for f in hp.functions() {
            all_fns.insert(f.name.clone(), f);
        }
    }
    let int_fast = scope::int_fast::analyze(&all_fns, fns);

    Ok(Analysis {
        file,
        src,
        program: prog,
        loader,
        int_fast,
    })
}

/// Collect every syntax and semantic error (used by `-errors`).
pub fn check(input: &Path) -> CheckResult {
    let file = input.display().to_string();
    let src = match read_source_file(input) {
        Ok(s) => s,
        Err(e) => {
            return CheckResult {
                src: String::new(),
                errors: vec![e],
            };
        }
    };

    // 1) Syntax scan: collect every syntax error, resuming per line.
    let (prog, mut errors) = parser::parse_collect(&src, &file);

    // 2) Entry-point consistency checks (only on a clean parse).
    if errors.is_empty() {
        if let Some(e) = check_entry(&prog, &file) {
            errors.push(e);
        }
    }

    // 3) Semantic scan (only on a clean parse, to avoid a partial AST).
    if errors.is_empty() {
        let root = input.parent().unwrap_or(Path::new("."));
        let mut loader = import::Loader::new(root);
        let loaded = loader
            .register_main(&prog, &file)
            .and_then(|_| loader.load(&prog, &file));
        match loaded {
            Ok(()) => {
                let fns = &loader.functions;
                let io_imported = loader.io_imported;
                let mut analyzer =
                    scope::ScopeAnalyzer::new(fns, &file, io_imported, loader.sys_imported);
                errors.extend(analyzer.analyze_program_collect(&prog));
                for (display, header_prog) in &loader.zero_headers {
                    let mut header_analyzer =
                        scope::ScopeAnalyzer::new(fns, display, io_imported, loader.sys_imported);
                    errors.extend(header_analyzer.analyze_program_collect(header_prog));
                }
            }
            Err(e) => errors.push(e),
        }
    }

    CheckResult { src, errors }
}

/// The entry point is either top-level statements or `fn main` (not both).
fn check_entry(prog: &ast::Program, file: &str) -> Option<CompileError> {
    let has_top = prog
        .items
        .iter()
        .any(|item| matches!(item, ast::Item::Top(_)));
    let has_main = prog.has_main();
    if has_top {
        if has_main {
            return Some(CompileError::new(
                "the entry point is the top-level code; remove 'fn main'",
                file,
            ));
        }
    } else if !has_main {
        return Some(CompileError::new(
            "no top-level statements or 'fn main' function found",
            file,
        ));
    }
    None
}

/// Emit Rust source with the Rust backend (`zeroc-codegen`).
pub fn emit_rust(a: &Analysis) -> String {
    codegen::generate(&a.program, &a.loader, &a.file, &a.int_fast)
}

/// Emit LLVM IR with the LLVM backend (`zeroc-llvm`).
///
/// Returns `Err` when the program uses a feature the LLVM backend does not
/// support yet; callers should fall back to [`emit_rust`].
pub fn emit_llvm(a: &Analysis) -> Result<llvm::Module, llvm::Unsupported> {
    emit_llvm_for(a, None)
}

/// Emit LLVM IR for a specific target triple (or the host when `None`).
pub fn emit_llvm_for(
    a: &Analysis,
    target: Option<&str>,
) -> Result<llvm::Module, llvm::Unsupported> {
    llvm::generate_for(&a.program, &a.loader, target)
}

/// The triple of the platform the compiler itself is running on.
pub fn host_target() -> &'static str {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        "x86_64-pc-windows-msvc"
    } else if cfg!(all(target_os = "windows", target_arch = "aarch64")) {
        "aarch64-pc-windows-msvc"
    } else if cfg!(all(target_os = "windows", target_arch = "x86")) {
        "i686-pc-windows-msvc"
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "x86_64-unknown-linux-gnu"
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        "aarch64-unknown-linux-gnu"
    } else if cfg!(all(target_os = "linux", target_arch = "x86")) {
        "i686-unknown-linux-gnu"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "aarch64-apple-darwin"
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        "x86_64-apple-darwin"
    } else {
        "unknown-unknown-unknown"
    }
}

/// Which codegen backend compiles a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// Primary compiler: LLVM IR + clang + C runtime.
    Llvm,
    /// Rust compiler (rustc / cargo) for Rust-only features.
    Rust,
}

/// Backend routing decision for an analysed program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendChoice {
    pub backend: Backend,
    /// Why the Rust backend is required (`None` when LLVM is used).
    pub reason: Option<&'static str>,
}

/// Choose the compiler backend for an analysed program.
///
/// LLVM is the primary compiler. The Rust backend is selected only when the
/// program needs Rust-only features: `try`/`catch`, io streams
/// (`set_stream` / `streaming` / `stop_streaming`), `call_rust` / `scope
/// lowlevel` (raw Rust), or `win` / `network` / `server`.
pub fn select_backend(a: &Analysis) -> BackendChoice {
    match rust_only_reason(a) {
        Some(reason) => BackendChoice {
            backend: Backend::Rust,
            reason: Some(reason),
        },
        None => BackendChoice {
            backend: Backend::Llvm,
            reason: None,
        },
    }
}

fn rust_only_reason(a: &Analysis) -> Option<&'static str> {
    if a.loader.win_imported {
        return Some("win (Slint)");
    }
    if a.loader.net_imported {
        return Some("network");
    }
    let io = a.loader.io_imported;
    for item in &a.program.items {
        if let Some(r) = item_reason(item, io) {
            return Some(r);
        }
    }
    for (_, hp) in &a.loader.zero_headers {
        for item in &hp.items {
            if let Some(r) = item_reason(item, io) {
                return Some(r);
            }
        }
    }
    None
}

fn item_reason(item: &ast::Item, io: bool) -> Option<&'static str> {
    match item {
        ast::Item::Import(_) => None,
        ast::Item::Top(s) => stmt_reason(s, io),
        ast::Item::Function(f) => block_reason(&f.body, io),
    }
}

fn block_reason(b: &ast::Block, io: bool) -> Option<&'static str> {
    match b {
        ast::Block::Raw(_) => Some("scope lowlevel"),
        ast::Block::Stmts(stmts) => stmts.iter().find_map(|s| stmt_reason(s, io)),
    }
}

fn stmt_reason(s: &ast::Stmt, io: bool) -> Option<&'static str> {
    use ast::Stmt;
    match s {
        Stmt::Assign { value, .. } => expr_reason(value, io),
        Stmt::Expr(e) => expr_reason(e, io),
        Stmt::Return { value } => value.as_ref().and_then(|e| expr_reason(e, io)),
        Stmt::ListDecl { .. } => None,
        Stmt::IndexAssign { target, value, .. } => {
            expr_reason(target, io).or_else(|| expr_reason(value, io))
        }
        Stmt::WinCreate { .. } => Some("win"),
        Stmt::Break { .. } | Stmt::Continue { .. } => None,
        Stmt::Scope { kind, block, .. } => match kind {
            ast::ScopeKind::LowLevel => Some("scope lowlevel"),
            ast::ScopeKind::HighLevel => block_reason(block, io),
        },
        Stmt::If {
            cond,
            then,
            else_ifs,
            else_branch,
        } => expr_reason(cond, io)
            .or_else(|| block_reason(then, io))
            .or_else(|| {
                else_ifs
                    .iter()
                    .find_map(|(c, b)| expr_reason(c, io).or_else(|| block_reason(b, io)))
            })
            .or_else(|| else_branch.as_ref().and_then(|b| block_reason(b, io))),
        Stmt::While { cond, body } => expr_reason(cond, io).or_else(|| block_reason(body, io)),
        Stmt::For {
            start,
            end,
            step,
            body,
            ..
        } => expr_reason(start, io)
            .or_else(|| expr_reason(end, io))
            .or_else(|| expr_reason(step, io))
            .or_else(|| block_reason(body, io)),
        Stmt::Each { iter, body, .. } => expr_reason(iter, io).or_else(|| block_reason(body, io)),
        Stmt::Switch {
            value,
            arms,
            default,
        } => expr_reason(value, io)
            .or_else(|| {
                arms.iter()
                    .find_map(|(v, b)| expr_reason(v, io).or_else(|| block_reason(b, io)))
            })
            .or_else(|| default.as_ref().and_then(|b| block_reason(b, io))),
        Stmt::Try { .. } => Some("try/catch"),
    }
}

fn expr_reason(e: &ast::Expr, io: bool) -> Option<&'static str> {
    use ast::Expr;
    match e {
        Expr::Int(..)
        | Expr::Float(..)
        | Expr::Str(..)
        | Expr::Bool(..)
        | Expr::Nil(..)
        | Expr::Ident(..) => None,
        Expr::Call { callee, args, .. } => {
            if callee == "call_rust" {
                return Some("call_rust");
            }
            if io
                && matches!(
                    callee.as_str(),
                    "set_stream" | "streaming" | "stop_streaming"
                )
            {
                return Some("io streams");
            }
            args.iter().find_map(|a| expr_reason(a, io))
        }
        Expr::TypeTo { value, .. } => expr_reason(value, io),
        Expr::NetCall { .. } => Some("network"),
        Expr::ServerCall { .. } => Some("server"),
        Expr::WinOp { .. } => Some("win"),
        Expr::Binary { lhs, rhs, .. } => expr_reason(lhs, io).or_else(|| expr_reason(rhs, io)),
        Expr::Unary { operand, .. } => expr_reason(operand, io),
        Expr::Index { base, index, .. } => expr_reason(base, io).or_else(|| expr_reason(index, io)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyzes_and_emits_both_backends() {
        let src = "import io\nx = 1 + 2\nprint(\"{}\\n\", x)\n";
        let path =
            std::env::temp_dir().join(format!("zeroc_driver_test_{}.zero", std::process::id()));
        std::fs::write(&path, src).unwrap();
        let a = analyze(&path).unwrap();
        assert!(!emit_rust(&a).is_empty());
        let ir = emit_llvm(&a).unwrap().ir;
        assert!(ir.contains("define i32 @main(i32 %argc, ptr %argv)"));
        assert!(ir.contains("call ptr @zero_add"));
        let _ = std::fs::remove_file(&path);
    }

    fn analyze_src(name: &str, src: &str) -> Analysis {
        let path =
            std::env::temp_dir().join(format!("zeroc_driver_{}_{}.zero", name, std::process::id()));
        std::fs::write(&path, src).unwrap();
        let a = analyze(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        a
    }

    #[test]
    fn llvm_is_the_primary_backend() {
        let a = analyze_src(
            "llvm_default",
            "import io\nx = 1 + 2\nprint(\"{}\\n\", x)\n",
        );
        let c = select_backend(&a);
        assert_eq!(c.backend, Backend::Llvm);
        assert!(c.reason.is_none());
    }

    #[test]
    fn rust_only_features_route_to_rust() {
        let cases: &[(&str, &str, &str)] = &[
            (
                "trycatch",
                "import control\ntry:\n    x = 1\ncatch e:\n    x = 2\n",
                "try/catch",
            ),
            ("iostrm", "import io\nset_stream(\"shell\")\n", "io streams"),
            ("callrust", "call_rust(\"let x = 1;\")\n", "call_rust"),
            (
                "lowlevel",
                "scope lowlevel { let x = 1; }\n",
                "scope lowlevel",
            ),
            (
                "winlib",
                "import win\nw<win> = {x=1}\nw.update()\n",
                "win (Slint)",
            ),
            (
                "netlib",
                "import network\nnet.get(\"http://x\")\n",
                "network",
            ),
            (
                "srvlib",
                "import server\nfunc cb(): { return 1 }\nserver.get(\"/\", cb)\n",
                "server",
            ),
        ];
        for (name, src, want) in cases {
            let a = analyze_src(name, src);
            let c = select_backend(&a);
            assert_eq!(c.backend, Backend::Rust, "case {name}");
            assert_eq!(c.reason, Some(*want), "case {name}");
        }
    }

    #[test]
    fn check_collects_semantic_errors() {
        let src = "import io\nprint(missing_var)\ny = nope()\n";
        let path =
            std::env::temp_dir().join(format!("zeroc_driver_check_{}.zero", std::process::id()));
        std::fs::write(&path, src).unwrap();
        let res = check(&path);
        assert_eq!(res.errors.len(), 2);
        let _ = std::fs::remove_file(&path);
    }
}
