//! End-to-end bootstrap fixpoint test for `bootstrap/compiler.zero`.
//!
//! Stage 1 is built from IR emitted by the Rust-hosted LLVM backend. It
//! compiles its own source to stage-2 IR, which is compiled to stage 2. Stage 2
//! then compiles the same source again; stage-2 and stage-3 IR must match byte
//! for byte.

use std::path::{Path, PathBuf};
use std::process::Command;

use zeroc_import::Loader;

/// Drop unreferenced runtime sections so test executables do not carry unused
/// file/process helpers and trigger heuristic antivirus detections.
fn link_gc_flag() -> &'static str {
    if cfg!(all(windows, target_env = "msvc")) {
        "-Wl,/OPT:REF"
    } else if cfg!(target_os = "macos") {
        "-Wl,-dead_strip"
    } else {
        "-Wl,--gc-sections"
    }
}

fn compile_ir(ll: &Path, runtime: &Path, exe: &Path) {
    let mut cmd = Command::new("clang");
    cmd.arg("-O1");
    if !cfg!(target_os = "macos") {
        cmd.arg("-ffunction-sections").arg("-fdata-sections");
    }
    cmd.arg(link_gc_flag())
        .arg("-Wno-override-module")
        .arg(ll)
        .arg(runtime)
        .arg("-o")
        .arg(exe);
    #[cfg(not(windows))]
    cmd.arg("-lm");
    let out = cmd.output().expect("run clang");
    assert!(
        out.status.success(),
        "clang failed for {}:\n{}",
        ll.display(),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn run_compiler(compiler: &Path, input: &Path, output: &Path, zero_std: &Path) {
    let out = Command::new(compiler)
        .env("ZERO_STD", zero_std)
        .arg(input)
        .arg(output)
        .output()
        .expect("run bootstrap compiler");
    assert!(
        out.status.success(),
        "{} failed on {}:\n{}",
        compiler.display(),
        input.display(),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn bootstrap_compiler_reaches_fixpoint() {
    if Command::new("clang").arg("--version").output().is_err() {
        eprintln!("clang not available; skipping self-host fixpoint test");
        return;
    }

    let root: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let compiler_src = root.join("bootstrap").join("compiler.zero");
    let src = std::fs::read_to_string(&compiler_src).expect("read bootstrap/compiler.zero");
    let file = compiler_src.display().to_string();
    let prog = zeroc_parser::parse(&src, &file).expect("parse bootstrap compiler");
    let mut loader = Loader::new(&root);
    loader
        .register_main(&prog, &file)
        .expect("register bootstrap compiler");
    loader
        .load(&prog, &file)
        .expect("load bootstrap compiler imports");
    let stage1_ir = zeroc_llvm::generate(&prog, &loader)
        .expect("LLVM backend must compile the bootstrap compiler")
        .ir;

    let dir = std::env::temp_dir().join(format!("zeroc_selfhost_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let runtime = dir.join("runtime.c");
    std::fs::write(&runtime, zeroc_llvm::RUNTIME_C).unwrap();

    let suffix = if cfg!(windows) { ".exe" } else { "" };

    let stage1_ll = dir.join("stage1.ll");
    std::fs::write(&stage1_ll, &stage1_ir).unwrap();
    let stage1 = dir.join(format!("stage1{suffix}"));
    compile_ir(&stage1_ll, &runtime, &stage1);

    let stage2_ll = dir.join("stage2.ll");
    run_compiler(&stage1, &compiler_src, &stage2_ll, &root.join("std"));
    let stage2_ir = std::fs::read_to_string(&stage2_ll).expect("read stage2 IR");
    let stage2 = dir.join(format!("stage2{suffix}"));
    compile_ir(&stage2_ll, &runtime, &stage2);

    let stage3_ll = dir.join("stage3.ll");
    run_compiler(&stage2, &compiler_src, &stage3_ll, &root.join("std"));
    let stage3_ir = std::fs::read_to_string(&stage3_ll).expect("read stage3 IR");
    assert_eq!(
        stage2_ir, stage3_ir,
        "stage-2 and stage-3 IR must be identical (bootstrap fixpoint)"
    );

    // Also compile and run the bundled sample with the self-hosted compiler.
    let sample_src = root.join("bootstrap").join("examples").join("hello.zero");
    let sample_ll = dir.join("hello.ll");
    run_compiler(&stage2, &sample_src, &sample_ll, &root.join("std"));
    let sample_exe = dir.join(format!("hello{suffix}"));
    compile_ir(&sample_ll, &runtime, &sample_exe);
    let out = Command::new(&sample_exe)
        .output()
        .expect("run hello sample");
    assert!(
        out.status.success(),
        "hello sample failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout)
        .replace("\r\n", "\n")
        .trim()
        .to_string();
    assert_eq!(stdout, "Hello, Zero! sum=45");

    // Compile and run the feature tour (std headers, ranges, each, switch,
    // else_if, floats, const, pathJoin) with the self-hosted compiler.
    let tour_src = root.join("bootstrap").join("examples").join("tour.zero");
    let tour_ll = dir.join("tour.ll");
    run_compiler(&stage2, &tour_src, &tour_ll, &root.join("std"));
    let tour_exe = dir.join(format!("tour{suffix}"));
    compile_ir(&tour_ll, &runtime, &tour_exe);
    let out = Command::new(&tour_exe).output().expect("run tour sample");
    assert!(
        out.status.success(),
        "tour sample failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout)
        .replace("\r\n", "\n")
        .trim()
        .to_string();
    let sep = std::path::MAIN_SEPARATOR;
    assert_eq!(stdout, format!("30 neg 7 6 OK a{sep}b 99"));

    // Relative .zh header loading.
    std::fs::write(
        dir.join("helper.zh"),
        "func triple(x): {\n    return x * 3\n}\n",
    )
    .unwrap();
    let use_src = dir.join("use_helper.zero");
    std::fs::write(
        &use_src,
        "import io\nimport helper\nprint(\"{}\\n\", triple(7))\n",
    )
    .unwrap();
    let use_ll = dir.join("use_helper.ll");
    run_compiler(&stage2, &use_src, &use_ll, &root.join("std"));
    let use_exe = dir.join(format!("use_helper{suffix}"));
    compile_ir(&use_ll, &runtime, &use_exe);
    let out = Command::new(&use_exe).output().expect("run helper program");
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout)
        .replace("\r\n", "\n")
        .trim()
        .to_string();
    assert_eq!(stdout, "21");

    // Const reassignment must be rejected at compile time.
    let bad_src = dir.join("bad_const.zero");
    std::fs::write(&bad_src, "x = 1<const>\nx = 2\n").unwrap();
    let bad = Command::new(&stage2)
        .env("ZERO_STD", root.join("std"))
        .arg(&bad_src)
        .arg(dir.join("bad_const.ll"))
        .output()
        .unwrap();
    assert!(!bad.status.success(), "const reassignment must fail");
    let stderr = String::from_utf8_lossy(&bad.stderr);
    assert!(
        stderr.contains("const"),
        "expected const diagnostic, got: {stderr}"
    );
    assert!(
        stderr.contains(&format!("--> {}:2:1", bad_src.display())),
        "expected file:line:column location, got: {stderr}"
    );
    assert!(
        stderr.contains("   | x = 2") && stderr.contains("   | ^"),
        "expected source snippet and caret, got: {stderr}"
    );

    // Parser diagnostics must also carry file:line:column and a caret.
    let bad_parse_src = dir.join("bad_parse.zero");
    std::fs::write(&bad_parse_src, "import io\nx = = 1\n").unwrap();
    let bad_parse = Command::new(&stage2)
        .env("ZERO_STD", root.join("std"))
        .arg(&bad_parse_src)
        .arg(dir.join("bad_parse.ll"))
        .output()
        .unwrap();
    assert!(!bad_parse.status.success(), "parse error must fail");
    let parse_stderr = String::from_utf8_lossy(&bad_parse.stderr);
    assert!(
        parse_stderr.contains(&format!("--> {}:2:", bad_parse_src.display())),
        "expected parser file:line:column location, got: {parse_stderr}"
    );
    assert!(
        parse_stderr.contains("   | x = = 1") && parse_stderr.contains("^"),
        "expected parser source snippet and caret, got: {parse_stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
