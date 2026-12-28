//! Environment variable parsing helpers.

/// Parse a boolean flag: `true`, `1`, `yes`, and `on` (case-insensitive).
pub fn parse_bool(value: &str) -> bool {
    matches!(value.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "on")
}

/// Read a boolean environment variable, returning `default` when unset.
pub fn env_bool(name: &str, default: bool) -> bool {
    std::env::var(name).map_or(default, |value| parse_bool(&value))
}

/// Environment changes for tests. Tests that share a variable must serialize with a lock.
#[cfg(test)]
pub mod test_env {
    use std::ffi::OsStr;

    /// Set an environment variable from a test.
    #[allow(unsafe_code)]
    pub fn set_var(name: &str, value: impl AsRef<OsStr>) {
        // SAFETY: test-only, and the tests read the environment through std, which
        // synchronizes with this write.
        unsafe { std::env::set_var(name, value) }
    }

    /// Remove an environment variable from a test.
    #[allow(unsafe_code)]
    pub fn remove_var(name: &str) {
        // SAFETY: see `set_var`.
        unsafe { std::env::remove_var(name) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, OnceLock};

    fn env_lock() -> &'static Mutex<()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(()))
    }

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
    fn env_bool_uses_default_when_unset_and_parses_when_set() {
        let guard = env_lock().lock();
        assert!(guard.is_ok(), "failed to acquire env mutex");
        let name = "RUSTATIO_TEST_ENV_BOOL";

        test_env::remove_var(name);
        assert!(!env_bool(name, false));
        assert!(env_bool(name, true));

        test_env::set_var(name, "Yes");
        assert!(env_bool(name, false));

        test_env::set_var(name, "off");
        assert!(!env_bool(name, true));

        test_env::remove_var(name);
    }
}
