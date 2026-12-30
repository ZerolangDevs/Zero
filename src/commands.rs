//! Non-build commands: static error scanning (`-errors`) and source
//! formatting (`fmt`).

use std::path::Path;
use std::process::ExitCode;

use zeroc_diag as diag;
use zeroc_driver as driver;
use zeroc_fmt as fmt;

use diag::CompileError;

/// Render an error with a source snippet (reads the file on disk).
pub fn render_error(err: &CompileError) -> String {
    let src = std::fs::read_to_string(&err.file).unwrap_or_default();
    diag::render_error(err, &src)
}

/// `-errors`: static error scan only (no build). Collects every syntax and
/// semantic error and prints them as a TOML-style list.
pub fn run_errors(input: &Path) -> ExitCode {
    let res = driver::check(input);
    print_errors_toml(&res.errors, &res.src);
    if res.errors.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Print collected errors as a TOML-style list:
/// ```text
/// errors = ["e1", "e2"]
/// [error.e1]
/// e1.error = "message"
/// e1.scope = [1.1, 1.5]
/// ```
/// `scope` uses `line.column` pairs: the integer part is the 1-based line
/// number, the fractional part is the column (1-based character offset
/// within that line).
fn print_errors_toml(errors: &[CompileError], src: &str) {
    if errors.is_empty() {
        println!("errors = []");
        return;
    }
    let names: Vec<String> = (1..=errors.len()).map(|i| format!("e{i}")).collect();
    let name_list: Vec<String> = names.iter().map(|n| format!("{n:?}")).collect();
    println!("errors = [{}]", name_list.join(", "));
    for (err, name) in errors.iter().zip(&names) {
        let (start_line, start_col) = match err.span {
            Some(s) => diag::line_col(src, s.start),
            None => (0, 0),
        };
        let (end_line, end_col) = match err.span {
            Some(s) => diag::line_col(src, s.end),
            None => (0, 0),
        };
        println!("[error.{name}]");
        println!("{name}.error = {:?}", err.message);
        println!("{name}.scope = [{start_line}.{start_col}, {end_line}.{end_col}]");
    }
}

/// `fmt`: parse and regenerate the source in canonical form. Writes to
/// stdout, or to `-o <output>` when given.
pub fn run_fmt(input: &Path, output: Option<&Path>) -> ExitCode {
    let file = input.display().to_string();
    let src = match std::fs::read_to_string(input) {
        Ok(s) => s,
        Err(e) => {
            let msg = zeroc_i18n::tr!("cannot read '{}': {}", path = input.display(), error = e);
            eprintln!("{}", zeroc_i18n::tr!("error: {}", msg = msg));
            return ExitCode::FAILURE;
        }
    };
    let formatted = match fmt::format(&src, &file) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("{}", render_error(&err));
            return ExitCode::FAILURE;
        }
    };
    match output {
        Some(out) => {
            if let Err(e) = std::fs::write(out, formatted) {
                let msg = zeroc_i18n::tr!("cannot write '{}': {}", path = out.display(), error = e);
                eprintln!("{}", zeroc_i18n::tr!("error: {}", msg = msg));
                return ExitCode::FAILURE;
            }
            println!(
                "{}",
                zeroc_i18n::tr!("✓ formatted {}", path = out.display())
            );
        }
        None => {
            print!("{formatted}");
            if !formatted.ends_with('\n') {
                println!();
            }
        }
    }
    ExitCode::SUCCESS
}
