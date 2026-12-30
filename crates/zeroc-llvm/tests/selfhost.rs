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

    // Lists, multidimensional indexes and Timsort must behave identically
    // when compiled by the self-hosted compiler.
    let lists_src = root.join("bootstrap").join("examples").join("lists.zero");
    let lists_ll = dir.join("lists.ll");
    run_compiler(&stage2, &lists_src, &lists_ll, &root.join("std"));
    let lists_exe = dir.join(format!("lists{suffix}"));
    compile_ir(&lists_ll, &runtime, &lists_exe);
    let out = Command::new(&lists_exe).output().expect("run lists sample");
    assert!(
        out.status.success(),
        "lists sample failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let expected = concat!(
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
        "0|nil"
    );
    assert_eq!(stdout.trim_end(), expected);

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

    // Semantic parity regressions: imports, duplicates, literal types, step zero.
    let invalid = [
        ("no_io.zero", "print(\"x\\n\")\n", "unknown function"),
        (
            "no_boot.zero",
            "x = fileExists(\"nope\")\n",
            "unknown function",
        ),
        (
            "no_control.zero",
            "import io\nif true:\n    print(\"x\\n\")\n",
            "control flow requires",
        ),
        (
            "duplicate.zero",
            "func f(): 1\nfunc f(): 2\nx = 1\n",
            "duplicate function",
        ),
        (
            "typed_arg.zero",
            "func f(x<int>) -> int: x\nf(\"bad\")\n",
            "expects int",
        ),
        (
            "typed_ret.zero",
            "func f() -> int: \"bad\"\nx = 1\n",
            "declared to return int",
        ),
        (
            "step_zero.zero",
            "import control\nfor i in from(0).to(3).step(0):\n    x = 1\n",
            "loop step cannot be zero",
        ),
        ("list_const.zero", "x = 1<const>\nlist x\n", "const"),
        ("list_name.zero", "list\n", "expected list name"),
        ("list_target.zero", "1[0] = 2\n", "must start with"),
    ];
    for (name, src, expected) in invalid {
        let path = dir.join(name);
        std::fs::write(&path, src).unwrap();
        let out = Command::new(&stage2)
            .env("ZERO_STD", root.join("std"))
            .arg(&path)
            .arg(dir.join(format!("{name}.ll")))
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{name} must fail, got: {stderr}");
        assert!(
            stderr.contains(expected),
            "{name}: expected '{expected}', got: {stderr}"
        );
    }

    // Self-hosted diagnostics follow ZERO_LANG too.
    let zh = Command::new(&stage2)
        .env("ZERO_STD", root.join("std"))
        .env("ZERO_LANG", "zh-CN")
        .arg(&bad_src)
        .arg(dir.join("bad_const_zh.ll"))
        .output()
        .unwrap();
    assert!(!zh.status.success());
    let zh_stderr = String::from_utf8_lossy(&zh.stderr);
    assert!(
        zh_stderr.contains("无法给 const 变量 'x' 赋值"),
        "expected localized selfhost diagnostic, got: {zh_stderr}"
    );

    let zh_list = Command::new(&stage2)
        .env("ZERO_STD", root.join("std"))
        .env("ZERO_LANG", "zh-CN")
        .arg(dir.join("list_name.zero"))
        .arg(dir.join("list_name_zh.ll"))
        .output()
        .unwrap();
    assert!(!zh_list.status.success());
    let zh_list_stderr = String::from_utf8_lossy(&zh_list.stderr);
    assert!(
        zh_list_stderr.contains("期望列表名"),
        "expected localized list diagnostic, got: {zh_list_stderr}"
    );

    // Unicode function identifiers and ./ header aliases match the host compiler.
    let unicode_src = dir.join("unicode.zero");
    std::fs::write(
        &unicode_src,
        "import io\nfunc 函数(): 1\nprint(\"{}\\n\", 函数())\n",
    )
    .unwrap();
    let unicode_ll = dir.join("unicode.ll");
    run_compiler(&stage2, &unicode_src, &unicode_ll, &root.join("std"));
    let unicode_exe = dir.join(format!("unicode{suffix}"));
    compile_ir(&unicode_ll, &runtime, &unicode_exe);
    let out = Command::new(&unicode_exe).output().unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1");

    std::fs::write(dir.join("alias_b.zh"), "func triple(x): x * 3\n").unwrap();
    std::fs::write(dir.join("alias_a.zh"), "import alias_b\n").unwrap();
    let alias_src = dir.join("alias_main.zero");
    std::fs::write(
        &alias_src,
        "import io\nimport control\nimport alias_a\nimport \"./alias_b.zh\"\nprint(\"{}\\n\", triple(7))\n",
    )
    .unwrap();
    let alias_ll = dir.join("alias_main.ll");
    run_compiler(&stage2, &alias_src, &alias_ll, &root.join("std"));
    let alias_exe = dir.join(format!("alias_main{suffix}"));
    compile_ir(&alias_ll, &runtime, &alias_exe);
    let out = Command::new(&alias_exe).output().unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "21");

    let _ = std::fs::remove_dir_all(&dir);
}
