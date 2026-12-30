//! CLI argument parsing for the `zero` compiler.

use std::path::PathBuf;

pub const USAGE: &str = "\
Zero compiler (zero)
Compiles Zero source code to native executables, Rust source, LLVM IR, or WebAssembly.

USAGE:
    zero <input.zero> [-rust | -llvm | -wasm | -errors | fmt] [-o1 | -o2 | -o3]
                      [--target <triple>] [-o <output>]

MODES:
    (default)   Build a native executable (LLVM backend, Rust fallback)
    -rust       Only generate Rust source code (stdout, or -o <file.rs>)
    -llvm       Only generate LLVM IR (stdout, or -o <file.ll>)
    -wasm       Generate Rust and compile it to WebAssembly (.wasm)
    -errors     Static error scan only (no build); prints a TOML error list
    fmt         Format the source file (stdout, or -o <output>)

OPTIONS:
    -o1           No optimization (fastest build)
    -o2           High value optimization (default)
    -o3           Full optimization (LTO; slower build, smallest & fastest)
    -o <output>   Output path: executable (default), .rs (-rust), .ll (-llvm), .wasm (-wasm)
    --target <triple>  Cross-compile target triple, e.g. x86_64-unknown-linux-musl,
                  aarch64-unknown-linux-gnu, wasm32-unknown-unknown
    --lang <locale>    Override language for this run: en, zh-CN, or system
    --set-lang <locale> Persist language setting: en, zh-CN, or system
    -h, --help    Show this help

EXAMPLES:
    zero hello.zero                       # hello.exe / hello
    zero hello.zero -llvm -o hello.ll
    zero hello.zero -rust -o hello.rs
    zero hello.zero -wasm -o hello.wasm
";

/// Localized help text for the current locale.
pub fn usage() -> String {
    zeroc_i18n::localize(USAGE)
}

/// Compilation / tool mode selected on the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Build a native executable (default).
    Native,
    /// Emit Rust source only (`-rust`).
    Rust,
    /// Emit LLVM IR only (`-llvm`).
    Llvm,
    /// Build a WebAssembly module (`-wasm`).
    Wasm,
    /// Static error scan (`-errors` / `errors`).
    Errors,
    /// Format source (`fmt` / `-fmt`).
    Fmt,
}

/// Parsed command-line invocation.
pub struct Cli {
    pub input: PathBuf,
    pub output: Option<PathBuf>,
    pub mode: Mode,
    pub opt_level: u8,
    /// Cross-compilation target triple (default: host).
    pub target: Option<String>,
}

/// Result of parsing arguments.
pub enum ParseOutcome {
    Run(Cli),
    Help,
}

/// Parse CLI arguments (without argv[0]).
pub fn parse(args: &[String]) -> Result<ParseOutcome, String> {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        return Ok(ParseOutcome::Help);
    }
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut mode: Option<Mode> = None;
    // 优化档位：1 = 无，2 = 高性价比（默认），3 = 完全优化。
    let mut opt_level: u8 = 2;
    let mut target: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-rust" => set_mode(&mut mode, Mode::Rust)?,
            "-llvm" => set_mode(&mut mode, Mode::Llvm)?,
            "-wasm" => set_mode(&mut mode, Mode::Wasm)?,
            "-errors" | "errors" => set_mode(&mut mode, Mode::Errors)?,
            "-fmt" | "fmt" => set_mode(&mut mode, Mode::Fmt)?,
            "-o1" => opt_level = 1,
            "-o2" => opt_level = 2,
            "-o3" => opt_level = 3,
            "--target" => {
                i += 1;
                match args.get(i) {
                    Some(t) => target = Some(t.clone()),
                    None => return Err(zeroc_i18n::tr!("missing triple after '--target'")),
                }
            }
            "-o" => {
                i += 1;
                match args.get(i) {
                    Some(path) => output = Some(PathBuf::from(path)),
                    None => return Err(zeroc_i18n::tr!("missing path after '-o'")),
                }
            }
            "-h" | "--help" => return Ok(ParseOutcome::Help),
            other if input.is_none() => input = Some(PathBuf::from(other)),
            other => return Err(zeroc_i18n::tr!("unexpected argument '{}'", other = other)),
        }
        i += 1;
    }
    let input = input.ok_or_else(|| zeroc_i18n::tr!("missing input file"))?;
    Ok(ParseOutcome::Run(Cli {
        input,
        output,
        mode: mode.unwrap_or(Mode::Native),
        opt_level,
        target,
    }))
}

fn set_mode(slot: &mut Option<Mode>, m: Mode) -> Result<(), String> {
    match slot {
        Some(prev) if *prev != m => Err(zeroc_i18n::tr!(
            "choose one of -rust / -llvm / -wasm / -errors / fmt (not both)"
        )),
        _ => {
            *slot = Some(m);
            Ok(())
        }
    }
}
