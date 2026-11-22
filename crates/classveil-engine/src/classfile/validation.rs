//! Structural validation and report (JRX-M1-008).
//!
//! Post-parse validation over the Class Model: constant pool references,
//! class/field/method constraints, attribute cross references and code
//! structure. JVM runtime semantics (operand stack types, StackMapTable
//! type-state verification) are explicitly out of scope (M2+).

use serde::Serialize;

use super::attribute::{AttributeInfo, KnownAttribute};
use super::bytecode::InstructionOperands;
use super::constant_pool::{ConstantPool, ConstantPoolEntry, ConstantPoolIndex};
use super::descriptor::{parse_field_descriptor, parse_method_descriptor};
use super::diagnostics::{ClassDiagnostic, DiagnosticCollector, DiagnosticSeverity, codes};
use super::structure::{
    ClassAccessFlags, ClassFile, FieldInfo, MethodInfo, field_flags, method_flags,
};

/// Outcome of structural validation.
#[derive(Debug, Clone, Serialize)]
pub struct ValidationReport {
    /// Findings in emission order.
    pub diagnostics: Vec<ClassDiagnostic>,
    /// Number of Fatal/Error findings.
    pub error_count: usize,
    /// Number of Warning findings.
    pub warning_count: usize,
    /// Whether no Fatal/Error findings exist.
    pub is_valid: bool,
}

/// Structural validator for a parsed class file.
pub struct ClassValidator;

impl ClassValidator {
    /// Validates structure and references; never panics on hostile models.
    pub fn validate(class_file: &ClassFile) -> ValidationReport {
        let mut validator = Validator {
            class: class_file,
            collector: DiagnosticCollector::new(),
        };
        validator.validate_constant_pool();
        validator.validate_class_header();
        for field in &class_file.fields {
            validator.validate_field(field);
        }
        for method in &class_file.methods {
            validator.validate_method(method);
        }
        for attribute in &class_file.attributes {
            validator.validate_attribute(attribute, "Class");
        }
        let diagnostics = validator.collector.into_inner();
        let error_count = diagnostics.iter().filter(|d| d.is_error()).count();
        let warning_count = diagnostics
            .iter()
            .filter(|d| d.severity == DiagnosticSeverity::Warning)
            .count();
        ValidationReport {
            diagnostics,
            error_count,
            warning_count,
            is_valid: error_count == 0,
        }
    }
}

/// Expected constant pool entry kind for a reference role.
#[derive(Clone, Copy)]
enum Expected {
    Utf8,
    Class,
    NameAndType,
    MethodHandle,
    Module,
    Package,
    Fieldref,
    Methodref,
    InterfaceMethodref,
}

impl Expected {
    fn matches(self, entry: &ConstantPoolEntry) -> bool {
        matches!(
            (self, entry),
            (Self::Utf8, ConstantPoolEntry::Utf8 { .. })
                | (Self::Class, ConstantPoolEntry::Class { .. })
                | (Self::NameAndType, ConstantPoolEntry::NameAndType { .. })
                | (Self::MethodHandle, ConstantPoolEntry::MethodHandle { .. })
                | (Self::Module, ConstantPoolEntry::Module { .. })
                | (Self::Package, ConstantPoolEntry::Package { .. })
                | (Self::Fieldref, ConstantPoolEntry::Fieldref { .. })
                | (Self::Methodref, ConstantPoolEntry::Methodref { .. })
                | (
                    Self::InterfaceMethodref,
                    ConstantPoolEntry::InterfaceMethodref { .. }
                )
        )
    }

    fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "Utf8",
            Self::Class => "Class",
            Self::NameAndType => "NameAndType",
            Self::MethodHandle => "MethodHandle",
            Self::Module => "Module",
            Self::Package => "Package",
            Self::Fieldref => "Fieldref",
            Self::Methodref => "Methodref",
            Self::InterfaceMethodref => "InterfaceMethodref",
        }
    }
}

struct Validator<'a> {
    class: &'a ClassFile,
    collector: DiagnosticCollector,
}

impl Validator<'_> {
    fn pool(&self) -> &ConstantPool {
        &self.class.constant_pool
    }

    fn error(&mut self, code: &str, message: impl Into<String>, context: &str) {
        self.collector.push(
            ClassDiagnostic::new(DiagnosticSeverity::Error, code, message).with_context(context),
        );
    }

    /// Checks index usability (CV-VAL-CP-001) and entry kind (CV-VAL-CP-002).
    fn require(&mut self, index: ConstantPoolIndex, expected: Expected, role: &str) -> bool {
        match self.pool().get(index) {
            None => {
                self.error(
                    codes::VAL_CP_001,
                    format!("{role}: index #{} is out of range or unusable", index.0),
                    "ConstantPool",
                );
                false
            }
            Some(entry) if !expected.matches(entry) => {
                self.error(
                    codes::VAL_CP_002,
                    format!(
                        "{role}: index #{} must reference {}, found tag {:?}",
                        index.0,
                        expected.label(),
                        entry.tag()
                    ),
                    "ConstantPool",
                );
                false
            }
            Some(_) => true,
        }
    }

    fn bootstrap_method_count(&self) -> Option<usize> {
        self.class
            .attributes
            .iter()
            .find_map(|attribute| match &attribute.kind {
                super::attribute::AttributeKind::Known(KnownAttribute::BootstrapMethods(boot)) => {
                    Some(boot.methods.len())
                }
                _ => None,
            })
    }

    fn validate_constant_pool(&mut self) {
        let entries: Vec<(ConstantPoolIndex, ConstantPoolEntry)> = self
            .pool()
            .entries()
            .map(|(index, entry)| (index, entry.clone()))
            .collect();
        for (index, entry) in entries {
            let role = format!("CP #{}", index.0);
            match entry {
                ConstantPoolEntry::Class { name_index } => {
                    self.require(name_index, Expected::Utf8, &format!("{role} Class name"));
                }
                ConstantPoolEntry::String { string_index } => {
                    self.require(string_index, Expected::Utf8, &format!("{role} String"));
                }
                ConstantPoolEntry::Fieldref {
                    class_index,
                    name_and_type_index,
                }
                | ConstantPoolEntry::Methodref {
                    class_index,
                    name_and_type_index,
                }
                | ConstantPoolEntry::InterfaceMethodref {
                    class_index,
                    name_and_type_index,
                } => {
                    self.require(class_index, Expected::Class, &format!("{role} ref class"));
                    self.require(
                        name_and_type_index,
                        Expected::NameAndType,
                        &format!("{role} ref name_and_type"),
                    );
                }
                ConstantPoolEntry::NameAndType {
                    name_index,
                    descriptor_index,
                } => {
                    self.require(name_index, Expected::Utf8, &format!("{role} NAT name"));
                    self.require(
                        descriptor_index,
                        Expected::Utf8,
                        &format!("{role} NAT descriptor"),
                    );
                }
                ConstantPoolEntry::MethodHandle {
                    reference_kind,
                    reference_index,
                } => {
                    // JVMS 4.4.8: kinds 1-4 field access; 5-7 method access
                    // (InterfaceMethodref allowed for interface targets since
                    // Java 8); 8 constructor (Methodref only); 9 interface.
                    match reference_kind {
                        1..=4 => {
                            self.require(
                                reference_index,
                                Expected::Fieldref,
                                &format!("{role} MethodHandle reference"),
                            );
                        }
                        5..=7 => {
                            let acceptable = matches!(
                                self.pool().get(reference_index),
                                Some(
                                    ConstantPoolEntry::Methodref { .. }
                                        | ConstantPoolEntry::InterfaceMethodref { .. }
                                )
                            );
                            if !acceptable {
                                self.error(
                                    codes::VAL_CP_002,
                                    format!(
                                        "{role} MethodHandle kind {reference_kind} requires Methodref or InterfaceMethodref at #{}",
                                        reference_index.0
                                    ),
                                    "ConstantPool",
                                );
                            }
                        }
                        8 => {
                            self.require(
                                reference_index,
                                Expected::Methodref,
                                &format!("{role} MethodHandle reference"),
                            );
                        }
                        9 => {
                            self.require(
                                reference_index,
                                Expected::InterfaceMethodref,
                                &format!("{role} MethodHandle reference"),
                            );
                        }
                        _ => self.error(
                            codes::VAL_CP_002,
                            format!(
                                "{role} MethodHandle reference_kind {reference_kind} outside 1..=9"
                            ),
                            "ConstantPool",
                        ),
                    }
                }
                ConstantPoolEntry::MethodType { descriptor_index } => {
                    if self.require(
                        descriptor_index,
                        Expected::Utf8,
                        &format!("{role} MethodType"),
                    ) && let Some(text) = self.pool().utf8(descriptor_index).map(str::to_string)
                        && parse_method_descriptor(&text).is_err()
                    {
                        self.error(
                            codes::VAL_CP_002,
                            format!(
                                "{role} MethodType descriptor \"{text}\" is not a method descriptor"
                            ),
                            "ConstantPool",
                        );
                    }
                }
                ConstantPoolEntry::Dynamic {
                    bootstrap_method_attr_index,
                    name_and_type_index,
                }
                | ConstantPoolEntry::InvokeDynamic {
                    bootstrap_method_attr_index,
                    name_and_type_index,
                } => {
                    self.require(
                        name_and_type_index,
                        Expected::NameAndType,
                        &format!("{role} dynamic name_and_type"),
                    );
                    self.check_bootstrap_index(
                        bootstrap_method_attr_index,
                        &format!("{role} dynamic"),
                    );
                }
                ConstantPoolEntry::Module { name_index }
                | ConstantPoolEntry::Package { name_index } => {
                    self.require(
                        name_index,
                        Expected::Utf8,
                        &format!("{role} module/package name"),
                    );
                }
                _ => {}
            }
        }
    }

    fn check_bootstrap_index(&mut self, index: u16, role: &str) {
        match self.bootstrap_method_count() {
            Some(count) if usize::from(index) < count => {}
            _ => self.error(
                codes::VAL_CP_004,
                format!(
                    "{role}: bootstrap_method_attr_index {index} has no BootstrapMethods entry"
                ),
                "ConstantPool",
            ),
        }
    }

    fn validate_class_header(&mut self) {
        let flags = self.class.access_flags;
        if !self.require(self.class.this_class, Expected::Class, "this_class") {
            // Already reported by require.
        } else if self.class.class_name().is_none() {
            self.error(
                codes::VAL_CLS_001,
                "this_class name does not resolve",
                "Class",
            );
        }
        match self.class.super_class {
            None => {
                // JVMS 4.1: super_class is 0 only for java/lang/Object and
                // module-info declarations.
                if self.class.class_name() != Some("java/lang/Object")
                    && !self.class.access_flags.is_module()
                {
                    self.error(
                        codes::VAL_CLS_002,
                        "super_class is 0 but this class is neither java/lang/Object nor module-info",
                        "Class",
                    );
                }
            }
            Some(index) => {
                self.require(index, Expected::Class, "super_class");
            }
        }
        for interface in &self.class.interfaces {
            self.require(*interface, Expected::Class, "interface");
        }

        if flags.is_interface() && !flags.is_abstract() {
            self.error(
                codes::VAL_CLS_004,
                "ACC_INTERFACE requires ACC_ABSTRACT",
                "Class",
            );
        }
        if flags.is_interface() && flags.contains(ClassAccessFlags::FINAL) {
            self.error(
                codes::VAL_CLS_004,
                "ACC_INTERFACE must not be ACC_FINAL",
                "Class",
            );
        }
        if flags.is_annotation() && !flags.is_interface() {
            self.error(
                codes::VAL_CLS_004,
                "ACC_ANNOTATION requires ACC_INTERFACE",
                "Class",
            );
        }
        if flags.is_enum() && flags.is_interface() {
            self.error(
                codes::VAL_CLS_004,
                "ACC_ENUM must not combine with ACC_INTERFACE",
                "Class",
            );
        }
        if flags.contains(ClassAccessFlags::FINAL) && flags.is_abstract() {
            self.error(
                codes::VAL_CLS_004,
                "ACC_FINAL must not combine with ACC_ABSTRACT",
                "Class",
            );
        }
        if flags.is_module() {
            if flags.raw() & !ClassAccessFlags::MODULE != 0 {
                self.error(
                    codes::VAL_CLS_004,
                    "ACC_MODULE must not combine with other flags",
                    "Class",
                );
            }
            if self.class.version.major < 53 {
                self.error(
                    codes::VAL_VER_002,
                    "ACC_MODULE requires major version >= 53",
                    "Class",
                );
            }
            if self.class.class_name() != Some("module-info") {
                self.error(
                    codes::VAL_VER_002,
                    "ACC_MODULE class must be named module-info",
                    "Class",
                );
            }
            if self.class.super_class.is_some()
                || !self.class.interfaces.is_empty()
                || !self.class.fields.is_empty()
                || !self.class.methods.is_empty()
            {
                self.error(
                    codes::VAL_VER_002,
                    "module-info must have no super class, interfaces, fields or methods",
                    "Class",
                );
            }
        }
    }

    fn validate_field(&mut self, field: &FieldInfo) {
        let name = self
            .pool()
            .utf8(field.name_index)
            .unwrap_or("<unresolved>")
            .to_string();
        let context = format!("Field {name}");
        if !self.require(field.name_index, Expected::Utf8, &context) {
            return;
        }
        if !self.require(field.descriptor_index, Expected::Utf8, &context) {
            return;
        }
        let descriptor = self
            .pool()
            .utf8(field.descriptor_index)
            .unwrap_or_default()
            .to_string();
        if parse_field_descriptor(&descriptor).is_err() {
            self.error(
                codes::VAL_FLD_002,
                format!("field descriptor \"{descriptor}\" is invalid"),
                &context,
            );
        }

        let visibility = field.access_flags
            & (field_flags::PUBLIC | field_flags::PRIVATE | field_flags::PROTECTED);
        if visibility.count_ones() > 1 {
            self.error(
                codes::VAL_CLS_004,
                "field has multiple visibility flags",
                &context,
            );
        }
        if field.access_flags & field_flags::FINAL != 0
            && field.access_flags & field_flags::VOLATILE != 0
        {
            self.error(
                codes::VAL_CLS_004,
                "field must not be both final and volatile",
                &context,
            );
        }
        if self.class.access_flags.is_interface()
            && field.access_flags & (field_flags::PUBLIC | field_flags::STATIC | field_flags::FINAL)
                != (field_flags::PUBLIC | field_flags::STATIC | field_flags::FINAL)
        {
            self.error(
                codes::VAL_CLS_004,
                "interface fields must be public static final",
                &context,
            );
        }

        for attribute in &field.attributes {
            self.validate_attribute(attribute, &context);
            if let super::attribute::AttributeKind::Known(KnownAttribute::ConstantValue(constant)) =
                &attribute.kind
            {
                self.validate_constant_value(constant.constantvalue_index, &descriptor, &context);
            }
        }
    }

    fn validate_constant_value(
        &mut self,
        index: ConstantPoolIndex,
        descriptor: &str,
        context: &str,
    ) {
        let Some(entry) = self.pool().get(index) else {
            self.error(
                codes::VAL_CP_001,
                format!(
                    "ConstantValue index #{} is out of range or unusable",
                    index.0
                ),
                context,
            );
            return;
        };
        let acceptable = match descriptor {
            "B" | "C" | "I" | "S" | "Z" => matches!(entry, ConstantPoolEntry::Integer { .. }),
            "F" => matches!(entry, ConstantPoolEntry::Float { .. }),
            "J" => matches!(entry, ConstantPoolEntry::Long { .. }),
            "D" => matches!(entry, ConstantPoolEntry::Double { .. }),
            "Ljava/lang/String;" => matches!(entry, ConstantPoolEntry::String { .. }),
            _ => false,
        };
        if !acceptable {
            self.error(
                codes::VAL_CP_002,
                format!(
                    "ConstantValue entry tag {:?} does not match field descriptor \"{descriptor}\"",
                    entry.tag()
                ),
                context,
            );
        }
    }

    fn validate_method(&mut self, method: &MethodInfo) {
        let name = self
            .pool()
            .utf8(method.name_index)
            .unwrap_or("<unresolved>")
            .to_string();
        let context = format!("Method {name}");
        if !self.require(method.name_index, Expected::Utf8, &context) {
            return;
        }
        if !self.require(method.descriptor_index, Expected::Utf8, &context) {
            return;
        }
        let descriptor = self
            .pool()
            .utf8(method.descriptor_index)
            .unwrap_or_default()
            .to_string();
        let parsed_descriptor = parse_method_descriptor(&descriptor);
        if parsed_descriptor.is_err() {
            self.error(
                codes::VAL_MTH_001,
                format!("method descriptor \"{descriptor}\" is invalid"),
                &context,
            );
        }

        let visibility = method.access_flags
            & (method_flags::PUBLIC | method_flags::PRIVATE | method_flags::PROTECTED);
        if visibility.count_ones() > 1 {
            self.error(
                codes::VAL_CLS_004,
                "method has multiple visibility flags",
                &context,
            );
        }
        let is_abstract = method.access_flags & method_flags::ABSTRACT != 0;
        let is_native = method.access_flags & method_flags::NATIVE != 0;
        if is_abstract {
            let forbidden = method_flags::FINAL
                | method_flags::NATIVE
                | method_flags::PRIVATE
                | method_flags::STATIC
                | method_flags::STRICT
                | method_flags::SYNCHRONIZED;
            if method.access_flags & forbidden != 0 {
                self.error(
                    codes::VAL_CLS_004,
                    "abstract method must not be final/native/private/static/strict/synchronized",
                    &context,
                );
            }
        }
        if name == "<clinit>" {
            if method.access_flags & method_flags::STATIC == 0 {
                self.error(codes::VAL_CLS_004, "<clinit> must be static", &context);
            }
            if descriptor != "()V" {
                self.error(
                    codes::VAL_MTH_001,
                    "<clinit> descriptor must be ()V",
                    &context,
                );
            }
        }

        let code_attributes: Vec<&super::code::CodeAttribute> = method
            .attributes
            .iter()
            .filter_map(|attribute| match &attribute.kind {
                super::attribute::AttributeKind::Known(KnownAttribute::Code(code)) => Some(code),
                _ => None,
            })
            .collect();
        if is_abstract || is_native {
            if !code_attributes.is_empty() {
                self.error(
                    codes::VAL_MTH_002,
                    "abstract or native method must not have a Code attribute",
                    &context,
                );
            }
        } else if code_attributes.is_empty() {
            self.error(
                codes::VAL_MTH_002,
                "concrete method must have a Code attribute",
                &context,
            );
        }

        for attribute in &method.attributes {
            self.validate_attribute(attribute, &context);
            if let super::attribute::AttributeKind::Known(KnownAttribute::MethodParameters(
                parameters,
            )) = &attribute.kind
                && let Ok(parsed) = &parsed_descriptor
                && parameters.parameters.len() != parsed.parameters.len()
            {
                self.collector.warning(
                    codes::VAL_MTH_001,
                    format!(
                        "MethodParameters count {} differs from descriptor parameter count {}",
                        parameters.parameters.len(),
                        parsed.parameters.len()
                    ),
                );
            }
        }
        for code in code_attributes {
            self.validate_code(code, &context);
        }
    }

    fn validate_code(&mut self, code: &super::code::CodeAttribute, context: &str) {
        let code_length = code.code.len() as u32;
        for handler in &code.exception_table {
            if handler.start_pc >= handler.end_pc || u32::from(handler.end_pc) > code_length {
                self.error(
                    codes::VAL_CODE_004,
                    format!(
                        "exception table region [{}, {}) invalid for code length {code_length}",
                        handler.start_pc, handler.end_pc
                    ),
                    context,
                );
            }
            if u32::from(handler.handler_pc) >= code_length {
                self.error(
                    codes::VAL_CODE_004,
                    format!(
                        "handler_pc {} outside code length {code_length}",
                        handler.handler_pc
                    ),
                    context,
                );
            }
            if let Some(catch_type) = handler.catch_type {
                self.require(
                    catch_type,
                    Expected::Class,
                    &format!("{context} catch_type"),
                );
            }
        }

        let Some(decoded) = &code.bytecode else {
            return;
        };
        for instruction in &decoded.instructions {
            for target in instruction.operands.branch_targets(instruction.offset) {
                if target < 0 || target >= i64::from(code_length) {
                    self.error(
                        codes::VAL_CODE_003,
                        format!(
                            "{} at {} targets out-of-range offset {target}",
                            instruction.mnemonic, instruction.offset
                        ),
                        context,
                    );
                } else if !decoded.boundaries.is_boundary(target as u32) {
                    self.error(
                        codes::VAL_CODE_003,
                        format!(
                            "{} at {} targets non-instruction offset {target}",
                            instruction.mnemonic, instruction.offset
                        ),
                        context,
                    );
                }
            }
            if let InstructionOperands::InvokeInterface { count, zero, .. } = &instruction.operands
            {
                if *zero != 0 {
                    self.error(
                        codes::VAL_CODE_001,
                        "invokeinterface reserved byte must be 0",
                        context,
                    );
                }
                if *count == 0 {
                    self.error(
                        codes::VAL_CODE_001,
                        "invokeinterface count must be non-zero",
                        context,
                    );
                }
            }
        }

        for attribute in &code.attributes {
            match &attribute.kind {
                super::attribute::AttributeKind::Known(KnownAttribute::StackMapTable(table)) => {
                    let mut offset: i64 = -1;
                    for frame in &table.frames {
                        let delta = i64::from(frame_offset_delta(frame));
                        offset = if offset < 0 {
                            delta
                        } else {
                            offset + delta + 1
                        };
                        if offset >= i64::from(code_length) {
                            self.error(
                                codes::VAL_CODE_002,
                                format!("StackMapTable frame offset {offset} outside code length {code_length}"),
                                context,
                            );
                        } else if !decoded.boundaries.is_boundary(offset as u32) {
                            self.error(
                                codes::VAL_CODE_002,
                                format!("StackMapTable frame offset {offset} is not an instruction boundary"),
                                context,
                            );
                        }
                    }
                }
                super::attribute::AttributeKind::Known(KnownAttribute::LineNumberTable(table)) => {
                    for entry in &table.entries {
                        if u32::from(entry.start_pc) >= code_length {
                            self.error(
                                codes::VAL_CODE_002,
                                format!("LineNumberTable start_pc {} outside code", entry.start_pc),
                                context,
                            );
                        }
                    }
                }
                super::attribute::AttributeKind::Known(KnownAttribute::LocalVariableTable(
                    table,
                ))
                | super::attribute::AttributeKind::Known(KnownAttribute::LocalVariableTypeTable(
                    table,
                )) => {
                    for entry in &table.entries {
                        if u32::from(entry.start_pc) + u32::from(entry.length) > code_length {
                            self.error(
                                codes::VAL_CODE_002,
                                format!(
                                    "local variable scope [{}, {}) outside code length {code_length}",
                                    entry.start_pc,
                                    u32::from(entry.start_pc) + u32::from(entry.length)
                                ),
                                context,
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn validate_attribute(&mut self, attribute: &AttributeInfo, context: &str) {
        let super::attribute::AttributeKind::Known(known) = &attribute.kind else {
            return;
        };
        let role = format!("{context} / {}", attribute.name);
        match known {
            KnownAttribute::Exceptions(exceptions) => {
                for index in &exceptions.exception_index_table {
                    self.require(*index, Expected::Class, &role);
                }
            }
            KnownAttribute::InnerClasses(inner) => {
                for entry in &inner.classes {
                    self.require(entry.inner_class_info_index, Expected::Class, &role);
                    if let Some(outer) = entry.outer_class_info_index {
                        self.require(outer, Expected::Class, &role);
                    }
                    if let Some(name) = entry.inner_name_index {
                        self.require(name, Expected::Utf8, &role);
                    }
                }
            }
            KnownAttribute::EnclosingMethod(enclosing) => {
                self.require(enclosing.class_index, Expected::Class, &role);
                if let Some(method) = enclosing.method_index {
                    self.require(method, Expected::NameAndType, &role);
                }
            }
            KnownAttribute::Signature(signature) => {
                self.require(signature.signature_index, Expected::Utf8, &role);
            }
            KnownAttribute::SourceFile(source) => {
                self.require(source.sourcefile_index, Expected::Utf8, &role);
            }
            KnownAttribute::BootstrapMethods(bootstrap) => {
                for method in &bootstrap.methods {
                    self.require(method.bootstrap_method_ref, Expected::MethodHandle, &role);
                    for argument in &method.bootstrap_arguments {
                        match self.pool().get(*argument) {
                            Some(
                                ConstantPoolEntry::Utf8 { .. }
                                | ConstantPoolEntry::Class { .. }
                                | ConstantPoolEntry::String { .. }
                                | ConstantPoolEntry::Integer { .. }
                                | ConstantPoolEntry::Float { .. }
                                | ConstantPoolEntry::Long { .. }
                                | ConstantPoolEntry::Double { .. }
                                | ConstantPoolEntry::MethodHandle { .. }
                                | ConstantPoolEntry::MethodType { .. },
                            ) => {}
                            Some(_) => self.error(
                                codes::VAL_CP_004,
                                format!(
                                    "bootstrap argument #{} has an illegal entry kind",
                                    argument.0
                                ),
                                &role,
                            ),
                            None => self.error(
                                codes::VAL_CP_001,
                                format!(
                                    "bootstrap argument #{} is out of range or unusable",
                                    argument.0
                                ),
                                &role,
                            ),
                        }
                    }
                }
            }
            KnownAttribute::Record(record) => {
                for component in &record.components {
                    self.require(component.name_index, Expected::Utf8, &role);
                    if self.require(component.descriptor_index, Expected::Utf8, &role)
                        && let Some(text) = self
                            .pool()
                            .utf8(component.descriptor_index)
                            .map(str::to_string)
                        && parse_field_descriptor(&text).is_err()
                    {
                        self.error(
                            codes::VAL_FLD_002,
                            format!("record component descriptor \"{text}\" is invalid"),
                            &role,
                        );
                    }
                }
            }
            KnownAttribute::PermittedSubclasses(permitted) => {
                for index in &permitted.classes {
                    self.require(*index, Expected::Class, &role);
                }
            }
            KnownAttribute::NestHost(host) => {
                self.require(host.host_class_index, Expected::Class, &role);
            }
            KnownAttribute::NestMembers(members) => {
                for index in &members.classes {
                    self.require(*index, Expected::Class, &role);
                }
            }
            KnownAttribute::Module(module) => {
                self.require(module.module_name_index, Expected::Module, &role);
                if let Some(version) = module.module_version_index {
                    self.require(version, Expected::Utf8, &role);
                }
                for require in &module.requires {
                    self.require(require.requires_index, Expected::Module, &role);
                    if let Some(version) = require.requires_version_index {
                        self.require(version, Expected::Utf8, &role);
                    }
                }
                for export in &module.exports {
                    self.require(export.exports_index, Expected::Package, &role);
                    for target in &export.exports_to_index {
                        self.require(*target, Expected::Module, &role);
                    }
                }
                for open in &module.opens {
                    self.require(open.opens_index, Expected::Package, &role);
                    for target in &open.opens_to_index {
                        self.require(*target, Expected::Module, &role);
                    }
                }
                for index in &module.uses {
                    self.require(*index, Expected::Class, &role);
                }
                for provide in &module.provides {
                    self.require(provide.provides_index, Expected::Class, &role);
                    for implementation in &provide.provides_with_index {
                        self.require(*implementation, Expected::Class, &role);
                    }
                }
            }
            KnownAttribute::ModulePackages(packages) => {
                for index in &packages.packages {
                    self.require(*index, Expected::Package, &role);
                }
            }
            KnownAttribute::ModuleMainClass(main) => {
                self.require(main.main_class_index, Expected::Class, &role);
            }
            KnownAttribute::Annotations(annotations) => {
                for annotation in &annotations.annotations {
                    self.require(annotation.type_index, Expected::Utf8, &role);
                }
            }
            KnownAttribute::ParameterAnnotations(parameters) => {
                for annotations in &parameters.parameters {
                    for annotation in annotations {
                        self.require(annotation.type_index, Expected::Utf8, &role);
                    }
                }
            }
            KnownAttribute::TypeAnnotations(annotations) => {
                for annotation in &annotations.annotations {
                    self.require(annotation.annotation.type_index, Expected::Utf8, &role);
                }
            }
            _ => {}
        }
    }
}

fn frame_offset_delta(frame: &super::attribute::stackmap::StackMapFrame) -> u16 {
    use super::attribute::stackmap::StackMapFrame;
    match frame {
        StackMapFrame::Same { offset_delta }
        | StackMapFrame::SameLocals1StackItem { offset_delta, .. } => u16::from(*offset_delta),
        StackMapFrame::SameLocals1StackItemExtended { offset_delta, .. }
        | StackMapFrame::Chop { offset_delta, .. }
        | StackMapFrame::SameExtended { offset_delta }
        | StackMapFrame::Append { offset_delta, .. }
        | StackMapFrame::Full { offset_delta, .. } => *offset_delta,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classfile::bytecode::decode_class_bytecode;
    use crate::classfile::limits::{AllocationBudget, ParseLimits};
    use crate::classfile::structure::parse_class_structure;
    use crate::classfile::testutil::{ClassBuilder, code_payload};

    fn parse_and_decode(builder: &ClassBuilder) -> ClassFile {
        let bytes = builder.build();
        let mut reader = super::super::binary::ClassReader::new(&bytes);
        let header = super::super::header::parse_header(&mut reader).unwrap();
        let limits = ParseLimits::default();
        let mut budget = AllocationBudget::new(limits.max_total_allocation);
        let pool = super::super::constant_pool::parse_constant_pool(
            &mut reader,
            header.version.major,
            &limits,
            &mut budget,
        )
        .unwrap();
        let mut class = parse_class_structure(
            &mut reader,
            pool,
            header.version,
            &limits,
            &mut budget,
            &mut DiagnosticCollector::new(),
        )
        .unwrap();
        decode_class_bytecode(&mut class, &limits, &mut budget).unwrap();
        class
    }

    fn codes_of(report: &ValidationReport) -> Vec<&str> {
        report.diagnostics.iter().map(|d| d.code.as_str()).collect()
    }

    #[test]
    fn minimal_class_is_valid() {
        let report = ClassValidator::validate(&parse_and_decode(&ClassBuilder::minimal()));
        assert!(report.is_valid, "{:?}", report.diagnostics);
        assert_eq!(report.error_count, 0);
    }

    #[test]
    fn non_object_without_super_is_invalid() {
        let mut builder = ClassBuilder::minimal();
        builder.super_class = 0;
        let report = ClassValidator::validate(&parse_and_decode(&builder));
        assert!(codes_of(&report).contains(&"CV-VAL-CLS-002"));
    }

    #[test]
    fn interface_requires_abstract() {
        let mut builder = ClassBuilder::minimal();
        builder.access_flags = ClassAccessFlags::INTERFACE | ClassAccessFlags::PUBLIC;
        let report = ClassValidator::validate(&parse_and_decode(&builder));
        assert!(codes_of(&report).contains(&"CV-VAL-CLS-004"));
    }

    #[test]
    fn concrete_method_requires_code() {
        let mut builder = ClassBuilder::minimal();
        builder.method(method_flags::PUBLIC, "run", "()V", vec![]);
        let report = ClassValidator::validate(&parse_and_decode(&builder));
        assert!(codes_of(&report).contains(&"CV-VAL-MTH-002"));
    }

    #[test]
    fn abstract_method_must_not_have_code() {
        let mut builder = ClassBuilder::minimal();
        builder.access_flags |= ClassAccessFlags::ABSTRACT;
        builder.method(
            method_flags::PUBLIC | method_flags::ABSTRACT,
            "run",
            "()V",
            vec![("Code".to_string(), code_payload(1, 1, &[0xB1], &[], &[]))],
        );
        let report = ClassValidator::validate(&parse_and_decode(&builder));
        assert!(codes_of(&report).contains(&"CV-VAL-MTH-002"));
    }

    #[test]
    fn out_of_range_branch_target_is_reported() {
        let mut builder = ClassBuilder::minimal();
        // goto +100 in a 3-byte code array
        builder.method(
            method_flags::PUBLIC,
            "run",
            "()V",
            vec![(
                "Code".to_string(),
                code_payload(1, 1, &[0xA7, 0x00, 0x64], &[], &[]),
            )],
        );
        let report = ClassValidator::validate(&parse_and_decode(&builder));
        assert!(codes_of(&report).contains(&"CV-VAL-CODE-003"));
    }

    #[test]
    fn branch_to_non_boundary_is_reported() {
        let mut builder = ClassBuilder::minimal();
        // sipush 0x0102 (3 bytes) then goto -2 lands inside sipush operands
        builder.method(
            method_flags::PUBLIC,
            "run",
            "()V",
            vec![(
                "Code".to_string(),
                code_payload(1, 1, &[0x11, 0x01, 0x02, 0xA7, 0xFF, 0xFE, 0xB1], &[], &[]),
            )],
        );
        let report = ClassValidator::validate(&parse_and_decode(&builder));
        assert!(codes_of(&report).contains(&"CV-VAL-CODE-003"));
    }

    #[test]
    fn valid_backward_branch_passes() {
        let mut builder = ClassBuilder::minimal();
        // goto +0 at offset 0 targets its own boundary; then return
        builder.method(
            method_flags::PUBLIC,
            "run",
            "()V",
            vec![(
                "Code".to_string(),
                code_payload(1, 1, &[0xA7, 0x00, 0x00, 0xB1], &[], &[]),
            )],
        );
        let report = ClassValidator::validate(&parse_and_decode(&builder));
        assert!(report.is_valid, "{:?}", report.diagnostics);
    }

    #[test]
    fn constant_value_kind_mismatch_is_reported() {
        let mut builder = ClassBuilder::minimal();
        let float_index = builder.push(crate::classfile::testutil::CpEntry::Float(0));
        builder.field(
            field_flags::STATIC | field_flags::FINAL,
            "X",
            "I",
            vec![(
                "ConstantValue".to_string(),
                float_index.to_be_bytes().to_vec(),
            )],
        );
        let report = ClassValidator::validate(&parse_and_decode(&builder));
        assert!(codes_of(&report).contains(&"CV-VAL-CP-002"));
    }

    #[test]
    fn invokedynamic_without_bootstrap_methods_is_reported() {
        let mut builder = ClassBuilder::minimal();
        let nat = builder.name_and_type("call", "()V");
        builder.push(crate::classfile::testutil::CpEntry::InvokeDynamic(0, nat));
        let report = ClassValidator::validate(&parse_and_decode(&builder));
        assert!(codes_of(&report).contains(&"CV-VAL-CP-004"));
    }

    #[test]
    fn invalid_cp_reference_is_reported() {
        let mut builder = ClassBuilder::minimal();
        // Class entry pointing at a non-Utf8 index (itself)
        builder.push(crate::classfile::testutil::CpEntry::Class(999));
        let report = ClassValidator::validate(&parse_and_decode(&builder));
        assert!(codes_of(&report).contains(&"CV-VAL-CP-001"));
    }

    #[test]
    fn interface_field_flags_are_enforced() {
        let mut builder = ClassBuilder::minimal();
        builder.access_flags =
            ClassAccessFlags::INTERFACE | ClassAccessFlags::ABSTRACT | ClassAccessFlags::PUBLIC;
        builder.field(field_flags::PRIVATE, "x", "I", vec![]);
        let report = ClassValidator::validate(&parse_and_decode(&builder));
        assert!(codes_of(&report).contains(&"CV-VAL-CLS-004"));
    }
}
