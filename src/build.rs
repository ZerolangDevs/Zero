//! Build orchestration: LLVM backend (default, via clang) with Rust-backend
//! fallback, plus the `-rust` / `-llvm` / `-wasm` output modes.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{SystemTime, UNIX_EPOCH};

use zeroc_driver as driver;
use zeroc_import as import;
use zeroc_llvm as llvm;

use crate::commands::render_error;

fn analyze_or_fail(input: &Path) -> Result<driver::Analysis, ExitCode> {
    driver::analyze(input).map_err(|err| {
        eprintln!("{}", render_error(&err));
        ExitCode::FAILURE
    })
}

/// `-rust`: emit Rust source only (stdout, or `-o` file).
pub fn emit_rust(input: &Path, output: Option<&Path>) -> ExitCode {
    let analysis = match analyze_or_fail(input) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let uses_win = analysis.loader.win_imported;
    let uses_net = analysis.loader.net_imported;
    let code = driver::emit_rust(&analysis);
    match output {
        Some(out) => {
            if let Err(e) = std::fs::write(out, &code) {
                eprintln!("error: cannot write '{}': {e}", out.display());
                return ExitCode::FAILURE;
            }
            println!("✓ generated {}", out.display());
            if uses_win {
                eprintln!(
                    "note: this program uses `win`; compile it as a Cargo project with Slint"
                );
            }
            if uses_net {
                eprintln!(
                    "note: this program uses `network`; compile it as a Cargo project with `ureq`"
                );
            }
            ExitCode::SUCCESS
        }
        None => {
            print!("{code}");
            ExitCode::SUCCESS
        }
    }
}

/// `-llvm`: emit LLVM IR only (stdout, or `-o` file).
pub fn emit_llvm(input: &Path, output: Option<&Path>) -> ExitCode {
    let analysis = match analyze_or_fail(input) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let choice = driver::select_backend(&analysis);
    if choice.backend == driver::Backend::Rust {
        eprintln!(
            "error: this program needs the Rust backend ({}); -llvm cannot compile it",
            choice.reason.unwrap_or("Rust-only feature")
        );
        return ExitCode::FAILURE;
    }
    let module = match driver::emit_llvm(&analysis) {
        Ok(m) => m,
        Err(unsupported) => {
            eprintln!("error: LLVM backend cannot compile this program: {unsupported}");
            return ExitCode::FAILURE;
        }
    };
    match output {
        Some(out) => {
            if let Err(e) = std::fs::write(out, &module.ir) {
                eprintln!("error: cannot write '{}': {e}", out.display());
                return ExitCode::FAILURE;
            }
            println!("✓ generated {}", out.display());
            ExitCode::SUCCESS
        }
        None => {
            print!("{}", module.ir);
            ExitCode::SUCCESS
        }
    }
}

/// Default mode: build a native executable. The LLVM backend is tried
/// first; if the program uses Rust-only features (or clang is unavailable),
/// the Rust backend is used as a fallback.
pub fn build_native(input: &Path, output: Option<&Path>, opt: u8) -> ExitCode {
    let analysis = match analyze_or_fail(input) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let stem = input.file_stem().and_then(|s| s.to_str()).unwrap_or("out");
    let exe_path = match output {
        Some(p) => p.to_path_buf(),
        None => {
            let ext = exe_suffix();
            PathBuf::from(if ext.is_empty() {
                stem.to_string()
            } else {
                format!("{stem}.{ext}")
            })
        }
    };

    // 1) Backend routing: LLVM is the primary compiler; the Rust compiler
    //    is used only for Rust-only features (try/catch, io streams,
    //    call_rust/lowlevel, win/network/server).
    let choice = driver::select_backend(&analysis);
    if choice.backend == driver::Backend::Rust {
        if let Some(reason) = choice.reason {
            eprintln!("note: using Rust backend ({reason})");
        }
    } else {
        match driver::emit_llvm(&analysis) {
            Ok(module) => {
                let ll_path = PathBuf::from(format!("{stem}.ll"));
                if let Err(e) = std::fs::write(&ll_path, &module.ir) {
                    eprintln!("error: cannot write '{}': {e}", ll_path.display());
                    return ExitCode::FAILURE;
                }
                println!("✓ generated {}", ll_path.display());
                match build_with_clang(&ll_path, &exe_path, opt) {
                    Ok(()) => {
                        println!("✓ built {}", exe_path.display());
                        return ExitCode::SUCCESS;
                    }
                    Err(e) => {
                        eprintln!("note: LLVM build failed ({e}); falling back to Rust backend");
                    }
                }
            }
            Err(unsupported) => {
                eprintln!(
                    "note: LLVM backend cannot compile this program ({unsupported}); using Rust backend"
                );
            }
        }
    }

    // 2) Rust backend fallback (win / network / call_rust / try / streams...).
    let code = driver::emit_rust(&analysis);
    let rust_path = PathBuf::from(format!("{stem}.rs"));
    if let Err(e) = std::fs::write(&rust_path, &code) {
        eprintln!("error: cannot write '{}': {e}", rust_path.display());
        return ExitCode::FAILURE;
    }
    println!("✓ generated {}", rust_path.display());

    let uses_win = analysis.loader.win_imported;
    let uses_net = analysis.loader.net_imported;
    let result = if uses_win || uses_net {
        // 用到 `win`（Slint）或 `network`（ureq）的程序需要 Cargo 工程。
        let mut deps: Vec<(&str, &str)> = Vec::new();
        if uses_win {
            deps.push((
                "slint",
                "{ version = \"1\", features = [\"backend-winit\", \"renderer-femtovg\"] }",
            ));
        }
        if uses_net {
            deps.push((
                "ureq",
                "{ version = \"=2.10.1\", default-features = false, features = [\"tls\", \"gzip\"] }",
            ));
        }
        build_with_cargo(&rust_path, &exe_path, opt, &deps)
    } else {
        build_with_rustc(&rust_path, &exe_path, opt)
    };
    match result {
        Ok(()) => {
            println!("✓ built {}", exe_path.display());
            ExitCode::SUCCESS
        }
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}

/// Compile an LLVM IR file to a native executable with `clang`, linking the
/// embedded C runtime. The compiler binary can be overridden with
/// `ZERO_CLANG` or `CLANG`.
fn build_with_clang(ll_path: &Path, exe_path: &Path, opt: u8) -> Result<(), String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!("zero-llvm-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&tmp).map_err(|e| format!("cannot create '{}': {e}", tmp.display()))?;
    let rt_path = tmp.join("runtime.c");
    std::fs::write(&rt_path, llvm::RUNTIME_C).map_err(|e| format!("cannot write runtime: {e}"))?;

    let clang = std::env::var("ZERO_CLANG")
        .or_else(|_| std::env::var("CLANG"))
        .unwrap_or_else(|_| "clang".to_string());
    let mut cmd = Command::new(&clang);
    match opt {
        1 => {
            cmd.arg("-O0");
        }
        3 => {
            cmd.arg("-O3");
        }
        _ => {
            cmd.arg("-O2");
        }
    }
    cmd.arg("-Wno-override-module")
        .arg(ll_path)
        .arg(&rt_path)
        .arg("-o")
        .arg(exe_path);
    #[cfg(not(windows))]
    cmd.arg("-lm");
    let status = cmd.status();
    let _ = std::fs::remove_dir_all(&tmp);
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("clang exited with {s}")),
        Err(e) => Err(format!("cannot run '{clang}': {e}")),
    }
}

/// `-wasm`: generate Rust, compile it to WebAssembly, and emit the
/// `<stem>.js` runtime glue (console + net HTTP bridge).
pub fn build_wasm(input: &Path, output: Option<&Path>, opt: u8) -> ExitCode {
    let analysis = match analyze_or_fail(input) {
        Ok(a) => a,
        Err(code) => return code,
    };
    if analysis.loader.win_imported {
        eprintln!("error: -wasm is not supported for `win` (Slint) programs");
        return ExitCode::FAILURE;
    }
    let code = driver::emit_rust(&analysis);
    let stem = input.file_stem().and_then(|s| s.to_str()).unwrap_or("out");
    let rust_path = PathBuf::from(format!("{stem}.rs"));
    if let Err(e) = std::fs::write(&rust_path, &code) {
        eprintln!("error: cannot write '{}': {e}", rust_path.display());
        return ExitCode::FAILURE;
    }
    println!("✓ generated {}", rust_path.display());

    let wasm_path = match output {
        Some(p) => p.to_path_buf(),
        None => PathBuf::from(format!("{stem}.wasm")),
    };
    let mut cmd = Command::new("rustc");
    cmd.arg(&rust_path)
        .arg("--target")
        .arg("wasm32-unknown-unknown");
    cmd.args(rustc_opt_flags(opt));
    cmd.arg("-o").arg(&wasm_path);
    let status = cmd
        .status()
        .map_err(|e| e.to_string())
        .and_then(|s| Ok(s.success()));
    match status {
        Ok(true) => {
            println!("✓ built {}", wasm_path.display());
            emit_wasm_glue(&wasm_path);
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!(
                "error: wasm build failed (hint: `rustup target add wasm32-unknown-unknown`)"
            );
            ExitCode::FAILURE
        }
    }
}

/// Write the `<stem>.js` runtime glue next to the wasm module (console
/// output + `net.*` HTTP via the JS host).
fn emit_wasm_glue(wasm_path: &Path) {
    let template = match import::std_asset("wasm_runtime.js") {
        Ok(t) => t,
        Err(e) => {
            eprintln!("warning: {e}");
            return;
        }
    };
    let stem = wasm_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("out");
    let glue_path = wasm_path.with_extension("js");
    let glue = template.replace("<STEM>", stem);
    if let Err(e) = std::fs::write(&glue_path, glue) {
        eprintln!("warning: cannot write '{}': {e}", glue_path.display());
        return;
    }
    println!("✓ built {} (runtime glue)", glue_path.display());
    println!(
        "note: run with `node {}` or load {} in a browser",
        glue_path.display(),
        wasm_path.display()
    );
}

/// Build a program that needs external crates (`win` -> Slint, `network` ->
/// ureq) as a Cargo project. The generated code is copied into
/// `<stem>_app/src/main.rs`; the built executable is copied to `exe_path`.
fn build_with_cargo(
    rust_path: &Path,
    exe_path: &Path,
    opt: u8,
    deps: &[(&str, &str)],
) -> Result<(), String> {
    let stem = rust_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("out");
    let parent = rust_path.parent().unwrap_or(Path::new("."));
    let app_dir = parent.join(format!("{stem}_app"));

    let main_rs = app_dir.join("src").join("main.rs");
    std::fs::create_dir_all(main_rs.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(app_dir.join(".cargo")).map_err(|e| e.to_string())?;
    std::fs::copy(rust_path, &main_rs).map_err(|e| format!("cannot copy generated code: {e}"))?;

    let deps_toml: Vec<String> = deps
        .iter()
        .map(|(name, spec)| format!("{name} = {spec}"))
        .collect();
    let cargo_toml = format!(
        "[package]\nname = \"{stem}_app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n{}\n\n[[bin]]\nname = \"{stem}_app\"\npath = \"src/main.rs\"\n\n[workspace]\n",
        deps_toml.join("\n")
    );
    std::fs::write(app_dir.join("Cargo.toml"), cargo_toml).map_err(|e| e.to_string())?;
    // 共享 target 目录：同一目录下的多个窗口程序复用已编译的 Slint。
    std::fs::write(
        app_dir.join(".cargo").join("config.toml"),
        "[build]\ntarget-dir = \"../.zeroc_target\"\n",
    )
    .map_err(|e| e.to_string())?;

    let profile = if opt == 1 { "debug" } else { "release" };
    let mut cmd = Command::new("cargo");
    cmd.current_dir(&app_dir).env("SLINT_STYLE", "material");
    if opt == 1 {
        // -o1：无优化，debug 构建。
        cmd.arg("build");
    } else {
        cmd.arg("build").arg("--release");
        cmd.env("CARGO_PROFILE_RELEASE_STRIP", "symbols");
        if opt == 2 {
            // -o2：高性价比 —— thin LTO。
            cmd.env("CARGO_PROFILE_RELEASE_LTO", "thin");
        } else {
            // -o3：完全优化 —— fat LTO + 单 codegen 单元。
            cmd.env("CARGO_PROFILE_RELEASE_LTO", "fat");
            cmd.env("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "1");
            cmd.env("CARGO_PROFILE_RELEASE_OPT_LEVEL", "3");
        }
    }
    let status = cmd.status().map_err(|e| format!("cannot run cargo: {e}"))?;
    if !status.success() {
        return Err(format!("cargo failed to build '{}'", rust_path.display()));
    }

    let bin = if exe_suffix().is_empty() {
        format!("{stem}_app")
    } else {
        format!("{stem}_app.{}", exe_suffix())
    };
    let exe = parent.join(".zeroc_target").join(profile).join(&bin);
    std::fs::copy(&exe, exe_path).map_err(|e| format!("cannot copy built exe: {e}"))?;
    Ok(())
}

/// Compile a generated `.rs` file with `rustc`. The first attempt uses the
/// default linker; if that fails (e.g. no MSVC `link.exe`), it retries with
/// the `rust-lld` linker bundled with the Rust toolchain.
fn build_with_rustc(rust_path: &Path, exe_path: &Path, opt: u8) -> Result<(), String> {
    let run = |use_lld: bool| -> Result<bool, String> {
        let mut cmd = Command::new("rustc");
        cmd.arg(rust_path).arg("-o").arg(exe_path);
        cmd.args(rustc_opt_flags(opt));
        if use_lld {
            cmd.args(["-C", "linker=rust-lld"]);
        }
        let status = cmd.status().map_err(|e| format!("cannot run rustc: {e}"))?;
        Ok(status.success())
    };

    if run(false)? {
        return Ok(());
    }
    eprintln!("note: rustc failed with the default linker, retrying with the bundled rust-lld...");
    if run(true)? {
        return Ok(());
    }
    Err(format!("rustc failed to build '{}'", rust_path.display()))
}

/// rustc 优化参数：1 = 无，2 = 高性价比（默认），3 = 完全（LTO）。
fn rustc_opt_flags(opt: u8) -> Vec<&'static str> {
    match opt {
        1 => Vec::new(),
        3 => vec![
            "-C",
            "opt-level=3",
            "-C",
            "strip=symbols",
            "-C",
            "lto=fat",
            "-C",
            "codegen-units=1",
        ],
        _ => vec!["-C", "opt-level=2", "-C", "strip=symbols"],
    }
}

/// Executable suffix for the current platform ("" on Unix).
fn exe_suffix() -> &'static str {
    if cfg!(windows) {
        "exe"
    } else {
        ""
    }
}
