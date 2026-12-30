//! i18n smoke tests for the `parrot` package manager.

use std::process::Command;

fn run_parrot(args: &[&str], lang: Option<&str>) -> std::process::Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_parrot"));
    cmd.args(args);
    match lang {
        Some(v) => cmd.env("ZERO_LANG", v),
        None => cmd.env_remove("ZERO_LANG"),
    };
    cmd.output().expect("run parrot")
}

#[test]
fn parrot_help_and_errors_follow_language() {
    let out = run_parrot(&["--lang", "zh-CN", "--help"], None);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("玄凤鹦鹉"));

    let out = run_parrot(&["--lang", "en", "--help"], None);
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("cockatiel"), "{stdout}");

    let out = run_parrot(&["--lang", "en", "no-such-command"], None);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("I don't know command"));

    let out = run_parrot(&["--lang", "zh-CN", "no-such-command"], None);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("不知道命令"));
}
