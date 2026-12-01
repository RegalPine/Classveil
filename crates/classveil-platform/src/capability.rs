//! Storage capability detection (WF-008 section 8).
//!
//! Platform only reports capabilities; decisions (create a directory,
//! limit tasks, prompt the user) belong to upper layers.

use std::path::Path;

/// Detected storage capabilities for a directory.
#[derive(Debug, Clone)]
pub struct StorageCapabilities {
    /// The directory can be listed/read.
    pub readable: bool,
    /// A probe file could be created and removed.
    pub writable: bool,
    /// Free space in bytes when the platform reports it (M0: not detected).
    pub available_bytes: Option<u64>,
}

/// Probe read/write capability of a directory without side effects beyond
/// a transient probe file that is always removed.
pub fn detect_storage_capabilities(path: &Path) -> StorageCapabilities {
    let readable = std::fs::read_dir(path).is_ok();
    let writable = probe_writable(path);
    StorageCapabilities {
        readable,
        writable,
        available_bytes: None,
    }
}

fn probe_writable(path: &Path) -> bool {
    let probe = path.join(format!(".classveil-probe-{}", std::process::id()));
    match std::fs::write(&probe, b"probe") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writable_temp_directory_is_detected() {
        let temp = tempfile::tempdir().expect("temp dir");
        let capabilities = detect_storage_capabilities(temp.path());
        assert!(capabilities.readable);
        assert!(capabilities.writable);
        assert!(capabilities.available_bytes.is_none());
        // Probe file must not remain.
        let entries: Vec<_> = std::fs::read_dir(temp.path())
            .expect("read dir")
            .filter_map(Result::ok)
            .collect();
        assert!(entries.is_empty());
    }

    #[test]
    fn missing_directory_is_not_capable() {
        let temp = tempfile::tempdir().expect("temp dir");
        let missing = temp.path().join("missing");
        let capabilities = detect_storage_capabilities(&missing);
        assert!(!capabilities.readable);
        assert!(!capabilities.writable);
    }
}
