//! Supported locales and locale tags.

/// Compiled-in locales. English is the canonical source language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Locale {
    En = 0,
    ZhCn = 1,
}

impl Locale {
    pub fn tag(self) -> &'static str {
        match self {
            Locale::En => "en",
            Locale::ZhCn => "zh-CN",
        }
    }

    /// Parse an OS / user locale tag. Unknown languages return `None`.
    pub fn from_tag(tag: &str) -> Option<Self> {
        let normalized = tag.trim().to_ascii_lowercase().replace('_', "-");
        if normalized.is_empty() {
            return None;
        }
        if normalized == "c" || normalized.starts_with("c.") || normalized == "posix" {
            return Some(Locale::En);
        }
        if normalized == "en" || normalized.starts_with("en-") {
            return Some(Locale::En);
        }
        if normalized == "zh" || normalized.starts_with("zh-") {
            return Some(Locale::ZhCn);
        }
        None
    }
}

/// Persisted/CLI language choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanguageSetting {
    System,
    Locale(Locale),
}
