//! Zero compiler CLI entry point.

mod build;
mod cli;
mod commands;

use std::process::ExitCode;
use zeroc_i18n as i18n;
use zeroc_i18n::tr;

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let action = match i18n::take_cli_language(&mut args) {
        Ok(action) => action,
        Err(err) => {
            let _ = i18n::init(None);
            let msg = match err {
                i18n::CliLanguageError::MissingValue(flag) => {
                    tr!("option '{}' requires a value", flag = flag)
                }
                i18n::CliLanguageError::BothFlags => {
                    tr!("--lang and --set-lang cannot be used together")
                }
            };
            eprintln!("{}", tr!("error: {}", msg = msg));
            return ExitCode::FAILURE;
        }
    };
    let explicit = match &action {
        i18n::CliLanguage::Override(v) | i18n::CliLanguage::Set(v) => Some(v.as_str()),
        i18n::CliLanguage::None => None,
    };
    if i18n::init(explicit).is_err() {
        let _ = i18n::init(None);
        let value = explicit.unwrap_or("");
        let msg = tr!(
            "unsupported language '{}' (supported: en, zh-CN, system)",
            value = value
        );
        eprintln!("{}", tr!("error: {}", msg = msg));
        return ExitCode::FAILURE;
    }
    if let i18n::CliLanguage::Set(value) = action {
        let canonical = match i18n::parse_language_setting(&value) {
            Some(i18n::LanguageSetting::System) => "system",
            Some(i18n::LanguageSetting::Locale(locale)) => locale.tag(),
            None => value.as_str(),
        };
        return match i18n::save_language_setting(canonical) {
            Ok(path) => {
                println!("{}", tr!("language set to {}", language = canonical));
                println!(
                    "{}",
                    tr!("language setting saved to '{}'", path = path.display())
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                let msg = tr!(
                    "cannot save language setting: {}",
                    error = i18n::localize(&e)
                );
                eprintln!("{}", tr!("error: {}", msg = msg));
                ExitCode::FAILURE
            }
        };
    }
    match cli::parse(&args) {
        Ok(cli::ParseOutcome::Help) => {
            print!("{}", cli::usage());
            ExitCode::SUCCESS
        }
        Ok(cli::ParseOutcome::Run(c)) => run(c),
        Err(msg) => {
            eprintln!("{}", tr!("error: {}", msg = msg));
            eprint!("{}", cli::usage());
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
