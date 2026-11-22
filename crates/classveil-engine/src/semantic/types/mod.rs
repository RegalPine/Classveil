//! JVM Verification Type System (JRX-M2-005).
//!
//! Abstract verification types for operand stack values, local variable
//! slots and StackMapTable frames. This is not the Java source type
//! system: `Integer` covers the whole JVM integer category, and precise
//! source types are recovered later (M3+).

pub mod compatibility;
pub mod hierarchy;
pub mod merge;
pub mod verification_type;

pub use compatibility::{CompatibilityResult, is_assignable};
pub use hierarchy::{BuiltinHierarchy, ClassHierarchy, HierarchyRelation};
pub use merge::{MergeDomain, TypeMergeResult, merge_types};
pub use verification_type::{
    ArrayType, ObjectType, ReferenceClassType, UninitializedObject, VerificationType,
};
