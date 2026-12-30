//! End-to-end list and Timsort tests.

use std::path::{Path, PathBuf};
use std::process::Command;

fn tool_available(name: &str) -> bool {
    Command::new(name).arg("--version").output().is_ok()
}

fn normalize(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

fn exe_name(dir: &Path, stem: &str) -> PathBuf {
    if cfg!(windows) {
        dir.join(format!("{stem}.exe"))
    } else {
        dir.join(stem)
    }
}

const EXPECTED_LIST_OUTPUT: &str = concat!(
    "2 3 4 5 12 |nil\n",
    "deep|top|nil\n",
    "apple apple banana pear zoo \n",
    "1|300|842746758\n",
    "30|2|20\n",
    "[0, -0, 0]\n",
    "[[...]]\n",
    "1|129|257\n",
    "0|128\n",
    "[nil, false, true, 1, 2, \"a\", \"b\"]\n",
    "0|nil\n"
);

#[test]
fn list_and_timsort_example_llvm_output() {
    if !tool_available("clang") {
        eprintln!("clang unavailable; skipping list LLVM test");
        return;
    }

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let src_path = root.join("bootstrap").join("examples").join("lists.zero");
    let dir = std::env::temp_dir().join(format!("zeroc_list_llvm_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let analysis = zeroc_driver::analyze(&src_path).expect("analyze lists example");
    let ll_path = dir.join("lists.ll");
    let module = zeroc_driver::emit_llvm(&analysis).expect("LLVM backend must compile lists");
    std::fs::write(&ll_path, &module.ir).unwrap();
    let runtime = dir.join("runtime.c");
    std::fs::write(&runtime, zeroc_llvm::RUNTIME_C).unwrap();
    let llvm_exe = exe_name(&dir, "lists_llvm");
    let mut clang = Command::new("clang");
    clang
        .arg("-O1")
        .arg("-Wno-override-module")
        .arg(&ll_path)
        .arg(&runtime)
        .arg("-o")
        .arg(&llvm_exe);
    if !cfg!(windows) {
        clang.arg("-lm");
    }
    let out = clang.output().expect("run clang");
    assert!(
        out.status.success(),
        "clang failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let run = Command::new(&llvm_exe).output().expect("run LLVM binary");
    assert!(
        run.status.success(),
        "LLVM binary failed:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(normalize(&run.stdout), EXPECTED_LIST_OUTPUT);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Windows endpoint security commonly quarantines freshly generated unsigned
/// rustc executables in `%TEMP%`. Keep full Rust-backend execution coverage on
/// Unix CI, while Windows validates the Rust backend through source/codegen
/// unit tests and runs only the native LLVM example above.
#[cfg(not(windows))]
#[test]
fn list_and_timsort_example_rust_backend_output() {
    if !tool_available("rustc") {
        eprintln!("rustc unavailable; skipping list Rust-backend test");
        return;
    }

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let src_path = root.join("bootstrap").join("examples").join("lists.zero");
    let dir = std::env::temp_dir().join(format!("zeroc_list_rust_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let analysis = zeroc_driver::analyze(&src_path).expect("analyze lists example");
    let rust_src = dir.join("lists.rs");
    std::fs::write(&rust_src, zeroc_driver::emit_rust(&analysis)).unwrap();
    let rust_exe = dir.join("lists_rust");
    let out = Command::new("rustc")
        .arg("-C")
        .arg("opt-level=2")
        .arg("-C")
        .arg("strip=symbols")
        .arg(&rust_src)
        .arg("-o")
        .arg(&rust_exe)
        .output()
        .expect("run rustc");
    assert!(
        out.status.success(),
        "rustc failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let run = Command::new(&rust_exe).output().expect("run Rust binary");
    assert!(
        run.status.success(),
        "Rust binary failed:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(normalize(&run.stdout), EXPECTED_LIST_OUTPUT);
    let _ = std::fs::remove_dir_all(&dir);
}
