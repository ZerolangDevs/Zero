//! Shared Zero compiler pipeline: analyse a source file, collect errors, and
//! emit code through a backend (Rust source or LLVM IR).
//!
//! This crate is the single place that wires parser -> import loader ->
//! scope analysis -> backend, so the CLI, `-errors` scan and future tools
//! (LSP, formatter, tests) all share one pipeline.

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
    let src = std::fs::read_to_string(input).map_err(|e| {
        CompileError::new(
            format!("cannot read '{}': {e}", input.display()),
            file.clone(),
        )
    })?;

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
    let src = match std::fs::read_to_string(input) {
        Ok(s) => s,
        Err(e) => {
            return CheckResult {
                src: String::new(),
                errors: vec![CompileError::new(
                    format!("cannot read '{}': {e}", input.display()),
                    file,
                )],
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
    llvm::generate(&a.program, &a.loader)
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
        assert!(ir.contains("define i32 @main()"));
        assert!(ir.contains("call ptr @zero_add"));
        let _ = std::fs::remove_file(&path);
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
