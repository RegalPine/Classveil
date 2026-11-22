//! Structured diagnostics (JRX-M1-008 §11–14).
//!
//! Non-fatal findings and validation results are structured data, never log
//! strings. Codes follow the frozen `CV-VAL-*` table from JRX-M1-008 §14.2;
//! fatal parse failures use `CV-ENG-*` via
//! [`crate::classfile::error::ClassParseError`].

use serde::Serialize;

/// Stable validation diagnostic codes (JRX-M1-008 §14.2).
pub mod codes {
    /// Invalid binary region.
    pub const VAL_BIN_001: &str = "CV-VAL-BIN-001";
    /// Length mismatch.
    pub const VAL_BIN_002: &str = "CV-VAL-BIN-002";
    /// Offset overflow.
    pub const VAL_BIN_003: &str = "CV-VAL-BIN-003";
    /// Invalid constant pool index.
    pub const VAL_CP_001: &str = "CV-VAL-CP-001";
    /// Invalid constant pool entry type.
    pub const VAL_CP_002: &str = "CV-VAL-CP-002";
    /// Invalid constant pool reference.
    pub const VAL_CP_003: &str = "CV-VAL-CP-003";
    /// Invalid bootstrap method reference.
    pub const VAL_CP_004: &str = "CV-VAL-CP-004";
    /// Invalid this_class.
    pub const VAL_CLS_001: &str = "CV-VAL-CLS-001";
    /// Invalid super_class.
    pub const VAL_CLS_002: &str = "CV-VAL-CLS-002";
    /// Invalid interface reference.
    pub const VAL_CLS_003: &str = "CV-VAL-CLS-003";
    /// Invalid access flags.
    pub const VAL_CLS_004: &str = "CV-VAL-CLS-004";
    /// Invalid field name.
    pub const VAL_FLD_001: &str = "CV-VAL-FLD-001";
    /// Invalid field descriptor.
    pub const VAL_FLD_002: &str = "CV-VAL-FLD-002";
    /// Invalid method descriptor.
    pub const VAL_MTH_001: &str = "CV-VAL-MTH-001";
    /// Invalid Code attribute presence.
    pub const VAL_MTH_002: &str = "CV-VAL-MTH-002";
    /// Invalid attribute owner.
    pub const VAL_ATT_001: &str = "CV-VAL-ATT-001";
    /// Duplicate attribute.
    pub const VAL_ATT_002: &str = "CV-VAL-ATT-002";
    /// Invalid attribute version.
    pub const VAL_ATT_003: &str = "CV-VAL-ATT-003";
    /// Invalid code structure.
    pub const VAL_CODE_001: &str = "CV-VAL-CODE-001";
    /// Invalid instruction boundary.
    pub const VAL_CODE_002: &str = "CV-VAL-CODE-002";
    /// Invalid branch target.
    pub const VAL_CODE_003: &str = "CV-VAL-CODE-003";
    /// Invalid exception table.
    pub const VAL_CODE_004: &str = "CV-VAL-CODE-004";
    /// Unsupported class version.
    pub const VAL_VER_001: &str = "CV-VAL-VER-001";
    /// Invalid version/feature combination.
    pub const VAL_VER_002: &str = "CV-VAL-VER-002";
}

/// Diagnostic severity levels (JRX-M1-008 §11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum DiagnosticSeverity {
    /// Structure cannot be trusted at all.
    Fatal,
    /// A format constraint is violated.
    Error,
    /// Suspicious but safely representable content.
    Warning,
    /// Informational note.
    Info,
    /// Low-priority hint.
    Hint,
}

/// One structured finding with location context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClassDiagnostic {
    /// Severity of the finding.
    pub severity: DiagnosticSeverity,
    /// Stable diagnostic code (`CV-VAL-*` or `CV-ENG-*`).
    pub code: String,
    /// Human-readable description.
    pub message: String,
    /// Absolute class file byte offset, when known.
    pub byte_offset: Option<u64>,
    /// Offset within a Code attribute byte array, when applicable.
    pub code_offset: Option<u32>,
    /// Structure context (owner, attribute name, method, ...).
    pub context: Option<String>,
}

impl ClassDiagnostic {
    /// Creates a diagnostic with code and message.
    pub fn new(
        severity: DiagnosticSeverity,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            severity,
            code: code.into(),
            message: message.into(),
            byte_offset: None,
            code_offset: None,
            context: None,
        }
    }

    /// Attaches an absolute file offset.
    #[must_use]
    pub fn with_byte_offset(mut self, offset: u64) -> Self {
        self.byte_offset = Some(offset);
        self
    }

    /// Attaches a Code attribute relative offset.
    #[must_use]
    pub fn with_code_offset(mut self, offset: u32) -> Self {
        self.code_offset = Some(offset);
        self
    }

    /// Attaches a structure context label.
    #[must_use]
    pub fn with_context(mut self, context: impl Into<String>) -> Self {
        self.context = Some(context.into());
        self
    }

    /// Whether this finding is Fatal or Error severity.
    pub fn is_error(&self) -> bool {
        matches!(
            self.severity,
            DiagnosticSeverity::Fatal | DiagnosticSeverity::Error
        )
    }
}

/// Collects diagnostics during parsing and validation.
#[derive(Debug, Default)]
pub struct DiagnosticCollector {
    diagnostics: Vec<ClassDiagnostic>,
}

impl DiagnosticCollector {
    /// Creates an empty collector.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a finding.
    pub fn push(&mut self, diagnostic: ClassDiagnostic) {
        self.diagnostics.push(diagnostic);
    }

    /// Appends findings from another source, preserving order.
    pub fn extend(&mut self, diagnostics: impl IntoIterator<Item = ClassDiagnostic>) {
        self.diagnostics.extend(diagnostics);
    }

    /// Records an Error-severity finding.
    pub fn error(&mut self, code: &str, message: impl Into<String>) {
        self.push(ClassDiagnostic::new(
            DiagnosticSeverity::Error,
            code,
            message,
        ));
    }

    /// Records a Warning-severity finding.
    pub fn warning(&mut self, code: &str, message: impl Into<String>) {
        self.push(ClassDiagnostic::new(
            DiagnosticSeverity::Warning,
            code,
            message,
        ));
    }

    /// Records an Info-severity finding.
    pub fn info(&mut self, code: &str, message: impl Into<String>) {
        self.push(ClassDiagnostic::new(
            DiagnosticSeverity::Info,
            code,
            message,
        ));
    }

    /// Whether any Fatal/Error finding was recorded.
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(ClassDiagnostic::is_error)
    }

    /// Whether any Warning finding was recorded.
    pub fn has_warnings(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Warning)
    }

    /// Number of recorded findings.
    pub fn len(&self) -> usize {
        self.diagnostics.len()
    }

    /// Whether no findings were recorded.
    pub fn is_empty(&self) -> bool {
        self.diagnostics.is_empty()
    }

    /// Iterates over recorded findings in emission order.
    pub fn iter(&self) -> impl Iterator<Item = &ClassDiagnostic> {
        self.diagnostics.iter()
    }

    /// Consumes the collector, returning findings in emission order.
    pub fn into_inner(self) -> Vec<ClassDiagnostic> {
        self.diagnostics
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collector_tracks_severities() {
        let mut collector = DiagnosticCollector::new();
        assert!(collector.is_empty());
        collector.warning(codes::VAL_VER_002, "preview features enabled");
        assert!(collector.has_warnings());
        assert!(!collector.has_errors());
        collector.error(codes::VAL_CP_001, "index out of range");
        assert!(collector.has_errors());
        assert_eq!(collector.len(), 2);
    }

    #[test]
    fn diagnostic_builder_attaches_location() {
        let diagnostic = ClassDiagnostic::new(
            DiagnosticSeverity::Error,
            codes::VAL_CODE_003,
            "branch target outside code",
        )
        .with_byte_offset(0x128)
        .with_code_offset(12)
        .with_context("MethodInfo / Code");
        assert_eq!(diagnostic.byte_offset, Some(0x128));
        assert_eq!(diagnostic.code_offset, Some(12));
        assert_eq!(diagnostic.context.as_deref(), Some("MethodInfo / Code"));
        assert!(diagnostic.is_error());
    }

    #[test]
    fn severity_ordering_puts_fatal_first() {
        assert!(DiagnosticSeverity::Fatal < DiagnosticSeverity::Error);
        assert!(DiagnosticSeverity::Error < DiagnosticSeverity::Warning);
        assert!(DiagnosticSeverity::Warning < DiagnosticSeverity::Info);
        assert!(DiagnosticSeverity::Info < DiagnosticSeverity::Hint);
    }

    #[test]
    fn codes_match_frozen_table() {
        assert_eq!(codes::VAL_BIN_001, "CV-VAL-BIN-001");
        assert_eq!(codes::VAL_CP_004, "CV-VAL-CP-004");
        assert_eq!(codes::VAL_MTH_002, "CV-VAL-MTH-002");
        assert_eq!(codes::VAL_ATT_003, "CV-VAL-ATT-003");
        assert_eq!(codes::VAL_CODE_004, "CV-VAL-CODE-004");
        assert_eq!(codes::VAL_VER_002, "CV-VAL-VER-002");
    }

    #[test]
    fn emission_order_is_preserved() {
        let mut collector = DiagnosticCollector::new();
        collector.info(codes::VAL_VER_002, "first");
        collector.warning(codes::VAL_ATT_003, "second");
        let all = collector.into_inner();
        assert_eq!(all[0].message, "first");
        assert_eq!(all[1].message, "second");
    }
}
