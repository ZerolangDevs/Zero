//! Minimal persistent settings file support.
//!
//! The file is TOML-like but parsed with a tiny dependency-free reader:
//! `language = "zh-CN"` (or `"system"`).

use std::path::{Path, PathBuf};

/// Path of the user settings file, or `None` when no home/config directory is
/// available. `ZERO_CONFIG` overrides the location (a full file path, or a
/// directory when it has no extension).
pub fn config_path() -> Option<PathBuf> {
    if let Ok(value) = std::env::var("ZERO_CONFIG") {
        let path = PathBuf::from(value);
        if path.extension().is_some() {
            return Some(path);
        }
        return Some(path.join("settings.toml"));
    }
    #[cfg(windows)]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            if !appdata.is_empty() {
                return Some(PathBuf::from(appdata).join("Zero").join("settings.toml"));
            }
        }
        if let Ok(home) = std::env::var("USERPROFILE") {
            if !home.is_empty() {
                return Some(PathBuf::from(home).join(".zero").join("settings.toml"));
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            if !home.is_empty() {
                return Some(
                    PathBuf::from(home)
                        .join("Library")
                        .join("Application Support")
                        .join("Zero")
                        .join("settings.toml"),
                );
            }
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
            if !xdg.is_empty() {
                return Some(PathBuf::from(xdg).join("zero").join("settings.toml"));
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            if !home.is_empty() {
                return Some(
                    PathBuf::from(home)
                        .join(".config")
                        .join("zero")
                        .join("settings.toml"),
                );
            }
        }
    }
    None
}

/// Read `language = "..."` from user settings.
pub fn read_language_setting() -> Option<String> {
    let path = config_path()?;
    read_language_from(&path)
}

fn read_language_from(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != "language" {
            continue;
        }
        let value = value.trim().trim_matches('"').trim_matches('\'').trim();
        if !value.is_empty() {
            return Some(value.to_string());
        }
    }
    None
}

/// Persist a language value while preserving unrelated settings lines.
/// Returns the settings file path. The caller validates `value` first.
pub fn save_language_setting(value: &str) -> Result<PathBuf, String> {
    let path = config_path().ok_or_else(|| "cannot determine config directory".to_string())?;
    write_language_to(&path, value)?;
    Ok(path)
}

fn write_language_to(path: &Path, value: &str) -> Result<(), String> {
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let mut lines: Vec<String> = existing.lines().map(ToString::to_string).collect();
    let mut replaced = false;
    for line in &mut lines {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            continue;
        }
        if let Some((key, _)) = trimmed.split_once('=') {
            if key.trim() == "language" {
                *line = format!("language = \"{value}\"");
                replaced = true;
            }
        }
    }
    if !replaced {
        lines.push(format!("language = \"{value}\""));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create '{}': {e}", parent.display()))?;
    }
    let mut content = lines.join("\n");
    content.push('\n');
    std::fs::write(path, content).map_err(|e| format!("cannot write '{}': {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_replaces_language_preserving_other_lines() {
        let dir = std::env::temp_dir().join(format!("zeroc_i18n_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.toml");
        std::fs::write(&path, "# comment\nlanguage = \"en\"\nother = 1\n").unwrap();
        assert_eq!(read_language_from(&path).as_deref(), Some("en"));
        write_language_to(&path, "zh-CN").unwrap();
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.contains("language = \"zh-CN\""));
        assert!(content.contains("other = 1"));
        assert_eq!(read_language_from(&path).as_deref(), Some("zh-CN"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
