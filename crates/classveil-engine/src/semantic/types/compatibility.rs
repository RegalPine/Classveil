//! Verification type compatibility (JRX-M2-005 §10).
//!
//! Assignability is not enum equality: primitives match exactly, null
//! follows reference rules, references follow hierarchy facts, and
//! uninitialized values keep their allocation-site identity. Missing
//! hierarchy facts yield Unknown, never a silent Compatible/No.

use super::hierarchy::{ClassHierarchy, HierarchyRelation};
use super::verification_type::{ObjectType, ReferenceClassType, VerificationType};

/// Result of an assignability check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompatibilityResult {
    /// The value may be used where the target type is required.
    Compatible,
    /// The value provably may not be used there.
    Incompatible,
    /// Metadata is missing; no conclusion may be drawn.
    Unknown,
}

/// Whether a value of `source` type is assignable to `target`
/// (JRX-M2-005 §10.6).
pub fn is_assignable(
    source: &VerificationType,
    target: &VerificationType,
    hierarchy: &dyn ClassHierarchy,
) -> CompatibilityResult {
    use VerificationType::{
        Double, Float, Integer, Long, Null, Object, ReturnAddress, Top, Uninitialized,
        UninitializedThis,
    };
    match (source, target) {
        // Top is never a readable value on either side.
        (Top, _) | (_, Top) => CompatibilityResult::Incompatible,
        // Legacy return addresses only match themselves.
        (ReturnAddress, ReturnAddress) => CompatibilityResult::Compatible,
        (ReturnAddress, _) | (_, ReturnAddress) => CompatibilityResult::Incompatible,
        // Primitives match exactly; no cross-category substitution.
        (Integer, Integer) | (Float, Float) | (Long, Long) | (Double, Double) => {
            CompatibilityResult::Compatible
        }
        (Integer | Float | Long | Double, _) | (_, Integer | Float | Long | Double) => {
            CompatibilityResult::Incompatible
        }
        // Uninitialized values are not ordinary references.
        (UninitializedThis, UninitializedThis) => CompatibilityResult::Compatible,
        (UninitializedThis, _) | (_, UninitializedThis) => CompatibilityResult::Incompatible,
        (Uninitialized(a), Uninitialized(b)) => {
            if a == b {
                CompatibilityResult::Compatible
            } else {
                CompatibilityResult::Incompatible
            }
        }
        (Uninitialized(_), _) | (_, Uninitialized(_)) => CompatibilityResult::Incompatible,
        // Null is assignable to any reference type.
        (Null, Object(_) | Null) => CompatibilityResult::Compatible,
        (Object(_), Null) => CompatibilityResult::Incompatible,
        (Object(from), Object(to)) => reference_assignable(from, to, hierarchy),
    }
}

/// Assignability between two initialized reference types, including the
/// JVM array rules (JRX-M2-005 §11.6).
pub(crate) fn reference_assignable(
    source: &ObjectType,
    target: &ObjectType,
    hierarchy: &dyn ClassHierarchy,
) -> CompatibilityResult {
    match (&source.class_type, &target.class_type) {
        (ReferenceClassType::Class(from), ReferenceClassType::Class(to)) => {
            if from == to || to == "java/lang/Object" {
                return CompatibilityResult::Compatible;
            }
            match hierarchy.is_assignable_from(to, from) {
                HierarchyRelation::Yes => CompatibilityResult::Compatible,
                HierarchyRelation::No => CompatibilityResult::Incompatible,
                HierarchyRelation::Unknown => CompatibilityResult::Unknown,
            }
        }
        (ReferenceClassType::Array(_), ReferenceClassType::Class(to)) => {
            // Arrays have exactly these class supertypes (JVMS 2.10 / 4.10.1.2).
            if matches!(
                to.as_str(),
                "java/lang/Object" | "java/lang/Cloneable" | "java/io/Serializable"
            ) {
                CompatibilityResult::Compatible
            } else {
                CompatibilityResult::Incompatible
            }
        }
        (ReferenceClassType::Class(_), ReferenceClassType::Array(_)) => {
            CompatibilityResult::Incompatible
        }
        (ReferenceClassType::Array(from), ReferenceClassType::Array(to)) => {
            component_assignable(&from.component, &to.component, hierarchy)
        }
    }
}

fn component_assignable(
    source: &VerificationType,
    target: &VerificationType,
    hierarchy: &dyn ClassHierarchy,
) -> CompatibilityResult {
    match (source, target) {
        // Reference components are covariant.
        (VerificationType::Object(from), VerificationType::Object(to)) => {
            reference_assignable(from, to, hierarchy)
        }
        // Primitive components require exact identity.
        (a, b) if a == b && !a.is_reference() => CompatibilityResult::Compatible,
        _ => CompatibilityResult::Incompatible,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantic::types::hierarchy::BuiltinHierarchy;
    use crate::semantic::types::verification_type::UninitializedObject;

    fn hierarchy() -> BuiltinHierarchy {
        BuiltinHierarchy::new()
    }

    fn object(name: &str) -> VerificationType {
        VerificationType::object(name)
    }

    fn array(component: VerificationType) -> VerificationType {
        VerificationType::Object(ObjectType::array(component).unwrap())
    }

    #[test]
    fn primitive_matrix_is_exact() {
        let primitives = [
            VerificationType::Integer,
            VerificationType::Float,
            VerificationType::Long,
            VerificationType::Double,
        ];
        for (i, a) in primitives.iter().enumerate() {
            for (j, b) in primitives.iter().enumerate() {
                let expected = if i == j {
                    CompatibilityResult::Compatible
                } else {
                    CompatibilityResult::Incompatible
                };
                assert_eq!(
                    is_assignable(a, b, &hierarchy()),
                    expected,
                    "{a:?} -> {b:?}"
                );
            }
        }
        // Primitives never mix with references or null.
        assert_eq!(
            is_assignable(
                &VerificationType::Integer,
                &object("java/lang/Object"),
                &hierarchy()
            ),
            CompatibilityResult::Incompatible
        );
        assert_eq!(
            is_assignable(
                &VerificationType::Null,
                &VerificationType::Integer,
                &hierarchy()
            ),
            CompatibilityResult::Incompatible
        );
    }

    #[test]
    fn null_follows_reference_rules() {
        assert_eq!(
            is_assignable(
                &VerificationType::Null,
                &object("java/lang/String"),
                &hierarchy()
            ),
            CompatibilityResult::Compatible
        );
        assert_eq!(
            is_assignable(
                &VerificationType::Null,
                &array(VerificationType::Integer),
                &hierarchy()
            ),
            CompatibilityResult::Compatible
        );
        assert_eq!(
            is_assignable(
                &VerificationType::Null,
                &VerificationType::Null,
                &hierarchy()
            ),
            CompatibilityResult::Compatible
        );
        assert_eq!(
            is_assignable(
                &object("java/lang/String"),
                &VerificationType::Null,
                &hierarchy()
            ),
            CompatibilityResult::Incompatible
        );
    }

    #[test]
    fn reference_relations_use_hierarchy() {
        assert_eq!(
            is_assignable(
                &object("java/lang/String"),
                &object("java/lang/Object"),
                &hierarchy()
            ),
            CompatibilityResult::Compatible
        );
        assert_eq!(
            is_assignable(
                &object("java/lang/String"),
                &object("java/lang/CharSequence"),
                &hierarchy()
            ),
            CompatibilityResult::Compatible
        );
        assert_eq!(
            is_assignable(
                &object("java/lang/Object"),
                &object("java/lang/String"),
                &hierarchy()
            ),
            CompatibilityResult::Incompatible
        );
        assert_eq!(
            is_assignable(
                &object("java/lang/String"),
                &object("com/example/Unknown"),
                &hierarchy()
            ),
            CompatibilityResult::Unknown
        );
        assert_eq!(
            is_assignable(
                &object("com/example/Unknown"),
                &object("java/lang/Object"),
                &hierarchy()
            ),
            CompatibilityResult::Compatible
        );
    }

    #[test]
    fn array_rules_follow_jvms() {
        let int_array = array(VerificationType::Integer);
        let string_array = array(object("java/lang/String"));
        let object_array = array(object("java/lang/Object"));
        let h = hierarchy();
        for target in [
            "java/lang/Object",
            "java/lang/Cloneable",
            "java/io/Serializable",
        ] {
            assert_eq!(
                is_assignable(&int_array, &object(target), &h),
                CompatibilityResult::Compatible
            );
        }
        assert_eq!(
            is_assignable(&int_array, &object("java/lang/String"), &h),
            CompatibilityResult::Incompatible
        );
        // Reference arrays are covariant.
        assert_eq!(
            is_assignable(&string_array, &object_array, &h),
            CompatibilityResult::Compatible
        );
        assert_eq!(
            is_assignable(&object_array, &string_array, &h),
            CompatibilityResult::Incompatible
        );
        // Primitive arrays require exact components.
        assert_eq!(
            is_assignable(&int_array, &array(VerificationType::Float), &h),
            CompatibilityResult::Incompatible
        );
        assert_eq!(
            is_assignable(&int_array, &int_array, &h),
            CompatibilityResult::Compatible
        );
        // Class types are never arrays.
        assert_eq!(
            is_assignable(&object("java/lang/String"), &string_array, &h),
            CompatibilityResult::Incompatible
        );
        // Multi-dimensional recursion.
        let nested = array(string_array.clone());
        let nested_target = array(object_array.clone());
        assert_eq!(
            is_assignable(&nested, &nested_target, &h),
            CompatibilityResult::Compatible
        );
    }

    #[test]
    fn uninitialized_keeps_allocation_identity() {
        let site_a = VerificationType::Uninitialized(UninitializedObject {
            allocation_site: 4,
            allocated_type: ObjectType::class("Test"),
        });
        let site_b = VerificationType::Uninitialized(UninitializedObject {
            allocation_site: 8,
            allocated_type: ObjectType::class("Test"),
        });
        let h = hierarchy();
        assert_eq!(
            is_assignable(&site_a, &site_a, &h),
            CompatibilityResult::Compatible
        );
        assert_eq!(
            is_assignable(&site_a, &site_b, &h),
            CompatibilityResult::Incompatible
        );
        assert_eq!(
            is_assignable(&site_a, &object("Test"), &h),
            CompatibilityResult::Incompatible
        );
        assert_eq!(
            is_assignable(&VerificationType::UninitializedThis, &object("Test"), &h),
            CompatibilityResult::Incompatible
        );
        assert_eq!(
            is_assignable(
                &VerificationType::UninitializedThis,
                &VerificationType::UninitializedThis,
                &h
            ),
            CompatibilityResult::Compatible
        );
    }

    #[test]
    fn top_is_never_assignable() {
        let h = hierarchy();
        assert_eq!(
            is_assignable(&VerificationType::Top, &VerificationType::Integer, &h),
            CompatibilityResult::Incompatible
        );
        assert_eq!(
            is_assignable(&VerificationType::Integer, &VerificationType::Top, &h),
            CompatibilityResult::Incompatible
        );
    }
}
