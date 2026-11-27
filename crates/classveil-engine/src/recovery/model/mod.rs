//! Java Semantic Model assembly (JRX-M4-002 §3).
//!
//! This module is the single language-level contract between the
//! recovery stages (M4-B … M4-F), the AST builder (M4-G) and the source
//! generator (M4-H). It owns no bytecode parsing and no analysis: the
//! facts come from M1/M2/M3 through [`super::adapter`], and this
//! module only interprets them as Java language constructs.
//!
//! Field placement follows JRX-M4-002 §3.1 with one deliberate
//! deviation that is recorded here and in the acceptance report: a
//! method body is stored exactly once, inside its declaration
//! ([`JavaMethodSemantic::body`], §5.5). [`JavaSemanticModel::method_bodies`]
//! is therefore the deterministic *index* of methods that have a body,
//! not a second copy of the content — duplicating the tree would make
//! the identity-integrity validators (§14.1) check a self-inflicted
//! consistency problem instead of the real one.

pub mod declarations;
pub mod identity;
pub mod provenance;
pub mod semantics;
pub mod types;
pub mod validate;

use serde::Serialize;

use validate::{SemanticModelValidationResult, ValidationPolicy};

use super::{RecoveryDiagnostic, RecoveryStatus, limits::RecoveryStatistics};

pub use declarations::{
    AnnotationVisibility, DESCRIPTOR_ORIGIN, DeclarationKind, DeclarationRef,
    JavaAnnotationElement, JavaAnnotationSemantic, JavaClassKind, JavaClassSemantic,
    JavaDeclaration, JavaDeclarationTable, JavaFieldSemantic, JavaMethodKind, JavaMethodSemantic,
    JavaModifier, JavaModifierSet, JavaParameterSemantic, SignatureFacts, Visibility,
    binary_name_of, classify_class, collection_view_signature, formal_type_parameter_display,
    generic_return_argument, member_type_in_scope, method_signature_display_in,
    parse_formal_type_parameters, primitive_from_descriptor_char, signature_binary_names,
    signature_display, signature_display_in, signature_raw_type_arguments,
    signature_type_arguments, source_type_name, split_binary_name,
};
pub use identity::{
    JavaControlId, JavaDeclarationId, JavaExpressionId, JavaFieldId, JavaMethodId, JavaScopeId,
    JavaStatementId, JavaTypeId, JavaVariableId, SemanticIdBuilder, SemanticModelId,
    is_well_formed_id, normalize_id,
};
pub use provenance::{
    InferenceKind, ProvenanceRecord, ProvenanceTable, SemanticConfidence, SemanticNodeStatus,
    SemanticOrigin, SemanticUncertainty, SourceOrigin, UncertaintyReason,
};
pub use semantics::{
    ControlTransferKind, EvaluationOrder, InvocationKind, InvocationSurface, JavaBlockSemantic,
    JavaConstantSemantic, JavaControlKind, JavaControlSemantic, JavaControlTransfer,
    JavaExpressionKind, JavaExpressionProperties, JavaExpressionSemantic, JavaInvocationSemantic,
    JavaMethodBodySemantic, JavaMethodReference, JavaOperator, JavaScopeSemantic,
    JavaStatementKind, JavaStatementSemantic, JavaVariableKind, JavaVariableSemantic, ScopeKind,
    ValueCategory,
};
pub use types::{
    JavaArrayType, JavaClassType, JavaIntersectionType, JavaParameterizedType, JavaTypeArgument,
    JavaTypeKind, JavaTypeRef, JavaTypeSemantic, JavaTypeTable, JavaTypeVariable, JavaWildcardType,
    PrimitiveType, TypeOrigin, TypeResolutionStatus, WildcardVariance,
};

/// Schema version of the semantic model (JRX-M4-002 §16.2).
///
/// Compatibility is declared per §16.3: the major number changes only
/// with an incompatible model change, a minor change is additive, a
/// patch change never alters semantics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct SemanticSchemaVersion {
    /// Incompatible model changes.
    pub major: u16,
    /// Backward-compatible extensions.
    pub minor: u16,
    /// Semantics-preserving fixes.
    pub patch: u16,
}

impl SemanticSchemaVersion {
    /// The schema produced by this implementation (M4, V1).
    pub const V1: Self = Self {
        major: 1,
        minor: 0,
        patch: 0,
    };

    /// Current schema version of the model.
    pub fn current() -> Self {
        Self::V1
    }

    /// Whether a model written with `other` can be read by this
    /// implementation: same major, not newer minor (§16.3).
    pub fn is_compatible_with(self, other: Self) -> bool {
        self.major == other.major && self.minor >= other.minor
    }

    /// Dotted version text used in reports and artifact headers.
    pub fn text(self) -> String {
        format!("{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl std::fmt::Display for SemanticSchemaVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Consistency state of the whole model (JRX-M4-002 §15.3).
///
/// Distinct from [`SemanticNodeStatus`], which describes one node: a
/// model can be `Partial` because some nodes are incomplete even though
/// every individual claim is internally consistent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum SemanticModelStatus {
    /// Every integrity constraint holds and no node is degraded.
    Valid,
    /// Integrity holds, but warnings (inference-heavy nodes) exist.
    ValidWithWarnings,
    /// Some structures are known to be incomplete.
    Partial,
    /// An integrity constraint is violated; the model must not publish.
    Invalid,
}

impl SemanticModelStatus {
    /// Whether the model may be handed to the AST builder.
    ///
    /// `Partial` stays usable (the generator degrades accordingly),
    /// `Invalid` never is (JRX-M4-002 §15.4: the validator must not
    /// patch semantics to hide an error).
    pub fn is_buildable(self) -> bool {
        !matches!(self, Self::Invalid)
    }

    /// Whether the model may be published as a complete result.
    pub fn is_publishable(self) -> bool {
        matches!(self, Self::Valid | Self::ValidWithWarnings)
    }

    /// Maps the model state onto the subsystem status space.
    pub fn to_recovery_status(self) -> RecoveryStatus {
        match self {
            Self::Valid => RecoveryStatus::Complete,
            Self::ValidWithWarnings => RecoveryStatus::Approximate,
            Self::Partial => RecoveryStatus::Partial,
            Self::Invalid => RecoveryStatus::Failed,
        }
    }

    /// Aggregation rank: the most restrictive state wins.
    fn rank(self) -> u8 {
        match self {
            Self::Valid => 0,
            Self::ValidWithWarnings => 1,
            Self::Partial => 2,
            Self::Invalid => 3,
        }
    }

    /// Aggregates model states; an empty set is `Invalid` because a
    /// model that was never assembled proves nothing.
    pub fn aggregate(statuses: impl IntoIterator<Item = Self>) -> Self {
        statuses
            .into_iter()
            .max_by_key(|status| status.rank())
            .unwrap_or(Self::Invalid)
    }
}

/// Node-level completeness summary of a model or one method body.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct SemanticNodeCensus {
    /// Nodes fully recovered.
    pub complete: u32,
    /// Nodes recovered with inference.
    pub approximate: u32,
    /// Nodes with known missing structure.
    pub partial: u32,
    /// Nodes hitting a capability boundary.
    pub unsupported: u32,
    /// Nodes violating a model invariant.
    pub invalid: u32,
}

impl SemanticNodeCensus {
    /// Total counted nodes.
    pub fn total(&self) -> u32 {
        self.complete
            .saturating_add(self.approximate)
            .saturating_add(self.partial)
            .saturating_add(self.unsupported)
            .saturating_add(self.invalid)
    }

    /// Folds one node status into the census (saturating: counters are
    /// reported, never used for allocation).
    pub fn add(&mut self, status: SemanticNodeStatus) {
        match status {
            SemanticNodeStatus::Complete => self.complete = self.complete.saturating_add(1),
            SemanticNodeStatus::Approximate => {
                self.approximate = self.approximate.saturating_add(1)
            }
            SemanticNodeStatus::Partial => self.partial = self.partial.saturating_add(1),
            SemanticNodeStatus::Unsupported => {
                self.unsupported = self.unsupported.saturating_add(1)
            }
            SemanticNodeStatus::Invalid => self.invalid = self.invalid.saturating_add(1),
        }
    }

    /// Merges another census in.
    pub fn merge(&mut self, other: &Self) {
        self.complete = self.complete.saturating_add(other.complete);
        self.approximate = self.approximate.saturating_add(other.approximate);
        self.partial = self.partial.saturating_add(other.partial);
        self.unsupported = self.unsupported.saturating_add(other.unsupported);
        self.invalid = self.invalid.saturating_add(other.invalid);
    }

    /// Model status implied by the census alone (§12.1, §15.3).
    pub fn implied_status(&self) -> SemanticModelStatus {
        if self.invalid > 0 {
            return SemanticModelStatus::Invalid;
        }
        if self.partial > 0 || self.unsupported > 0 {
            return SemanticModelStatus::Partial;
        }
        if self.approximate > 0 {
            return SemanticModelStatus::ValidWithWarnings;
        }
        SemanticModelStatus::Valid
    }
}

/// The complete Java language interpretation of one class artifact
/// (JRX-M4-002 §3.1).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JavaSemanticModel {
    /// Stable model identity.
    pub model_id: SemanticModelId,
    /// Schema the model conforms to.
    pub schema_version: SemanticSchemaVersion,
    /// The class-level declaration, owning members and bodies.
    pub class: JavaClassSemantic,
    /// Java type entities referenced anywhere in the model.
    pub type_table: JavaTypeTable,
    /// Declaration identity index.
    pub declaration_table: JavaDeclarationTable,
    /// Deterministic index of methods whose body was attached.
    pub method_bodies: Vec<JavaMethodId>,
    /// Per-node provenance records.
    pub provenance_table: ProvenanceTable,
    /// Findings collected while assembling the model.
    pub diagnostics: Vec<RecoveryDiagnostic>,
    /// Aggregate consistency state.
    pub status: SemanticModelStatus,
}

impl JavaSemanticModel {
    /// Assembles a model around one class declaration.
    ///
    /// The declaration table is indexed immediately so that every later
    /// stage can resolve references without walking vectors (§3.3 rule
    /// 2: no vector position may become an identity).
    pub fn new(class: JavaClassSemantic) -> Self {
        let model_context = class.internal_name.clone();
        let schema_version = SemanticSchemaVersion::current();
        let mut model = Self {
            model_id: SemanticIdBuilder::model_id(&model_context, &schema_version.text()),
            schema_version,
            class,
            type_table: JavaTypeTable::default(),
            declaration_table: JavaDeclarationTable::default(),
            method_bodies: Vec::new(),
            provenance_table: ProvenanceTable::new(),
            diagnostics: Vec::new(),
            status: SemanticModelStatus::Valid,
        };
        model.index_declarations();
        model.refresh_status();
        model
    }

    /// Model context string used when building identifiers: the internal
    /// name, so cross-model references carry artifact context (§3.3
    /// rule 4).
    pub fn context(&self) -> &str {
        &self.class.internal_name
    }

    /// Indexes class, field, method and nested-type declarations.
    fn index_declarations(&mut self) {
        let owner = self.class.internal_name.clone();
        let class_id = self.class.declaration_id.clone();
        self.declaration_table.register(
            &class_id,
            DeclarationRef {
                kind: DeclarationKind::Class,
                // The enclosing class of a nested type is only provable
                // from `InnerClasses`/`EnclosingMethod` evidence, which
                // the adapter records separately (§5.3: never guessed
                // from a `$` in the name).
                owner: None,
                name: Some(self.class.name.clone()),
            },
        );
        let field_names: Vec<String> = self
            .class
            .fields
            .iter()
            .map(|field| field.name.clone())
            .collect();
        for (index, name) in field_names.iter().enumerate() {
            let field = &self.class.fields[index];
            self.declaration_table.register(
                &field.declaration_id,
                DeclarationRef {
                    kind: DeclarationKind::Field,
                    owner: Some(owner.clone()),
                    name: Some(name.clone()),
                },
            );
        }
        let method_names: Vec<String> = self
            .class
            .methods
            .iter()
            .map(|method| method.name.clone())
            .collect();
        for (index, name) in method_names.iter().enumerate() {
            let method = &self.class.methods[index];
            self.declaration_table.register(
                &method.declaration_id,
                DeclarationRef {
                    kind: DeclarationKind::Method,
                    owner: Some(owner.clone()),
                    name: Some(name.clone()),
                },
            );
            let parameter_count = u16::try_from(method.parameters.len()).unwrap_or(u16::MAX);
            for position in 0..parameter_count {
                let parameter = &method.parameters[usize::from(position)];
                self.declaration_table.register(
                    &parameter.declaration_id,
                    DeclarationRef {
                        kind: DeclarationKind::Parameter,
                        owner: Some(method.method_id.as_str().to_string()),
                        name: parameter.name.clone(),
                    },
                );
            }
        }
    }

    /// Attaches a recovered body to its method declaration.
    ///
    /// Returns `false` — and keeps the model untouched — when the body
    /// belongs to another method, when no method with that identity
    /// exists, or when the declaration cannot carry a body at all
    /// (`abstract`/`native`, JRX-M4-002 §5.6). Attaching twice replaces
    /// the body without duplicating the index entry, so a re-run cannot
    /// accumulate stale structures.
    pub fn attach_body(&mut self, method_id: &JavaMethodId, body: JavaMethodBodySemantic) -> bool {
        if body.method_id != *method_id {
            return false;
        }
        let Some(method) = self
            .class
            .methods
            .iter_mut()
            .find(|method| method.method_id == *method_id)
        else {
            return false;
        };
        if !method.accepts_body() {
            return false;
        }
        if method.body.is_none() {
            self.method_bodies.push(method_id.clone());
        }
        method.body = Some(body);
        self.refresh_status();
        true
    }

    /// Body of one method, when attached.
    pub fn body(&self, method_id: &JavaMethodId) -> Option<&JavaMethodBodySemantic> {
        self.class
            .methods
            .iter()
            .find(|method| method.method_id == *method_id)
            .and_then(|method| method.body.as_ref())
    }

    /// Methods that may carry a body but do not have one yet.
    ///
    /// Used by the orchestration stage to report which work is still
    /// pending without re-deriving method metadata.
    pub fn pending_bodies(&self) -> Vec<JavaMethodId> {
        self.class
            .methods
            .iter()
            .filter(|method| method.accepts_body() && method.body.is_none())
            .map(|method| method.method_id.clone())
            .collect()
    }

    /// Whether the body index agrees with the declarations (§14.1).
    ///
    /// Every indexed method must exist, accept a body and carry one, and
    /// no method may carry a body without being indexed.
    pub fn body_index_matches_declarations(&self) -> bool {
        let indexed_bodies: usize = self
            .method_bodies
            .iter()
            .filter(|id| {
                self.class.methods.iter().any(|method| {
                    method.method_id == **id && method.accepts_body() && method.body.is_some()
                })
            })
            .count();
        let declared_bodies = self
            .class
            .methods
            .iter()
            .filter(|method| method.body.is_some())
            .count();
        indexed_bodies == self.method_bodies.len() && indexed_bodies == declared_bodies
    }

    /// Records provenance for one node (called by every stage that
    /// produces or rewrites a node).
    pub fn record_provenance(
        &mut self,
        node_id: &str,
        origin: SemanticOrigin,
        status: SemanticNodeStatus,
        uncertainties: Vec<SemanticUncertainty>,
    ) {
        self.provenance_table
            .record(node_id, origin, status, uncertainties);
    }

    /// Provenance record of one node.
    pub fn provenance_of(&self, node_id: &str) -> Option<&ProvenanceRecord> {
        self.provenance_table.get(node_id)
    }

    /// Whether the identifier names a node that exists in this model.
    ///
    /// The provenance table is deliberately not consulted: a record may
    /// not vouch for its own key, otherwise a dangling provenance entry
    /// would validate itself (JRX-M4-002 §14.2).
    pub fn contains_node(&self, id: &str) -> bool {
        if self.declaration_table.contains(id) || self.class.declaration_id.as_str() == id {
            return true;
        }
        if self.type_table.iter().any(|(type_id, _)| type_id == id) {
            return true;
        }
        let class = &self.class;
        if class
            .nested_types
            .iter()
            .chain(class.type_parameters.iter())
            .any(|type_id| type_id.as_str() == id)
        {
            return true;
        }
        if class
            .fields
            .iter()
            .any(|field| field.field_id.as_str() == id || field.declaration_id.as_str() == id)
        {
            return true;
        }
        class.methods.iter().any(|method| {
            method.method_id.as_str() == id
                || method.declaration_id.as_str() == id
                || method
                    .type_parameters
                    .iter()
                    .any(|type_id| type_id.as_str() == id)
                || method
                    .parameters
                    .iter()
                    .any(|parameter| parameter.declaration_id.as_str() == id)
                || method
                    .body
                    .as_ref()
                    .is_some_and(|body| body.contains_node(id))
        })
    }

    /// Adds a finding without changing the model status.
    pub fn push_diagnostic(&mut self, diagnostic: RecoveryDiagnostic) {
        self.diagnostics.push(diagnostic);
    }

    /// Collects every uncertainty recorded on the model, deterministically.
    ///
    /// Body-level uncertainties are merged with the provenance table so
    /// a report can list them once per node instead of per carrier.
    pub fn uncertainties(&self) -> Vec<(String, SemanticUncertainty)> {
        let mut collected: Vec<(String, SemanticUncertainty)> = self
            .provenance_table
            .iter()
            .flat_map(|(id, record)| {
                record
                    .uncertainties
                    .iter()
                    .cloned()
                    .map(|uncertainty| (id.to_string(), uncertainty))
                    .collect::<Vec<_>>()
            })
            .collect();
        for method in &self.class.methods {
            if let Some(body) = &method.body {
                for uncertainty in &body.uncertainty {
                    collected.push((method.method_id.as_str().to_string(), uncertainty.clone()));
                }
            }
        }
        collected.sort_by(|(left, a), (right, b)| (left, a.reason).cmp(&(right, b.reason)));
        collected
    }

    /// Distinct uncertainty reasons present in the model.
    pub fn uncertainty_reasons(&self) -> Vec<UncertaintyReason> {
        let mut reasons = self.provenance_table.uncertainty_reasons();
        for (_, uncertainty) in self.uncertainties() {
            if !reasons.contains(&uncertainty.reason) {
                reasons.push(uncertainty.reason);
            }
        }
        reasons.sort_by_key(|reason| reason.tag());
        reasons.dedup();
        reasons
    }

    /// Counts node statuses across declarations, bodies and the
    /// provenance table.
    pub fn census(&self) -> SemanticNodeCensus {
        let mut census = SemanticNodeCensus::default();
        census.add(self.class.status);
        for field in &self.class.fields {
            census.add(field.status);
        }
        for method in &self.class.methods {
            census.add(method.status);
            for parameter in &method.parameters {
                census.add(parameter.status);
            }
            if let Some(body) = &method.body {
                census.add(body.status);
                for statement in &body.statements {
                    census.add(statement.status);
                }
                for expression in &body.expressions {
                    census.add(expression.status);
                }
                for control in &body.controls {
                    census.add(control.status);
                }
                for variable in &body.variables {
                    census.add(variable.status);
                }
            }
        }
        for (_, record) in self.provenance_table.iter() {
            census.add(record.status);
        }
        census
    }

    /// Shape statistics for budgets and reports (JRX-M4-001 §18).
    ///
    /// Only the fields the model itself can prove are filled; AST node
    /// and source line counts are contributed by later stages.
    pub fn statistics(&self) -> RecoveryStatistics {
        let mut expressions = 0u32;
        let mut statements = 0u32;
        let mut regions = 0u32;
        for method in &self.class.methods {
            let Some(body) = &method.body else {
                continue;
            };
            expressions = expressions
                .saturating_add(u32::try_from(body.expressions.len()).unwrap_or(u32::MAX));
            statements =
                statements.saturating_add(u32::try_from(body.statements.len()).unwrap_or(u32::MAX));
            regions =
                regions.saturating_add(u32::try_from(body.controls.len()).unwrap_or(u32::MAX));
        }
        RecoveryStatistics {
            expressions,
            statements,
            regions,
            ..RecoveryStatistics::default()
        }
    }

    /// Number of semantic nodes reachable from the model.
    pub fn node_count(&self) -> usize {
        usize::try_from(self.census().total()).unwrap_or(usize::MAX)
    }

    /// Statements of one body in declaration order, for stage reuse.
    pub fn statements_of(&self, method_id: &JavaMethodId) -> Vec<JavaStatementSemantic> {
        self.body(method_id)
            .map(|body| body.statements.clone())
            .unwrap_or_default()
    }

    /// Recomputes [`Self::status`] from node statuses and findings.
    ///
    /// Blocking diagnostics are authoritative: a violation found by a
    /// validator must degrade the model even when every node claims to
    /// be complete (§15.4). The previously recorded status is kept when
    /// it is already stricter, so degradation is monotone.
    pub fn refresh_status(&mut self) {
        let implied = self.census().implied_status();
        let recorded = self.status;
        self.status = if self.diagnostics.iter().any(RecoveryDiagnostic::is_blocking) {
            SemanticModelStatus::Invalid
        } else {
            SemanticModelStatus::aggregate([implied, recorded])
        };
    }

    /// Validates the model under `policy` and stores the findings.
    ///
    /// The validator never mutates nodes: the result is returned to the
    /// caller, which decides whether to publish (JRX-M4-002 §15.4).
    pub fn validate(&self, policy: ValidationPolicy) -> SemanticModelValidationResult {
        validate::JavaSemanticModelValidator::new(policy).validate(self)
    }

    /// Iterates method declarations in class-file order.
    pub fn methods(&self) -> impl Iterator<Item = &JavaMethodSemantic> {
        self.class.methods.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{RecoveryStage, codes};
    use super::*;

    fn parameter(owner: &str, position: u16) -> JavaParameterSemantic {
        JavaParameterSemantic {
            declaration_id: SemanticIdBuilder::declaration_id(
                owner,
                "parameter",
                "p",
                &position.to_string(),
            ),
            name: None,
            parameter_type: JavaTypeRef::unknown(),
            position,
            modifiers: JavaModifierSet::default(),
            is_synthetic: false,
            is_mandated: false,
            name_origin: None,
            status: SemanticNodeStatus::Complete,
        }
    }

    fn method(name: &str, descriptor: &str, kind: JavaMethodKind) -> JavaMethodSemantic {
        JavaMethodSemantic::new(
            "com/example/Test",
            name,
            descriptor,
            JavaTypeRef::unknown(),
            vec![parameter("com/example/Test", 0)],
            kind,
            JavaModifierSet::default(),
            SemanticOrigin::from_metadata(vec![SourceOrigin::metadata("method")]),
            SemanticNodeStatus::Complete,
        )
    }

    fn class(methods: Vec<JavaMethodSemantic>) -> JavaClassSemantic {
        JavaClassSemantic {
            declaration_id: SemanticIdBuilder::declaration_id(
                "com/example/Test",
                "class",
                "Test",
                "",
            ),
            name: "Test".into(),
            binary_name: "com.example.Test".into(),
            internal_name: "com/example/Test".into(),
            package_name: Some("com.example".into()),
            class_kind: JavaClassKind::Class,
            modifiers: JavaModifierSet::default(),
            superclass: None,
            interfaces: Vec::new(),
            fields: Vec::new(),
            methods,
            nested_types: Vec::new(),
            type_parameters: Vec::new(),
            annotations: Vec::new(),
            signature: None,
            source_file: Some("Test.java".into()),
            major_version: 52,
            origin: SemanticOrigin::from_metadata(vec![SourceOrigin::metadata("class")]),
            status: SemanticNodeStatus::Complete,
        }
    }

    fn body_of(method: &JavaMethodSemantic) -> JavaMethodBodySemantic {
        JavaMethodBodySemantic {
            method_id: method.method_id.clone(),
            entry_block: None,
            blocks: Vec::new(),
            statements: Vec::new(),
            expressions: Vec::new(),
            controls: Vec::new(),
            scopes: Vec::new(),
            variables: Vec::new(),
            transfers: Vec::new(),
            origin: SemanticOrigin::synthetic(),
            status: SemanticNodeStatus::Complete,
            uncertainty: vec![SemanticUncertainty::new(
                UncertaintyReason::MissingMetadata,
                "parameter name is not recorded",
                vec![SourceOrigin::metadata("method")],
            )],
        }
    }

    #[test]
    fn model_identity_is_deterministic_and_contextual() {
        let first =
            JavaSemanticModel::new(class(vec![method("run", "()V", JavaMethodKind::Ordinary)]));
        let second =
            JavaSemanticModel::new(class(vec![method("run", "()V", JavaMethodKind::Ordinary)]));
        assert_eq!(first.model_id, second.model_id);
        assert_eq!(first.model_id.as_str(), "model:com/example/Test:1.0.0");
        assert!(first.model_id.is_well_formed());
        assert_eq!(first.context(), "com/example/Test");
    }

    #[test]
    fn declarations_are_indexed_without_vector_positions() {
        let model =
            JavaSemanticModel::new(class(vec![method("run", "()V", JavaMethodKind::Ordinary)]));
        assert_eq!(model.declaration_table.len(), 3);
        assert!(
            model
                .declaration_table
                .iter()
                .all(|(id, _)| is_well_formed_id(id))
        );
        let parameter_id =
            SemanticIdBuilder::declaration_id("com/example/Test", "parameter", "p", "0");
        assert_eq!(
            model
                .declaration_table
                .lookup(&parameter_id)
                .map(|entry| entry.kind),
            Some(DeclarationKind::Parameter)
        );
    }

    #[test]
    fn attaching_a_body_indexes_it_once() {
        let run = method("run", "()V", JavaMethodKind::Ordinary);
        let id = run.method_id.clone();
        let mut model = JavaSemanticModel::new(class(vec![run]));
        assert_eq!(model.pending_bodies(), vec![id.clone()]);
        assert!(model.attach_body(&id, body_of(model.class.methods.first().unwrap())));
        // A mismatched body owner is rejected instead of being grafted
        // onto an unrelated method.
        let other = method("other", "()V", JavaMethodKind::Ordinary);
        assert!(!model.attach_body(&other.method_id, body_of(&other)));
        assert!(model.body(&id).is_some());
        assert_eq!(model.method_bodies.len(), 1);
        assert!(model.body_index_matches_declarations());
        assert!(model.pending_bodies().is_empty());
    }

    #[test]
    fn methods_without_body_are_never_pending() {
        let native_method = method("nativeMethod", "()V", JavaMethodKind::Native);
        let native_id = native_method.method_id.clone();
        let mut model = JavaSemanticModel::new(class(vec![native_method]));
        assert!(model.pending_bodies().is_empty());
        // A body cannot be grafted onto a declaration that has none.
        let candidate = body_of(&method("nativeMethod", "()V", JavaMethodKind::Native));
        assert!(!model.attach_body(&native_id, candidate));
        assert!(model.body(&native_id).is_none());
        assert!(model.method_bodies.is_empty());
    }

    #[test]
    fn status_follows_node_census_and_blocking_findings() {
        let run = method("run", "()V", JavaMethodKind::Ordinary);
        let id = run.method_id.clone();
        let mut model = JavaSemanticModel::new(class(vec![run]));
        assert_eq!(model.status, SemanticModelStatus::Valid);
        assert!(model.attach_body(&id, body_of(model.class.methods.first().unwrap())));
        // An uncertainty alone does not degrade the model status; it is
        // carried locally so the generator can annotate (§12.3).
        assert_eq!(model.census().implied_status(), SemanticModelStatus::Valid);
        model.class.methods[0].status = SemanticNodeStatus::Partial;
        model.refresh_status();
        assert_eq!(model.status, SemanticModelStatus::Partial);
        model.push_diagnostic(RecoveryDiagnostic::new(
            RecoveryStage::Ast,
            codes::RCV_MDL_001,
            "identity violated",
        ));
        model.refresh_status();
        assert_eq!(model.status, SemanticModelStatus::Invalid);
        assert!(!model.status.is_buildable());
        assert!(!model.status.is_publishable());
    }

    #[test]
    fn uncertainty_collection_is_deterministic() {
        let run = method("run", "()V", JavaMethodKind::Ordinary);
        let id = run.method_id.clone();
        let mut model = JavaSemanticModel::new(class(vec![run]));
        model.attach_body(&id, body_of(model.class.methods.first().unwrap()));
        let first = model.uncertainties();
        let second = model.uncertainties();
        assert_eq!(first, second);
        assert_eq!(first.len(), 1);
        assert_eq!(
            model.uncertainty_reasons(),
            vec![UncertaintyReason::MissingMetadata]
        );
    }

    #[test]
    fn statistics_count_only_provable_shapes() {
        let run = method("run", "()V", JavaMethodKind::Ordinary);
        let id = run.method_id.clone();
        let mut model = JavaSemanticModel::new(class(vec![run]));
        assert_eq!(model.statistics(), RecoveryStatistics::default());
        model.attach_body(&id, body_of(model.class.methods.first().unwrap()));
        let statistics = model.statistics();
        assert_eq!(statistics.expressions, 0);
        assert_eq!(statistics.statements, 0);
        assert_eq!(statistics.regions, 0);
        assert_eq!(
            model.node_count(),
            usize::try_from(model.census().total()).unwrap()
        );
    }

    #[test]
    fn schema_version_compatibility_rule() {
        let current = SemanticSchemaVersion::current();
        assert!(current.is_compatible_with(SemanticSchemaVersion::V1));
        assert!(current.is_compatible_with(SemanticSchemaVersion {
            major: 1,
            minor: 0,
            patch: 7
        }));
        assert!(!current.is_compatible_with(SemanticSchemaVersion {
            major: 1,
            minor: 9,
            patch: 0
        }));
        assert!(!current.is_compatible_with(SemanticSchemaVersion {
            major: 2,
            minor: 0,
            patch: 0
        }));
        assert_eq!(current.text(), "1.0.0");
        assert_eq!(current.to_string(), "1.0.0");
    }

    #[test]
    fn model_status_aggregation_and_recovery_mapping() {
        use SemanticModelStatus as S;
        assert_eq!(
            S::aggregate([S::Valid, S::Partial, S::ValidWithWarnings]),
            S::Partial
        );
        assert_eq!(S::aggregate([S::Valid, S::Invalid]), S::Invalid);
        assert_eq!(S::aggregate([]), S::Invalid);
        assert_eq!(S::Valid.to_recovery_status(), RecoveryStatus::Complete);
        assert_eq!(
            S::ValidWithWarnings.to_recovery_status(),
            RecoveryStatus::Approximate
        );
        assert_eq!(S::Partial.to_recovery_status(), RecoveryStatus::Partial);
        assert_eq!(S::Invalid.to_recovery_status(), RecoveryStatus::Failed);
    }

    #[test]
    fn census_merges_and_reports_totals() {
        let mut census = SemanticNodeCensus::default();
        census.add(SemanticNodeStatus::Complete);
        census.add(SemanticNodeStatus::Approximate);
        census.add(SemanticNodeStatus::Unsupported);
        let mut other = SemanticNodeCensus::default();
        other.add(SemanticNodeStatus::Invalid);
        census.merge(&other);
        assert_eq!(census.total(), 4);
        assert_eq!(census.implied_status(), SemanticModelStatus::Invalid);
        assert_eq!(
            SemanticNodeCensus {
                complete: 3,
                approximate: 1,
                ..SemanticNodeCensus::default()
            }
            .implied_status(),
            SemanticModelStatus::ValidWithWarnings
        );
    }
}
