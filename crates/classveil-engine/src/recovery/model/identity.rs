//! Stable semantic identity (JRX-M4-002 §3.3).
//!
//! Identity rules frozen for the whole subsystem: identifiers are
//! strings derived from the *content* an entity stands for (class +
//! member + bytecode anchor), never from a `Vec` index; they are unique
//! inside the owning model, deterministic for the same input and build
//! strategy, and cross-model references carry the model or artifact
//! context. Identifiers are persisted and queried, so they must be
//! stable across runs and platform-independent.

use serde::Serialize;

/// Maximum length of a generated identifier (defence against unbounded
/// metadata strings; JRX-M4-001 §18 forbids unbounded artifacts).
pub const MAX_ID_LENGTH: usize = 512;

macro_rules! define_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
        pub struct $name(pub String);

        impl $name {
            /// Borrows the identifier text.
            pub fn as_str(&self) -> &str {
                &self.0
            }

            /// Whether the identifier satisfies the identity rules.
            pub fn is_well_formed(&self) -> bool {
                is_well_formed_id(&self.0)
            }

            /// Builds an identifier from its parts, prefixing the kind
            /// tag used by the model tables.
            pub fn build(prefix: &str, parts: &[&str]) -> Self {
                Self(normalize_id(&format!(
                    "{prefix}:{}",
                    parts.join(":")
                )))
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                Self(value)
            }
        }
    };
}

define_id!(
    /// Identity of one [`super::JavaSemanticModel`].
    SemanticModelId
);
define_id!(
    /// Identity of one Java type entity.
    JavaTypeId
);
define_id!(
    /// Identity of one Java declaration.
    JavaDeclarationId
);
define_id!(
    /// Identity of one Java expression.
    JavaExpressionId
);
define_id!(
    /// Identity of one Java statement.
    JavaStatementId
);
define_id!(
    /// Identity of one Java scope.
    JavaScopeId
);
define_id!(
    /// Identity of one Java method.
    JavaMethodId
);
define_id!(
    /// Identity of one Java field.
    JavaFieldId
);
define_id!(
    /// Identity of one Java variable (local, parameter, resource, ...).
    JavaVariableId
);
define_id!(
    /// Identity of one control structure.
    JavaControlId
);

/// Whether an identifier is non-empty, bounded and free of whitespace
/// or control characters (identity persistence requirement: identifiers
/// appear in reports, source maps and stored artifacts).
pub fn is_well_formed_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_LENGTH
        && !id.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Normalizes an identifier deterministically: trims, replaces
/// whitespace and control characters with `_`, and keeps the result
/// within [`MAX_ID_LENGTH`].
///
/// An over-long identifier is not simply cut short — that would collapse
/// two different entities onto one identity. It is shortened to a
/// boundary-safe prefix plus a digest of the whole normalized text, so
/// the id stays bounded, stays well formed and stays injective in
/// practice (frozen plan decision 5: deterministic ids).
pub fn normalize_id(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.trim().chars() {
        if ch.is_whitespace() || ch.is_control() {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    if out.len() <= MAX_ID_LENGTH {
        return out;
    }
    let digest = identity_digest(&out);
    // `~` plus 16 hex digits: the marker is not a legal identifier
    // character in the inputs this model builds, so a shortened id can
    // never be mistaken for a complete one.
    let suffix = format!("~{digest:016x}");
    let mut end = MAX_ID_LENGTH - suffix.len();
    while !out.is_char_boundary(end) {
        end -= 1;
    }
    out.truncate(end);
    out.push_str(&suffix);
    out
}

/// FNV-1a over the bytes of an already-normalized identifier.
///
/// Chosen because it is a fixed function of the input available from
/// `std` alone: no dependency, no `Hash` seed that varies per run.
fn identity_digest(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Deterministic identifier construction helpers.
///
/// Every builder is a pure function of the facts it is given, so the
/// same class file always produces the same identifiers (frozen plan
/// decision 5: same input, byte-identical output).
pub struct SemanticIdBuilder;

impl SemanticIdBuilder {
    /// Type identity inside a model context: `type:<ctx>:<binary>`.
    pub fn type_id(model_context: &str, binary_name: &str) -> JavaTypeId {
        JavaTypeId::build("type", &[model_context, binary_name])
    }

    /// Array type identity, distinguished by dimensions.
    pub fn array_type_id(model_context: &str, component: &str, dimensions: u16) -> JavaTypeId {
        JavaTypeId::build(
            "type",
            &[model_context, component, &format!("arr{dimensions}")],
        )
    }

    /// Declaration identity: `decl:<owner>:<kind>:<name>:<signature>`.
    pub fn declaration_id(
        owner: &str,
        kind: &str,
        name: &str,
        signature: &str,
    ) -> JavaDeclarationId {
        JavaDeclarationId::build("decl", &[owner, kind, name, signature])
    }

    /// Method identity, keyed by the JVM name-and-descriptor pair.
    pub fn method_id(class_context: &str, name: &str, descriptor: &str) -> JavaMethodId {
        JavaMethodId::build("method", &[class_context, name, descriptor])
    }

    /// Field identity.
    pub fn field_id(class_context: &str, name: &str, descriptor: &str) -> JavaFieldId {
        JavaFieldId::build("field", &[class_context, name, descriptor])
    }

    /// Expression identity, anchored at the producing SSA value.
    ///
    /// The SSA value number is stable inside one `MethodIR` (contract
    /// §4), so the identifier survives re-ordering of model vectors.
    pub fn expression_id(method_context: &str, ssa_value: u32) -> JavaExpressionId {
        JavaExpressionId::build("expr", &[method_context, &format!("v{ssa_value}")])
    }

    /// Identity of an expression that has no SSA value of its own.
    ///
    /// Java syntax sometimes needs more nodes than the JVM has values for:
    /// the array or field target of a store expression, the literal
    /// segments of a recognized concatenation. Those nodes still need a
    /// unique, deterministic id, so they are keyed by the SSA value they
    /// were derived from plus an ordinal inside that derivation
    /// (JRX-M4-002 §3.3, JRX-M4-003 §6.3).
    pub fn synthetic_expression_id(
        method_context: &str,
        ssa_value: u32,
        ordinal: u32,
    ) -> JavaExpressionId {
        JavaExpressionId::build(
            "expr",
            &[method_context, &format!("v{ssa_value}~s{ordinal}")],
        )
    }

    /// Statement identity, anchored at the block start offset and the
    /// statement ordinal inside that block.
    ///
    /// The pair is one semantic anchor: the ordinal only counts inside
    /// the block named by the offset, so splitting them across separator
    /// levels would suggest they can vary independently.
    pub fn statement_id(method_context: &str, block_offset: u32, ordinal: u32) -> JavaStatementId {
        JavaStatementId::build(
            "stmt",
            &[method_context, &format!("@{block_offset}#{ordinal}")],
        )
    }

    /// Identity of a control-transfer statement published by control-flow
    /// recovery (JRX-M4-005 §12.3 step 8).
    ///
    /// `break`/`continue`/label statements have no bytecode instruction of
    /// their own: they name the jump that produced them, so the anchor is
    /// the jumping block's leader offset plus the transfer index inside
    /// that block. The prefix differs from [`Self::statement_id`] because
    /// the same offset already carries the ordinary statements of that
    /// block, and two structures must not share one identity (§16.1
    /// `StatementOwnershipValidator`).
    pub fn transfer_id(method_context: &str, block_offset: u32, index: u32) -> JavaStatementId {
        JavaStatementId::build(
            "stmt",
            &[method_context, &format!("@{block_offset}~t{index}")],
        )
    }

    /// Java block identity: `block:<ctx>:<anchor>`.
    ///
    /// A block is carried by the statement identity type (JRX-M4-002
    /// §8.4 calls `block_id` "a statement identity of `Block` kind"), but
    /// it needs its own prefix: the model tables count statement and
    /// block identities separately (JRX-M4-002 §14.1), so reusing the
    /// `stmt:` namespace would make a block and one of its member
    /// statements indistinguishable in a report.
    ///
    /// The anchor is a semantic one: a CFG-derived block is named by its
    /// leader bytecode offset, the method body by the literal `body`.
    pub fn block_id(method_context: &str, anchor: &str) -> JavaStatementId {
        JavaStatementId::build("block", &[method_context, anchor])
    }

    /// Scope identity, keyed by kind and lexical anchor.
    pub fn scope_id(method_context: &str, kind: &str, anchor: &str) -> JavaScopeId {
        JavaScopeId::build("scope", &[method_context, kind, anchor])
    }

    /// Control structure identity, anchored at its entry block offset.
    pub fn control_id(method_context: &str, kind: &str, entry_offset: u32) -> JavaControlId {
        JavaControlId::build("ctrl", &[method_context, kind, &format!("@{entry_offset}")])
    }

    /// Variable identity, keyed by slot and first live offset — the
    /// pair that defines a slot lifetime fragment (JRX-M4-007 §6).
    pub fn variable_id(method_context: &str, slot: u16, start_offset: u32) -> JavaVariableId {
        JavaVariableId::build("var", &[method_context, &format!("s{slot}@{start_offset}")])
    }

    /// Model identity for one class artifact.
    pub fn model_id(class_context: &str, schema: &str) -> SemanticModelId {
        SemanticModelId::build("model", &[class_context, schema])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builders_are_deterministic_and_distinct() {
        let a = SemanticIdBuilder::expression_id("Test.m:()I", 7);
        let b = SemanticIdBuilder::expression_id("Test.m:()I", 7);
        let c = SemanticIdBuilder::expression_id("Test.m:()I", 8);
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a.as_str(), "expr:Test.m:()I:v7");
        assert!(a.is_well_formed());
    }

    #[test]
    fn ids_never_embed_vector_indices() {
        // Anchors are semantic (offset, slot, SSA value, signature),
        // so re-ordering a table cannot rename an entity.
        let stmt = SemanticIdBuilder::statement_id("Test.m:()V", 12, 0);
        assert_eq!(stmt.as_str(), "stmt:Test.m:()V:@12#0");
        let var = SemanticIdBuilder::variable_id("Test.m:()V", 3, 8);
        assert_eq!(var.as_str(), "var:Test.m:()V:s3@8");
    }

    #[test]
    fn transfer_identity_is_distinct_from_the_block_statements() {
        let ordinary = SemanticIdBuilder::statement_id("Test.m:()V", 12, 0);
        let transfer = SemanticIdBuilder::transfer_id("Test.m:()V", 12, 0);
        assert_eq!(transfer.as_str(), "stmt:Test.m:()V:@12~t0");
        // The same jump at the same offset never collides with a statement
        // of that block, and transfers are indexed inside the block.
        assert_ne!(transfer, ordinary);
        assert_ne!(
            transfer,
            SemanticIdBuilder::transfer_id("Test.m:()V", 12, 1)
        );
        assert_eq!(
            SemanticIdBuilder::transfer_id("Test.m:()V", 12, 1),
            SemanticIdBuilder::transfer_id("Test.m:()V", 12, 1)
        );
        assert!(transfer.is_well_formed());
    }

    #[test]
    fn block_identity_uses_its_own_namespace() {
        let block = SemanticIdBuilder::block_id("Test.m:()V", "@12");
        let member = SemanticIdBuilder::statement_id("Test.m:()V", 12, 0);
        assert_eq!(block.as_str(), "block:Test.m:()V:@12");
        // A block and a statement of the same anchor must never collide.
        assert_ne!(block, member);
        assert!(block.is_well_formed());
        assert_eq!(
            SemanticIdBuilder::block_id("Test.m:()V", "body"),
            SemanticIdBuilder::block_id("Test.m:()V", "body")
        );
    }

    #[test]
    fn normalization_replaces_whitespace_and_control() {
        let id = JavaTypeId::build("type", &["bad name", "a\u{1}b"]);
        assert_eq!(id.as_str(), "type:bad_name:a_b");
        assert!(id.is_well_formed());
        assert!(!JavaTypeId(String::new()).is_well_formed());
        assert!(!JavaTypeId("with space".into()).is_well_formed());
    }

    #[test]
    fn normalization_is_char_boundary_safe() {
        let long = "字".repeat(400);
        let prefixed = format!("type:{long}");
        let normalized = normalize_id(&prefixed);
        assert!(normalized.len() <= MAX_ID_LENGTH);
        assert!(normalized.is_char_boundary(normalized.len()));
        assert!(
            JavaTypeId(normalized.clone()).is_well_formed(),
            "a bounded id must stay usable, not be reported as malformed"
        );
        // Shortening must not merge two identities: the digest covers the
        // whole text, so a trailing difference survives truncation.
        let sibling = format!("type:{}字x", long);
        assert_ne!(normalize_id(&sibling), normalized);
        assert!(JavaTypeId(normalize_id(&sibling)).is_well_formed());
    }

    #[test]
    fn ids_sort_deterministically() {
        let mut ids = Vec::from([
            SemanticIdBuilder::method_id("Test", "m", "()V"),
            SemanticIdBuilder::method_id("Test", "a", "()I"),
            SemanticIdBuilder::method_id("Test", "m", "()I"),
        ]);
        ids.sort();
        let texts: Vec<String> = ids.iter().map(|id| id.to_string()).collect();
        assert_eq!(
            texts,
            vec![
                "method:Test:a:()I",
                "method:Test:m:()I",
                "method:Test:m:()V",
            ]
        );
    }
}
