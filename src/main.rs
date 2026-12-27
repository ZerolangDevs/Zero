//! Zero compiler CLI entry point.

mod build;
mod cli;
mod commands;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match cli::parse(&args) {
        Ok(cli::ParseOutcome::Help) => {
            print!("{}", cli::USAGE);
            ExitCode::SUCCESS
        }
        Ok(cli::ParseOutcome::Run(c)) => run(c),
        Err(msg) => {
            eprintln!("error: {msg}");
            eprint!("{}", cli::USAGE);
            ExitCode::FAILURE
        }
    }
}

fn run(c: cli::Cli) -> ExitCode {
    match c.mode {
        cli::Mode::Native => build::build_native(
            &c.input,
            c.output.as_deref(),
            c.opt_level,
            c.target.as_deref(),
        ),
        cli::Mode::Rust => build::emit_rust(&c.input, c.output.as_deref()),
        cli::Mode::Llvm => build::emit_llvm(&c.input, c.output.as_deref(), c.target.as_deref()),
        cli::Mode::Wasm => build::build_wasm(
            &c.input,
            c.output.as_deref(),
            c.opt_level,
            c.target.as_deref(),
        ),
        cli::Mode::Errors => commands::run_errors(&c.input),
        cli::Mode::Fmt => commands::run_fmt(&c.input, c.output.as_deref()),
    }
}
