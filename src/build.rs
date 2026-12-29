//! Build orchestration: LLVM backend (default, via clang) with Rust-backend
//! fallback, plus the `-rust` / `-llvm` / `-wasm` output modes.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{SystemTime, UNIX_EPOCH};

use zeroc_driver as driver;
use zeroc_import as import;
use zeroc_llvm as llvm;

use crate::commands::render_error;

/// Selected target triple: explicit `--target`, or the host triple.
fn effective_target<'a>(target: Option<&'a str>) -> &'a str {
    match target {
        Some(t) => t,
        None => driver::host_target(),
    }
}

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
pub fn emit_llvm(input: &Path, output: Option<&Path>, target: Option<&str>) -> ExitCode {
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
    let eff_target = effective_target(target);
    let module = match driver::emit_llvm_for(&analysis, Some(eff_target)) {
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
pub fn build_native(
    input: &Path,
    output: Option<&Path>,
    opt: u8,
    target: Option<&str>,
) -> ExitCode {
    // `--target wasm32-*` routes to the WebAssembly pipeline.
    if let Some(t) = target {
        if t.starts_with("wasm32") {
            return build_wasm(input, output, opt, Some(t));
        }
    }
    let analysis = match analyze_or_fail(input) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let host = driver::host_target();
    let eff_target = target.unwrap_or(host);
    let stem = input.file_stem().and_then(|s| s.to_str()).unwrap_or("out");
    let exe_path = match output {
        Some(p) => p.to_path_buf(),
        None => {
            let ext = exe_suffix_for(eff_target);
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
        match driver::emit_llvm_for(&analysis, Some(eff_target)) {
            Ok(module) => {
                let ll_path = PathBuf::from(format!("{stem}.ll"));
                if let Err(e) = std::fs::write(&ll_path, &module.ir) {
                    eprintln!("error: cannot write '{}': {e}", ll_path.display());
                    return ExitCode::FAILURE;
                }
                println!("✓ generated {}", ll_path.display());
                match build_with_clang(&ll_path, &exe_path, opt, Some(eff_target)) {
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
        build_with_cargo(&rust_path, &exe_path, opt, &deps, target)
    } else {
        build_with_rustc(&rust_path, &exe_path, opt, target)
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

/// Optimization flag for clang.
fn clang_opt_flag(opt: u8) -> &'static str {
    match opt {
        1 => "-O0",
        3 => "-O3",
        _ => "-O2",
    }
}

/// Whether the target uses Mach-O (where dead stripping uses `-dead_strip`).
fn is_apple_target(target: &str) -> bool {
    target.contains("apple") || target.contains("darwin") || target.contains("macos")
}

/// Linker flag that discards unreferenced function/data sections. This keeps
/// unrelated runtime helpers (file/process/network strings, etc.) out of small
/// programs, reducing binary size and heuristic antivirus noise.
fn linker_gc_flag(target: &str) -> &'static str {
    if target.contains("msvc") {
        "-Wl,/OPT:REF"
    } else if is_apple_target(target) {
        "-Wl,-dead_strip"
    } else {
        "-Wl,--gc-sections"
    }
}

/// FNV-1a 64-bit hash used to key the cached runtime object.
fn fnv1a(parts: &[&[u8]]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for &b in *part {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

/// Locate the `rust-lld` linker bundled with the active Rust toolchain.
fn find_rust_lld() -> Option<PathBuf> {
    let out = Command::new("rustc")
        .arg("--print")
        .arg("sysroot")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let sysroot = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let host = driver::host_target();
    let name = if cfg!(windows) {
        "rust-lld.exe"
    } else {
        "rust-lld"
    };
    let p = PathBuf::from(sysroot)
        .join("lib")
        .join("rustlib")
        .join(host)
        .join("bin")
        .join(name);
    if p.is_file() {
        Some(p)
    } else {
        None
    }
}

/// Add cross-target flags (`--target`, optional `ZERO_SYSROOT`) to a clang
/// command.
fn clang_target_args(cmd: &mut Command, target: Option<&str>) {
    if let Some(t) = target {
        cmd.arg(format!("--target={t}"));
    }
    if let Ok(sysroot) = std::env::var("ZERO_SYSROOT") {
        if !sysroot.is_empty() {
            cmd.arg(format!("--sysroot={sysroot}"));
        }
    }
}

/// Compile an LLVM IR file to a native executable with `clang`, linking the
/// C runtime. Prefers LTO (so LLVM can inline runtime helpers such as
/// `zero_int` / `zero_bool` into generated code) and falls back to a plain
/// link when the toolchain cannot do LTO. The compiler binary can be
/// overridden with `ZERO_CLANG` or `CLANG`.
fn build_with_clang(
    ll_path: &Path,
    exe_path: &Path,
    opt: u8,
    target: Option<&str>,
) -> Result<(), String> {
    // -o1 is the fast-build tier: skip LTO entirely.
    if opt <= 1 {
        return link_llvm(ll_path, exe_path, opt, target, false);
    }
    match link_llvm(ll_path, exe_path, opt, target, true) {
        Ok(()) => Ok(()),
        Err(lto_err) => link_llvm(ll_path, exe_path, opt, target, false)
            .map_err(|e| format!("{e} (LTO attempt: {lto_err})")),
    }
}

/// Compile the cached C runtime object (with or without LTO) and link the
/// LLVM module against it.
fn link_llvm(
    ll_path: &Path,
    exe_path: &Path,
    opt: u8,
    target: Option<&str>,
    lto: bool,
) -> Result<(), String> {
    let clang = std::env::var("ZERO_CLANG")
        .or_else(|_| std::env::var("CLANG"))
        .unwrap_or_else(|_| "clang".to_string());
    let opt_flag = clang_opt_flag(opt);
    let effective = target.unwrap_or(driver::host_target());

    // 1) Runtime object: cached per runtime source / target / opt / clang / LTO.
    let cache_dir = std::env::temp_dir().join("zero-llvm-cache");
    std::fs::create_dir_all(&cache_dir)
        .map_err(|e| format!("cannot create '{}': {e}", cache_dir.display()))?;
    let key = fnv1a(&[
        llvm::RUNTIME_C.as_bytes(),
        target.unwrap_or("host").as_bytes(),
        opt_flag.as_bytes(),
        clang.as_bytes(),
        if lto { b"lto" } else { b"no-lto" },
        b"gc-sections-v1",
    ]);
    let obj_ext = if cfg!(windows) { "obj" } else { "o" };
    let rt_obj = cache_dir.join(format!("runtime-{key:016x}.{obj_ext}"));
    if !rt_obj.is_file() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let stamp = format!("{}-{nanos}", std::process::id());
        let rt_src = cache_dir.join(format!("runtime-{stamp}.c"));
        let rt_tmp = cache_dir.join(format!("runtime-{stamp}.{obj_ext}"));
        std::fs::write(&rt_src, llvm::RUNTIME_C)
            .map_err(|e| format!("cannot write runtime: {e}"))?;
        let mut cc = Command::new(&clang);
        clang_target_args(&mut cc, target);
        cc.arg(opt_flag);
        if !is_apple_target(effective) {
            cc.arg("-ffunction-sections").arg("-fdata-sections");
        }
        if lto {
            cc.arg("-flto").arg("-DZERO_LTO");
        }
        cc.arg("-c").arg(&rt_src).arg("-o").arg(&rt_tmp);
        let output = cc
            .output()
            .map_err(|e| format!("cannot run '{clang}': {e}"))?;
        let _ = std::fs::remove_file(&rt_src);
        if !output.status.success() {
            let _ = std::fs::remove_file(&rt_tmp);
            let detail = String::from_utf8_lossy(&output.stderr);
            return Err(format!(
                "clang failed to compile the C runtime ({}): {}",
                output.status,
                detail.trim()
            ));
        }
        // Rename into place; tolerate another `zero` process winning the race.
        if std::fs::rename(&rt_tmp, &rt_obj).is_err() && !rt_obj.is_file() {
            let _ = std::fs::remove_file(&rt_tmp);
            return Err("cannot store cached runtime object".to_string());
        }
    }

    // 2) Compile the LLVM module and link it with the runtime object.
    let mut cmd = Command::new(&clang);
    clang_target_args(&mut cmd, target);
    cmd.arg(opt_flag);
    if lto {
        cmd.arg("-flto").arg("-fuse-ld=lld");
    }
    cmd.arg("-Wno-override-module")
        .arg(ll_path)
        .arg(&rt_obj)
        .arg(linker_gc_flag(effective))
        .arg("-o")
        .arg(exe_path);
    #[cfg(not(windows))]
    cmd.arg("-lm");
    let output = cmd
        .output()
        .map_err(|e| format!("cannot run '{clang}': {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "clang exited with {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// `-wasm`: generate Rust, compile it to WebAssembly, and emit the
/// `<stem>.js` runtime glue (console + net HTTP bridge).
pub fn build_wasm(input: &Path, output: Option<&Path>, opt: u8, target: Option<&str>) -> ExitCode {
    let wasm_target = target.unwrap_or("wasm32-unknown-unknown");
    if !wasm_target.starts_with("wasm32") {
        eprintln!("error: -wasm / --target expects a wasm32 target, got '{wasm_target}'");
        return ExitCode::FAILURE;
    }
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
    cmd.arg(&rust_path).arg("--target").arg(wasm_target);
    cmd.args(rustc_opt_flags(opt));
    cmd.arg("-o").arg(&wasm_path);
    let status = cmd
        .status()
        .map_err(|e| e.to_string())
        .and_then(|s| Ok(s.success()));
    match status {
        Ok(true) => {
            println!("✓ built {}", wasm_path.display());
            if wasm_target == "wasm32-unknown-unknown" {
                emit_wasm_glue(&wasm_path);
            }
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("error: wasm build failed (hint: `rustup target add {wasm_target}`)");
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
    target: Option<&str>,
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
    if let Some(t) = target {
        cmd.arg("--target").arg(t);
    }
    let status = cmd.status().map_err(|e| format!("cannot run cargo: {e}"))?;
    if !status.success() {
        return Err(format!("cargo failed to build '{}'", rust_path.display()));
    }

    let suffix = exe_suffix_for(effective_target(target));
    let bin = if suffix.is_empty() {
        format!("{stem}_app")
    } else {
        format!("{stem}_app.{suffix}")
    };
    let exe = match target {
        Some(t) => parent
            .join(".zeroc_target")
            .join(t)
            .join(profile)
            .join(&bin),
        None => parent.join(".zeroc_target").join(profile).join(&bin),
    };
    std::fs::copy(&exe, exe_path).map_err(|e| format!("cannot copy built exe: {e}"))?;
    Ok(())
}

/// Compile a generated `.rs` file with `rustc`. The first attempt uses the
/// default linker; if that fails (e.g. no MSVC `link.exe` or a cross target),
/// it retries with the `rust-lld` linker bundled with the Rust toolchain
/// (and `link-self-contained=yes` for cross targets such as musl).
fn build_with_rustc(
    rust_path: &Path,
    exe_path: &Path,
    opt: u8,
    target: Option<&str>,
) -> Result<(), String> {
    if run_rustc(rust_path, exe_path, opt, target, None, false)? {
        return Ok(());
    }
    eprintln!("note: rustc failed with the default linker, retrying with the bundled rust-lld...");
    if let Some(lld) = find_rust_lld() {
        let lld = lld.display().to_string();
        if run_rustc(rust_path, exe_path, opt, target, Some(&lld), false)? {
            return Ok(());
        }
        if run_rustc(rust_path, exe_path, opt, target, Some(&lld), true)? {
            return Ok(());
        }
    }
    Err(format!("rustc failed to build '{}'", rust_path.display()))
}

/// Run `rustc` once with the given linker options.
fn run_rustc(
    rust_path: &Path,
    exe_path: &Path,
    opt: u8,
    target: Option<&str>,
    linker: Option<&str>,
    self_contained: bool,
) -> Result<bool, String> {
    let mut cmd = Command::new("rustc");
    cmd.arg(rust_path).arg("-o").arg(exe_path);
    if let Some(t) = target {
        cmd.arg("--target").arg(t);
    }
    cmd.args(rustc_opt_flags(opt));
    if let Some(l) = linker {
        cmd.arg("-C").arg(format!("linker={l}"));
    }
    if self_contained {
        cmd.arg("-C").arg("link-self-contained=yes");
    }
    let status = cmd.status().map_err(|e| format!("cannot run rustc: {e}"))?;
    Ok(status.success())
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

/// Executable suffix for a target triple (`"exe"` for Windows targets).
fn exe_suffix_for(target: &str) -> &'static str {
    if target.contains("windows") {
        "exe"
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::linker_gc_flag;

    #[test]
    fn linker_gc_flags_cover_target_families() {
        assert_eq!(linker_gc_flag("x86_64-pc-windows-msvc"), "-Wl,/OPT:REF");
        assert_eq!(linker_gc_flag("aarch64-apple-darwin"), "-Wl,-dead_strip");
        assert_eq!(
            linker_gc_flag("x86_64-unknown-linux-gnu"),
            "-Wl,--gc-sections"
        );
    }
}
