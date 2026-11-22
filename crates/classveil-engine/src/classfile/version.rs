//! Class file version model and support policy (JRX-M1-003).
//!
//! Version recognition is separated from version support. The frozen
//! Classveil V1 policy (see `docs/engineering/class-version-support.md`):
//!
//! - Recognized majors: 45–70 (Java 1.1 – Java 26 mapping table).
//! - Fully supported majors: 45–69 (Java 1.1 – Java 25).
//! - Major >= 56 requires minor 0 or 65535; 65535 marks preview features.
//! - Major 45–55 accepts any minor value, preserved losslessly.
//! - Unknown or out-of-range versions are rejected, never coerced.

use serde::Serialize;

use super::diagnostics::{ClassDiagnostic, DiagnosticCollector, DiagnosticSeverity, codes};
use super::error::ClassParseError;

/// Lowest recognized major version (Java 1.1).
pub const MINIMUM_RECOGNIZED_MAJOR: u16 = 45;
/// Highest recognized major version (Java 26).
pub const MAXIMUM_RECOGNIZED_MAJOR: u16 = 70;
/// Lowest fully supported major version.
pub const MINIMUM_SUPPORTED_MAJOR: u16 = 45;
/// Highest fully supported major version (Java 25).
pub const MAXIMUM_SUPPORTED_MAJOR: u16 = 69;
/// Minor version marking preview features (major >= 56).
pub const PREVIEW_MINOR_VERSION: u16 = 65_535;

/// Raw class file version, preserved without lossy conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct ClassFileVersion {
    /// Minor version as read from the header.
    pub minor: u16,
    /// Major version as read from the header.
    pub major: u16,
}

impl ClassFileVersion {
    /// Creates a version from raw header fields.
    pub const fn new(major: u16, minor: u16) -> Self {
        Self { minor, major }
    }

    /// Whether this version marks preview features.
    pub const fn is_preview(&self) -> bool {
        self.major >= 56 && self.minor == PREVIEW_MINOR_VERSION
    }

    /// The Java release for this major version, when recognized.
    pub fn java_release(&self) -> Option<JavaRelease> {
        JavaRelease::from_major(self.major)
    }
}

/// A Java release identified by its class file major version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct JavaRelease {
    /// Class file major version of the release.
    pub major: u16,
}

impl JavaRelease {
    /// Maps a major version to a release within the recognized table.
    pub fn from_major(major: u16) -> Option<Self> {
        if (MINIMUM_RECOGNIZED_MAJOR..=MAXIMUM_RECOGNIZED_MAJOR).contains(&major) {
            Some(Self { major })
        } else {
            None
        }
    }

    /// Release number (Java 5+ numbering; 1 for the Java 1.x era).
    pub fn number(&self) -> u16 {
        self.major - 44
    }

    /// Display name such as "1.1", "8" or "25".
    pub fn name(&self) -> String {
        let number = self.number();
        if self.major <= 48 {
            format!("1.{number}")
        } else {
            number.to_string()
        }
    }
}

/// Class file variant derived from version and structure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ClassFileVariant {
    /// Ordinary class file.
    Normal,
    /// Preview-feature class file (minor 65535).
    Preview,
    /// Module declaration (`module-info`).
    ModuleInfo,
}

/// Version support level (JRX-M1-003 §6.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VersionSupportStatus {
    /// Version is within the fully supported range.
    Supported,
    /// Version is recognized but only partially supported.
    PartiallySupported,
    /// Version header can be recognized but structures are not supported.
    RecognizedOnly,
    /// Version is outside the recognized range.
    Unsupported,
}

/// Result of version resolution for one parse (immutable afterwards).
#[derive(Debug, Clone, Serialize)]
pub struct VersionAssessment {
    /// Raw version from the header.
    pub version: ClassFileVersion,
    /// Mapped Java release, when recognized.
    pub release: Option<JavaRelease>,
    /// Variant derived from the version (module detection happens later).
    pub variant: ClassFileVariant,
    /// Support status under the frozen V1 policy.
    pub support: VersionSupportStatus,
}

/// Resolves a version against the frozen support policy.
///
/// Preview versions parse with a Warning diagnostic. Invalid minor versions
/// and unsupported majors are fatal errors; unknown versions are never
/// coerced into the newest supported rule set (M1-ADR-030/031).
pub fn assess_version(
    version: ClassFileVersion,
    collector: &mut DiagnosticCollector,
) -> Result<VersionAssessment, ClassParseError> {
    let release = version.java_release();
    let support = if (MINIMUM_SUPPORTED_MAJOR..=MAXIMUM_SUPPORTED_MAJOR).contains(&version.major) {
        VersionSupportStatus::Supported
    } else if release.is_some() {
        VersionSupportStatus::RecognizedOnly
    } else {
        VersionSupportStatus::Unsupported
    };

    if support != VersionSupportStatus::Supported {
        return Err(ClassParseError::UnsupportedVersion {
            major: version.major,
            minor: version.minor,
        });
    }

    if version.major >= 56 && version.minor != 0 && version.minor != PREVIEW_MINOR_VERSION {
        return Err(ClassParseError::InvalidMinorVersion {
            major: version.major,
            minor: version.minor,
        });
    }

    let variant = if version.is_preview() {
        collector.push(
            ClassDiagnostic::new(
                DiagnosticSeverity::Warning,
                codes::VAL_VER_002,
                format!(
                    "Class file uses preview features (version {}.{})",
                    version.major, version.minor
                ),
            )
            .with_byte_offset(4),
        );
        ClassFileVariant::Preview
    } else {
        ClassFileVariant::Normal
    };

    Ok(VersionAssessment {
        version,
        release,
        variant,
        support,
    })
}

/// Minimum major version for a constant pool tag, when version-gated.
///
/// Tags without a gate are valid in all supported versions.
pub fn constant_tag_minimum_major(tag: u8) -> Option<u16> {
    match tag {
        // MethodHandle, MethodType, InvokeDynamic: Java 7+.
        15 | 16 | 18 => Some(51),
        // Module, Package: Java 9+.
        19 | 20 => Some(53),
        // Dynamic: Java 11+.
        17 => Some(55),
        _ => None,
    }
}

/// Minimum major version for a standard attribute, when version-gated.
pub fn attribute_minimum_major(name: &str) -> Option<u16> {
    match name {
        // Java 5 (49): generics, annotations, enums.
        "Signature"
        | "RuntimeVisibleAnnotations"
        | "RuntimeInvisibleAnnotations"
        | "RuntimeVisibleParameterAnnotations"
        | "RuntimeInvisibleParameterAnnotations"
        | "AnnotationDefault"
        | "LocalVariableTypeTable"
        | "EnclosingMethod" => Some(49),
        // Java 6 (50): StackMapTable.
        "StackMapTable" => Some(50),
        // Java 7 (51): invokedynamic support.
        "BootstrapMethods" => Some(51),
        // Java 8 (52): method parameters, type annotations.
        "MethodParameters"
        | "RuntimeVisibleTypeAnnotations"
        | "RuntimeInvisibleTypeAnnotations" => Some(52),
        // Java 9 (53): modules.
        "Module" | "ModulePackages" | "ModuleMainClass" => Some(53),
        // Java 11 (55): nestmates.
        "NestHost" | "NestMembers" => Some(55),
        // Java 16 (60): records.
        "Record" => Some(60),
        // Java 17 (61): sealed classes.
        "PermittedSubclasses" => Some(61),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assess(major: u16, minor: u16) -> Result<VersionAssessment, ClassParseError> {
        assess_version(
            ClassFileVersion::new(major, minor),
            &mut DiagnosticCollector::new(),
        )
    }

    #[test]
    fn supported_versions_resolve_releases() {
        for (major, name) in [
            (45, "1.1"),
            (48, "1.4"),
            (52, "8"),
            (55, "11"),
            (61, "17"),
            (65, "21"),
            (69, "25"),
        ] {
            let assessment = assess(major, 0).unwrap();
            assert_eq!(assessment.support, VersionSupportStatus::Supported);
            assert_eq!(assessment.release.unwrap().name(), name);
            assert_eq!(assessment.variant, ClassFileVariant::Normal);
        }
    }

    #[test]
    fn java_26_is_recognized_but_not_supported() {
        let error = assess(70, 0).unwrap_err();
        assert_eq!(error.code(), "CV-ENG-VER-001");
        assert!(JavaRelease::from_major(70).is_some());
        assert_eq!(JavaRelease::from_major(70).unwrap().name(), "26");
    }

    #[test]
    fn unknown_versions_are_rejected() {
        for major in [0, 44, 71, 100, u16::MAX] {
            let error = assess(major, 0).unwrap_err();
            assert_eq!(error.code(), "CV-ENG-VER-001");
        }
        assert!(JavaRelease::from_major(71).is_none());
    }

    #[test]
    fn modern_majors_require_zero_or_preview_minor() {
        assert!(assess(56, 0).is_ok());
        assert!(assess(65, PREVIEW_MINOR_VERSION).is_ok());
        let error = assess(61, 3).unwrap_err();
        assert_eq!(error.code(), "CV-ENG-VER-002");
        assert!(assess(56, 1).is_err());
    }

    #[test]
    fn legacy_majors_accept_any_minor() {
        assert!(assess(45, 3).is_ok());
        assert!(assess(52, 7).is_ok());
        assert!(assess(55, 65_535).is_ok());
        // Preview marking only applies to major >= 56.
        assert!(!ClassFileVersion::new(55, 65_535).is_preview());
    }

    #[test]
    fn preview_produces_warning_and_variant() {
        let mut collector = DiagnosticCollector::new();
        let assessment = assess_version(
            ClassFileVersion::new(65, PREVIEW_MINOR_VERSION),
            &mut collector,
        )
        .unwrap();
        assert_eq!(assessment.variant, ClassFileVariant::Preview);
        assert!(collector.has_warnings());
        assert!(!collector.has_errors());
        let diagnostic = collector.iter().next().unwrap();
        assert_eq!(diagnostic.code, "CV-VAL-VER-002");
        assert_eq!(diagnostic.byte_offset, Some(4));
    }

    #[test]
    fn constant_tag_version_gates() {
        assert_eq!(constant_tag_minimum_major(1), None);
        assert_eq!(constant_tag_minimum_major(12), None);
        assert_eq!(constant_tag_minimum_major(15), Some(51));
        assert_eq!(constant_tag_minimum_major(16), Some(51));
        assert_eq!(constant_tag_minimum_major(18), Some(51));
        assert_eq!(constant_tag_minimum_major(19), Some(53));
        assert_eq!(constant_tag_minimum_major(20), Some(53));
        assert_eq!(constant_tag_minimum_major(17), Some(55));
    }

    #[test]
    fn attribute_version_gates() {
        assert_eq!(attribute_minimum_major("Code"), None);
        assert_eq!(attribute_minimum_major("Signature"), Some(49));
        assert_eq!(attribute_minimum_major("StackMapTable"), Some(50));
        assert_eq!(attribute_minimum_major("BootstrapMethods"), Some(51));
        assert_eq!(attribute_minimum_major("MethodParameters"), Some(52));
        assert_eq!(attribute_minimum_major("Module"), Some(53));
        assert_eq!(attribute_minimum_major("NestHost"), Some(55));
        assert_eq!(attribute_minimum_major("Record"), Some(60));
        assert_eq!(attribute_minimum_major("PermittedSubclasses"), Some(61));
        assert_eq!(attribute_minimum_major("SomeFutureAttribute"), None);
    }

    #[test]
    fn release_number_formula() {
        assert_eq!(JavaRelease::from_major(52).unwrap().number(), 8);
        assert_eq!(JavaRelease::from_major(69).unwrap().number(), 25);
        assert_eq!(JavaRelease::from_major(45).unwrap().number(), 1);
    }
}
