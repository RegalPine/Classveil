//! JVM descriptor grammar (JRX-M1-005 §6–7).
//!
//! Strict field and method descriptor parsing into a typed AST. Descriptors
//! are format-level data; semantic type resolution belongs to later stages.

use serde::Serialize;

use super::error::ClassParseError;

/// Maximum array dimensions per JVMS 4.3.2.
pub const MAX_ARRAY_DIMENSIONS: usize = 255;

/// JVM base (primitive) types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum BaseType {
    /// `B`
    Byte,
    /// `C`
    Char,
    /// `D`
    Double,
    /// `F`
    Float,
    /// `I`
    Int,
    /// `J`
    Long,
    /// `S`
    Short,
    /// `Z`
    Boolean,
}

impl BaseType {
    /// The descriptor character for this base type.
    pub fn code(self) -> char {
        match self {
            Self::Byte => 'B',
            Self::Char => 'C',
            Self::Double => 'D',
            Self::Float => 'F',
            Self::Int => 'I',
            Self::Long => 'J',
            Self::Short => 'S',
            Self::Boolean => 'Z',
        }
    }

    fn from_code(code: u8) -> Option<Self> {
        match code {
            b'B' => Some(Self::Byte),
            b'C' => Some(Self::Char),
            b'D' => Some(Self::Double),
            b'F' => Some(Self::Float),
            b'I' => Some(Self::Int),
            b'J' => Some(Self::Long),
            b'S' => Some(Self::Short),
            b'Z' => Some(Self::Boolean),
            _ => None,
        }
    }
}

/// A field type: base type, object type or array.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum FieldType {
    /// Primitive type.
    Base(BaseType),
    /// Object type with internal name (`java/lang/String`).
    Object(String),
    /// Array of the element type.
    Array(Box<FieldType>),
}

impl FieldType {
    /// Rebuilds the descriptor text (lossless for valid descriptors).
    pub fn to_descriptor(&self) -> String {
        match self {
            Self::Base(base) => base.code().to_string(),
            Self::Object(name) => format!("L{name};"),
            Self::Array(element) => format!("[{}", element.to_descriptor()),
        }
    }

    /// Array dimension count (0 for non-arrays).
    pub fn array_dimensions(&self) -> usize {
        let mut dimensions = 0;
        let mut current = self;
        while let Self::Array(element) = current {
            dimensions += 1;
            current = element;
        }
        dimensions
    }
}

/// Method return type (`void` is only legal as a return type).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum ReturnType {
    /// `V`
    Void,
    /// Any field type.
    Field(FieldType),
}

impl ReturnType {
    /// Rebuilds the descriptor text.
    pub fn to_descriptor(&self) -> String {
        match self {
            Self::Void => "V".to_string(),
            Self::Field(field) => field.to_descriptor(),
        }
    }
}

/// A parsed method descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MethodDescriptor {
    /// Parameter types in declaration order.
    pub parameters: Vec<FieldType>,
    /// Return type.
    pub return_type: ReturnType,
}

impl MethodDescriptor {
    /// Rebuilds the descriptor text (lossless for valid descriptors).
    pub fn to_descriptor(&self) -> String {
        let mut text = String::from("(");
        for parameter in &self.parameters {
            text.push_str(&parameter.to_descriptor());
        }
        text.push(')');
        text.push_str(&self.return_type.to_descriptor());
        text
    }
}

/// Parses a complete field descriptor.
pub fn parse_field_descriptor(text: &str) -> Result<FieldType, ClassParseError> {
    let mut cursor = Cursor::new(text, "field");
    let field = cursor.parse_field_type(0)?;
    cursor.finish()?;
    Ok(field)
}

/// Parses a complete method descriptor.
pub fn parse_method_descriptor(text: &str) -> Result<MethodDescriptor, ClassParseError> {
    let mut cursor = Cursor::new(text, "method");
    cursor.expect(b'(')?;
    let mut parameters = Vec::new();
    while cursor.peek() != Some(b')') {
        if cursor.peek().is_none() {
            return Err(cursor.error("unterminated parameter list"));
        }
        parameters.push(cursor.parse_field_type(0)?);
        if parameters.len() > 255 {
            return Err(cursor.error("more than 255 parameters"));
        }
    }
    cursor.expect(b')')?;
    let return_type = if cursor.peek() == Some(b'V') {
        cursor.advance();
        ReturnType::Void
    } else {
        ReturnType::Field(cursor.parse_field_type(0)?)
    };
    cursor.finish()?;
    Ok(MethodDescriptor {
        parameters,
        return_type,
    })
}

struct Cursor<'a> {
    text: &'a str,
    position: usize,
    kind: &'static str,
}

impl<'a> Cursor<'a> {
    fn new(text: &'a str, kind: &'static str) -> Self {
        Self {
            text,
            position: 0,
            kind,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.position).copied()
    }

    fn advance(&mut self) {
        self.position += 1;
    }

    fn error(&self, reason: &str) -> ClassParseError {
        ClassParseError::InvalidDescriptor {
            kind: self.kind,
            text: self.text.to_string(),
            reason: reason.to_string(),
        }
    }

    fn expect(&mut self, byte: u8) -> Result<(), ClassParseError> {
        if self.peek() != Some(byte) {
            return Err(self.error(&format!("expected '{}'", char::from(byte))));
        }
        self.advance();
        Ok(())
    }

    fn finish(&self) -> Result<(), ClassParseError> {
        if self.position != self.text.len() {
            return Err(self.error("trailing characters after descriptor"));
        }
        Ok(())
    }

    fn parse_field_type(&mut self, depth: usize) -> Result<FieldType, ClassParseError> {
        match self.peek() {
            Some(b'[') => {
                if depth >= MAX_ARRAY_DIMENSIONS {
                    return Err(self.error("array exceeds 255 dimensions"));
                }
                self.advance();
                let element = self.parse_field_type(depth + 1)?;
                Ok(FieldType::Array(Box::new(element)))
            }
            Some(b'L') => {
                self.advance();
                let start = self.position;
                while let Some(byte) = self.peek() {
                    if byte == b';' {
                        break;
                    }
                    if matches!(byte, b'.' | b'[') {
                        return Err(self.error("illegal character in object type name"));
                    }
                    self.advance();
                }
                let name = &self.text[start..self.position];
                self.expect(b';')?;
                validate_class_name(name).map_err(|reason| self.error(reason))?;
                Ok(FieldType::Object(name.to_string()))
            }
            Some(byte) => match BaseType::from_code(byte) {
                Some(base) => {
                    self.advance();
                    Ok(FieldType::Base(base))
                }
                None => Err(self.error("unknown type code")),
            },
            None => Err(self.error("unexpected end of descriptor")),
        }
    }
}

fn validate_class_name(name: &str) -> Result<(), &'static str> {
    if name.is_empty() {
        return Err("empty object type name");
    }
    // Internal form: slash-separated unqualified names. Unqualified names
    // must not contain '.', ';', '[' or '/' (JVMS 4.2.2); '<' and '>' are
    // also excluded outside the special method names.
    for segment in name.split('/') {
        if segment.is_empty() {
            return Err("empty segment in object type name");
        }
        if segment.contains(['.', ';', '[', '<', '>']) {
            return Err("illegal character in object type name");
        }
    }
    Ok(())
}

/// Validates an unqualified field or method name (JVMS 4.2.2).
///
/// `<init>` and `<clinit>` are accepted for methods only.
pub fn validate_member_name(name: &str, is_method: bool) -> Result<(), &'static str> {
    if is_method && (name == "<init>" || name == "<clinit>") {
        return Ok(());
    }
    if name.is_empty() {
        return Err("empty member name");
    }
    if name.contains(['.', ';', '[', '/', '<', '>']) {
        return Err("illegal character in member name");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_base_types() {
        for (text, base) in [
            ("B", BaseType::Byte),
            ("C", BaseType::Char),
            ("D", BaseType::Double),
            ("F", BaseType::Float),
            ("I", BaseType::Int),
            ("J", BaseType::Long),
            ("S", BaseType::Short),
            ("Z", BaseType::Boolean),
        ] {
            assert_eq!(parse_field_descriptor(text).unwrap(), FieldType::Base(base));
        }
    }

    #[test]
    fn parses_object_and_array_types() {
        assert_eq!(
            parse_field_descriptor("Ljava/lang/String;").unwrap(),
            FieldType::Object("java/lang/String".into())
        );
        assert_eq!(
            parse_field_descriptor("[[I").unwrap(),
            FieldType::Array(Box::new(FieldType::Array(Box::new(FieldType::Base(
                BaseType::Int
            )))))
        );
        assert_eq!(
            parse_field_descriptor("[Ljava/lang/Object;")
                .unwrap()
                .array_dimensions(),
            1
        );
    }

    #[test]
    fn parses_method_descriptors() {
        let descriptor =
            parse_method_descriptor("(IDLjava/lang/Thread;)Ljava/lang/Object;").unwrap();
        assert_eq!(descriptor.parameters.len(), 3);
        assert_eq!(descriptor.parameters[0], FieldType::Base(BaseType::Int));
        assert_eq!(descriptor.parameters[1], FieldType::Base(BaseType::Double));
        assert_eq!(
            descriptor.return_type,
            ReturnType::Field(FieldType::Object("java/lang/Object".into()))
        );
        let void = parse_method_descriptor("()V").unwrap();
        assert!(void.parameters.is_empty());
        assert_eq!(void.return_type, ReturnType::Void);
    }

    #[test]
    fn descriptor_roundtrip_is_lossless() {
        for text in [
            "I",
            "[[Ljava/lang/String;",
            "(IDLjava/lang/Thread;)Ljava/lang/Object;",
            "()V",
            "([B[[J)V",
        ] {
            if text.starts_with('(') {
                assert_eq!(parse_method_descriptor(text).unwrap().to_descriptor(), text);
            } else {
                assert_eq!(parse_field_descriptor(text).unwrap().to_descriptor(), text);
            }
        }
    }

    #[test]
    fn rejects_invalid_field_descriptors() {
        for text in [
            "",
            "X",
            "V",
            "I;",
            "Ljava/lang/String",
            "L;",
            "Ljava.lang.String;",
            "L//A;",
            "[",
            "II",
            "La[b;",
            "La<b;",
        ] {
            assert!(
                parse_field_descriptor(text).is_err(),
                "expected rejection for {text:?}"
            );
        }
    }

    #[test]
    fn rejects_invalid_method_descriptors() {
        for text in [
            "",
            "()I extra",
            "(I",
            "I)V",
            "()VV",
            "(V)V",
            "()Ljava/lang/String",
            "(Ljava/lang/String;)",
        ] {
            assert!(
                parse_method_descriptor(text).is_err(),
                "expected rejection for {text:?}"
            );
        }
    }

    #[test]
    fn array_dimension_limit_is_enforced() {
        let deep = format!("{}I", "[".repeat(255));
        assert!(parse_field_descriptor(&deep).is_ok());
        let too_deep = format!("{}I", "[".repeat(256));
        assert!(parse_field_descriptor(&too_deep).is_err());
    }

    #[test]
    fn void_is_not_a_field_type() {
        assert!(parse_field_descriptor("V").is_err());
        assert!(parse_method_descriptor("(V)V").is_err());
    }

    #[test]
    fn member_name_rules() {
        assert!(validate_member_name("value", false).is_ok());
        assert!(validate_member_name("<init>", true).is_ok());
        assert!(validate_member_name("<clinit>", true).is_ok());
        assert!(validate_member_name("<init>", false).is_err());
        assert!(validate_member_name("a.b", false).is_err());
        assert!(validate_member_name("a/b", true).is_err());
        assert!(validate_member_name("", false).is_err());
        assert!(validate_member_name("a[", false).is_err());
    }

    #[test]
    fn unicode_object_names_are_accepted() {
        assert!(parse_field_descriptor("Lcom/例/类型;").is_ok());
    }
}
