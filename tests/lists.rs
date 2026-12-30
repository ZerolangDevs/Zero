//! End-to-end list and Timsort parity tests across both compiler backends.

use std::path::{Path, PathBuf};
use std::process::Command;

fn tool_available(name: &str) -> bool {
    Command::new(name).arg("--version").output().is_ok()
}

fn normalize(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

/// Windows security software can briefly lock a freshly linked unsigned PE
/// (ERROR_ACCESS_DENIED / SHARING_VIOLATION / LOCK_VIOLATION). This is an
/// environment policy rather than a compiler failure.
fn windows_security_lock(err: &std::io::Error) -> bool {
    cfg!(windows) && matches!(err.raw_os_error(), Some(5 | 32 | 33))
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
fn list_and_timsort_example_matches_on_llvm_and_rust_backends() {
    if !tool_available("clang") || !tool_available("rustc") {
        eprintln!("clang/rustc unavailable; skipping list backend parity test");
        return;
    }

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let src_path = root.join("bootstrap").join("examples").join("lists.zero");
    let dir = std::env::temp_dir().join(format!("zeroc_list_backends_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let analysis = zeroc_driver::analyze(&src_path).expect("analyze lists example");

    // Rust backend
    let rust_src = dir.join("lists.rs");
    std::fs::write(&rust_src, zeroc_driver::emit_rust(&analysis)).unwrap();
    let rust_exe = exe_name(&dir, "lists_rust");
    let out = Command::new("rustc")
        .arg("-O")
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

    // LLVM backend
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

    // On Windows, security software can temporarily hold a freshly linked rustc
    // executable (the generated PE is unsigned). Retry briefly before giving up
    // on executing the Rust binary; the LLVM binary is always checked.
    let mut rust_run = None;
    for attempt in 0..4 {
        match Command::new(&rust_exe).output() {
            Ok(out) => {
                rust_run = Some(out);
                break;
            }
            Err(err) if windows_security_lock(&err) => {
                if attempt == 3 {
                    eprintln!(
                        "note: security software blocked launching the temporary Rust binary ({err}); skipping Rust execution"
                    );
                } else {
                    std::thread::sleep(std::time::Duration::from_millis(350));
                }
            }
            Err(err) => panic!("run Rust binary: {err}"),
        }
    }

    let llvm_out = Command::new(&llvm_exe).output().expect("run LLVM binary");
    assert!(
        llvm_out.status.success(),
        "LLVM binary failed:\n{}",
        String::from_utf8_lossy(&llvm_out.stderr)
    );
    let llvm_text = normalize(&llvm_out.stdout);
    assert_eq!(llvm_text, EXPECTED_LIST_OUTPUT);

    let Some(rust_out) = rust_run else {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    };
    assert!(
        rust_out.status.success(),
        "Rust binary failed:\n{}",
        String::from_utf8_lossy(&rust_out.stderr)
    );
    let rust_text = normalize(&rust_out.stdout);
    assert_eq!(rust_text, llvm_text, "backend outputs must match");
    assert_eq!(rust_text, EXPECTED_LIST_OUTPUT);

    let _ = std::fs::remove_dir_all(&dir);
}
