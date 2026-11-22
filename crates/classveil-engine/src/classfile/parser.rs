//! Class parser facade (JRX-M1-001 §14, JRX-M1-008 §15).
//!
//! Single public entry point orchestrating the parse pipeline: input budget
//! check, header, version policy, constant pool, structure, attributes,
//! optional bytecode decoding and structural validation. Fatal failures
//! return structured errors; non-fatal findings travel as diagnostics.

use serde::Serialize;

use super::binary::ClassReader;
use super::bytecode::decode_class_bytecode;
use super::constant_pool::parse_constant_pool;
use super::diagnostics::{ClassDiagnostic, DiagnosticCollector, codes};
use super::error::ClassParseError;
use super::header::parse_header;
use super::limits::{AllocationBudget, ParseLimits};
use super::structure::{ClassFile, parse_class_structure};
use super::validation::{ClassValidator, ValidationReport};
use super::version::assess_version;

/// Options controlling one parse (JRX-M1-001 §14.2).
#[derive(Debug, Clone, Serialize)]
pub struct ParseOptions {
    /// Treat structural Error findings as fatal rejection.
    pub strict: bool,
    /// Resource budgets for untrusted input.
    pub limits: ParseLimits,
    /// Keep raw bytes of unknown attributes (metadata is always kept).
    pub preserve_unknown_attributes: bool,
    /// Decode Code attribute instructions; raw bytes are kept regardless.
    pub parse_bytecode: bool,
}

impl Default for ParseOptions {
    fn default() -> Self {
        Self {
            strict: false,
            limits: ParseLimits::default(),
            preserve_unknown_attributes: true,
            parse_bytecode: true,
        }
    }
}

/// Success states of a parse (JRX-M1-001 §4.4).
///
/// `Rejected` and `Unsupported` outcomes are returned as `Err` and never
/// appear here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ParseStatus {
    /// Structure parsed; structural Error findings exist (non-strict mode).
    Parsed,
    /// Structure parsed and validation passed without findings.
    Validated,
    /// Structure parsed and validation passed with Warning findings.
    ParsedWithWarnings,
}

/// Successful parse result: model plus structured diagnostics.
#[derive(Debug, Clone, Serialize)]
pub struct ParsedClass {
    /// The structural class model.
    pub class_file: ClassFile,
    /// Parse and validation findings in emission order.
    pub diagnostics: Vec<ClassDiagnostic>,
    /// Outcome classification.
    pub status: ParseStatus,
}

/// Self-contained class file parser (JRX-M1-001 §14.1).
pub struct ClassParser;

impl ClassParser {
    /// Parses one class file from untrusted bytes.
    pub fn parse(input: &[u8], options: &ParseOptions) -> Result<ParsedClass, ClassParseError> {
        if input.len() as u64 > options.limits.max_class_file_size {
            return Err(ClassParseError::ResourceLimitExceeded {
                resource: "class_file_size".to_string(),
            });
        }
        let mut reader = ClassReader::new(input);
        let header = parse_header(&mut reader)?;
        let mut collector = DiagnosticCollector::new();
        let _assessment = assess_version(header.version, &mut collector)?;

        let mut budget = AllocationBudget::new(options.limits.max_total_allocation);
        let pool = parse_constant_pool(
            &mut reader,
            header.version.major,
            &options.limits,
            &mut budget,
        )?;
        let mut class_file = parse_class_structure(
            &mut reader,
            pool,
            header.version,
            &options.limits,
            &mut budget,
            &mut collector,
        )?;

        if !reader.is_empty() {
            collector.error(
                codes::VAL_BIN_001,
                format!(
                    "{} trailing bytes after class structure",
                    reader.remaining()
                ),
            );
        }

        if options.parse_bytecode {
            decode_class_bytecode(&mut class_file, &options.limits, &mut budget)?;
        }
        if !options.preserve_unknown_attributes {
            strip_unknown_payloads(&mut class_file);
        }

        let report: ValidationReport = ClassValidator::validate(&class_file);
        collector.extend(report.diagnostics);

        let status = if collector.has_errors() {
            if options.strict {
                return Err(ClassParseError::InvalidStructure {
                    reason: format!(
                        "strict mode rejected class with {} structural error(s)",
                        collector.iter().filter(|d| d.is_error()).count()
                    ),
                });
            }
            ParseStatus::Parsed
        } else if collector.has_warnings() {
            ParseStatus::ParsedWithWarnings
        } else {
            ParseStatus::Validated
        };

        Ok(ParsedClass {
            class_file,
            diagnostics: collector.into_inner(),
            status,
        })
    }
}

fn strip_unknown_payloads(class_file: &mut ClassFile) {
    fn strip(attributes: &mut [super::attribute::AttributeInfo]) {
        for attribute in attributes {
            match &mut attribute.kind {
                super::attribute::AttributeKind::Unknown(unknown) => {
                    unknown.raw_info.bytes.clear();
                }
                super::attribute::AttributeKind::Known(super::attribute::KnownAttribute::Code(
                    code,
                )) => {
                    strip(&mut code.attributes);
                }
                super::attribute::AttributeKind::Known(
                    super::attribute::KnownAttribute::Record(record),
                ) => {
                    for component in &mut record.components {
                        strip(&mut component.attributes);
                    }
                }
                _ => {}
            }
        }
    }
    for field in &mut class_file.fields {
        strip(&mut field.attributes);
    }
    for method in &mut class_file.methods {
        strip(&mut method.attributes);
    }
    strip(&mut class_file.attributes);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classfile::attribute::{AttributeKind, KnownAttribute};
    use crate::classfile::structure::{field_flags, method_flags};
    use crate::classfile::testutil::{ClassBuilder, code_payload};
    use crate::classfile::version::ClassFileVersion;

    fn parse(bytes: &[u8]) -> Result<ParsedClass, ClassParseError> {
        ClassParser::parse(bytes, &ParseOptions::default())
    }

    #[test]
    fn minimal_class_validates() {
        let parsed = parse(&ClassBuilder::minimal().build()).unwrap();
        assert_eq!(parsed.status, ParseStatus::Validated);
        assert!(parsed.diagnostics.is_empty());
        assert_eq!(parsed.class_file.class_name(), Some("Test"));
    }

    #[test]
    fn full_featured_class_validates() {
        let mut builder = ClassBuilder::minimal();
        let line_table = builder.utf8("LineNumberTable");
        let source = builder.utf8("Test.java");
        builder.field(
            field_flags::PRIVATE | field_flags::STATIC | field_flags::FINAL,
            "COUNT",
            "I",
            vec![],
        );
        // Code with nested LineNumberTable (start_pc 0 -> line 3)
        let nested = vec![(line_table, vec![0, 1, 0, 0, 0, 3])];
        builder.method(
            method_flags::PUBLIC,
            "<init>",
            "()V",
            vec![(
                "Code".to_string(),
                code_payload(1, 1, &[0xB1], &[], &nested),
            )],
        );
        builder.attribute("SourceFile", source.to_be_bytes().to_vec());
        let parsed = parse(&builder.build()).unwrap();
        assert_eq!(
            parsed.status,
            ParseStatus::Validated,
            "{:?}",
            parsed.diagnostics
        );
        let code = match &parsed.class_file.methods[0].attributes[0].kind {
            AttributeKind::Known(KnownAttribute::Code(code)) => code,
            other => panic!("expected Code: {other:?}"),
        };
        let decoded = code.bytecode.as_ref().expect("bytecode decoded");
        assert_eq!(decoded.instructions.len(), 1);
        assert_eq!(decoded.instructions[0].mnemonic, "return");
        assert!(matches!(
            code.attributes[0].kind,
            AttributeKind::Known(KnownAttribute::LineNumberTable(_))
        ));
    }

    #[test]
    fn parse_bytecode_false_keeps_raw_code() {
        let mut builder = ClassBuilder::minimal();
        builder.method(
            method_flags::PUBLIC,
            "run",
            "()V",
            vec![("Code".to_string(), code_payload(1, 1, &[0xB1], &[], &[]))],
        );
        let options = ParseOptions {
            parse_bytecode: false,
            ..ParseOptions::default()
        };
        let parsed = ClassParser::parse(&builder.build(), &options).unwrap();
        let code = match &parsed.class_file.methods[0].attributes[0].kind {
            AttributeKind::Known(KnownAttribute::Code(code)) => code,
            other => panic!("expected Code: {other:?}"),
        };
        assert!(code.bytecode.is_none());
        assert_eq!(code.code, vec![0xB1]);
    }

    #[test]
    fn bad_magic_is_rejected() {
        let mut bytes = ClassBuilder::minimal().build();
        bytes[3] = 0;
        assert_eq!(parse(&bytes).unwrap_err().code(), "CV-ENG-FMT-001");
    }

    #[test]
    fn unsupported_version_is_rejected() {
        let mut builder = ClassBuilder::minimal();
        builder.major = 70;
        assert_eq!(
            parse(&builder.build()).unwrap_err().code(),
            "CV-ENG-VER-001"
        );
    }

    #[test]
    fn invalid_minor_for_modern_major_is_rejected() {
        let mut builder = ClassBuilder::minimal();
        builder.major = 61;
        builder.minor = 7;
        assert_eq!(
            parse(&builder.build()).unwrap_err().code(),
            "CV-ENG-VER-002"
        );
    }

    #[test]
    fn preview_class_parses_with_warning() {
        let mut builder = ClassBuilder::minimal();
        builder.major = 65;
        builder.minor = 65_535;
        let parsed = parse(&builder.build()).unwrap();
        assert_eq!(parsed.status, ParseStatus::ParsedWithWarnings);
        assert!(
            parsed
                .diagnostics
                .iter()
                .any(|d| d.code == "CV-VAL-VER-002")
        );
        assert_eq!(parsed.class_file.version, ClassFileVersion::new(65, 65_535));
    }

    #[test]
    fn truncated_input_is_rejected_with_offset() {
        let bytes = ClassBuilder::minimal().build();
        let error = parse(&bytes[..bytes.len() - 1]).unwrap_err();
        assert_eq!(error.code(), "CV-ENG-BIN-001");
    }

    #[test]
    fn oversized_input_hits_size_budget() {
        let options = ParseOptions {
            limits: ParseLimits {
                max_class_file_size: 10,
                ..ParseLimits::default()
            },
            ..ParseOptions::default()
        };
        let error = ClassParser::parse(&ClassBuilder::minimal().build(), &options).unwrap_err();
        assert_eq!(error.code(), "CV-ENG-RES-001");
    }

    #[test]
    fn trailing_bytes_are_diagnosed() {
        let mut bytes = ClassBuilder::minimal().build();
        bytes.extend([0xDE, 0xAD]);
        let parsed = parse(&bytes).unwrap();
        assert_eq!(parsed.status, ParseStatus::Parsed);
        assert!(
            parsed
                .diagnostics
                .iter()
                .any(|d| d.code == "CV-VAL-BIN-001")
        );
    }

    #[test]
    fn strict_mode_rejects_structural_errors() {
        let mut builder = ClassBuilder::minimal();
        builder.method(method_flags::PUBLIC, "run", "()V", vec![]); // missing Code
        let bytes = builder.build();
        let lenient = parse(&bytes).unwrap();
        assert_eq!(lenient.status, ParseStatus::Parsed);
        assert!(
            lenient
                .diagnostics
                .iter()
                .any(|d| d.code == "CV-VAL-MTH-002")
        );

        let strict_options = ParseOptions {
            strict: true,
            ..ParseOptions::default()
        };
        let error = ClassParser::parse(&bytes, &strict_options).unwrap_err();
        assert!(error.to_string().contains("strict mode"));
    }

    #[test]
    fn unknown_attribute_preservation_is_configurable() {
        let mut builder = ClassBuilder::minimal();
        builder.attribute("VendorCustom", vec![1, 2, 3, 4]);
        let bytes = builder.build();

        let kept = parse(&bytes).unwrap();
        match &kept.class_file.attributes[0].kind {
            AttributeKind::Unknown(unknown) => {
                assert_eq!(unknown.raw_info.bytes, vec![1, 2, 3, 4]);
            }
            other => panic!("expected unknown: {other:?}"),
        }

        let options = ParseOptions {
            preserve_unknown_attributes: false,
            ..ParseOptions::default()
        };
        let stripped = ClassParser::parse(&bytes, &options).unwrap();
        match &stripped.class_file.attributes[0].kind {
            AttributeKind::Unknown(unknown) => {
                assert!(unknown.raw_info.bytes.is_empty());
            }
            other => panic!("expected unknown: {other:?}"),
        }
        assert_eq!(stripped.class_file.attributes[0].name, "VendorCustom");
        assert_eq!(stripped.class_file.attributes[0].declared_length, 4);
    }

    #[test]
    fn hostile_inputs_never_panic() {
        // Deterministic mutation sweep over a valid sample: every single-byte
        // mutation and every truncation must resolve to Ok or a structured Err.
        let base = ClassBuilder::minimal().build();
        for cut in 0..base.len() {
            let _ = parse(&base[..cut]);
        }
        for position in 0..base.len() {
            for replacement in [0x00u8, 0xFF, 0x7F] {
                let mutated = {
                    let mut bytes = base.clone();
                    bytes[position] = replacement;
                    bytes
                };
                let _ = parse(&mutated);
            }
        }
    }

    #[test]
    fn empty_input_is_rejected() {
        assert!(parse(&[]).is_err());
    }
}
