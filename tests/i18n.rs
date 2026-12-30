//! End-to-end i18n tests for the `zero` CLI.

use std::path::PathBuf;
use std::process::{Command, Output};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("zeroc_i18n_cli_{}_{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_zero(args: &[&str], config: &PathBuf, env_lang: Option<&str>) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_zero"));
    let std_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("std");
    cmd.args(args)
        .env("ZERO_CONFIG", config)
        .env("ZERO_STD", std_dir)
        .current_dir(config.parent().unwrap());
    match env_lang {
        Some(v) => cmd.env("ZERO_LANG", v),
        None => cmd.env_remove("ZERO_LANG"),
    };
    cmd.output().expect("run zero")
}

#[test]
fn cli_language_precedence_and_persisted_setting() {
    let dir = temp_dir("precedence");
    let config = dir.join("settings.toml");
    let src = dir.join("bad.zero");
    let ll = dir.join("bad.ll");
    std::fs::write(&src, "x = 1<const>\nx = 2\n").unwrap();

    let out = run_zero(
        &[
            "--lang",
            "zh-CN",
            src.to_str().unwrap(),
            "-llvm",
            "-o",
            ll.to_str().unwrap(),
        ],
        &config,
        Some("en"),
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        stderr.contains("错误") && stderr.contains("不可变变量"),
        "{stderr}"
    );

    let out = run_zero(&["--set-lang", "zh-CN"], &config, None);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("语言已设置为 zh-CN"));
    assert!(std::fs::read_to_string(&config)
        .unwrap()
        .contains("language = \"zh-CN\""));

    let out = run_zero(
        &[src.to_str().unwrap(), "-llvm", "-o", ll.to_str().unwrap()],
        &config,
        None,
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("不可变变量"));

    let out = run_zero(
        &[src.to_str().unwrap(), "-llvm", "-o", ll.to_str().unwrap()],
        &config,
        Some("en"),
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("cannot assign to immutable variable"),
        "{stderr}"
    );

    let out = run_zero(
        &[
            "--lang",
            "en",
            src.to_str().unwrap(),
            "-llvm",
            "-o",
            ll.to_str().unwrap(),
        ],
        &config,
        Some("zh-CN"),
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot assign to immutable variable"));

    let out = run_zero(&["--lang", "zh-CN", "--help"], &config, None);
    assert!(String::from_utf8_lossy(&out.stdout).contains("Zero 编译器 (zero)"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn errors_toml_contains_localized_diagnostic() {
    let dir = temp_dir("errors");
    let config = dir.join("settings.toml");
    let src = dir.join("escape.zero");
    std::fs::write(&src, "x = \"\\q\"\n").unwrap();
    let out = run_zero(
        &["--lang", "zh-CN", src.to_str().unwrap(), "-errors"],
        &config,
        None,
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("errors = ["), "{stdout}");
    assert!(stdout.contains("未知转义序列"), "{stdout}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn generated_runtime_errors_follow_selected_language() {
    if Command::new("clang").arg("--version").output().is_err() {
        return;
    }
    let dir = temp_dir("runtime");
    let config = dir.join("settings.toml");
    let src = dir.join("runtime_type.zero");
    let exe = dir.join("runtime_type.exe");
    std::fs::write(
        &src,
        "import io\nfunc f(a<int>): a\ny = \"bad\"\nprint(\"{}\\n\", f(y))\n",
    )
    .unwrap();
    let out = run_zero(
        &[
            "--lang",
            "zh-CN",
            src.to_str().unwrap(),
            "-o1",
            "-o",
            exe.to_str().unwrap(),
        ],
        &config,
        None,
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let run = Command::new(&exe).output().expect("run generated program");
    assert!(!run.status.success());
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(stderr.contains("类型错误"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn list_errors_follow_language() {
    let dir = temp_dir("list_errors");
    let config = dir.join("settings.toml");

    let bad_name = dir.join("list_name.zero");
    std::fs::write(&bad_name, "list\n").unwrap();
    let out = run_zero(
        &["--lang", "zh-CN", bad_name.to_str().unwrap(), "-errors"],
        &config,
        None,
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("期望") && stdout.contains("列表名"),
        "{stdout}"
    );

    let bad_const = dir.join("list_const.zero");
    std::fs::write(&bad_const, "xs[0] = 1<const>\n").unwrap();
    let out = run_zero(
        &["--lang", "zh-CN", bad_const.to_str().unwrap(), "-errors"],
        &config,
        None,
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("仅可用于变量赋值"), "{stdout}");
    let _ = std::fs::remove_dir_all(&dir);
}
