//! Single-pair verification type merge (JRX-M2-005 §12).
//!
//! M2 defines the merge rule for one pair of types at a join point; the
//! whole-method fixed-point iteration over a CFG belongs to M3. Stack
//! and local-variable merge domains are distinct: Top absorbs in locals
//! but is illegal on the operand stack.

use super::compatibility::{CompatibilityResult, reference_assignable};
use super::hierarchy::ClassHierarchy;
use super::verification_type::{ObjectType, ReferenceClassType, VerificationType};
use VerificationType::{Null, Object, Top};

/// Where the merge happens (JRX-M2-005 §12.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeDomain {
    /// Local variable slots: Top absorbs any type.
    Locals,
    /// Operand stack values: Top is never legal.
    Stack,
}

/// Outcome of merging one type pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeMergeResult {
    /// The least common verification type.
    Merged(VerificationType),
    /// The paths cannot be reconciled.
    Incompatible,
    /// Hierarchy metadata is missing; no conclusion may be drawn.
    Unknown,
}

/// Merges two verification types at a join point (JVMS 4.10.1.4).
pub fn merge_types(
    left: &VerificationType,
    right: &VerificationType,
    domain: MergeDomain,
    hierarchy: &dyn ClassHierarchy,
) -> TypeMergeResult {
    // Top handling is domain-specific.
    if matches!(left, Top) || matches!(right, Top) {
        return match domain {
            MergeDomain::Locals => TypeMergeResult::Merged(Top),
            MergeDomain::Stack => TypeMergeResult::Incompatible,
        };
    }
    if left == right {
        return TypeMergeResult::Merged(left.clone());
    }
    match (left, right) {
        // Null is absorbed by any reference type.
        (Null, Object(_)) => TypeMergeResult::Merged(right.clone()),
        (Object(_), Null) => TypeMergeResult::Merged(left.clone()),
        // Two initialized references merge to their common supertype.
        (Object(a), Object(b)) => merge_references(a, b, hierarchy),
        // Everything else (primitive mismatch, uninitialized identity
        // mismatch, uninitializedThis vs initialized, returnAddress,
        // null vs uninitialized) cannot be reconciled.
        _ => TypeMergeResult::Incompatible,
    }
}

fn merge_references(
    a: &ObjectType,
    b: &ObjectType,
    hierarchy: &dyn ClassHierarchy,
) -> TypeMergeResult {
    // One side already is a supertype of the other (interfaces included).
    match reference_assignable(b, a, hierarchy) {
        CompatibilityResult::Compatible => return TypeMergeResult::Merged(Object(a.clone())),
        CompatibilityResult::Unknown => return TypeMergeResult::Unknown,
        CompatibilityResult::Incompatible => {}
    }
    match reference_assignable(a, b, hierarchy) {
        CompatibilityResult::Compatible => return TypeMergeResult::Merged(Object(b.clone())),
        CompatibilityResult::Unknown => return TypeMergeResult::Unknown,
        CompatibilityResult::Incompatible => {}
    }
    match (&a.class_type, &b.class_type) {
        // Two classes: least common ancestor along the superclass chain
        // (JVMS 4.10.1.4; interfaces participate in assignability above,
        // not in the chain walk).
        (ReferenceClassType::Class(name_a), ReferenceClassType::Class(_)) => {
            let mut chain = Vec::new();
            let mut unknown = false;
            super_chain(name_a, hierarchy, &mut chain, &mut unknown);
            for ancestor in &chain {
                let candidate = ObjectType::class(ancestor.clone());
                match reference_assignable(b, &candidate, hierarchy) {
                    CompatibilityResult::Compatible => {
                        return TypeMergeResult::Merged(Object(candidate));
                    }
                    CompatibilityResult::Unknown => return TypeMergeResult::Unknown,
                    CompatibilityResult::Incompatible => {}
                }
            }
            if unknown {
                TypeMergeResult::Unknown
            } else {
                TypeMergeResult::Merged(VerificationType::object("java/lang/Object"))
            }
        }
        // Two arrays: reference components merge covariantly; anything
        // else falls back to Object (both arrays are assignable to it).
        (ReferenceClassType::Array(array_a), ReferenceClassType::Array(array_b)) => {
            match (array_a.component.as_ref(), array_b.component.as_ref()) {
                (Object(component_a), Object(component_b)) => {
                    match merge_references(component_a, component_b, hierarchy) {
                        TypeMergeResult::Merged(Object(component)) => {
                            match ObjectType::array(Object(component)) {
                                Some(array) => TypeMergeResult::Merged(Object(array)),
                                None => TypeMergeResult::Incompatible,
                            }
                        }
                        TypeMergeResult::Unknown => TypeMergeResult::Unknown,
                        _ => TypeMergeResult::Merged(VerificationType::object("java/lang/Object")),
                    }
                }
                _ => TypeMergeResult::Merged(VerificationType::object("java/lang/Object")),
            }
        }
        // Array vs class: no shared array supertype was found above, so
        // Object is the least common supertype.
        _ => TypeMergeResult::Merged(VerificationType::object("java/lang/Object")),
    }
}

/// Superclass chain from (excluding) `name` up to the root, most specific
/// first. Bounded; missing metadata sets `unknown`.
fn super_chain(
    name: &str,
    hierarchy: &dyn ClassHierarchy,
    out: &mut Vec<String>,
    unknown: &mut bool,
) {
    let mut current = name.to_string();
    for _ in 0..1024 {
        match hierarchy.super_class(&current) {
            Some(Some(parent)) => {
                out.push(parent.clone());
                current = parent;
            }
            Some(None) => return,
            None => {
                *unknown = true;
                return;
            }
        }
    }
    *unknown = true;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantic::types::hierarchy::BuiltinHierarchy;
    use crate::semantic::types::verification_type::UninitializedObject;

    fn h() -> BuiltinHierarchy {
        BuiltinHierarchy::new()
    }

    fn object(name: &str) -> VerificationType {
        VerificationType::object(name)
    }

    fn array(component: VerificationType) -> VerificationType {
        VerificationType::Object(ObjectType::array(component).unwrap())
    }

    fn merged(left: &VerificationType, right: &VerificationType) -> TypeMergeResult {
        merge_types(left, right, MergeDomain::Locals, &h())
    }

    #[test]
    fn identical_types_merge_to_themselves() {
        for value in [
            VerificationType::Integer,
            VerificationType::Long,
            VerificationType::Null,
            object("java/lang/String"),
            VerificationType::UninitializedThis,
        ] {
            assert_eq!(
                merged(&value, &value),
                TypeMergeResult::Merged(value.clone())
            );
        }
    }

    #[test]
    fn different_primitives_are_incompatible() {
        assert_eq!(
            merged(&VerificationType::Integer, &VerificationType::Float),
            TypeMergeResult::Incompatible
        );
        assert_eq!(
            merged(&VerificationType::Long, &VerificationType::Double),
            TypeMergeResult::Incompatible
        );
        assert_eq!(
            merged(&VerificationType::Integer, &object("java/lang/Object")),
            TypeMergeResult::Incompatible
        );
    }

    #[test]
    fn reference_merge_finds_common_supertype() {
        // Subtype absorbed by supertype.
        assert_eq!(
            merged(&object("java/lang/String"), &object("java/lang/Object")),
            TypeMergeResult::Merged(object("java/lang/Object"))
        );
        // Sibling classes merge along the superclass chain to Object
        // (interfaces participate in assignability, not the chain walk).
        assert_eq!(
            merged(&object("java/lang/String"), &object("java/lang/Integer")),
            TypeMergeResult::Merged(object("java/lang/Object"))
        );
        assert_eq!(
            merged(
                &object("java/lang/String"),
                &object("java/lang/StringBuilder")
            ),
            TypeMergeResult::Merged(object("java/lang/Object"))
        );
        // Chain LCA below Object: ArrayList and java/util/AbstractList.
        assert_eq!(
            merged(
                &object("java/util/ArrayList"),
                &object("java/util/AbstractCollection")
            ),
            TypeMergeResult::Merged(object("java/util/AbstractCollection"))
        );
    }

    #[test]
    fn null_merge_is_absorbed_by_reference() {
        assert_eq!(
            merged(&VerificationType::Null, &object("java/lang/String")),
            TypeMergeResult::Merged(object("java/lang/String"))
        );
        assert_eq!(
            merged(&object("java/lang/String"), &VerificationType::Null),
            TypeMergeResult::Merged(object("java/lang/String"))
        );
        assert_eq!(
            merged(&VerificationType::Null, &VerificationType::Integer),
            TypeMergeResult::Incompatible
        );
    }

    #[test]
    fn array_merge_rules() {
        // Same primitive component.
        let int_array = array(VerificationType::Integer);
        assert_eq!(
            merged(&int_array, &int_array),
            TypeMergeResult::Merged(int_array.clone())
        );
        // Different primitive components: Object is the common supertype.
        assert_eq!(
            merged(&int_array, &array(VerificationType::Float)),
            TypeMergeResult::Merged(object("java/lang/Object"))
        );
        // Reference components merge covariantly.
        assert_eq!(
            merged(
                &array(object("java/lang/String")),
                &array(object("java/lang/Integer"))
            ),
            TypeMergeResult::Merged(array(object("java/lang/Object")))
        );
        // Array vs class.
        assert_eq!(
            merged(&int_array, &object("java/lang/String")),
            TypeMergeResult::Merged(object("java/lang/Object"))
        );
    }

    #[test]
    fn uninitialized_merge_keeps_identity() {
        let site = VerificationType::Uninitialized(UninitializedObject {
            allocation_site: 4,
            allocated_type: ObjectType::class("Test"),
        });
        let other = VerificationType::Uninitialized(UninitializedObject {
            allocation_site: 8,
            allocated_type: ObjectType::class("Test"),
        });
        assert_eq!(merged(&site, &site), TypeMergeResult::Merged(site.clone()));
        assert_eq!(merged(&site, &other), TypeMergeResult::Incompatible);
        assert_eq!(
            merged(&site, &object("Test")),
            TypeMergeResult::Incompatible
        );
        assert_eq!(
            merged(&VerificationType::UninitializedThis, &object("Test")),
            TypeMergeResult::Incompatible
        );
    }

    #[test]
    fn missing_metadata_yields_unknown() {
        assert_eq!(
            merged(&object("com/example/A"), &object("com/example/B")),
            TypeMergeResult::Unknown
        );
        assert_eq!(
            merged(&object("java/lang/String"), &object("com/example/B")),
            TypeMergeResult::Unknown
        );
    }

    #[test]
    fn top_domains_differ() {
        assert_eq!(
            merge_types(
                &VerificationType::Top,
                &VerificationType::Integer,
                MergeDomain::Locals,
                &h()
            ),
            TypeMergeResult::Merged(VerificationType::Top)
        );
        assert_eq!(
            merge_types(
                &VerificationType::Top,
                &VerificationType::Integer,
                MergeDomain::Stack,
                &h()
            ),
            TypeMergeResult::Incompatible
        );
        assert_eq!(
            merge_types(
                &VerificationType::Top,
                &VerificationType::Top,
                MergeDomain::Stack,
                &h()
            ),
            TypeMergeResult::Incompatible
        );
    }
}
