//! Shared `--lang` / `--set-lang` command-line preprocessing.

/// Language action extracted from argv before normal CLI parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliLanguage {
    None,
    /// Per-invocation override; does not modify persisted settings.
    Override(String),
    /// Persist the choice and exit after printing confirmation.
    Set(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliLanguageError {
    MissingValue(String),
    BothFlags,
}

/// Remove `--lang <value>` / `--set-lang <value>` (also `--flag=value`) from
/// `args`, returning the selected action. The last occurrence of a flag wins.
pub fn take_cli_language(args: &mut Vec<String>) -> Result<CliLanguage, CliLanguageError> {
    let mut override_value: Option<String> = None;
    let mut set_value: Option<String> = None;
    let mut kept = Vec::with_capacity(args.len());
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--lang" || arg == "--set-lang" {
            let flag = arg.clone();
            i += 1;
            let Some(value) = args.get(i).cloned() else {
                return Err(CliLanguageError::MissingValue(flag));
            };
            if value.is_empty() || value == "--" {
                return Err(CliLanguageError::MissingValue(flag));
            }
            if flag == "--lang" {
                override_value = Some(value);
            } else {
                set_value = Some(value);
            }
        } else if let Some(value) = arg.strip_prefix("--lang=") {
            if value.is_empty() {
                return Err(CliLanguageError::MissingValue("--lang".to_string()));
            }
            override_value = Some(value.to_string());
        } else if let Some(value) = arg.strip_prefix("--set-lang=") {
            if value.is_empty() {
                return Err(CliLanguageError::MissingValue("--set-lang".to_string()));
            }
            set_value = Some(value.to_string());
        } else {
            kept.push(arg.clone());
        }
        i += 1;
    }
    if override_value.is_some() && set_value.is_some() {
        return Err(CliLanguageError::BothFlags);
    }
    *args = kept;
    Ok(if let Some(v) = set_value {
        CliLanguage::Set(v)
    } else if let Some(v) = override_value {
        CliLanguage::Override(v)
    } else {
        CliLanguage::None
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_and_removes_language_flags() {
        let mut args = vec![
            "input.zero".into(),
            "--lang".into(),
            "zh-CN".into(),
            "-o".into(),
            "out.exe".into(),
        ];
        assert_eq!(
            take_cli_language(&mut args),
            Ok(CliLanguage::Override("zh-CN".into()))
        );
        assert_eq!(args, vec!["input.zero", "-o", "out.exe"]);
    }

    #[test]
    fn supports_equals_form_and_detects_conflicts() {
        let mut args = vec!["--lang=en".into(), "--set-lang=zh-CN".into()];
        assert_eq!(
            take_cli_language(&mut args),
            Err(CliLanguageError::BothFlags)
        );
    }
}
