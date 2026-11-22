//! Platform identity (WF-008 section 4).
//!
//! Compile-target identification only; runtime capability detection lives
//! in [`crate::capability`].

/// Operating system family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperatingSystem {
    /// Microsoft Windows.
    Windows,
    /// Apple macOS.
    MacOS,
    /// Linux.
    Linux,
    /// Any other target.
    Other,
}

/// CPU architecture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Architecture {
    /// 64-bit x86.
    X86_64,
    /// 64-bit ARM.
    Aarch64,
    /// 32-bit x86.
    X86,
    /// Any other architecture.
    Other,
}

/// Identified build platform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformInfo {
    /// Operating system family.
    pub operating_system: OperatingSystem,
    /// CPU architecture.
    pub architecture: Architecture,
}

/// Identify the current compile target.
pub fn current_platform() -> PlatformInfo {
    let operating_system = if cfg!(target_os = "windows") {
        OperatingSystem::Windows
    } else if cfg!(target_os = "macos") {
        OperatingSystem::MacOS
    } else if cfg!(target_os = "linux") {
        OperatingSystem::Linux
    } else {
        OperatingSystem::Other
    };

    let architecture = if cfg!(target_arch = "x86_64") {
        Architecture::X86_64
    } else if cfg!(target_arch = "aarch64") {
        Architecture::Aarch64
    } else if cfg!(target_arch = "x86") {
        Architecture::X86
    } else {
        Architecture::Other
    };

    PlatformInfo {
        operating_system,
        architecture,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_matches_compile_target() {
        let info = current_platform();
        if cfg!(target_os = "macos") {
            assert_eq!(info.operating_system, OperatingSystem::MacOS);
        }
        if cfg!(target_os = "linux") {
            assert_eq!(info.operating_system, OperatingSystem::Linux);
        }
        if cfg!(target_os = "windows") {
            assert_eq!(info.operating_system, OperatingSystem::Windows);
        }
        if cfg!(target_arch = "aarch64") {
            assert_eq!(info.architecture, Architecture::Aarch64);
        }
        if cfg!(target_arch = "x86_64") {
            assert_eq!(info.architecture, Architecture::X86_64);
        }
    }
}
