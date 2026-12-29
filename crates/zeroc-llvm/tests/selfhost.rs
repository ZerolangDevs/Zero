//! End-to-end bootstrap fixpoint test for `bootstrap/compiler.zero`.
//!
//! Stage 1 is built from IR emitted by the Rust-hosted LLVM backend. It
//! compiles its own source to stage-2 IR, which is compiled to stage 2. Stage 2
//! then compiles the same source again; stage-2 and stage-3 IR must match byte
//! for byte.

use std::path::{Path, PathBuf};
use std::process::Command;

use zeroc_import::Loader;

fn compile_ir(ll: &Path, runtime: &Path, exe: &Path) {
    let mut cmd = Command::new("clang");
    cmd.arg("-O1")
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

fn run_compiler(compiler: &Path, input: &Path, output: &Path) {
    let out = Command::new(compiler)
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
    run_compiler(&stage1, &compiler_src, &stage2_ll);
    let stage2_ir = std::fs::read_to_string(&stage2_ll).expect("read stage2 IR");
    let stage2 = dir.join(format!("stage2{suffix}"));
    compile_ir(&stage2_ll, &runtime, &stage2);

    let stage3_ll = dir.join("stage3.ll");
    run_compiler(&stage2, &compiler_src, &stage3_ll);
    let stage3_ir = std::fs::read_to_string(&stage3_ll).expect("read stage3 IR");
    assert_eq!(
        stage2_ir, stage3_ir,
        "stage-2 and stage-3 IR must be identical (bootstrap fixpoint)"
    );

    // Also compile and run the bundled sample with the self-hosted compiler.
    let sample_src = root.join("bootstrap").join("examples").join("hello.zero");
    let sample_ll = dir.join("hello.ll");
    run_compiler(&stage2, &sample_src, &sample_ll);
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

    let _ = std::fs::remove_dir_all(&dir);
}
