//! parrot — 为主人的猫效劳的玄凤鹦鹉，Zero 第三方库包管理器 啾～
//!
//! 库放在 `third_party/` 目录（从当前目录向上查找，或用 `ZERO_THIRD_PARTY`
//! 环境变量显式指定）。

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use zeroc_i18n as i18n;
use zeroc_i18n::tr;

const USAGE: &str = "\
parrot — a cockatiel serving the cat's owner (Zero third-party package manager)

Usage:
    parrot <command> [args...]

Commands:
    install <source> [name]   Install a library (git URL, or local file/dir)
    uninstall <name>          Remove an installed library
    list                      List installed libraries
    update [name]             Update installed libraries (git pull)
    help                      Show this help

Options:
    --lang <locale>           Override language for this run: en, zh-CN, or system
    --set-lang <locale>       Persist language setting: en, zh-CN, or system

Libraries live in `third_party/`, searched upward from the current directory,
or use ZERO_THIRD_PARTY to specify it explicitly.
";

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let action = match i18n::take_cli_language(&mut args) {
        Ok(action) => action,
        Err(err) => {
            let _ = i18n::init(None);
            let msg = match err {
                i18n::CliLanguageError::MissingValue(flag) => {
                    tr!("option '{}' requires a value", flag = flag)
                }
                i18n::CliLanguageError::BothFlags => {
                    tr!("--lang and --set-lang cannot be used together")
                }
            };
            eprintln!("{}", tr!("error: {}", msg = msg));
            return ExitCode::FAILURE;
        }
    };
    let explicit = match &action {
        i18n::CliLanguage::Override(v) | i18n::CliLanguage::Set(v) => Some(v.as_str()),
        i18n::CliLanguage::None => None,
    };
    if i18n::init(explicit).is_err() {
        let _ = i18n::init(None);
        let msg = tr!(
            "unsupported language '{}' (supported: en, zh-CN, system)",
            value = explicit.unwrap_or("")
        );
        eprintln!("{}", tr!("error: {}", msg = msg));
        return ExitCode::FAILURE;
    }
    if let i18n::CliLanguage::Set(value) = action {
        let canonical = match i18n::parse_language_setting(&value) {
            Some(i18n::LanguageSetting::System) => "system",
            Some(i18n::LanguageSetting::Locale(locale)) => locale.tag(),
            None => value.as_str(),
        };
        return match i18n::save_language_setting(canonical) {
            Ok(path) => {
                println!("{}", tr!("language set to {}", language = canonical));
                println!(
                    "{}",
                    tr!("language setting saved to '{}'", path = path.display())
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                let msg = tr!(
                    "cannot save language setting: {}",
                    error = i18n::localize(&e)
                );
                eprintln!("{}", tr!("error: {}", msg = msg));
                ExitCode::FAILURE
            }
        };
    }
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print!("{}", i18n::localize(USAGE));
        return ExitCode::SUCCESS;
    }
    match args[0].as_str() {
        "install" => cmd_install(&args[1..]),
        "uninstall" | "remove" | "rm" => cmd_uninstall(&args[1..]),
        "list" | "ls" => cmd_list(),
        "update" => cmd_update(&args[1..]),
        other => {
            eprintln!(
                "{}",
                tr!(
                    "Chirp... I don't know command '{}' (・ω・)",
                    command = other
                )
            );
            eprint!("{}", i18n::localize(USAGE));
            ExitCode::FAILURE
        }
    }
}

// ---- install ----

fn cmd_install(args: &[String]) -> ExitCode {
    let Some(source) = args.first() else {
        eprintln!(
            "{}",
            tr!("Chirp... install needs a source (git URL or local path)")
        );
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
        eprintln!(
            "{}",
            tr!(
                "Chirp... cannot create '{}': {}",
                path = install_dir.display(),
                error = e
            )
        );
        return ExitCode::FAILURE;
    }

    let name = match name_override {
        Some(n) => n.to_string(),
        None => infer_lib_name(source),
    };
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\\') {
        eprintln!(
            "{}",
            tr!(
                "Chirp... cannot infer a library name from '{}'",
                source = source
            )
        );
        return ExitCode::FAILURE;
    }

    let target = install_dir.join(&name);
    if target.exists() {
        eprintln!(
            "{}",
            tr!(
                "Chirp... '{}' is already installed",
                path = target.display()
            )
        );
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
                println!(
                    "{}",
                    tr!(
                        "✓ Chirp~ Cockatiel installed {} for the cat's owner (´｡• ᵕ •｡`)",
                        name = name
                    )
                );
                ExitCode::SUCCESS
            }
            Ok(_) => {
                eprintln!(
                    "{}",
                    tr!("Chirp... git clone failed: '{}'", source = source)
                );
                ExitCode::FAILURE
            }
            Err(e) => {
                eprintln!(
                    "{}",
                    tr!("Chirp... cannot run git: {} (is git installed?)", error = e)
                );
                ExitCode::FAILURE
            }
        }
    } else {
        // 本地路径。
        let src = Path::new(source);
        if !src.exists() {
            eprintln!("{}", tr!("Chirp... cannot find '{}'", source = source));
            return ExitCode::FAILURE;
        }
        if src.is_dir() && src.join(".git").is_dir() {
            // 本地 git 仓库：克隆，让 `.git` 保留可用的 origin，update 能 pull。
            let mut cmd = Command::new("git");
            cmd.arg("clone").arg(source).arg(&target);
            match cmd.status() {
                Ok(st) if st.success() => {
                    println!(
                        "{}",
                        tr!(
                            "✓ Chirp~ Cockatiel installed {} for the cat's owner (´｡• ᵕ •｡`)",
                            name = name
                        )
                    );
                    return ExitCode::SUCCESS;
                }
                _ => {
                    eprintln!(
                        "{}",
                        tr!("Chirp... git clone failed: '{}'", source = source)
                    );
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
                    .map_err(|e| tr!("cannot copy '{}': {}", path = src.display(), error = e))
            }
        };
        match result {
            Ok(dst) => {
                println!(
                    "{}",
                    tr!(
                        "✓ Chirp~ Cockatiel installed {} -> {} (´｡• ᵕ •｡`)",
                        name = name,
                        destination = dst.display()
                    )
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!(
                    "{}",
                    tr!("Chirp... install failed: {}", error = i18n::localize(&e))
                );
                ExitCode::FAILURE
            }
        }
    }
}

// ---- uninstall ----

fn cmd_uninstall(args: &[String]) -> ExitCode {
    let Some(name) = args.first() else {
        eprintln!("{}", tr!("Chirp... uninstall needs a library name"));
        return ExitCode::FAILURE;
    };
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let Some(tp) = find_install_dir(&cwd) else {
        eprintln!("{}", tr!("Chirp... cannot find a third_party directory"));
        return ExitCode::FAILURE;
    };
    let target = find_installed(&tp, name);
    let Some(target) = target else {
        eprintln!("{}", tr!("Chirp... '{}' is not installed", name = name));
        return ExitCode::FAILURE;
    };
    let result = if target.is_dir() {
        std::fs::remove_dir_all(&target)
    } else {
        std::fs::remove_file(&target)
    };
    match result {
        Ok(()) => {
            println!(
                "{}",
                tr!(
                    "✓ Chirp~ Cockatiel removed {} for the cat's owner (´｡• ᵕ •｡`)",
                    name = name
                )
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!(
                "{}",
                tr!(
                    "Chirp... cannot remove '{}': {}",
                    path = target.display(),
                    error = e
                )
            );
            ExitCode::FAILURE
        }
    }
}

// ---- list ----

fn cmd_list() -> ExitCode {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let Some(tp) = find_install_dir(&cwd) else {
        println!(
            "{}",
            tr!("Chirp~ the cat's owner has not created third_party yet (・ω・)")
        );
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
        println!(
            "{}",
            tr!(
                "Chirp~ the cat's owner's inventory is empty ({})",
                path = tp.display()
            )
        );
    } else {
        println!(
            "{}",
            tr!(
                "Chirp~ the cat's owner's inventory ({}):",
                path = tp.display()
            )
        );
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
        eprintln!("{}", tr!("Chirp... cannot find a third_party directory"));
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
        eprintln!("{}", tr!("Chirp... '{}' is not installed", name = name));
        return ExitCode::FAILURE;
    };
    if !target.is_dir() || !target.join(".git").is_dir() {
        println!(
            "{}",
            tr!(
                "Chirp~ '{}' was not installed from git; skipping pull",
                name = name
            )
        );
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
        println!(
            "{}",
            tr!(
                "✓ Chirp~ Cockatiel updated {} for the cat's owner (´｡• ᵕ •｡`)",
                name = name
            )
        );
        ExitCode::SUCCESS
    } else {
        eprintln!("{}", tr!("Chirp... git pull failed for '{}'", name = name));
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
    std::fs::create_dir_all(dst)
        .map_err(|e| tr!("cannot create '{}': {}", path = dst.display(), error = e))?;
    for entry in std::fs::read_dir(src)
        .map_err(|e| tr!("cannot read '{}': {}", path = src.display(), error = e))?
    {
        let entry = entry.map_err(|e| e.to_string())?;
        let s = entry.path();
        let d = dst.join(entry.file_name());
        let ty = entry.file_type().map_err(|e| e.to_string())?;
        if ty.is_dir() {
            copy_dir_recursive(&s, &d)?;
        } else {
            std::fs::copy(&s, &d)
                .map_err(|e| tr!("cannot copy '{}': {}", path = s.display(), error = e))?;
        }
    }
    Ok(dst.to_path_buf())
}
