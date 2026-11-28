//! parrot — 为主人的猫效劳的玄凤鹦鹉，Zero 第三方库包管理器 啾～
//!
//! 库放在 `third_party/` 目录（从当前目录向上查找，或用 `ZERO_THIRD_PARTY`
//! 环境变量显式指定）。

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const USAGE: &str = "\
parrot — 为主人的猫效劳的玄凤鹦鹉（Zero 第三方库包管理器）啾～

用法:
    parrot <command> [args...]

命令:
    install <source> [name]   安装一个库（git URL，或本地文件/目录）
    uninstall <name>          移除已安装的库
    list                      列出已安装的库
    update [name]             更新已安装的库（git pull）
    help                      显示本帮助

库存放在 `third_party/`，从当前目录向上查找，
或用 ZERO_THIRD_PARTY 环境变量显式指定。
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 1 || matches!(args[1].as_str(), "-h" | "--help" | "help") {
        print!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match args[1].as_str() {
        "install" => cmd_install(&args[2..]),
        "uninstall" | "remove" | "rm" => cmd_uninstall(&args[2..]),
        "list" | "ls" => cmd_list(),
        "update" => cmd_update(&args[2..]),
        other => {
            eprintln!("啾呜… 不知道命令 '{other}' 啾 (・ω・)");
            eprint!("{USAGE}");
            ExitCode::FAILURE
        }
    }
}

// ---- install ----

fn cmd_install(args: &[String]) -> ExitCode {
    let Some(source) = args.first() else {
        eprintln!("啾呜… install 需要一个来源（git URL 或本地路径）啾");
        return ExitCode::FAILURE;
    };
    let name_override = args.get(1).map(String::as_str);

    // 安装目录：已存在的 third_party/（向上查找），否则 <cwd>/third_party，
    // 按需创建。
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let install_dir = match find_install_dir(&cwd) {
        Some(d) => d,
        None => cwd.join("third_party"),
    };
    if let Err(e) = std::fs::create_dir_all(&install_dir) {
        eprintln!("啾呜… 无法创建 '{}' 啾：{e}", install_dir.display());
        return ExitCode::FAILURE;
    }

    let name = match name_override {
        Some(n) => n.to_string(),
        None => infer_lib_name(source),
    };
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\\') {
        eprintln!("啾呜… 无法从 '{source}' 推断库名啾");
        return ExitCode::FAILURE;
    }

    let target = install_dir.join(&name);
    if target.exists() {
        eprintln!("啾呜… '{}' 已经装过啦啾", target.display());
        return ExitCode::FAILURE;
    }

    if source.starts_with("http://") || source.starts_with("https://") || source.starts_with("git@")
    {
        // Git URL：浅克隆。
        let mut cmd = Command::new("git");
        cmd.arg("clone")
            .arg("--depth")
            .arg("1")
            .arg(source)
            .arg(&target);
        match cmd.status() {
            Ok(st) if st.success() => {
                println!("✓ 啾～ 玄凤鹦鹉为主人的猫装好了 {name} (´｡• ᵕ •｡`)");
                ExitCode::SUCCESS
            }
            Ok(_) => {
                eprintln!("啾呜… git clone 失败了啾：'{source}'");
                ExitCode::FAILURE
            }
            Err(e) => {
                eprintln!("啾呜… 跑不了 git 啾：{e}（装了 git 吗？）");
                ExitCode::FAILURE
            }
        }
    } else {
        // 本地路径。
        let src = Path::new(source);
        if !src.exists() {
            eprintln!("啾呜… 找不到 '{source}' 啾");
            return ExitCode::FAILURE;
        }
        if src.is_dir() && src.join(".git").is_dir() {
            // 本地 git 仓库：克隆，让 `.git` 保留可用的 origin，update 能 pull。
            let mut cmd = Command::new("git");
            cmd.arg("clone").arg(source).arg(&target);
            match cmd.status() {
                Ok(st) if st.success() => {
                    println!("✓ 啾～ 玄凤鹦鹉为主人的猫装好了 {name} (´｡• ᵕ •｡`)");
                    return ExitCode::SUCCESS;
                }
                _ => {
                    eprintln!("啾呜… git clone 失败了啾：'{source}'");
                    return ExitCode::FAILURE;
                }
            }
        }
        let result = if src.is_dir() {
            copy_dir_recursive(src, &target)
        } else {
            let file_name = src.file_name().and_then(|s| s.to_str()).unwrap_or(&name);
            let target_file = if src.extension().is_some() {
                install_dir.join(file_name)
            } else {
                install_dir.join(format!("{file_name}.zh"))
            };
            if let Err(e) = std::fs::create_dir_all(&install_dir) {
                Err(e.to_string())
            } else {
                std::fs::copy(src, &target_file)
                    .map(|_| target_file)
                    .map_err(|e| format!("cannot copy '{}': {e}", src.display()))
            }
        };
        match result {
            Ok(dst) => {
                println!(
                    "✓ 啾～ 玄凤鹦鹉为主人的猫装好了 {name} -> {} (´｡• ᵕ •｡`)",
                    dst.display()
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("啾呜… 安装失败啾：{e}");
                ExitCode::FAILURE
            }
        }
    }
}

// ---- uninstall ----

fn cmd_uninstall(args: &[String]) -> ExitCode {
    let Some(name) = args.first() else {
        eprintln!("啾呜… uninstall 需要一个库名啾");
        return ExitCode::FAILURE;
    };
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let Some(tp) = find_install_dir(&cwd) else {
        eprintln!("啾呜… 没找到 third_party 目录啾");
        return ExitCode::FAILURE;
    };
    let target = find_installed(&tp, name);
    let Some(target) = target else {
        eprintln!("啾呜… '{name}' 还没装过啾");
        return ExitCode::FAILURE;
    };
    let result = if target.is_dir() {
        std::fs::remove_dir_all(&target)
    } else {
        std::fs::remove_file(&target)
    };
    match result {
        Ok(()) => {
            println!("✓ 啾～ 玄凤鹦鹉为主人的猫移除了 {name} (´｡• ᵕ •｡`)");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("啾呜… 移不掉 '{}' 啾：{e}", target.display());
            ExitCode::FAILURE
        }
    }
}

// ---- list ----

fn cmd_list() -> ExitCode {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let Some(tp) = find_install_dir(&cwd) else {
        println!("啾～ 主人猫猫还没建 third_party 目录啾 (・ω・)");
        return ExitCode::SUCCESS;
    };
    let mut libs: Vec<(String, bool)> = Vec::new(); // (name, is_git)
    if let Ok(entries) = std::fs::read_dir(&tp) {
        for entry in entries.flatten() {
            let path = entry.path();
            let file_name = entry.file_name();
            let name = file_name.to_string_lossy().to_string();
            let base = if path.is_dir() {
                Some(name.clone())
            } else {
                Path::new(&name)
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|ext| name.trim_end_matches(&format!(".{ext}")).to_string())
            };
            if let Some(base) = base {
                let is_git = path.join(".git").is_dir();
                libs.push((base, is_git));
            }
        }
    }
    libs.sort_by(|a, b| a.0.cmp(&b.0));
    if libs.is_empty() {
        println!("啾～ 主人猫猫的库存空空的啾 ({})", tp.display());
    } else {
        println!("啾～ 主人猫猫的库存（{}）：", tp.display());
        for (name, is_git) in &libs {
            println!("  {name}{}", if *is_git { "  (git)" } else { "" });
        }
    }
    ExitCode::SUCCESS
}

// ---- update ----

fn cmd_update(args: &[String]) -> ExitCode {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let Some(tp) = find_install_dir(&cwd) else {
        eprintln!("啾呜… 没找到 third_party 目录啾");
        return ExitCode::FAILURE;
    };
    match args.first() {
        Some(name) => update_one(&tp, name),
        None => {
            // 更新所有 git 装的库。
            let mut ok = true;
            if let Ok(entries) = std::fs::read_dir(&tp) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() && path.join(".git").is_dir() {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if update_one(&tp, &name) != ExitCode::SUCCESS {
                            ok = false;
                        }
                    }
                }
            }
            if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

fn update_one(tp: &Path, name: &str) -> ExitCode {
    let Some(target) = find_installed(tp, name) else {
        eprintln!("啾呜… '{name}' 还没装过啾");
        return ExitCode::FAILURE;
    };
    if !target.is_dir() || !target.join(".git").is_dir() {
        println!("啾～ '{name}' 不是 git 装的，拉不了啾（跳过）");
        return ExitCode::SUCCESS;
    }
    let pull = || {
        Command::new("git")
            .current_dir(&target)
            .arg("pull")
            .status()
            .map(|s| s.success())
    };
    // 普通 `git pull` 需要分支跟踪（`git clone <url>` 会设置）；
    // 本地路径克隆可能没有，回退 `git pull origin HEAD`。
    let ok = pull().unwrap_or(false)
        || Command::new("git")
            .current_dir(&target)
            .args(["pull", "origin", "HEAD"])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
    if ok {
        println!("✓ 啾～ 玄凤鹦鹉为主人的猫更新了 {name} (´｡• ᵕ •｡`)");
        ExitCode::SUCCESS
    } else {
        eprintln!("啾呜… 给 '{name}' git pull 失败啾");
        ExitCode::FAILURE
    }
}

// ---- 共享辅助 ----

/// 按名字找已安装的库：目录 `third_party/<name>`，文件
/// `third_party/<name>.zh|zero|rs`，或裸的 `third_party/<name>`。
fn find_installed(tp: &Path, name: &str) -> Option<PathBuf> {
    for ext in ["zh", "zero", "rs"] {
        let f = tp.join(format!("{name}.{ext}"));
        if f.is_file() {
            return Some(f);
        }
    }
    let d = tp.join(name);
    if d.is_dir() || d.is_file() {
        Some(d)
    } else {
        None
    }
}

/// 定位已存在的 `third_party/`：`ZERO_THIRD_PARTY`，或从 `cwd` 向上查找。
/// 不存在时返回 `None`。
fn find_install_dir(cwd: &Path) -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("ZERO_THIRD_PARTY") {
        let p = PathBuf::from(dir);
        if p.is_dir() {
            return Some(p);
        }
    }
    let mut dir = cwd;
    loop {
        let candidate = dir.join("third_party");
        if candidate.is_dir() {
            return Some(candidate);
        }
        match dir.parent() {
            Some(p) => dir = p,
            None => break,
        }
    }
    None
}

/// 从 git URL 或本地路径推断库名。同时处理 `/`（URL、Unix）和 `\`（Windows）。
fn infer_lib_name(source: &str) -> String {
    let trimmed = source.trim_end_matches(['/', '\\']);
    let last = trimmed.rsplit(['/', '\\', ':']).next().unwrap_or(trimmed);
    let base = last.strip_suffix(".git").unwrap_or(last);
    base.to_string()
}

/// 递归拷贝目录树。
fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("cannot create '{}': {e}", dst.display()))?;
    for entry in
        std::fs::read_dir(src).map_err(|e| format!("cannot read '{}': {e}", src.display()))?
    {
        let entry = entry.map_err(|e| e.to_string())?;
        let s = entry.path();
        let d = dst.join(entry.file_name());
        let ty = entry.file_type().map_err(|e| e.to_string())?;
        if ty.is_dir() {
            copy_dir_recursive(&s, &d)?;
        } else {
            std::fs::copy(&s, &d).map_err(|e| format!("cannot copy '{}': {e}", s.display()))?;
        }
    }
    Ok(dst.to_path_buf())
}
