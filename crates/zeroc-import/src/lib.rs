//! Header import resolution for the Zero language.
//!
//! `import name` resolves in this order:
//!   1. standard library headers (dependency chains `io -> stream_io ->
//!      stream`, `math -> lowlevel_math`, `strings -> lowlevel_strings`;
//!      stream* and the lowlevel_* headers are inlined as raw Rust, `math`
//!      and `strings` are written in Zero and compiled)
//!   2. builtin alias table                  -> emits a Rust `use` statement
//!   3. a file next to the importing source:
//!        - `<name>.zh` / `<name>.zero` -> recursively compiled Zero header
//!        - `<name>.rs`                 -> raw Rust, inlined verbatim
//! Files are included once even when reachable through several imports.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
pub use zeroc_ast as ast;
pub use zeroc_diag as diag;
pub use zeroc_parser as parser;
pub use zeroc_scope as scope;

use crate::ast::{Function, Item, Program};
use crate::diag::CompileError;
use crate::scope::{FnInfo, BOOT_FUNCTIONS, IO_FUNCTIONS};

/// Standard library dependency chain: io -> stream_io -> stream.
mod stdlib;

use stdlib::{builtin_use, std_source};

const MAX_IMPORT_DEPTH: usize = 32;
const MAX_IMPORTED_FILES: usize = 128;
const MAX_TOTAL_IMPORT_BYTES: usize = 16 * 1024 * 1024;
pub use stdlib::{std_asset, BUILTIN_IMPORTS, STD_DEPS};

pub struct Loader {
    root_dir: PathBuf,
    /// True once `import io` has been seen: the IO API becomes available.
    pub io_imported: bool,
    /// True once `import boot` has been seen: self-host runtime builtins are available.
    pub boot_imported: bool,
    /// True once `import sys` has been seen: the `+<path>` path-join
    /// operator becomes available.
    pub sys_imported: bool,
    /// True once `import win` has been seen: the program needs the Slint
    /// backend and must be built as a Cargo project (not plain rustc).
    pub win_imported: bool,
    /// True once `import network` has been seen: the program uses the
    /// HTTP client (ureq) and must be built as a Cargo project.
    pub net_imported: bool,
    /// Builtin aliases used (ordered, deduplicated).
    pub builtins: Vec<String>,
    /// Raw Rust headers, inlined in order: (display path, content).
    pub rust_headers: Vec<(String, String)>,
    /// Compiled Zero headers: (display path, program).
    pub zero_headers: Vec<(String, Program)>,
    /// Every callable function in main + headers (+ io).
    pub functions: HashMap<String, FnInfo>,
    /// Third-party library directory (`third_party/`, or `ZERO_THIRD_PARTY`).
    third_party: Option<PathBuf>,
    imported_files: HashSet<PathBuf>,
    builtin_set: HashSet<String>,
    std_set: HashSet<String>,
    imported_bytes: usize,
}

impl Loader {
    pub fn new(root_dir: &Path) -> Self {
        Loader {
            root_dir: root_dir.to_path_buf(),
            io_imported: false,
            boot_imported: false,
            sys_imported: false,
            win_imported: false,
            net_imported: false,
            builtins: Vec::new(),
            rust_headers: Vec::new(),
            zero_headers: Vec::new(),
            functions: HashMap::new(),
            third_party: find_third_party(root_dir),
            imported_files: HashSet::new(),
            builtin_set: HashSet::new(),
            std_set: HashSet::new(),
            imported_bytes: 0,
        }
    }

    /// Third-party candidates for `name`: a directory library
    /// `third_party/<name>/<name>.{zh,zero,rs}` or a single file
    /// `third_party/<name>.{zh,zero,rs}` (paths like `foo/bar` are kept).
    fn third_party_candidates(&self, name: &str) -> Vec<PathBuf> {
        let Some(tp) = &self.third_party else {
            return Vec::new();
        };
        let p = Path::new(name);
        let mut out = Vec::new();
        if p.extension().is_none() {
            if let Some(file_name) = p.file_name().and_then(|s| s.to_str()) {
                for ext in ["zh", "zero", "rs"] {
                    out.push(tp.join(p).join(format!("{file_name}.{ext}")));
                    out.push(tp.join(format!("{name}.{ext}")));
                }
            }
        } else {
            out.push(tp.join(p));
        }
        out
    }

    /// Resolve `name` inside the third-party library directory.
    fn resolve_third_party(&self, name: &str) -> Option<PathBuf> {
        // 1. Same-name candidates: `third_party/<name>/<name>.{zh,zero,rs}`
        //    or a single file `third_party/<name>.{zh,zero,rs}`.
        if let Some(p) = self
            .third_party_candidates(name)
            .into_iter()
            .find(|p| p.is_file())
        {
            return Some(p);
        }
        // 2. Directory library with any entry file: `third_party/<name>/`
        //    containing one `.zh` / `.zero` / `.rs` file (e.g. a git repo
        //    whose main file has a different name).
        let tp = self.third_party.as_ref()?;
        let dir = tp.join(name);
        if dir.is_dir() {
            for ext in ["zh", "zero", "rs"] {
                if let Ok(entries) = std::fs::read_dir(&dir) {
                    for entry in entries.flatten() {
                        let path = entry.path();
                        if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some(ext)
                        {
                            return Some(path);
                        }
                    }
                }
            }
        }
        None
    }

    /// Register the functions of the main program (including `main`).
    pub fn register_main(&mut self, prog: &Program, file: &str) -> Result<(), CompileError> {
        for f in prog.functions() {
            self.register_function(f, file)?;
        }
        Ok(())
    }

    fn register_function(&mut self, f: &Function, file: &str) -> Result<(), CompileError> {
        if self.functions.contains_key(&f.name) {
            return Err(CompileError::at(
                format!("duplicate function '{}'", f.name),
                file.to_string(),
                f.span,
            ));
        }
        self.functions.insert(
            f.name.clone(),
            FnInfo {
                arity: Some(f.params.len()),
                params: f.params.iter().map(|p| p.ty).collect(),
            },
        );
        Ok(())
    }

    /// Load all headers reachable from `prog` (recursively).
    pub fn load(&mut self, prog: &Program, file: &str) -> Result<(), CompileError> {
        let root = self.root_dir.clone();
        self.load_program(prog, file, &root, 0)
    }

    fn load_program(
        &mut self,
        prog: &Program,
        file: &str,
        dir: &Path,
        depth: usize,
    ) -> Result<(), CompileError> {
        if depth > MAX_IMPORT_DEPTH {
            return Err(CompileError::new(
                format!("import nesting is too deep (maximum {MAX_IMPORT_DEPTH})"),
                file.to_string(),
            ));
        }
        let imports: Vec<_> = prog
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Import(imp) => Some(imp.clone()),
                _ => None,
            })
            .collect();

        for imp in imports {
            // 0. control-flow library: pure syntax, enabled by the parser
            if imp.name == "control" {
                continue;
            }

            // 0b. bootstrap runtime library: functions backed by runtime.c
            if imp.name == "boot" {
                self.boot_imported = true;
                for (name, arity, _) in BOOT_FUNCTIONS {
                    self.functions.entry(name.to_string()).or_insert(FnInfo {
                        arity: Some(*arity),
                        params: Vec::new(),
                    });
                }
                continue;
            }

            // 1. standard library headers
            if STD_DEPS.iter().any(|(name, _)| *name == imp.name) {
                self.load_std(&imp.name)?;
                continue;
            }

            // 2. builtin aliases -> `use` statements
            if builtin_use(&imp.name).is_some() {
                if self.builtin_set.insert(imp.name.clone()) {
                    self.builtins.push(imp.name.clone());
                }
                continue;
            }

            // 3. header files: local first, then the third-party directory.
            let path = self
                .resolve_file(&imp.name, dir)
                .or_else(|| self.resolve_third_party(&imp.name))
                .ok_or_else(|| {
                    let mut searched: Vec<String> = self
                        .candidates(&imp.name, dir)
                        .into_iter()
                        .map(|p| p.display().to_string())
                        .collect();
                    searched.extend(
                        self.third_party_candidates(&imp.name)
                            .into_iter()
                            .map(|p| p.display().to_string()),
                    );
                    CompileError::at(
                        format!(
                            "cannot find header '{}' (searched: {})",
                            imp.name,
                            searched.join(", ")
                        ),
                        file.to_string(),
                        imp.span,
                    )
                })?;

            let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
            if !self.imported_files.contains(&canonical) {
                let incoming = std::fs::metadata(&canonical)
                    .map(|m| m.len().min(usize::MAX as u64) as usize)
                    .unwrap_or(0);
                if self.imported_bytes.saturating_add(incoming) > MAX_TOTAL_IMPORT_BYTES {
                    return Err(CompileError::at(
                        "imported headers exceed the total size limit",
                        file.to_string(),
                        imp.span,
                    ));
                }
            }
            if !self.imported_files.contains(&canonical)
                && self.imported_files.len() >= MAX_IMPORTED_FILES
            {
                return Err(CompileError::at(
                    format!("too many imported headers (maximum {MAX_IMPORTED_FILES})"),
                    file.to_string(),
                    imp.span,
                ));
            }
            if !self.imported_files.insert(canonical.clone()) {
                continue; // already included once
            }

            let ext = canonical
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase();
            match ext.as_str() {
                "rs" => {
                    let content = read_header_file(&canonical, file, imp.span)?;
                    self.imported_bytes += content.len();
                    self.register_rust_fns(&content);
                    self.rust_headers
                        .push((path.display().to_string(), content));
                }
                "zh" | "zero" => {
                    let content = read_header_file(&canonical, file, imp.span)?;
                    self.imported_bytes += content.len();
                    let display = path.display().to_string();
                    let header_prog = parser::parse(&content, &display)?;
                    for f in header_prog.functions() {
                        // A header may not define the entry point.
                        if f.name != "main" {
                            self.register_function(f, &display)?;
                        }
                    }
                    self.zero_headers
                        .push((display.clone(), header_prog.clone()));
                    let parent = path.parent().unwrap_or(Path::new("."));
                    self.load_program(&header_prog, &display, parent, depth + 1)?;
                }
                other => {
                    return Err(CompileError::at(
                        format!("unsupported header extension '.{other}'"),
                        file.to_string(),
                        imp.span,
                    ));
                }
            }
        }
        Ok(())
    }

    /// Load a standard library header plus its dependency chain.
    fn load_std(&mut self, name: &str) -> Result<(), CompileError> {
        if self.std_set.contains(name) {
            return Ok(());
        }
        self.std_set.insert(name.to_string());

        if name == "io" {
            self.io_imported = true;
            for fname in IO_FUNCTIONS.iter() {
                self.functions.entry(fname.to_string()).or_insert(FnInfo {
                    // Arity is checked specially by the analyzer.
                    arity: None,
                    params: Vec::new(),
                });
            }
        }
        if name == "sys" {
            self.sys_imported = true;
        }
        if name == "network" || name == "network_stream" {
            self.net_imported = true;
        }

        // Dependencies first, then the header itself
        // (stream < stream_io < io, lowlevel_math < math).
        for dep in STD_DEPS
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, deps)| *deps)
            .unwrap_or(&[])
        {
            self.load_std(dep)?;
        }

        if name == "win" {
            // `win` is a syntax library: the parser gates `<win>` and window
            // operations. Its runtime (`lowlevel_win`) is loaded as a
            // dependency above, so nothing else to inline here.
            self.win_imported = true;
            return Ok(());
        }

        if name == "network" {
            // `network` is a syntax library: the parser gates `net.*` calls.
            // Its runtime (`network_stream`) is loaded as a dependency above.
            self.net_imported = true;
            return Ok(());
        }
        if name == "server" {
            // `server` is a syntax library: the parser gates `server.*` calls.
            // Its runtime (`lowlevel_server`) is loaded as a dependency above.
            return Ok(());
        }

        if name == "math" || name == "strings" || name == "sys" || name == "sleep" {
            // These std headers are written in Zero: parse them like a
            // `.zh` header so their functions participate in scope analysis
            // and codegen. They build on the matching raw-Rust lowlevel
            // header (loaded above).
            let display = format!("std/{name}.zh");
            let src = std_source(name).map_err(|e| CompileError::new(e, display.clone()))?;
            let header_prog = parser::parse(&src, &display)?;
            for f in header_prog.functions() {
                if f.name != "main" {
                    self.register_function(f, &display)?;
                }
            }
            self.zero_headers.push((display, header_prog));
            return Ok(());
        }

        // Every other std header is raw Rust: inline it. The lowlevel
        // headers additionally expose callable names (`zadd`, `zlen`, ...)
        // used by their Zero wrappers.
        let content = std_source(name).map_err(|e| CompileError::new(e, format!("std/{name}")))?;
        if name == "lowlevel_math"
            || name == "lowlevel_strings"
            || name == "lowlevel_sys"
            || name == "lowlevel_win"
            || name == "lowlevel_sleep"
            || name == "network_stream"
            || name == "lowlevel_server"
        {
            self.register_rust_fns(&content);
        }
        self.rust_headers
            .push((format!("std/{name}.rs"), content.to_string()));
        Ok(())
    }

    /// Register function names found in a raw Rust header by scanning for
    /// `fn <name>`. A light heuristic; strings/comments are not skipped, but
    /// false positives only widen the set of callable names, never break.
    /// Arity is unknown for raw Rust functions, so it is left unchecked.
    fn register_rust_fns(&mut self, content: &str) {
        // Byte-wise scan that stays on UTF-8 char boundaries, so headers
        // with non-ASCII comments (e.g. Chinese) never panic. A light
        // heuristic: strings/comments are not skipped, but false positives
        // only widen the set of callable names, never break. Arity is
        // unknown for raw Rust functions, so it is left unchecked.
        let bytes = content.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if content[i..].starts_with("fn ") || content[i..].starts_with("fn\t") {
                let mut j = i + 2;
                while j < bytes.len() && (bytes[j] as char).is_whitespace() {
                    j += 1;
                }
                let start = j;
                while j < bytes.len() && ((bytes[j] as char).is_alphanumeric() || bytes[j] == b'_')
                {
                    j += 1;
                }
                if j > start {
                    let name = &content[start..j];
                    self.functions.entry(name.to_string()).or_insert(FnInfo {
                        arity: None,
                        params: Vec::new(),
                    });
                }
                i = j;
            } else {
                // Advance past one full UTF-8 character.
                i += 1;
                while i < bytes.len() && (bytes[i] & 0b1100_0000) == 0b1000_0000 {
                    i += 1;
                }
            }
        }
    }

    fn candidates(&self, name: &str, dir: &Path) -> Vec<PathBuf> {
        let p = Path::new(name);
        let mut out = vec![dir.join(p)];
        if p.extension().is_none() {
            for ext in ["zh", "zero", "rs"] {
                out.push(dir.join(format!("{name}.{ext}")));
            }
        }
        out
    }

    fn resolve_file(&self, name: &str, dir: &Path) -> Option<PathBuf> {
        self.candidates(name, dir).into_iter().find(|p| p.is_file())
    }
}

/// Locate the third-party library directory. Resolution order:
/// 1. `ZERO_THIRD_PARTY` environment variable;
/// 2. walk up from `root_dir` looking for a `third_party/` directory.
fn find_third_party(root_dir: &Path) -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("ZERO_THIRD_PARTY") {
        let p = PathBuf::from(dir);
        if p.is_dir() {
            return Some(p);
        }
    }
    let mut dir = root_dir;
    loop {
        let candidate = dir.join("third_party");
        if candidate.is_dir() {
            return Some(candidate);
        }
        match dir.parent() {
            Some(p) => dir = p,
            None => break,
        }
    }
    None
}

fn read_header_file(
    path: &Path,
    importer: &str,
    span: zeroc_diag::Span,
) -> Result<String, CompileError> {
    if let Ok(meta) = std::fs::metadata(path) {
        if meta.len() > zeroc_diag::MAX_SOURCE_BYTES as u64 {
            return Err(CompileError::at(
                format!(
                    "source file is too large ({} bytes, maximum {})",
                    meta.len(),
                    zeroc_diag::MAX_SOURCE_BYTES
                ),
                importer.to_string(),
                span,
            ));
        }
    }
    std::fs::read_to_string(path).map_err(|e| {
        CompileError::at(
            format!("cannot read header '{}': {e}", path.display()),
            importer.to_string(),
            span,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Create an isolated project root with a `third_party/<name>/<name>.zh`
    /// library, and return the project root path.
    fn tp_project(name: &str, lib_src: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("zeroc_tp_{}_{name}", std::process::id()));
        let lib_dir = dir.join("third_party").join(name);
        std::fs::create_dir_all(&lib_dir).unwrap();
        std::fs::write(lib_dir.join(format!("{name}.zh")), lib_src).unwrap();
        dir
    }

    #[test]
    fn imports_library_from_third_party_dir() {
        let root = tp_project(
            "mylib",
            "func greet(x): {\n    return x\n}\nfunc double(n): {\n    return n * 2\n}\n",
        );
        let src = "import io\nimport mylib\nfn main() { greet(1) }";
        let prog = parser::parse(src, "test.zero").unwrap();
        let mut loader = Loader::new(&root);
        loader.register_main(&prog, "test.zero").unwrap();
        loader.load(&prog, "test.zero").unwrap();
        assert!(loader.functions.contains_key("greet"));
        assert!(loader.functions.contains_key("double"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_library_reports_search_paths() {
        let root = std::env::temp_dir().join(format!("zeroc_tp_miss_{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(root.join("third_party")).unwrap();
        let src = "import io\nimport nosuchlib\nfn main() { 1 }";
        let prog = parser::parse(src, "test.zero").unwrap();
        let mut loader = Loader::new(&root);
        loader.register_main(&prog, "test.zero").unwrap();
        let err = loader.load(&prog, "test.zero").unwrap_err();
        assert!(err.message.contains("cannot find header 'nosuchlib'"));
        assert!(err.message.contains("third_party"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
