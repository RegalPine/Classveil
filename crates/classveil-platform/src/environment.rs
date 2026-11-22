//! Controlled environment access (WF-008 section 9).
//!
//! Domain and Engine never read environment variables directly. Callers
//! request only the variables they explicitly need (e.g. XDG overrides);
//! the full environment is never exported to logs.

/// Read-only environment capability.
pub trait Environment {
    /// Read a single variable; missing or non-UTF-8 values yield `None`.
    fn get(&self, key: &str) -> Option<String>;
}

/// Standard-library backed implementation.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemEnvironment;

impl Environment for SystemEnvironment {
    fn get(&self, key: &str) -> Option<String> {
        std::env::var(key).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_variable_is_none() {
        let env = SystemEnvironment;
        assert!(env.get("CLASSVEIL_DEFINITELY_MISSING_VARIABLE").is_none());
    }

    #[test]
    fn reads_process_variable() {
        // PATH exists on all supported platforms.
        let env = SystemEnvironment;
        assert!(env.get("PATH").is_some());
    }
}
