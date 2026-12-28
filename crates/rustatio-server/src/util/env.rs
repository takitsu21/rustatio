//! Environment variable parsing helpers.

/// Parse a boolean flag: `true`, `1`, `yes`, and `on` (case-insensitive).
pub fn parse_bool(value: &str) -> bool {
    matches!(value.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "on")
}

/// Read an environment variable, returning `None` when unset or not valid Unicode.
pub fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// Parse an optional boolean flag, returning `default` when it is missing.
pub fn bool_or(value: Option<&str>, default: bool) -> bool {
    value.map_or(default, parse_bool)
}

/// Read a boolean environment variable, returning `default` when unset.
pub fn env_bool(name: &str, default: bool) -> bool {
    bool_or(env_var(name).as_deref(), default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_bool_accepts_truthy_values_case_insensitively() {
        for value in ["true", "TRUE", "True", "1", "yes", "YES", "on", "On", " on "] {
            assert!(parse_bool(value), "{value} should be truthy");
        }
    }

    #[test]
    fn parse_bool_rejects_falsy_and_unknown_values() {
        for value in ["false", "FALSE", "0", "no", "off", "", "maybe"] {
            assert!(!parse_bool(value), "{value} should be falsy");
        }
    }

    #[test]
    fn bool_or_uses_default_only_when_missing() {
        assert!(!bool_or(None, false));
        assert!(bool_or(None, true));
        assert!(bool_or(Some("Yes"), false));
        assert!(!bool_or(Some("off"), true));
    }

    #[test]
    fn env_bool_uses_default_when_unset() {
        assert!(!env_bool("RUSTATIO_TEST_UNSET", false));
        assert!(env_bool("RUSTATIO_TEST_UNSET", true));
    }
}
