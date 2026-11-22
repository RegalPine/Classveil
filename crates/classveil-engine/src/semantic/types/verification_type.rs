//! Verification type model (JRX-M2-005 §3–9, §13).
//!
//! Internal class names use JVM internal form (`java/lang/String`), never
//! Java source form. Array types keep their component structure; Long and
//! Double are category 2 (two slots, one value). `Top` is a frame-state
//! marker, never a readable value; `ReturnAddress` exists for legacy
//! jsr/ret modeling only (evaluation is Unsupported, frozen decision 3).

use serde::Serialize;

use crate::classfile::descriptor::{BaseType, FieldType};

/// One JVM verification type (JRX-M2-005 §3.2).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub enum VerificationType {
    /// Unusable / undetermined slot state; never a readable value.
    Top,
    /// JVM integer category (boolean/byte/char/short/int).
    Integer,
    /// float
    Float,
    /// long (category 2)
    Long,
    /// double (category 2)
    Double,
    /// The null reference state.
    Null,
    /// An initialized class, interface or array reference.
    Object(ObjectType),
    /// Constructor `this` before the super/this initializer call.
    UninitializedThis,
    /// An object allocated by `new` but not yet initialized.
    Uninitialized(UninitializedObject),
    /// Legacy jsr/ret return address (model only; never evaluated).
    ReturnAddress,
}

/// An initialized reference type: class/interface or array.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct ObjectType {
    /// Class or array form.
    pub class_type: ReferenceClassType,
}

/// Class vs array reference forms (JRX-M2-005 §5.2).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub enum ReferenceClassType {
    /// Class or interface with a JVM internal name.
    Class(String),
    /// Array type.
    Array(ArrayType),
}

/// Array type with an explicit component (JRX-M2-005 §5.4).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct ArrayType {
    /// Component verification type: a primitive or an Object reference.
    pub component: Box<VerificationType>,
}

/// Identity of an uninitialized object (JRX-M2-005 §6.2).
///
/// Two `new` instructions never share identity, even for the same class.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct UninitializedObject {
    /// Code offset of the creating `new` instruction.
    pub allocation_site: u32,
    /// The class allocated by that `new`.
    pub allocated_type: ObjectType,
}

impl ObjectType {
    /// A class/interface reference from a JVM internal name.
    pub fn class(name: impl Into<String>) -> Self {
        Self {
            class_type: ReferenceClassType::Class(name.into()),
        }
    }

    /// An array reference; `None` when the component is not a valid
    /// array component (primitive or reference only).
    pub fn array(component: VerificationType) -> Option<Self> {
        let valid = matches!(
            component,
            VerificationType::Integer
                | VerificationType::Float
                | VerificationType::Long
                | VerificationType::Double
                | VerificationType::Object(_)
        );
        valid.then(|| Self {
            class_type: ReferenceClassType::Array(ArrayType {
                component: Box::new(component),
            }),
        })
    }

    /// Internal class name for class form; `None` for arrays.
    pub fn class_name(&self) -> Option<&str> {
        match &self.class_type {
            ReferenceClassType::Class(name) => Some(name),
            ReferenceClassType::Array(_) => None,
        }
    }

    /// Array form accessor.
    pub fn as_array(&self) -> Option<&ArrayType> {
        match &self.class_type {
            ReferenceClassType::Array(array) => Some(array),
            ReferenceClassType::Class(_) => None,
        }
    }

    /// Number of array dimensions (0 for class form).
    pub fn dimensions(&self) -> u32 {
        let mut current = self;
        let mut depth = 0;
        while let Some(array) = current.as_array() {
            depth += 1;
            match array.component.as_ref() {
                VerificationType::Object(next) => current = next,
                _ => break,
            }
        }
        depth
    }

    /// JVM descriptor text of this reference type.
    pub fn to_descriptor(&self) -> String {
        match &self.class_type {
            ReferenceClassType::Class(name) => format!("L{name};"),
            ReferenceClassType::Array(array) => {
                format!("[{}", component_descriptor(&array.component))
            }
        }
    }
}

fn component_descriptor(component: &VerificationType) -> String {
    match component {
        VerificationType::Integer => "I".to_string(),
        VerificationType::Float => "F".to_string(),
        VerificationType::Long => "J".to_string(),
        VerificationType::Double => "D".to_string(),
        VerificationType::Object(object) => object.to_descriptor(),
        other => other.describe(),
    }
}

impl VerificationType {
    /// A class/interface reference value.
    pub fn object(name: impl Into<String>) -> Self {
        Self::Object(ObjectType::class(name))
    }

    /// Slot width: Long/Double occupy two slots, everything else one
    /// (JRX-M2-005 §9; Top occupies one local slot).
    pub fn slot_width(&self) -> u32 {
        match self {
            Self::Long | Self::Double => 2,
            _ => 1,
        }
    }

    /// Whether this is a category 2 computational type.
    pub fn is_category2(&self) -> bool {
        matches!(self, Self::Long | Self::Double)
    }

    /// Whether this is an ordinary initialized reference or null.
    pub fn is_reference(&self) -> bool {
        matches!(self, Self::Object(_) | Self::Null)
    }

    /// Whether this value may appear on the operand stack at all.
    /// Top is a local/frame marker only (JRX-M2-005 §7.3).
    pub fn is_stack_value(&self) -> bool {
        !matches!(self, Self::Top)
    }

    /// Maps a parsed M1 field type to its verification type
    /// (JRX-M2-005 §13; Z/B/C/S/I all map to Integer).
    pub fn from_field_type(field: &FieldType) -> Self {
        match field {
            FieldType::Base(base) => match base {
                BaseType::Double => Self::Double,
                BaseType::Float => Self::Float,
                BaseType::Long => Self::Long,
                BaseType::Byte
                | BaseType::Char
                | BaseType::Int
                | BaseType::Short
                | BaseType::Boolean => Self::Integer,
            },
            FieldType::Object(name) => Self::object(name.clone()),
            FieldType::Array(component) => {
                let mapped = Self::from_field_type(component);
                Self::Object(
                    ObjectType::array(mapped)
                        .expect("field descriptor components are primitives or references"),
                )
            }
        }
    }

    /// Compact human-readable description for diagnostics.
    pub fn describe(&self) -> String {
        match self {
            Self::Top => "top".to_string(),
            Self::Integer => "int".to_string(),
            Self::Float => "float".to_string(),
            Self::Long => "long".to_string(),
            Self::Double => "double".to_string(),
            Self::Null => "null".to_string(),
            Self::Object(object) => match &object.class_type {
                ReferenceClassType::Class(name) => name.clone(),
                ReferenceClassType::Array(_) => object.to_descriptor(),
            },
            Self::UninitializedThis => "uninitializedThis".to_string(),
            Self::Uninitialized(uninitialized) => {
                format!("uninitialized(new@{})", uninitialized.allocation_site)
            }
            Self::ReturnAddress => "returnAddress".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classfile::descriptor::parse_field_descriptor;

    #[test]
    fn descriptor_mapping_covers_all_base_types() {
        for text in ["Z", "B", "C", "S", "I"] {
            let field = parse_field_descriptor(text).unwrap();
            assert_eq!(
                VerificationType::from_field_type(&field),
                VerificationType::Integer
            );
        }
        for (text, expected) in [
            ("F", VerificationType::Float),
            ("J", VerificationType::Long),
            ("D", VerificationType::Double),
        ] {
            let field = parse_field_descriptor(text).unwrap();
            assert_eq!(VerificationType::from_field_type(&field), expected);
        }
    }

    #[test]
    fn descriptor_mapping_handles_objects_and_arrays() {
        let field = parse_field_descriptor("Ljava/lang/String;").unwrap();
        assert_eq!(
            VerificationType::from_field_type(&field),
            VerificationType::object("java/lang/String")
        );
        let field = parse_field_descriptor("[[Ljava/lang/String;").unwrap();
        let mapped = VerificationType::from_field_type(&field);
        let VerificationType::Object(object) = &mapped else {
            panic!("array must map to Object");
        };
        assert_eq!(object.dimensions(), 2);
        assert_eq!(object.to_descriptor(), "[[Ljava/lang/String;");
        let field = parse_field_descriptor("[I").unwrap();
        let mapped = VerificationType::from_field_type(&field);
        assert_eq!(mapped.slot_width(), 1);
    }

    #[test]
    fn category_and_width_rules() {
        assert_eq!(VerificationType::Long.slot_width(), 2);
        assert_eq!(VerificationType::Double.slot_width(), 2);
        assert!(VerificationType::Long.is_category2());
        for value in [
            VerificationType::Integer,
            VerificationType::Float,
            VerificationType::Null,
            VerificationType::Top,
            VerificationType::object("java/lang/Object"),
        ] {
            assert_eq!(value.slot_width(), 1);
            assert!(!value.is_category2());
        }
    }

    #[test]
    fn top_is_not_a_stack_value() {
        assert!(!VerificationType::Top.is_stack_value());
        assert!(VerificationType::Integer.is_stack_value());
        assert!(VerificationType::Null.is_stack_value());
    }

    #[test]
    fn array_constructor_rejects_invalid_components() {
        assert!(ObjectType::array(VerificationType::Integer).is_some());
        assert!(ObjectType::array(VerificationType::object("java/lang/String")).is_some());
        assert!(ObjectType::array(VerificationType::Null).is_none());
        assert!(ObjectType::array(VerificationType::Top).is_none());
        assert!(ObjectType::array(VerificationType::UninitializedThis).is_none());
    }

    #[test]
    fn uninitialized_identity_includes_allocation_site() {
        let a = VerificationType::Uninitialized(UninitializedObject {
            allocation_site: 10,
            allocated_type: ObjectType::class("Test"),
        });
        let b = VerificationType::Uninitialized(UninitializedObject {
            allocation_site: 20,
            allocated_type: ObjectType::class("Test"),
        });
        assert_ne!(a, b);
        assert_eq!(a.describe(), "uninitialized(new@10)");
    }

    #[test]
    fn class_names_stay_internal_form() {
        let object = ObjectType::class("java/lang/String");
        assert_eq!(object.class_name(), Some("java/lang/String"));
        assert_eq!(object.to_descriptor(), "Ljava/lang/String;");
        assert_eq!(object.dimensions(), 0);
    }
}
