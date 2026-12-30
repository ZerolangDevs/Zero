//! Lightweight localization support for the Zero toolchain.
//!
//! Language resolution order (highest priority first):
//! 1. explicit CLI override (`--lang`),
//! 2. `ZERO_LANG` environment variable,
//! 3. persisted user setting (`language = "..."`),
//! 4. operating-system locale,
//! 5. English fallback.

mod catalog;
mod cli;
mod locale;
mod settings;

use std::sync::atomic::{AtomicU8, Ordering};

pub use cli::{take_cli_language, CliLanguage, CliLanguageError};
pub use locale::{LanguageSetting, Locale};
pub use settings::{config_path, read_language_setting, save_language_setting};

static CURRENT: AtomicU8 = AtomicU8::new(Locale::En as u8);

/// Current process locale. Defaults to English until [`init`] is called by a
/// binary; library tests therefore remain deterministic.
pub fn current() -> Locale {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Locale::ZhCn,
        _ => Locale::En,
    }
}

/// Force the current process locale.
pub fn set_current(locale: Locale) {
    CURRENT.store(locale as u8, Ordering::Relaxed);
}

/// Resolve and install the active locale.
///
/// An invalid explicit override returns `Err(())`; invalid environment or
/// settings values are ignored and fall through to the next source.
pub fn init(cli_override: Option<&str>) -> Result<Locale, ()> {
    let locale = resolve(cli_override)?;
    set_current(locale);
    Ok(locale)
}

/// Resolve the locale without mutating process state.
pub fn resolve(cli_override: Option<&str>) -> Result<Locale, ()> {
    if let Some(value) = cli_override {
        return resolve_explicit(value).ok_or(());
    }
    if let Ok(value) = std::env::var("ZERO_LANG") {
        if let Some(locale) = resolve_explicit(&value) {
            return Ok(locale);
        }
    }
    if let Some(value) = read_language_setting() {
        if let Some(locale) = resolve_explicit(&value) {
            return Ok(locale);
        }
    }
    Ok(system_locale())
}

/// Parse one language value (`en`, `zh-CN`, `system`, `auto`, ...).
pub fn parse_language_setting(value: &str) -> Option<LanguageSetting> {
    let trimmed = value.trim();
    if trimmed.eq_ignore_ascii_case("system") || trimmed.eq_ignore_ascii_case("auto") {
        return Some(LanguageSetting::System);
    }
    Locale::from_tag(trimmed).map(LanguageSetting::Locale)
}

fn resolve_explicit(value: &str) -> Option<Locale> {
    match parse_language_setting(value)? {
        LanguageSetting::System => Some(system_locale()),
        LanguageSetting::Locale(locale) => Some(locale),
    }
}

/// Locale reported by the operating system, mapped to a supported catalog.
pub fn system_locale() -> Locale {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"] {
        if let Ok(value) = std::env::var(key) {
            if let Some(locale) = Locale::from_tag(&value) {
                return locale;
            }
        }
    }
    if let Some(tag) = platform_locale_tag() {
        if let Some(locale) = Locale::from_tag(&tag) {
            return locale;
        }
    }
    Locale::En
}

#[cfg(windows)]
fn platform_locale_tag() -> Option<String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultLocaleName(locale_name: *mut u16, cch_locale_name: i32) -> i32;
    }

    let mut buf = [0u16; 85];
    let len = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    if len > 1 {
        Some(String::from_utf16_lossy(&buf[..(len - 1) as usize]))
    } else {
        None
    }
}

#[cfg(not(windows))]
fn platform_locale_tag() -> Option<String> {
    None
}

/// Translate an already-formatted English message using the current locale.
pub fn localize(message: &str) -> String {
    localize_with(current(), message)
}

/// Translate using an explicit locale.
pub fn localize_with(locale: Locale, message: &str) -> String {
    if locale == Locale::En {
        return message.to_string();
    }
    for &(en, zh) in catalog::MESSAGES {
        if let Some(localized) = match_template(en, zh, message) {
            return localized;
        }
    }
    message.to_string()
}

fn match_template(en: &str, zh: &str, message: &str) -> Option<String> {
    if en == message {
        return Some(zh.to_string());
    }
    if !en.contains("{}") {
        return None;
    }
    let en_parts: Vec<&str> = en.split("{}").collect();
    if !message.starts_with(en_parts[0]) {
        return None;
    }
    let mut rest = &message[en_parts[0].len()..];
    let mut captures = Vec::with_capacity(en_parts.len() - 1);
    for (index, part) in en_parts.iter().enumerate().skip(1) {
        if index + 1 == en_parts.len() {
            if !rest.ends_with(part) {
                return None;
            }
            captures.push(&rest[..rest.len() - part.len()]);
            rest = "";
        } else {
            let pos = rest.find(part)?;
            captures.push(&rest[..pos]);
            rest = &rest[pos + part.len()..];
        }
    }
    let zh_parts: Vec<&str> = zh.split("{}").collect();
    if zh_parts.len() != captures.len() + 1 {
        return None;
    }
    let mut out = String::new();
    for (index, part) in zh_parts.iter().enumerate() {
        out.push_str(part);
        if index < captures.len() {
            out.push_str(captures[index]);
        }
    }
    Some(out)
}

/// Replace simple `{name}` placeholders in a template in one pass.
pub fn format_named(template: &str, args: &[(&str, String)]) -> String {
    let mut out = String::new();
    let mut rest = template;
    let mut positional = 0usize;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            out.push_str(&rest[open..]);
            return out;
        };
        let key = &after[..close];
        let value = if key.is_empty() {
            let found = args.get(positional).map(|(_, value)| value);
            positional += usize::from(found.is_some());
            found
        } else {
            args.iter().find(|(name, _)| *name == key).map(|(_, v)| v)
        };
        if let Some(value) = value {
            out.push_str(value);
            rest = &after[close + 1..];
        } else {
            out.push('{');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// Localized message builder with named placeholders.
#[macro_export]
macro_rules! tr {
    ($template:literal) => {
        $crate::localize($template)
    };
    ($template:literal, $($name:ident = $value:expr),+ $(,)?) => {{
        let __zeroc_i18n_args = [$( (stringify!($name), format!("{}", &$value)) ),+];
        let __zeroc_i18n_text = $crate::format_named($template, &__zeroc_i18n_args);
        $crate::localize(&__zeroc_i18n_text)
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_locale_tags() {
        assert_eq!(Locale::from_tag("en_US.UTF-8"), Some(Locale::En));
        assert_eq!(Locale::from_tag("zh-CN"), Some(Locale::ZhCn));
        assert_eq!(Locale::from_tag("zh_Hans_CN"), Some(Locale::ZhCn));
        assert_eq!(Locale::from_tag("fr-FR"), None);
    }

    #[test]
    fn translates_fixed_and_dynamic_messages() {
        assert_eq!(
            localize_with(Locale::ZhCn, "unterminated string literal"),
            "字符串字面量未结束"
        );
        assert_eq!(
            localize_with(Locale::ZhCn, "unknown variable 'answer'"),
            "未知变量 'answer'"
        );
        assert_eq!(
            localize_with(Locale::ZhCn, "cannot read 'a.zero': denied"),
            "无法读取 'a.zero': denied"
        );
    }

    #[test]
    fn replaces_named_placeholders_once_without_rescanning() {
        let args = [
            ("path", "{value}".to_string()),
            ("value", "bar".to_string()),
        ];
        assert_eq!(
            format_named("path={path}, value={value}", &args),
            "path={value}, value=bar"
        );
        assert_eq!(
            format_named("first={}, second={}", &args),
            "first={value}, second=bar"
        );
    }

    #[test]
    fn catalog_placeholder_counts_match() {
        for (en, zh) in catalog::MESSAGES {
            assert_eq!(
                en.matches("{}").count(),
                zh.matches("{}").count(),
                "placeholder mismatch for {en:?} -> {zh:?}"
            );
        }
    }

    #[test]
    fn catalog_has_no_duplicate_keys() {
        let mut seen = std::collections::HashSet::new();
        for (en, _) in catalog::MESSAGES {
            assert!(seen.insert(*en), "duplicate i18n key: {en:?}");
        }
    }
}
