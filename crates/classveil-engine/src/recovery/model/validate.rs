//! Java Semantic Model Validator (JRX-M4-002 §15).
//!
//! The validator *checks* and *reports*; it never repairs. Silently
//! folding a node, deleting a statement or promoting a status would
//! launder exactly the defects recovery has to disclose (JRX-M4-002
//! §15.4, frozen plan decision 2).
//!
//! The nine check families mirror §15.2 one-to-one. Integrity rules come
//! from §14, and each family maps to its own `CV-RCV-MDL-*` code, so a
//! report can tell "identity is broken" apart from "provenance is
//! missing" without re-reading messages.

use std::collections::BTreeSet;

use serde::Serialize;

use super::declarations::{
    JavaClassKind, JavaMethodKind, JavaMethodSemantic, JavaModifier, JavaModifierSet, Visibility,
    binary_name_of, split_binary_name,
};
use super::identity::{JavaControlId, JavaDeclarationId, JavaScopeId, JavaVariableId};
use super::provenance::{SemanticNodeStatus, SemanticOrigin, SemanticUncertainty, SourceOrigin};
use super::semantics::{
    ControlTransferKind, JavaControlKind, JavaExpressionKind, JavaMethodBodySemantic,
    JavaStatementKind,
};
use super::types::{JavaTypeKind, JavaTypeRef, JavaTypeTable, TypeResolutionStatus};
use super::{JavaSemanticModel, SemanticModelStatus};

use crate::classfile::descriptor::{
    FieldType, MethodDescriptor, ReturnType, parse_method_descriptor,
};
use crate::classfile::diagnostics::DiagnosticSeverity;
use crate::recovery::RecoveryDiagnostic;
use crate::recovery::RecoveryStage;
use crate::recovery::diagnostics::codes;

/// Family of a validation finding (JRX-M4-002 §15.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum SemanticValidationCategory {
    /// Identifier and reference integrity.
    Identity,
    /// Type integrity.
    Type,
    /// Declaration legality.
    Declaration,
    /// Expression semantics.
    Expression,
    /// Statement semantics.
    Statement,
    /// Scope relations.
    Scope,
    /// Control targets.
    Control,
    /// Provenance information.
    Provenance,
    /// Uncertainty propagation.
    Uncertainty,
}

impl SemanticValidationCategory {
    /// Diagnostic code of the family, in §15.2 order.
    pub fn code(self) -> &'static str {
        match self {
            Self::Identity => codes::RCV_MDL_001,
            Self::Type => codes::RCV_MDL_002,
            Self::Declaration => codes::RCV_MDL_003,
            Self::Expression => codes::RCV_MDL_004,
            Self::Statement => codes::RCV_MDL_005,
            Self::Scope => codes::RCV_MDL_006,
            Self::Control => codes::RCV_MDL_007,
            Self::Provenance => codes::RCV_MDL_008,
            Self::Uncertainty => codes::RCV_MDL_009,
        }
    }

    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Identity => "identity",
            Self::Type => "type",
            Self::Declaration => "declaration",
            Self::Expression => "expression",
            Self::Statement => "statement",
            Self::Scope => "scope",
            Self::Control => "control",
            Self::Provenance => "provenance",
            Self::Uncertainty => "uncertainty",
        }
    }

    /// Pipeline stage a finding is attributed to.
    ///
    /// Model validation is not a pipeline stage of its own; findings are
    /// attributed to the stage that produced the node family, so the
    /// orchestration status aggregation stays meaningful (M4-011 §17).
    pub fn stage(self) -> RecoveryStage {
        match self {
            Self::Identity | Self::Type | Self::Declaration => RecoveryStage::Adapt,
            Self::Expression => RecoveryStage::Expression,
            Self::Statement => RecoveryStage::Statement,
            Self::Scope | Self::Control => RecoveryStage::ControlFlow,
            Self::Provenance | Self::Uncertainty => RecoveryStage::Adapt,
        }
    }
}

/// One validation finding (JRX-M4-002 §15.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SemanticValidationIssue {
    /// Check family.
    pub category: SemanticValidationCategory,
    /// Diagnostic code, taken from the family.
    pub code: String,
    /// Severity of the finding.
    pub severity: DiagnosticSeverity,
    /// Human-readable detail (never a bare code).
    pub message: String,
    /// Identifier of the offending node or declaration.
    pub node_id: Option<String>,
    /// Related identifiers, sorted and deduplicated.
    pub related_ids: Vec<String>,
}

impl SemanticValidationIssue {
    /// A blocking finding: a §14 constraint is violated.
    pub fn error(
        category: SemanticValidationCategory,
        message: impl Into<String>,
        node_id: Option<String>,
    ) -> Self {
        Self::build(
            category,
            DiagnosticSeverity::Error,
            message,
            node_id,
            Vec::new(),
        )
    }

    /// A blocking finding that also names related identifiers.
    pub fn error_with_related(
        category: SemanticValidationCategory,
        message: impl Into<String>,
        node_id: Option<String>,
        related_ids: Vec<String>,
    ) -> Self {
        Self::build(
            category,
            DiagnosticSeverity::Error,
            message,
            node_id,
            related_ids,
        )
    }

    /// A non-blocking finding: incomplete but internally consistent.
    pub fn warning(
        category: SemanticValidationCategory,
        message: impl Into<String>,
        node_id: Option<String>,
    ) -> Self {
        Self::build(
            category,
            DiagnosticSeverity::Warning,
            message,
            node_id,
            Vec::new(),
        )
    }

    fn build(
        category: SemanticValidationCategory,
        severity: DiagnosticSeverity,
        message: impl Into<String>,
        node_id: Option<String>,
        related_ids: Vec<String>,
    ) -> Self {
        let mut related_ids = related_ids;
        related_ids.sort();
        related_ids.dedup();
        Self {
            category,
            code: category.code().to_string(),
            severity,
            message: message.into(),
            node_id,
            related_ids,
        }
    }

    /// Whether the finding blocks publication of a complete model.
    pub fn is_blocking(&self) -> bool {
        matches!(
            self.severity,
            DiagnosticSeverity::Fatal | DiagnosticSeverity::Error
        )
    }

    /// Converts the finding into a recovery diagnostic.
    ///
    /// The model code is kept as the diagnostic code, not as a
    /// translated upstream code: `source_code` is reserved for findings
    /// borrowed verbatim from M1/M2/M3 (contract §8).
    pub fn to_diagnostic(&self) -> RecoveryDiagnostic {
        let diagnostic = RecoveryDiagnostic::new(
            self.category.stage(),
            self.code.clone(),
            self.message.clone(),
        )
        .with_severity(self.severity);
        match &self.node_id {
            Some(node) => diagnostic.with_ast_node(node.clone()),
            None => diagnostic,
        }
    }
}

/// Validation policy (JRX-M4-002 §15.4).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub enum ValidationPolicy {
    /// Reject the whole model when a semantic constraint is violated.
    Strict,
    /// Default: tolerate locally incomplete nodes, keep the findings.
    #[default]
    Standard,
    /// Keep as much of the result as possible, mark the risk.
    BestEffort,
}

impl ValidationPolicy {
    /// Stable policy name.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Strict => "strict",
            Self::Standard => "standard",
            Self::BestEffort => "best-effort",
        }
    }

    /// Whether locally incomplete nodes stay warnings.
    pub fn tolerates_incomplete(self) -> bool {
        matches!(self, Self::Standard | Self::BestEffort)
    }

    /// Whether a violated constraint may still ship its artifact.
    ///
    /// Only `BestEffort` does so, and it degrades instead of upgrading.
    pub fn retains_invalid_result(self) -> bool {
        matches!(self, Self::BestEffort)
    }
}

/// Aggregated validation outcome (JRX-M4-002 §15.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SemanticModelValidationResult {
    /// Resulting model status under the applied policy.
    pub status: SemanticModelStatus,
    /// Policy the result was produced under.
    pub policy: ValidationPolicy,
    /// Blocking findings.
    pub errors: Vec<SemanticValidationIssue>,
    /// Non-blocking findings.
    pub warnings: Vec<SemanticValidationIssue>,
    /// Identifiers of nodes known to be incomplete.
    pub incomplete_nodes: Vec<String>,
}

impl SemanticModelValidationResult {
    /// Applies the policy to raw findings (§15.4).
    ///
    /// `Strict` and `Standard` both invalidate the model on any error;
    /// `Strict` additionally promotes incomplete nodes to violations,
    /// `BestEffort` keeps the artifact and reports `Partial`. No policy
    /// can produce `Valid` while a blocking finding exists.
    pub fn assemble(
        policy: ValidationPolicy,
        issues: Vec<SemanticValidationIssue>,
        incomplete_nodes: Vec<String>,
    ) -> Self {
        let mut incomplete_nodes = incomplete_nodes;
        let mut issues = issues;
        if !policy.tolerates_incomplete() && !incomplete_nodes.is_empty() {
            for id in &incomplete_nodes {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Identity,
                    format!("strict policy rejects incomplete node {id}"),
                    Some(id.clone()),
                ));
            }
            incomplete_nodes.clear();
        }
        let sorter = |left: &SemanticValidationIssue, right: &SemanticValidationIssue| {
            (
                left.category,
                left.code.as_str(),
                left.node_id.as_deref().unwrap_or_default(),
                left.message.as_str(),
            )
                .cmp(&(
                    right.category,
                    right.code.as_str(),
                    right.node_id.as_deref().unwrap_or_default(),
                    right.message.as_str(),
                ))
        };
        let (mut errors, mut warnings): (Vec<_>, Vec<_>) =
            issues.into_iter().partition(|issue| issue.is_blocking());
        errors.sort_by(sorter);
        warnings.sort_by(sorter);
        incomplete_nodes.sort();
        incomplete_nodes.dedup();
        let status = if !errors.is_empty() {
            if policy.retains_invalid_result() {
                SemanticModelStatus::Partial
            } else {
                SemanticModelStatus::Invalid
            }
        } else if !incomplete_nodes.is_empty() {
            SemanticModelStatus::Partial
        } else if !warnings.is_empty() {
            SemanticModelStatus::ValidWithWarnings
        } else {
            SemanticModelStatus::Valid
        };
        Self {
            status,
            policy,
            errors,
            warnings,
            incomplete_nodes,
        }
    }

    /// Whether the model may be published without qualification.
    pub fn is_valid(&self) -> bool {
        matches!(
            self.status,
            SemanticModelStatus::Valid | SemanticModelStatus::ValidWithWarnings
        )
    }

    /// Total findings.
    pub fn issue_count(&self) -> usize {
        self.errors.len() + self.warnings.len()
    }

    /// Findings as recovery diagnostics, for the pipeline outcome.
    pub fn to_diagnostics(&self) -> Vec<RecoveryDiagnostic> {
        self.errors
            .iter()
            .chain(self.warnings.iter())
            .map(SemanticValidationIssue::to_diagnostic)
            .collect()
    }
}

/// Identifier sets of one method body arena (§3.3: identifiers, never
/// vector positions, are the only legal handles).
struct BodyIndex {
    expressions: BTreeSet<String>,
    statements: BTreeSet<String>,
    blocks: BTreeSet<String>,
    controls: BTreeSet<String>,
    scopes: BTreeSet<String>,
    variables: BTreeSet<String>,
    /// Arena sizes, used to prove duplicate identities.
    raw_counts: [usize; 6],
}

impl BodyIndex {
    fn build(body: &JavaMethodBodySemantic) -> Self {
        let expressions: BTreeSet<String> = body
            .expressions
            .iter()
            .map(|node| node.expression_id.as_str().to_string())
            .collect();
        let statements: BTreeSet<String> = body
            .statements
            .iter()
            .map(|node| node.statement_id.as_str().to_string())
            .collect();
        let blocks: BTreeSet<String> = body
            .blocks
            .iter()
            .map(|block| block.block_id.as_str().to_string())
            .collect();
        let controls: BTreeSet<String> = body
            .controls
            .iter()
            .map(|node| node.control_id.as_str().to_string())
            .collect();
        let scopes: BTreeSet<String> = body
            .scopes
            .iter()
            .map(|node| node.scope_id.as_str().to_string())
            .collect();
        let variables: BTreeSet<String> = body
            .variables
            .iter()
            .map(|node| node.variable_id.as_str().to_string())
            .collect();
        Self {
            expressions,
            statements,
            blocks,
            controls,
            scopes,
            variables,
            raw_counts: [
                body.expressions.len(),
                body.statements.len(),
                body.blocks.len(),
                body.controls.len(),
                body.scopes.len(),
                body.variables.len(),
            ],
        }
    }

    /// Arena kinds whose entry count exceeds the distinct identity count,
    /// i.e. the same identity was inserted twice (§3.3 rule 1).
    fn duplicated(&self) -> Vec<(&'static str, usize)> {
        let names = [
            "expression",
            "statement",
            "block",
            "control",
            "scope",
            "variable",
        ];
        let sizes = [
            self.expressions.len(),
            self.statements.len(),
            self.blocks.len(),
            self.controls.len(),
            self.scopes.len(),
            self.variables.len(),
        ];
        names
            .iter()
            .zip(sizes.iter().zip(self.raw_counts.iter()))
            .filter_map(|(name, (distinct, total))| {
                if total > distinct {
                    Some((*name, total - distinct))
                } else {
                    None
                }
            })
            .collect()
    }
}

/// The model-wide consistency checker (JRX-M4-002 §15.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JavaSemanticModelValidator {
    policy: ValidationPolicy,
}

impl Default for JavaSemanticModelValidator {
    fn default() -> Self {
        Self::new(ValidationPolicy::default())
    }
}

impl JavaSemanticModelValidator {
    /// Creates a validator for one policy.
    pub fn new(policy: ValidationPolicy) -> Self {
        Self { policy }
    }

    /// Policy in force.
    pub fn policy(&self) -> ValidationPolicy {
        self.policy
    }

    /// Runs all nine check families over the model.
    ///
    /// Family order is fixed and each family reports independently, so
    /// one broken sub-model cannot hide another family's findings
    /// (§15.2).
    pub fn validate(&self, model: &JavaSemanticModel) -> SemanticModelValidationResult {
        let mut issues = Vec::new();
        let mut incomplete = Vec::new();
        issues.extend(self.validate_identity(model));
        issues.extend(self.validate_types(model));
        issues.extend(self.validate_declarations(model));
        for method in &model.class.methods {
            let Some(body) = method.body.as_ref() else {
                continue;
            };
            let index = BodyIndex::build(body);
            issues.extend(self.validate_body_references(model, body, &index));
            issues.extend(self.validate_expressions(body, &index, &mut incomplete));
            issues.extend(self.validate_statements(body, &index, method, &mut incomplete));
            issues.extend(self.validate_scopes(body, &index));
            issues.extend(self.validate_controls(body, &index, method, &mut incomplete));
            issues.extend(self.validate_uncertainty_of(body, &mut incomplete));
        }
        issues.extend(self.validate_provenance(model));
        issues.extend(self.validate_uncertainty_reporting(model, &mut incomplete));
        SemanticModelValidationResult::assemble(self.policy, issues, incomplete)
    }

    /// Identity and reference integrity (§14.1, §3.3).
    pub fn validate_identity(&self, model: &JavaSemanticModel) -> Vec<SemanticValidationIssue> {
        let mut issues = Vec::new();
        if !model.model_id.is_well_formed() {
            issues.push(SemanticValidationIssue::error(
                SemanticValidationCategory::Identity,
                format!("model identifier {:?} is not well formed", model.model_id),
                Some(model.model_id.as_str().to_string()),
            ));
        }
        for id in model.declaration_table.malformed_ids() {
            issues.push(SemanticValidationIssue::error(
                SemanticValidationCategory::Identity,
                format!("declaration identifier {id} is not well formed"),
                Some(id),
            ));
        }
        if !model.body_index_matches_declarations() {
            issues.push(SemanticValidationIssue::error(
                SemanticValidationCategory::Identity,
                "method body index disagrees with the declarations",
                None,
            ));
        }
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for method in &model.class.methods {
            if !seen.insert(method.method_id.as_str()) {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Identity,
                    format!("duplicate method identity {}", method.method_id.as_str()),
                    Some(method.method_id.as_str().to_string()),
                ));
            }
        }
        issues
    }

    /// Reference closure of one body arena (§14.1).
    ///
    /// The model is passed in because the arena has no back-pointer: a
    /// declaration reference can only be resolved against the declaration
    /// table, and resolving it there is what makes the check real rather
    /// than a standing warning.
    fn validate_body_references(
        &self,
        model: &JavaSemanticModel,
        body: &JavaMethodBodySemantic,
        index: &BodyIndex,
    ) -> Vec<SemanticValidationIssue> {
        let mut issues = Vec::new();
        let body_id = body.method_id.as_str().to_string();
        for (kind, duplicates) in index.duplicated() {
            issues.push(SemanticValidationIssue::error(
                SemanticValidationCategory::Identity,
                format!("{duplicates} duplicate {kind} identities in body {body_id}"),
                Some(body_id.clone()),
            ));
        }
        if let Some(entry) = &body.entry_block
            && !index.statements.contains(entry.as_str())
            && !index.blocks.contains(entry.as_str())
        {
            issues.push(SemanticValidationIssue::error(
                SemanticValidationCategory::Identity,
                "entry block references no recovered block or statement".to_string(),
                Some(entry.as_str().to_string()),
            ));
        }
        for block in &body.blocks {
            if let Some(scope_id) = &block.scope_id
                && !index.scopes.contains(scope_id.as_str())
            {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Identity,
                    format!(
                        "block {} references missing scope {}",
                        block.block_id.as_str(),
                        scope_id.as_str()
                    ),
                    Some(block.block_id.as_str().to_string()),
                ));
            }
            for statement in &block.statements {
                if !index.statements.contains(statement.as_str()) {
                    issues.push(SemanticValidationIssue::error(
                        SemanticValidationCategory::Identity,
                        format!(
                            "block {} references statement {} outside the arena",
                            block.block_id.as_str(),
                            statement.as_str()
                        ),
                        Some(block.block_id.as_str().to_string()),
                    ));
                }
            }
        }
        for expression in &body.expressions {
            for operand in &expression.operands {
                if !index.expressions.contains(operand.as_str()) {
                    issues.push(SemanticValidationIssue::error(
                        SemanticValidationCategory::Identity,
                        format!(
                            "expression {} references missing operand {}",
                            expression.expression_id.as_str(),
                            operand.as_str()
                        ),
                        Some(expression.expression_id.as_str().to_string()),
                    ));
                }
                if operand == &expression.expression_id {
                    issues.push(SemanticValidationIssue::error(
                        SemanticValidationCategory::Identity,
                        "expression operand refers to the expression itself".to_string(),
                        Some(expression.expression_id.as_str().to_string()),
                    ));
                }
            }
        }
        for statement in &body.statements {
            for child in &statement.children {
                if !index.statements.contains(child.as_str()) {
                    issues.push(SemanticValidationIssue::error(
                        SemanticValidationCategory::Identity,
                        format!(
                            "statement {} references missing child {}",
                            statement.statement_id.as_str(),
                            child.as_str()
                        ),
                        Some(statement.statement_id.as_str().to_string()),
                    ));
                }
            }
            for used in &statement.expressions {
                if !index.expressions.contains(used.as_str()) {
                    issues.push(SemanticValidationIssue::error(
                        SemanticValidationCategory::Identity,
                        format!(
                            "statement {} references missing expression {}",
                            statement.statement_id.as_str(),
                            used.as_str()
                        ),
                        Some(statement.statement_id.as_str().to_string()),
                    ));
                }
            }
            for declared in &statement.declared {
                if !index.variables.contains(declared.as_str()) {
                    issues.push(SemanticValidationIssue::error(
                        SemanticValidationCategory::Identity,
                        format!(
                            "statement {} declares missing variable {}",
                            statement.statement_id.as_str(),
                            declared.as_str()
                        ),
                        Some(statement.statement_id.as_str().to_string()),
                    ));
                }
            }
            if let Some(control) = &statement.control
                && !index.controls.contains(control.as_str())
            {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Identity,
                    format!(
                        "statement {} references missing control {}",
                        statement.statement_id.as_str(),
                        control.as_str()
                    ),
                    Some(statement.statement_id.as_str().to_string()),
                ));
            }
        }
        for control in &body.controls {
            if let Some(condition) = &control.condition
                && !index.expressions.contains(condition.as_str())
            {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Identity,
                    format!(
                        "control {} references missing condition {}",
                        control.control_id.as_str(),
                        condition.as_str()
                    ),
                    Some(control.control_id.as_str().to_string()),
                ));
            }
            for member in &control.body {
                if !index.statements.contains(member.as_str()) {
                    issues.push(SemanticValidationIssue::error(
                        SemanticValidationCategory::Identity,
                        format!(
                            "control {} references missing body statement {}",
                            control.control_id.as_str(),
                            member.as_str()
                        ),
                        Some(control.control_id.as_str().to_string()),
                    ));
                }
            }
        }
        for transfer in &body.transfers {
            if !index.controls.contains(transfer.target_control_id.as_str()) {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Control,
                    format!(
                        "transfer targets missing control {}",
                        transfer.target_control_id.as_str()
                    ),
                    Some(transfer.statement_id.as_str().to_string()),
                ));
            }
            if !index.statements.contains(transfer.statement_id.as_str()) {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Identity,
                    format!(
                        "transfer owner {} is not in the statement arena",
                        transfer.statement_id.as_str()
                    ),
                    Some(transfer.statement_id.as_str().to_string()),
                ));
            }
        }
        for variable in &body.variables {
            if let Some(scope_id) = &variable.scope_id
                && !index.scopes.contains(scope_id.as_str())
            {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Identity,
                    format!(
                        "variable {} references missing scope {}",
                        variable.variable_id.as_str(),
                        scope_id.as_str()
                    ),
                    Some(variable.variable_id.as_str().to_string()),
                ));
            }
            if let Some(declaration_id) = &variable.declaration_id
                && !model.declaration_table.contains(declaration_id.as_str())
            {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Identity,
                    format!(
                        "variable {} references declaration {} outside the declaration table",
                        variable.variable_id.as_str(),
                        declaration_id.as_str()
                    ),
                    Some(variable.variable_id.as_str().to_string()),
                ));
            }
        }
        issues
    }

    /// Type integrity (§14.2).
    pub fn validate_types(&self, model: &JavaSemanticModel) -> Vec<SemanticValidationIssue> {
        let mut issues = Vec::new();
        let table = &model.type_table;
        let mut references: Vec<(String, JavaTypeRef)> = Vec::new();
        references.extend(model.class.superclass.iter().map(|reference| {
            (
                format!("superclass of {}", model.class.binary_name),
                reference.clone(),
            )
        }));
        for interface in &model.class.interfaces {
            references.push((
                format!("interface of {}", model.class.binary_name),
                interface.clone(),
            ));
        }
        for field in &model.class.fields {
            references.push((
                format!("type of field {}", field.name),
                field.field_type.clone(),
            ));
        }
        for method in &model.class.methods {
            references.push((
                format!("return type of {}", method.method_id.as_str()),
                method.return_type.clone(),
            ));
            for parameter in &method.parameters {
                references.push((
                    format!(
                        "type of parameter {} of {}",
                        parameter.position,
                        method.method_id.as_str()
                    ),
                    parameter.parameter_type.clone(),
                ));
            }
            for thrown in &method.thrown_types {
                references.push((
                    format!("declared exception of {}", method.method_id.as_str()),
                    thrown.clone(),
                ));
            }
            let Some(body) = method.body.as_ref() else {
                continue;
            };
            for expression in &body.expressions {
                references.push((
                    format!(
                        "result type of expression {}",
                        expression.expression_id.as_str()
                    ),
                    expression.expression_type.clone(),
                ));
            }
            for variable in &body.variables {
                references.push((
                    format!("type of variable {}", variable.variable_id.as_str()),
                    variable.variable_type.clone(),
                ));
            }
        }
        for (context, reference) in references {
            issues.extend(validate_type_ref(table, &context, &reference));
        }
        for (_, entity) in table.iter() {
            if let JavaTypeKind::Array(array) = &entity.kind {
                if array.dimensions == 0 {
                    issues.push(SemanticValidationIssue::error(
                        SemanticValidationCategory::Type,
                        format!("array type {} has zero dimensions", entity.type_id.as_str()),
                        Some(entity.type_id.as_str().to_string()),
                    ));
                }
                issues.extend(validate_type_ref(
                    table,
                    &format!("component type of {}", entity.type_id.as_str()),
                    &array.component_type,
                ));
            }
        }
        issues
    }

    /// Declaration legality (§14.3, §6.1).
    pub fn validate_declarations(&self, model: &JavaSemanticModel) -> Vec<SemanticValidationIssue> {
        let mut issues = Vec::new();
        let class = &model.class;
        let major = class.major_version;
        issues.extend(validate_modifiers(
            &class.declaration_id,
            &class.modifiers,
            major,
        ));
        if class.name.is_empty() {
            issues.push(SemanticValidationIssue::error(
                SemanticValidationCategory::Declaration,
                "class declaration carries no simple name".to_string(),
                Some(class.declaration_id.as_str().to_string()),
            ));
        } else if !is_java_identifier(&class.name) {
            // Two class-file shapes legitimately have no Java simple name: an
            // anonymous class, whose javac name is a decimal suffix (`Outer$1`, no
            // `inner_name` in `InnerClasses`, JLS §15.9.5 / JVMS §4.7.8), and the
            // Java 9 module descriptor `module-info`, whose name is a file name
            // rather than an identifier (JVMS §2.4). Rejecting either would make
            // every modular jar produce an invalid model.
            let anonymous = class.name.chars().all(|ch| ch.is_ascii_digit());
            if anonymous || class.internal_name == "module-info" {
                issues.push(SemanticValidationIssue::warning(
                    SemanticValidationCategory::Declaration,
                    format!(
                        "class {} has no source-level simple name",
                        class.binary_name
                    ),
                    Some(class.declaration_id.as_str().to_string()),
                ));
            } else {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Declaration,
                    format!(
                        "class simple name {:?} is not a legal identifier",
                        class.name
                    ),
                    Some(class.declaration_id.as_str().to_string()),
                ));
            }
        }
        if binary_name_of(&class.internal_name) != class.binary_name {
            issues.push(SemanticValidationIssue::error(
                SemanticValidationCategory::Declaration,
                format!(
                    "internal name {} disagrees with binary name {}",
                    class.internal_name, class.binary_name
                ),
                Some(class.declaration_id.as_str().to_string()),
            ));
        }
        let (_, tail) = split_binary_name(&class.binary_name);
        if !tail.is_empty() && tail != class.name {
            issues.push(SemanticValidationIssue::warning(
                SemanticValidationCategory::Declaration,
                format!(
                    "simple name {} is not the binary-name tail {tail}",
                    class.name
                ),
                Some(class.declaration_id.as_str().to_string()),
            ));
        }
        if class.package_name.is_some()
            && class.package_name.as_deref().unwrap_or_default().is_empty()
        {
            issues.push(SemanticValidationIssue::error(
                SemanticValidationCategory::Declaration,
                "default package must be recorded as absent, not empty".to_string(),
                Some(class.declaration_id.as_str().to_string()),
            ));
        }
        for field in &class.fields {
            issues.extend(validate_name(
                &field.declaration_id,
                Some(field.name.as_str()),
                format!("field {}", field.name),
            ));
            issues.extend(validate_modifiers(
                &field.declaration_id,
                &field.modifiers,
                major,
            ));
            if field.is_enum_constant && class.class_kind != JavaClassKind::Enum {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Declaration,
                    format!(
                        "field {} is an enum constant of a non-enum class",
                        field.name
                    ),
                    Some(field.declaration_id.as_str().to_string()),
                ));
            }
        }
        let mut names: BTreeSet<(String, String)> = BTreeSet::new();
        for method in &class.methods {
            // JVMS §2.9: `<init>` and `<clinit>` are the only method names in a
            // class file that are not Java identifiers, and the adapter derives
            // the method kind from them. Checking the identifier rule first would
            // reject every constructor and class initializer, so the two special
            // names are validated against their kind instead (§14.3).
            let special = match method.method_kind {
                JavaMethodKind::Constructor => Some("<init>"),
                JavaMethodKind::StaticInitializer => Some("<clinit>"),
                _ => None,
            };
            match special {
                Some(expected) => {
                    if method.name != expected {
                        issues.push(SemanticValidationIssue::error(
                            SemanticValidationCategory::Declaration,
                            format!(
                                "{} method must be named {expected}, found {:?}",
                                method.method_kind.tag(),
                                method.name
                            ),
                            Some(method.declaration_id.as_str().to_string()),
                        ));
                    }
                }
                None => {
                    issues.extend(validate_name(
                        &method.declaration_id,
                        Some(method.name.as_str()),
                        format!("method {}", method.name),
                    ));
                    if method.name == "<init>" || method.name == "<clinit>" {
                        issues.push(SemanticValidationIssue::error(
                            SemanticValidationCategory::Declaration,
                            format!(
                                "special name {} is classified as {}",
                                method.name,
                                method.method_kind.tag()
                            ),
                            Some(method.declaration_id.as_str().to_string()),
                        ));
                    }
                }
            }
            issues.extend(validate_modifiers(
                &method.declaration_id,
                &method.modifiers,
                major,
            ));
            issues.extend(validate_parameters(method));
            issues.extend(validate_descriptor_agreement(method));
            if method.method_kind == JavaMethodKind::Constructor
                && !is_void_reference(&method.return_type)
                && !method.return_type.is_unknown()
            {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Declaration,
                    format!(
                        "constructor {} declares a return type",
                        method.method_id.as_str()
                    ),
                    Some(method.declaration_id.as_str().to_string()),
                ));
            }
            if method.method_kind.has_no_body() && method.body.is_some() {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Declaration,
                    format!(
                        "{} method {} carries a recovered body",
                        method.method_kind.tag(),
                        method.name
                    ),
                    Some(method.declaration_id.as_str().to_string()),
                ));
            }
            if !names.insert((method.name.clone(), method_descriptor(method))) {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Declaration,
                    format!(
                        "duplicate method signature {}{}",
                        method.name,
                        method_descriptor(method)
                    ),
                    Some(method.declaration_id.as_str().to_string()),
                ));
            }
        }
        issues
    }

    /// Expression semantics (§14.4).
    fn validate_expressions(
        &self,
        body: &JavaMethodBodySemantic,
        index: &BodyIndex,
        incomplete: &mut Vec<String>,
    ) -> Vec<SemanticValidationIssue> {
        let mut issues = Vec::new();
        for expression in &body.expressions {
            let id = expression.expression_id.as_str().to_string();
            if matches!(expression.expression_kind, JavaExpressionKind::Unknown) {
                issues.push(SemanticValidationIssue::warning(
                    SemanticValidationCategory::Expression,
                    format!("expression {id} could not be represented"),
                    Some(id.clone()),
                ));
                incomplete.push(id);
                continue;
            }
            if expression.origin.overclaims() {
                issues.push(provenance_overclaim_issue(
                    SemanticValidationCategory::Provenance,
                    &id,
                    &expression.origin,
                ));
            }
            if expression.status == SemanticNodeStatus::Complete
                && expression.expression_type.is_unknown()
            {
                issues.push(SemanticValidationIssue::warning(
                    SemanticValidationCategory::Expression,
                    format!("complete expression {id} has no established type"),
                    Some(id.clone()),
                ));
                incomplete.push(id.clone());
            }
            // §14.5 "Variable Reference 必须具有可追踪的目标": a reference that
            // resolves to neither a variable nor a name, and a reference whose
            // variable is absent from the arena, are properties of the target and
            // not of the operand arity. They used to sit below the arity gate, and
            // because `expected_operand_count` answers `None` for a variable
            // reference the gate `continue`d past them — the rule could never fire
            // (F-007, closed by M7-WF-01's rule-by-rule injection matrix).
            if let JavaExpressionKind::VariableReference { variable, name } =
                &expression.expression_kind
            {
                if variable.is_none() && name.is_none() {
                    issues.push(SemanticValidationIssue::warning(
                        SemanticValidationCategory::Expression,
                        format!("variable reference {id} resolves to neither variable nor name"),
                        Some(id.clone()),
                    ));
                    incomplete.push(id.clone());
                }
                if let Some(variable_id) = variable
                    && !index.variables.contains(variable_id.as_str())
                {
                    issues.push(SemanticValidationIssue::error(
                        SemanticValidationCategory::Expression,
                        format!(
                            "variable reference {id} resolves to unknown variable {}",
                            variable_id.as_str()
                        ),
                        Some(id.clone()),
                    ));
                }
            }
            let Some(expected) = expected_operand_count(&expression.expression_kind) else {
                continue;
            };
            if expression.operands.len() != expected {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Expression,
                    format!(
                        "{} expression {id} has {} operands, expected {expected}",
                        expression.expression_kind.tag(),
                        expression.operands.len()
                    ),
                    Some(id),
                ));
                continue;
            }
            if matches!(
                expression.expression_kind,
                JavaExpressionKind::Assignment | JavaExpressionKind::CompoundAssignment { .. }
            ) {
                let assignable = body
                    .expressions
                    .iter()
                    .find(|candidate| candidate.expression_id == expression.operands[0])
                    .is_some_and(|candidate| is_assignable_kind(&candidate.expression_kind));
                if !assignable {
                    issues.push(SemanticValidationIssue::error(
                        SemanticValidationCategory::Expression,
                        format!("assignment {id} has no assignable left-hand operand"),
                        Some(id),
                    ));
                }
            }
        }
        issues
    }

    /// Statement semantics (§14.4, §8.3).
    fn validate_statements(
        &self,
        body: &JavaMethodBodySemantic,
        index: &BodyIndex,
        _method: &JavaMethodSemantic,
        incomplete: &mut Vec<String>,
    ) -> Vec<SemanticValidationIssue> {
        let mut issues = Vec::new();
        for statement in &body.statements {
            let id = statement.statement_id.as_str().to_string();
            if matches!(statement.statement_kind, JavaStatementKind::Unknown) {
                issues.push(SemanticValidationIssue::warning(
                    SemanticValidationCategory::Statement,
                    format!("statement {id} could not be represented"),
                    Some(id.clone()),
                ));
                incomplete.push(id);
                continue;
            }
            if statement.origin.overclaims() {
                issues.push(provenance_overclaim_issue(
                    SemanticValidationCategory::Provenance,
                    &id,
                    &statement.origin,
                ));
            }
            // §8.3 statement shape rules that must be evaluated before the
            // generic arity gate. They used to sit behind it, and because
            // `Empty`/`Break`/`Continue` all expect exactly zero children the
            // gate rejected the same shape first with a `continue` — neither rule
            // could ever fire, and an `Empty` statement that only carried
            // expressions passed the StatementValidator unnoticed (F-007, closed by
            // M7-WF-01's rule-by-rule injection matrix).
            if matches!(statement.statement_kind, JavaStatementKind::Empty)
                && (!statement.children.is_empty() || !statement.expressions.is_empty())
            {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Statement,
                    format!("empty statement {id} carries content"),
                    Some(id.clone()),
                ));
                continue;
            }
            if matches!(
                statement.statement_kind,
                JavaStatementKind::Break | JavaStatementKind::Continue
            ) && !statement.children.is_empty()
            {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Statement,
                    format!(
                        "{} statement {id} nests statements",
                        statement.statement_kind.tag()
                    ),
                    Some(id.clone()),
                ));
                continue;
            }
            let expected = expected_child_count(&statement.statement_kind);
            if !expected.contains(&statement.children.len()) {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Statement,
                    format!(
                        "{} statement {id} has {} nested statements, expected {}",
                        statement.statement_kind.tag(),
                        statement.children.len(),
                        describe_arities(&expected)
                    ),
                    Some(id.clone()),
                ));
                continue;
            }
            if requires_expression(&statement.statement_kind) && statement.expressions.is_empty() {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Statement,
                    format!(
                        "{} statement {id} carries no expression",
                        statement.statement_kind.tag()
                    ),
                    Some(id),
                ));
                continue;
            }
            if matches!(
                statement.statement_kind,
                JavaStatementKind::Expression | JavaStatementKind::Assert
            ) && statement.expressions.len() > 2
            {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Statement,
                    format!("statement {id} carries more expressions than the form allows"),
                    Some(id.clone()),
                ));
            }
            if statement.status == SemanticNodeStatus::Complete && !statement.origin.has_sources() {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Provenance,
                    format!("complete statement {id} carries no provenance source"),
                    Some(id),
                ));
            }
        }
        // Statements not reachable from any block are reported once per
        // body: unreachable structure is a recovery defect, not a
        // language property (§8.4).
        let referenced: BTreeSet<String> =
            body.blocks
                .iter()
                .flat_map(|block| block.statements.iter().map(|id| id.as_str().to_string()))
                .chain(
                    body.controls
                        .iter()
                        .flat_map(|control| control.body.iter().map(|id| id.as_str().to_string())),
                )
                .chain(body.statements.iter().flat_map(|statement| {
                    statement.children.iter().map(|id| id.as_str().to_string())
                }))
                .chain(body.entry_block.iter().map(|id| id.as_str().to_string()))
                .collect();
        let orphan: Vec<String> = body
            .statements
            .iter()
            .map(|statement| statement.statement_id.as_str().to_string())
            .filter(|id| {
                !referenced.contains(id) && !index.blocks.contains(id) && body.statements.len() > 1
            })
            .collect();
        if !orphan.is_empty() {
            issues.push(SemanticValidationIssue::warning(
                SemanticValidationCategory::Statement,
                format!(
                    "{} statement(s) of {} are not referenced by any block or control",
                    orphan.len(),
                    body.method_id.as_str()
                ),
                Some(body.method_id.as_str().to_string()),
            ));
        }
        issues
    }

    /// Scope relations (§14.5).
    fn validate_scopes(
        &self,
        body: &JavaMethodBodySemantic,
        index: &BodyIndex,
    ) -> Vec<SemanticValidationIssue> {
        let mut issues = Vec::new();
        for scope in &body.scopes {
            let id = scope.scope_id.as_str().to_string();
            let mut seen: BTreeSet<String> = BTreeSet::new();
            seen.insert(id.clone());
            let mut current = scope.parent_scope.clone();
            while let Some(parent) = current {
                let parent_id = parent.as_str().to_string();
                if !seen.insert(parent_id.clone()) {
                    issues.push(SemanticValidationIssue::error(
                        SemanticValidationCategory::Scope,
                        format!("scope {id} participates in a parent cycle"),
                        Some(id.clone()),
                    ));
                    break;
                }
                let Some(parent_scope) = body
                    .scopes
                    .iter()
                    .find(|candidate| candidate.scope_id == parent)
                else {
                    issues.push(SemanticValidationIssue::error(
                        SemanticValidationCategory::Scope,
                        format!("scope {id} references missing parent {parent_id}"),
                        Some(id.clone()),
                    ));
                    break;
                };
                current = parent_scope.parent_scope.clone();
            }
            for child in &scope.children {
                let Some(child_scope) = body
                    .scopes
                    .iter()
                    .find(|candidate| candidate.scope_id == *child)
                else {
                    issues.push(SemanticValidationIssue::error(
                        SemanticValidationCategory::Scope,
                        format!("scope {id} lists missing child {}", child.as_str()),
                        Some(id.clone()),
                    ));
                    continue;
                };
                if child_scope.parent_scope.as_ref() != Some(&scope.scope_id) {
                    issues.push(SemanticValidationIssue::error(
                        SemanticValidationCategory::Scope,
                        format!(
                            "scope {id} claims child {} which reports another parent",
                            child.as_str()
                        ),
                        Some(id.clone()),
                    ));
                }
            }
        }
        let mut declaring_scopes: BTreeSet<String> = BTreeSet::new();
        for scope in &body.scopes {
            for declaration in &scope.declarations {
                if !body.statements.iter().any(|statement| {
                    statement.declared.iter().any(|variable| {
                        body.variables.iter().any(|candidate| {
                            candidate.variable_id == *variable
                                && candidate.declaration_id.as_ref() == Some(declaration)
                        })
                    })
                }) {
                    issues.push(SemanticValidationIssue::error(
                        SemanticValidationCategory::Scope,
                        format!(
                            "scope {} introduces declaration {} that no variable owns",
                            scope.scope_id.as_str(),
                            declaration.as_str()
                        ),
                        Some(scope.scope_id.as_str().to_string()),
                    ));
                }
                if !declaring_scopes.insert(declaration.as_str().to_string()) {
                    issues.push(SemanticValidationIssue::error(
                        SemanticValidationCategory::Scope,
                        format!(
                            "declaration {} is introduced by more than one scope",
                            declaration.as_str()
                        ),
                        Some(scope.scope_id.as_str().to_string()),
                    ));
                }
            }
        }
        for variable in &body.variables {
            if variable.scope_id.is_some()
                && !index.scopes.contains(
                    variable
                        .scope_id
                        .as_ref()
                        .map(JavaScopeId::as_str)
                        .unwrap_or_default(),
                )
            {
                // Reported by the reference pass; nothing to add here.
                continue;
            }
        }
        if !body.statements.is_empty()
            && !body.scopes.iter().any(|scope| scope.parent_scope.is_none())
        {
            issues.push(SemanticValidationIssue::error(
                SemanticValidationCategory::Scope,
                "method body has no outermost scope".to_string(),
                Some(body.method_id.as_str().to_string()),
            ));
        }
        issues
    }

    /// Control targets and return conformance (§14.6).
    fn validate_controls(
        &self,
        body: &JavaMethodBodySemantic,
        index: &BodyIndex,
        method: &JavaMethodSemantic,
        incomplete: &mut Vec<String>,
    ) -> Vec<SemanticValidationIssue> {
        let mut issues = Vec::new();
        for control in &body.controls {
            let id = control.control_id.as_str().to_string();
            let mut seen: BTreeSet<String> = BTreeSet::new();
            seen.insert(id.clone());
            let mut current = control.parent_control.clone();
            while let Some(parent) = current {
                let parent_id = parent.as_str().to_string();
                if !seen.insert(parent_id.clone()) {
                    issues.push(SemanticValidationIssue::error(
                        SemanticValidationCategory::Control,
                        format!("control {id} participates in a nesting cycle"),
                        Some(id.clone()),
                    ));
                    break;
                }
                let Some(parent_control) = body
                    .controls
                    .iter()
                    .find(|candidate| candidate.control_id == parent)
                else {
                    issues.push(SemanticValidationIssue::error(
                        SemanticValidationCategory::Control,
                        format!("control {id} references missing parent {parent_id}"),
                        Some(id.clone()),
                    ));
                    break;
                };
                current = parent_control.parent_control.clone();
            }
            if control.body.is_empty() && !matches!(control.control_kind, JavaControlKind::Switch) {
                issues.push(SemanticValidationIssue::warning(
                    SemanticValidationCategory::Control,
                    format!(
                        "{} control {id} has an empty body",
                        control.control_kind.tag()
                    ),
                    Some(id.clone()),
                ));
                if control.status == SemanticNodeStatus::Complete {
                    incomplete.push(id.clone());
                }
            }
            if control
                .source_blocks
                .iter()
                .any(|block| block.trim().is_empty())
            {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Control,
                    format!("control {id} records an unnamed source block"),
                    Some(id),
                ));
            }
        }
        for transfer in &body.transfers {
            let Some(target) = body
                .controls
                .iter()
                .find(|control| control.control_id == transfer.target_control_id)
            else {
                // Already an identity/control finding from the reference
                // pass; the kind rules below need a resolvable target.
                continue;
            };
            let statement_id = transfer.statement_id.as_str().to_string();
            match transfer.transfer_kind {
                ControlTransferKind::Continue if !target.control_kind.is_loop() => {
                    issues.push(SemanticValidationIssue::error(
                        SemanticValidationCategory::Control,
                        format!(
                            "continue targets {} control {}",
                            target.control_kind.tag(),
                            target.control_id.as_str()
                        ),
                        Some(statement_id.clone()),
                    ));
                }
                ControlTransferKind::Break if !target.control_kind.accepts_break() => {
                    issues.push(SemanticValidationIssue::error(
                        SemanticValidationCategory::Control,
                        format!(
                            "break targets {} control {}",
                            target.control_kind.tag(),
                            target.control_id.as_str()
                        ),
                        Some(statement_id.clone()),
                    ));
                }
                _ => {}
            }
            if transfer.label.is_some()
                && matches!(transfer.transfer_kind, ControlTransferKind::Continue)
            {
                issues.push(SemanticValidationIssue::warning(
                    SemanticValidationCategory::Control,
                    "labeled continue is only legal when the plain form cannot address the target"
                        .to_string(),
                    Some(statement_id),
                ));
            }
        }
        for statement in &body.statements {
            let JavaStatementKind::Return { carries_value } = statement.statement_kind else {
                continue;
            };
            let id = statement.statement_id.as_str().to_string();
            if method.return_type.is_unknown() {
                issues.push(SemanticValidationIssue::warning(
                    SemanticValidationCategory::Control,
                    format!(
                        "return {id} carries {} a value while the method type is unknown",
                        if carries_value { "a" } else { "no" }
                    ),
                    Some(id),
                ));
            } else if is_void_reference(&method.return_type) && carries_value {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Control,
                    format!(
                        "void method {} has a return with a value",
                        method.method_id.as_str()
                    ),
                    Some(id),
                ));
            } else if !is_void_reference(&method.return_type)
                && !carries_value
                && method.accepts_body()
                && method.method_kind != JavaMethodKind::StaticInitializer
            {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Control,
                    format!(
                        "non-void method {} has a valueless return",
                        method.method_id.as_str()
                    ),
                    Some(id),
                ));
            }
        }
        if !index.statements.is_empty()
            && !body.statements.iter().any(|statement| {
                matches!(statement.statement_kind, JavaStatementKind::Return { .. })
            })
            && method.accepts_body()
        {
            issues.push(SemanticValidationIssue::warning(
                SemanticValidationCategory::Control,
                format!(
                    "body of {} has no explicit return; the implicit terminator must be proven",
                    method.method_id.as_str()
                ),
                Some(body.method_id.as_str().to_string()),
            ));
        }
        issues
    }

    /// Provenance completeness (§11.2, §15.2).
    pub fn validate_provenance(&self, model: &JavaSemanticModel) -> Vec<SemanticValidationIssue> {
        let mut issues = Vec::new();
        let class = &model.class;
        if !class.origin.has_sources() && class.status == SemanticNodeStatus::Complete {
            issues.push(SemanticValidationIssue::error(
                SemanticValidationCategory::Provenance,
                "complete class declaration carries no provenance source".to_string(),
                Some(class.declaration_id.as_str().to_string()),
            ));
        }
        if class.origin.overclaims() {
            issues.push(provenance_overclaim_issue(
                SemanticValidationCategory::Provenance,
                class.declaration_id.as_str(),
                &class.origin,
            ));
        }
        for method in &class.methods {
            if method.origin.overclaims() {
                issues.push(provenance_overclaim_issue(
                    SemanticValidationCategory::Provenance,
                    method.declaration_id.as_str(),
                    &method.origin,
                ));
            }
            if method.body.is_some()
                && model
                    .provenance_table
                    .get(method.method_id.as_str())
                    .is_none()
            {
                issues.push(SemanticValidationIssue::warning(
                    SemanticValidationCategory::Provenance,
                    format!(
                        "recovered body of {} has no provenance record",
                        method.method_id.as_str()
                    ),
                    Some(method.method_id.as_str().to_string()),
                ));
            }
        }
        for field in &class.fields {
            if field.origin.overclaims() {
                issues.push(provenance_overclaim_issue(
                    SemanticValidationCategory::Provenance,
                    field.declaration_id.as_str(),
                    &field.origin,
                ));
            }
        }
        for (id, record) in model.provenance_table.iter() {
            if !id.is_empty() && !super::identity::is_well_formed_id(id) {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Identity,
                    format!("provenance key {id} is not a well formed identifier"),
                    Some(id.to_string()),
                ));
            }
            if record.origin.overclaims() {
                issues.push(provenance_overclaim_issue(
                    SemanticValidationCategory::Provenance,
                    id,
                    &record.origin,
                ));
            }
            if !model.contains_node(id) {
                issues.push(SemanticValidationIssue::warning(
                    SemanticValidationCategory::Provenance,
                    format!("provenance record {id} has no node in the model"),
                    Some(id.to_string()),
                ));
            }
        }
        issues
    }

    /// Uncertainty propagation on the nodes of one body (§12.2, §12.3).
    fn validate_uncertainty_of(
        &self,
        body: &JavaMethodBodySemantic,
        incomplete: &mut Vec<String>,
    ) -> Vec<SemanticValidationIssue> {
        let mut issues = Vec::new();
        let mut nodes: Vec<(
            String,
            SemanticNodeStatus,
            &Vec<SemanticUncertainty>,
            &Vec<SourceOrigin>,
        )> = Vec::new();
        nodes.push((
            body.method_id.as_str().to_string(),
            body.status,
            &body.uncertainty,
            &body.origin.sources,
        ));
        for expression in &body.expressions {
            nodes.push((
                expression.expression_id.as_str().to_string(),
                expression.status,
                &expression.uncertainty,
                &expression.origin.sources,
            ));
        }
        for statement in &body.statements {
            nodes.push((
                statement.statement_id.as_str().to_string(),
                statement.status,
                &statement.uncertainty,
                &statement.origin.sources,
            ));
        }
        for (id, status, uncertainties, sources) in nodes {
            if status != SemanticNodeStatus::Complete && uncertainties.is_empty() {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Uncertainty,
                    format!("degraded node {id} does not explain its uncertainty"),
                    Some(id.clone()),
                ));
                incomplete.push(id.clone());
            }
            if status == SemanticNodeStatus::Complete
                && uncertainties
                    .iter()
                    .any(|uncertainty| uncertainty.reason.blocks_completeness())
            {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Uncertainty,
                    format!("complete node {id} carries blocking uncertainty"),
                    Some(id.clone()),
                ));
            }
            for uncertainty in uncertainties {
                for source in &uncertainty.affected_sources {
                    if !sources.contains(source) {
                        issues.push(SemanticValidationIssue::error(
                            SemanticValidationCategory::Uncertainty,
                            format!("uncertainty on {id} taints evidence the node does not carry"),
                            Some(id.clone()),
                        ));
                    }
                }
            }
        }
        issues
    }

    /// Model-level uncertainty bookkeeping (§12.3).
    ///
    /// Every degraded declaration is listed as a known-incomplete node:
    /// an explanation tells *why* the model is incomplete, it does not
    /// make the node complete (§15.3, frozen plan decision 2).
    pub fn validate_uncertainty_reporting(
        &self,
        model: &JavaSemanticModel,
        incomplete: &mut Vec<String>,
    ) -> Vec<SemanticValidationIssue> {
        let mut issues = Vec::new();
        if model.class.status != SemanticNodeStatus::Complete {
            incomplete.push(model.class.declaration_id.as_str().to_string());
        }
        for method in &model.class.methods {
            if method.status != SemanticNodeStatus::Complete {
                incomplete.push(method.method_id.as_str().to_string());
            }
            if method.status != SemanticNodeStatus::Complete
                && method
                    .body
                    .as_ref()
                    .is_none_or(|body| body.uncertainty.is_empty())
                && model
                    .provenance_table
                    .get(method.method_id.as_str())
                    .is_none_or(|record| record.uncertainties.is_empty())
            {
                issues.push(SemanticValidationIssue::warning(
                    SemanticValidationCategory::Uncertainty,
                    format!(
                        "degraded method {} has no uncertainty recorded anywhere",
                        method.method_id.as_str()
                    ),
                    Some(method.method_id.as_str().to_string()),
                ));
            }
        }
        for field in &model.class.fields {
            if field.status != SemanticNodeStatus::Complete {
                incomplete.push(field.field_id.as_str().to_string());
            }
        }
        for (id, record) in model.provenance_table.iter() {
            if record.status != SemanticNodeStatus::Complete && record.uncertainties.is_empty() {
                issues.push(SemanticValidationIssue::warning(
                    SemanticValidationCategory::Uncertainty,
                    format!("degraded record {id} carries no uncertainty detail"),
                    Some(id.to_string()),
                ));
            }
        }
        issues
    }
}

/// Whether a reference is explicitly `void`.
fn is_void_reference(reference: &JavaTypeRef) -> bool {
    reference.display_name.as_deref() == Some("void")
        || reference
            .type_id
            .as_ref()
            .is_some_and(|id| id.as_str().ends_with(":void"))
}

/// Descriptor tail of a method identity (`method:<class>:<name>:<descriptor>`).
///
/// A JVM descriptor never contains `:`, so the split is unambiguous.
pub fn descriptor_of(method_id: &crate::recovery::model::identity::JavaMethodId) -> Option<String> {
    let raw = method_id.as_str();
    let mut parts = raw.splitn(4, ':');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some("method"), Some(_class), Some(_name), Some(descriptor)) if !descriptor.is_empty() => {
            Some(descriptor.to_string())
        }
        _ => None,
    }
}

/// Descriptor of one method declaration, read from its identity.
fn method_descriptor(method: &JavaMethodSemantic) -> String {
    descriptor_of(&method.method_id).unwrap_or_default()
}

/// Type integrity for one reference (§14.2).
fn validate_type_ref(
    table: &JavaTypeTable,
    context: &str,
    reference: &JavaTypeRef,
) -> Vec<SemanticValidationIssue> {
    let mut issues = Vec::new();
    match &reference.type_id {
        Some(type_id) => {
            if !type_id.is_well_formed() {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Type,
                    format!("{context} carries a malformed type identifier"),
                    Some(type_id.as_str().to_string()),
                ));
            }
            if table.lookup(type_id).is_none() && !reference.is_unknown() {
                issues.push(SemanticValidationIssue::error(
                    SemanticValidationCategory::Type,
                    format!(
                        "{context} references unregistered type entity {}",
                        type_id.as_str()
                    ),
                    Some(type_id.as_str().to_string()),
                ));
            }
        }
        None if reference.resolution == TypeResolutionStatus::Resolved => {
            issues.push(SemanticValidationIssue::error(
                SemanticValidationCategory::Type,
                format!("{context} is resolved but references no type entity"),
                None,
            ));
        }
        // A partially resolved or inferred reference without a table entry
        // is the documented raw fallback (§4.2): the erased spelling is
        // known, the entity is not, so the fallback carries a spelling and
        // no identity claim.
        None => {}
    }
    if reference.is_unknown() && reference.confidence.is_exact() {
        issues.push(SemanticValidationIssue::error(
            SemanticValidationCategory::Type,
            format!("{context} claims exact evidence for an unknown type"),
            None,
        ));
    }
    if reference.resolution == TypeResolutionStatus::PartiallyResolved
        && reference.display_name.is_none()
    {
        issues.push(SemanticValidationIssue::error(
            SemanticValidationCategory::Type,
            format!("{context} is partially resolved but carries no spelling"),
            None,
        ));
    }
    issues
}

/// Modifier conflicts and version gates (§14.3, §6.1).
fn validate_modifiers(
    declaration_id: &JavaDeclarationId,
    modifiers: &JavaModifierSet,
    major: u16,
) -> Vec<SemanticValidationIssue> {
    let mut issues = Vec::new();
    let id = || Some(declaration_id.as_str().to_string());
    for (left, right) in modifiers.conflicts() {
        issues.push(SemanticValidationIssue::error(
            SemanticValidationCategory::Declaration,
            format!(
                "illegal modifier combination {} {}",
                left.keyword(),
                right.keyword()
            ),
            id(),
        ));
    }
    for modifier in modifiers.version_violations(major) {
        issues.push(SemanticValidationIssue::error(
            SemanticValidationCategory::Declaration,
            format!("{modifier} requires a newer class file than major {major}"),
            id(),
        ));
    }
    if modifiers.visibility == Visibility::Private
        && modifiers.contains(JavaModifier::Abstract)
        && !modifiers.contains(JavaModifier::Static)
    {
        issues.push(SemanticValidationIssue::error(
            SemanticValidationCategory::Declaration,
            "private abstract instance member is not expressible".to_string(),
            id(),
        ));
    }
    issues
}

fn validate_name(
    declaration_id: &JavaDeclarationId,
    name: Option<&str>,
    context: String,
) -> Vec<SemanticValidationIssue> {
    match name {
        None => vec![SemanticValidationIssue::warning(
            SemanticValidationCategory::Declaration,
            format!("{context} is not named yet"),
            Some(declaration_id.as_str().to_string()),
        )],
        Some(text) if is_java_identifier(text) => Vec::new(),
        Some(text) => vec![SemanticValidationIssue::error(
            SemanticValidationCategory::Declaration,
            format!("{context} name {text:?} is not a legal Java identifier"),
            Some(declaration_id.as_str().to_string()),
        )],
    }
}

fn validate_parameters(method: &JavaMethodSemantic) -> Vec<SemanticValidationIssue> {
    let mut issues = Vec::new();
    let id = Some(method.declaration_id.as_str().to_string());
    let mut positions: Vec<u16> = method.parameters.iter().map(|p| p.position).collect();
    positions.sort_unstable();
    if positions.windows(2).any(|pair| pair[0] == pair[1]) {
        issues.push(SemanticValidationIssue::error(
            SemanticValidationCategory::Declaration,
            format!(
                "{} has duplicate parameter positions",
                method.method_id.as_str()
            ),
            id.clone(),
        ));
    }
    if positions.len() == method.parameters.len() && positions.first().copied().unwrap_or(0) != 0 {
        issues.push(SemanticValidationIssue::error(
            SemanticValidationCategory::Declaration,
            format!(
                "{} parameter positions do not start at zero",
                method.method_id.as_str()
            ),
            id,
        ));
    }
    issues
}

/// Compares the parameter list against the descriptor carried by the
/// method identity (§14.3).
fn validate_descriptor_agreement(method: &JavaMethodSemantic) -> Vec<SemanticValidationIssue> {
    let Some(descriptor) = descriptor_of(&method.method_id) else {
        return vec![SemanticValidationIssue::warning(
            SemanticValidationCategory::Declaration,
            format!(
                "method identity {} does not carry a parseable descriptor",
                method.method_id.as_str()
            ),
            Some(method.method_id.as_str().to_string()),
        )];
    };
    let id = Some(method.method_id.as_str().to_string());
    let Ok(parsed) = parse_method_descriptor(&descriptor) else {
        return vec![SemanticValidationIssue::warning(
            SemanticValidationCategory::Declaration,
            format!(
                "descriptor {descriptor} of {} cannot be parsed statically",
                method.method_id.as_str()
            ),
            id,
        )];
    };
    let declared = parsed.parameters.len();
    let recorded = method.parameters.len();
    let receiver = !method.modifiers.contains(JavaModifier::Static)
        && method.method_kind != JavaMethodKind::StaticInitializer;
    let expected = declared + usize::from(receiver && recorded != declared);
    let mut issues = Vec::new();
    if recorded != declared && recorded != expected {
        issues.push(SemanticValidationIssue::error(
            SemanticValidationCategory::Declaration,
            format!(
                "{} records {recorded} parameters, descriptor declares {declared}",
                method.method_id.as_str()
            ),
            id.clone(),
        ));
    }
    if matches!(
        method.method_kind,
        JavaMethodKind::Constructor | JavaMethodKind::StaticInitializer
    ) && !matches!(parsed.return_type, ReturnType::Void)
    {
        issues.push(SemanticValidationIssue::error(
            SemanticValidationCategory::Declaration,
            format!(
                "{} has a non-void descriptor return",
                method.method_kind.tag()
            ),
            id.clone(),
        ));
    }
    if category_two_slots(&parsed) != recorded_category_two(method) && recorded > 0 {
        issues.push(SemanticValidationIssue::warning(
            SemanticValidationCategory::Type,
            format!(
                "{} disagrees about category-two parameter count",
                method.method_id.as_str()
            ),
            id,
        ));
    }
    issues
}

fn category_two_slots(parsed: &MethodDescriptor) -> usize {
    parsed
        .parameters
        .iter()
        .filter(|field_type| {
            matches!(
                field_type,
                FieldType::Base(crate::classfile::descriptor::BaseType::Long)
                    | FieldType::Base(crate::classfile::descriptor::BaseType::Double)
            )
        })
        .count()
}

fn recorded_category_two(method: &JavaMethodSemantic) -> usize {
    method
        .parameters
        .iter()
        .filter(|parameter| {
            parameter
                .parameter_type
                .display_name
                .as_deref()
                .is_some_and(|name| name == "long" || name == "double")
        })
        .count()
}

/// Operand arity implied by the expression form (§14.4).
fn expected_operand_count(kind: &JavaExpressionKind) -> Option<usize> {
    Some(match kind {
        JavaExpressionKind::Binary { .. }
        | JavaExpressionKind::Assignment
        | JavaExpressionKind::CompoundAssignment { .. }
        | JavaExpressionKind::ArrayAccess => 2,
        JavaExpressionKind::Unary { .. }
        | JavaExpressionKind::Cast { .. }
        | JavaExpressionKind::InstanceOf { .. }
        | JavaExpressionKind::Parenthesized => 1,
        JavaExpressionKind::Conditional => 3,
        JavaExpressionKind::NewArray { dimensions, .. } => dimensions.len(),
        JavaExpressionKind::Literal(_)
        | JavaExpressionKind::ThisReference
        | JavaExpressionKind::SuperReference
        | JavaExpressionKind::ClassLiteral { .. }
        | JavaExpressionKind::Unknown => 0,
        // Arity is owner-specific and validated with the target
        // signature once declarations resolve (M4-B).
        JavaExpressionKind::FieldAccess { .. }
        | JavaExpressionKind::MethodInvocation(_)
        | JavaExpressionKind::ConstructorInvocation(_)
        | JavaExpressionKind::NewObject { .. }
        | JavaExpressionKind::Lambda { .. }
        | JavaExpressionKind::MethodReference { .. }
        | JavaExpressionKind::VariableReference { .. }
        | JavaExpressionKind::ArrayInitializer => return None,
    })
}

/// Whether the operand position of an expression form can be assigned
/// to (§14.4: side effects and value categories must not be lost).
fn is_assignable_kind(kind: &JavaExpressionKind) -> bool {
    matches!(
        kind,
        JavaExpressionKind::VariableReference { .. }
            | JavaExpressionKind::FieldAccess { .. }
            | JavaExpressionKind::ArrayAccess
    )
}

/// Nested-statement counts allowed for a statement form (§8.2).
fn expected_child_count(kind: &JavaStatementKind) -> Vec<usize> {
    match kind {
        JavaStatementKind::Block | JavaStatementKind::Try | JavaStatementKind::Labeled => {
            vec![0, 1, 2, 3, 4]
        }
        JavaStatementKind::If { has_else: false } | JavaStatementKind::Synchronized => vec![1],
        JavaStatementKind::If { has_else: true } => vec![2],
        JavaStatementKind::While | JavaStatementKind::DoWhile | JavaStatementKind::Assert => {
            vec![0, 1]
        }
        JavaStatementKind::For | JavaStatementKind::EnhancedFor => vec![1],
        // A switch has one child per case group; a wide tableswitch has as
        // many groups as it has distinct keys.
        JavaStatementKind::Switch { .. } => (0..=256).collect(),
        JavaStatementKind::SwitchCase { .. } => vec![1],
        JavaStatementKind::Expression
        | JavaStatementKind::VariableDeclaration
        | JavaStatementKind::Return { .. }
        | JavaStatementKind::Throw
        | JavaStatementKind::Break
        | JavaStatementKind::Continue
        | JavaStatementKind::Empty
        | JavaStatementKind::Unknown => vec![0],
    }
}

/// Forms that must carry at least one expression (§8.2).
fn requires_expression(kind: &JavaStatementKind) -> bool {
    matches!(
        kind,
        JavaStatementKind::Expression
            | JavaStatementKind::Throw
            | JavaStatementKind::Return {
                carries_value: true
            }
            | JavaStatementKind::Assert
            | JavaStatementKind::Synchronized
    )
}

fn describe_arities(arities: &[usize]) -> String {
    let names: Vec<String> = arities.iter().map(|value| value.to_string()).collect();
    names.join(" or ")
}

fn provenance_overclaim_issue(
    category: SemanticValidationCategory,
    id: &str,
    origin: &SemanticOrigin,
) -> SemanticValidationIssue {
    SemanticValidationIssue::error(
        category,
        format!(
            "node {id} claims {} while its evidence supports at most {}",
            origin.confidence.tag(),
            origin.upper_bound().tag()
        ),
        Some(id.to_string()),
    )
}

/// A legal Java identifier for declaration names (§14.3).
///
/// Reserved words are accepted on purpose: recovery must not rename an
/// obfuscated member without a separate diagnostic (M4-007 §7.4).
pub fn is_java_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    if !chars
        .next()
        .is_some_and(|first| first.is_alphabetic() || first == '_' || first == '$')
    {
        return false;
    }
    chars.all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '$')
}

/// Report grouping helper: the reference state of a type reference.
pub fn reference_kind_tag(reference: &JavaTypeRef) -> &'static str {
    match &reference.type_id {
        Some(_) if reference.is_unknown() => "unknown",
        Some(_) if reference.resolution.is_resolved() => "resolved",
        Some(_) => "inferred",
        None => "anonymous",
    }
}

/// Type kinds present in a model, sorted for deterministic reports.
pub fn kinds_present(model: &JavaSemanticModel) -> Vec<&'static str> {
    let mut tags: Vec<&'static str> = model
        .type_table
        .iter()
        .map(|(_, entity)| match entity.kind {
            JavaTypeKind::Primitive(_) => "primitive",
            JavaTypeKind::Class(_) => "class",
            JavaTypeKind::Interface(_) => "interface",
            JavaTypeKind::Array(_) => "array",
            JavaTypeKind::TypeVariable(_) => "type-variable",
            JavaTypeKind::Parameterized(_) => "parameterized",
            JavaTypeKind::Wildcard(_) => "wildcard",
            JavaTypeKind::Intersection(_) => "intersection",
            JavaTypeKind::Void => "void",
            JavaTypeKind::Null => "null",
            JavaTypeKind::Unknown => "unknown",
        })
        .collect();
    tags.sort_unstable();
    tags.dedup();
    tags
}

/// Node kinds used by statement-level reports.
pub fn statement_tags(body: &JavaMethodBodySemantic) -> Vec<&'static str> {
    let mut tags: Vec<&'static str> = body
        .statements
        .iter()
        .map(|statement| statement.statement_kind.tag())
        .collect();
    tags.sort_unstable();
    tags.dedup();
    tags
}

/// Expression kinds used by expression-level reports.
pub fn expression_tags(body: &JavaMethodBodySemantic) -> Vec<&'static str> {
    let mut tags: Vec<&'static str> = body
        .expressions
        .iter()
        .map(|expression| expression.expression_kind.tag())
        .collect();
    tags.sort_unstable();
    tags.dedup();
    tags
}

/// Control kinds used by control-level reports.
pub fn control_kinds(body: &JavaMethodBodySemantic) -> Vec<JavaControlKind> {
    let mut kinds: Vec<JavaControlKind> = body.controls.iter().map(|c| c.control_kind).collect();
    kinds.sort_by_key(|kind| kind.tag());
    kinds.dedup();
    kinds
}

/// Variable identities referenced but never declared in the body.
///
/// The helpers below take the body alone: the derived index is an
/// internal shortcut of this module and must not leak through a `pub`
/// signature.
pub fn unresolved_variables(body: &JavaMethodBodySemantic) -> Vec<JavaVariableId> {
    let index = BodyIndex::build(body);
    body.expressions
        .iter()
        .filter_map(|expression| match &expression.expression_kind {
            JavaExpressionKind::VariableReference { variable, .. } => variable.clone(),
            _ => None,
        })
        .filter(|variable| !index.variables.contains(variable.as_str()))
        .collect()
}

/// Transfer identities whose target could not be resolved.
pub fn dangling_transfers(body: &JavaMethodBodySemantic) -> Vec<JavaControlId> {
    let index = BodyIndex::build(body);
    body.transfers
        .iter()
        .filter(|transfer| !index.controls.contains(transfer.target_control_id.as_str()))
        .map(|transfer| transfer.target_control_id.clone())
        .collect()
}

/// Scope identities that no variable or block references.
pub fn unused_scopes(body: &JavaMethodBodySemantic) -> Vec<JavaScopeId> {
    let index = BodyIndex::build(body);
    let used: BTreeSet<String> = body
        .variables
        .iter()
        .filter_map(|variable| variable.scope_id.as_ref())
        .chain(
            body.blocks
                .iter()
                .filter_map(|block| block.scope_id.as_ref()),
        )
        .map(|id| id.as_str().to_string())
        .collect();
    index
        .scopes
        .iter()
        .filter(|id| !used.contains(id.as_str()))
        .cloned()
        .map(JavaScopeId::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recovery::RecoveryStage;
    use crate::recovery::diagnostics::codes;
    use crate::recovery::model::declarations::{
        DeclarationKind, DeclarationRef, JavaClassSemantic, JavaParameterSemantic,
    };
    use crate::recovery::model::identity::{JavaExpressionId, JavaStatementId, SemanticIdBuilder};
    use crate::recovery::model::provenance::{
        InferenceKind, SemanticConfidence, UncertaintyReason,
    };
    use crate::recovery::model::semantics::{
        ControlTransferKind, JavaBlockSemantic, JavaConstantSemantic, JavaControlSemantic,
        JavaControlTransfer, JavaExpressionSemantic, JavaScopeSemantic, JavaStatementSemantic,
        JavaVariableKind, JavaVariableSemantic, ScopeKind,
    };
    use crate::recovery::model::types::{JavaTypeSemantic, PrimitiveType, TypeOrigin};

    const OWNER: &str = "com/example/Test";
    const BODY: &str = "com/example/Test.run:()V";

    fn metadata(id: &str) -> SemanticOrigin {
        SemanticOrigin::from_metadata(vec![SourceOrigin::metadata(id)])
    }

    fn analysis(value: u32) -> SemanticOrigin {
        SemanticOrigin::from_analysis(vec![SourceOrigin::ssa(BODY, value)])
    }

    fn stmt_id(offset: u32, ordinal: u32) -> JavaStatementId {
        SemanticIdBuilder::statement_id(BODY, offset, ordinal)
    }

    fn expr_id(value: u32) -> JavaExpressionId {
        SemanticIdBuilder::expression_id(BODY, value)
    }

    fn var_id(slot: u16, start: u32) -> JavaVariableId {
        SemanticIdBuilder::variable_id(BODY, slot, start)
    }

    fn scope_id(kind: &str, anchor: &str) -> JavaScopeId {
        SemanticIdBuilder::scope_id(BODY, kind, anchor)
    }

    fn control_id(kind: &str, offset: u32) -> JavaControlId {
        SemanticIdBuilder::control_id(BODY, kind, offset)
    }

    /// A body that satisfies every invariant of §14: one block holding a
    /// declaration and a plain return, one literal, one local, one scope.
    fn clean_body(int_ref: JavaTypeRef) -> JavaMethodBodySemantic {
        let outer = scope_id("method", "@0");
        let initializer = JavaExpressionSemantic::new(
            expr_id(1),
            JavaExpressionKind::Literal(JavaConstantSemantic::Int(1)),
            int_ref.clone(),
            Vec::new(),
            analysis(1),
            SemanticNodeStatus::Complete,
        );
        let mut local = JavaVariableSemantic::new(
            var_id(1, 0),
            JavaVariableKind::Local,
            int_ref,
            metadata("local-variable-table"),
            SemanticNodeStatus::Complete,
        );
        local.name = Some("x".to_string());
        local.scope_id = Some(outer.clone());
        let mut declare = JavaStatementSemantic::new(
            stmt_id(0, 1),
            JavaStatementKind::VariableDeclaration,
            metadata("code"),
            SemanticNodeStatus::Complete,
        );
        declare.declared = vec![var_id(1, 0)];
        declare.expressions = vec![expr_id(1)];
        let exit = JavaStatementSemantic::new(
            stmt_id(0, 2),
            JavaStatementKind::Return {
                carries_value: false,
            },
            analysis(2),
            SemanticNodeStatus::Complete,
        );
        let block = JavaBlockSemantic {
            block_id: stmt_id(0, 0),
            statements: vec![stmt_id(0, 1), stmt_id(0, 2)],
            scope_id: Some(outer.clone()),
            source_blocks: vec!["@0".to_string()],
            origin: metadata("code"),
            status: SemanticNodeStatus::Complete,
        };
        let scopes = vec![JavaScopeSemantic {
            scope_id: outer,
            parent_scope: None,
            declarations: Vec::new(),
            children: Vec::new(),
            scope_kind: ScopeKind::Method,
        }];
        JavaMethodBodySemantic {
            method_id: SemanticIdBuilder::method_id(OWNER, "run", "()V"),
            entry_block: Some(stmt_id(0, 0)),
            blocks: vec![block],
            statements: vec![declare, exit],
            expressions: vec![initializer],
            controls: Vec::new(),
            scopes,
            variables: vec![local],
            transfers: Vec::new(),
            origin: metadata("code"),
            status: SemanticNodeStatus::Complete,
            uncertainty: Vec::new(),
        }
    }

    /// A model whose declaration layer and one body are fully provenanced.
    fn clean_model() -> JavaSemanticModel {
        let method = JavaMethodSemantic::new(
            OWNER,
            "run",
            "()V",
            JavaTypeRef::unknown(),
            Vec::new(),
            JavaMethodKind::Ordinary,
            JavaModifierSet::default(),
            metadata("method"),
            SemanticNodeStatus::Complete,
        );
        let method_id = method.method_id.clone();
        let class = JavaClassSemantic {
            declaration_id: SemanticIdBuilder::declaration_id(OWNER, "class", "Test", ""),
            name: "Test".to_string(),
            binary_name: "com.example.Test".to_string(),
            internal_name: OWNER.to_string(),
            package_name: Some("com.example".to_string()),
            class_kind: JavaClassKind::Class,
            modifiers: JavaModifierSet::default(),
            superclass: None,
            interfaces: Vec::new(),
            fields: Vec::new(),
            methods: vec![method],
            nested_types: Vec::new(),
            type_parameters: Vec::new(),
            annotations: Vec::new(),
            signature: None,
            source_file: Some("Test.java".to_string()),
            major_version: 52,
            origin: metadata("class"),
            status: SemanticNodeStatus::Complete,
        };
        let mut model = JavaSemanticModel::new(class);
        let int = model.type_table.register(JavaTypeSemantic::new(
            OWNER,
            JavaTypeKind::Primitive(PrimitiveType::Int),
            TypeOrigin::ClassDescriptor,
        ));
        let void = model.type_table.register(JavaTypeSemantic::new(
            OWNER,
            JavaTypeKind::Void,
            TypeOrigin::ClassDescriptor,
        ));
        model.class.methods[0].return_type = void;
        assert!(model.attach_body(&method_id, clean_body(int)));
        // The recovered body needs its own record, or the provenance pass
        // reports an unexplained artifact.
        model.record_provenance(
            method_id.as_str(),
            metadata("code"),
            SemanticNodeStatus::Complete,
            Vec::new(),
        );
        model
    }

    fn categories() -> [SemanticValidationCategory; 9] {
        [
            SemanticValidationCategory::Identity,
            SemanticValidationCategory::Type,
            SemanticValidationCategory::Declaration,
            SemanticValidationCategory::Expression,
            SemanticValidationCategory::Statement,
            SemanticValidationCategory::Scope,
            SemanticValidationCategory::Control,
            SemanticValidationCategory::Provenance,
            SemanticValidationCategory::Uncertainty,
        ]
    }

    fn has_category(
        result: &SemanticModelValidationResult,
        category: SemanticValidationCategory,
    ) -> bool {
        result
            .errors
            .iter()
            .chain(result.warnings.iter())
            .any(|issue| issue.category == category)
    }

    #[test]
    fn clean_model_passes_every_family() {
        let model = clean_model();
        let result = JavaSemanticModelValidator::new(ValidationPolicy::Standard).validate(&model);
        assert_eq!(result.status, SemanticModelStatus::Valid, "{result:?}");
        assert_eq!(result.issue_count(), 0);
        assert!(result.incomplete_nodes.is_empty());
        assert!(result.is_valid());
    }

    #[test]
    fn dangling_references_are_identity_errors() {
        let mut model = clean_model();
        {
            let body = model.class.methods[0].body.as_mut().unwrap();
            // An operand that was never allocated.
            body.expressions[0].operands = vec![expr_id(99)];
            // A declared variable outside the arena.
            body.statements[0].declared = vec![var_id(42, 42)];
            // A scope that does not exist.
            body.blocks[0].scope_id = Some(scope_id("block", "@999"));
        }
        let result = JavaSemanticModelValidator::default().validate(&model);
        assert_eq!(result.status, SemanticModelStatus::Invalid);
        assert!(has_category(&result, SemanticValidationCategory::Identity));
        let messages: Vec<&str> = result
            .errors
            .iter()
            .map(|issue| issue.message.as_str())
            .collect();
        assert!(
            messages.iter().any(|text| text.contains("missing operand")),
            "{messages:?}"
        );
        assert!(
            messages
                .iter()
                .any(|text| text.contains("missing variable"))
        );
        assert!(messages.iter().any(|text| text.contains("missing scope")));
    }

    #[test]
    fn duplicate_identity_in_a_body_is_rejected() {
        let mut model = clean_model();
        let duplicate = model.class.methods[0].body.as_ref().unwrap().expressions[0].clone();
        model.class.methods[0]
            .body
            .as_mut()
            .unwrap()
            .expressions
            .push(duplicate);
        let result = JavaSemanticModelValidator::default().validate(&model);
        assert_eq!(result.status, SemanticModelStatus::Invalid);
        assert!(
            result
                .errors
                .iter()
                .any(|issue| issue.message.contains("duplicate expression identities")),
            "{result:?}"
        );
    }

    #[test]
    fn entry_block_must_resolve_to_a_block_or_statement() {
        let mut model = clean_model();
        model.class.methods[0].body.as_mut().unwrap().entry_block = Some(stmt_id(7, 7));
        let result = JavaSemanticModelValidator::default().validate(&model);
        assert!(
            result
                .errors
                .iter()
                .any(|issue| issue.message.contains("entry block references")),
            "{result:?}"
        );
    }

    #[test]
    fn an_overclaiming_node_is_reported_and_never_repaired() {
        let mut model = clean_model();
        let overclaim = SemanticOrigin {
            sources: vec![SourceOrigin::metadata("guessed")],
            confidence: SemanticConfidence::Certain,
            inference: InferenceKind::Heuristic,
        };
        model.class.methods[0].body.as_mut().unwrap().expressions[0].origin = overclaim.clone();
        let result = JavaSemanticModelValidator::default().validate(&model);
        assert!(has_category(
            &result,
            SemanticValidationCategory::Provenance
        ));
        // Checking must not launder the claim: the model still says Certain
        // while the evidence supports at most Low (§15.4).
        let checked = &model.class.methods[0].body.as_ref().unwrap().expressions[0].origin;
        assert_eq!(checked.confidence, SemanticConfidence::Certain);
        assert_eq!(checked.upper_bound(), SemanticConfidence::Low);
        assert!(checked.overclaims());
    }

    #[test]
    fn unknown_types_are_never_promoted_to_claims() {
        let mut model = clean_model();
        // Unknown evidence with an exactness claim is a type violation.
        model.class.methods[0].body.as_mut().unwrap().expressions[0].expression_type =
            JavaTypeRef {
                confidence: SemanticConfidence::Certain,
                ..JavaTypeRef::unknown()
            };
        let result = JavaSemanticModelValidator::default().validate(&model);
        assert!(
            result.errors.iter().any(|issue| issue
                .message
                .contains("claims exact evidence for an unknown type")),
            "{result:?}"
        );
        // A merely unknown type, on the other hand, is incomplete, not wrong.
        let mut model = clean_model();
        model.class.methods[0].body.as_mut().unwrap().expressions[0].expression_type =
            JavaTypeRef::unknown();
        let result = JavaSemanticModelValidator::default().validate(&model);
        assert_eq!(result.status, SemanticModelStatus::Partial);
        assert!(result.errors.is_empty());
        assert_eq!(result.incomplete_nodes.len(), 1);
    }

    #[test]
    fn degraded_nodes_must_explain_their_uncertainty() {
        let mut model = clean_model();
        model.class.methods[0].body.as_mut().unwrap().statements[0].status =
            SemanticNodeStatus::Partial;
        let result = JavaSemanticModelValidator::default().validate(&model);
        assert!(has_category(
            &result,
            SemanticValidationCategory::Uncertainty
        ));
        assert!(
            result
                .errors
                .iter()
                .any(|issue| issue.message.contains("does not explain its uncertainty")),
            "{result:?}"
        );
    }

    #[test]
    fn uncertainty_cannot_taint_evidence_the_node_does_not_carry() {
        let mut model = clean_model();
        {
            let body = model.class.methods[0].body.as_mut().unwrap();
            body.statements[0].status = SemanticNodeStatus::Approximate;
            body.statements[0].uncertainty = vec![SemanticUncertainty::new(
                UncertaintyReason::AmbiguousType,
                "type was guessed",
                vec![SourceOrigin::metadata("not-a-source-of-this-node")],
            )];
        }
        let result = JavaSemanticModelValidator::default().validate(&model);
        assert!(
            result.errors.iter().any(|issue| issue
                .message
                .contains("taints evidence the node does not carry")),
            "{result:?}"
        );
    }

    #[test]
    fn blocking_uncertainty_prevents_a_complete_claim() {
        let mut model = clean_model();
        let source = SourceOrigin::metadata("code");
        {
            let body = model.class.methods[0].body.as_mut().unwrap();
            body.statements[0].uncertainty = vec![SemanticUncertainty::new(
                UncertaintyReason::UnsupportedOpcodeSemantics,
                "construct cannot be expressed",
                vec![source],
            )];
        }
        let result = JavaSemanticModelValidator::default().validate(&model);
        assert!(
            result
                .errors
                .iter()
                .any(|issue| issue.message.contains("carries blocking uncertainty")),
            "{result:?}"
        );
    }

    #[test]
    fn policy_decides_the_status_of_a_broken_model() {
        let mut model = clean_model();
        model.class.methods[0].body.as_mut().unwrap().expressions[0].operands = vec![expr_id(99)];
        let validator = JavaSemanticModelValidator::default();
        assert_eq!(
            validator.validate(&model).status,
            SemanticModelStatus::Invalid,
            "standard policy must not publish a violated constraint"
        );
        assert_eq!(
            JavaSemanticModelValidator::new(ValidationPolicy::Strict)
                .validate(&model)
                .status,
            SemanticModelStatus::Invalid
        );
        // Best effort still ships the artifact, degraded — never as valid.
        let lenient =
            JavaSemanticModelValidator::new(ValidationPolicy::BestEffort).validate(&model);
        assert_eq!(lenient.status, SemanticModelStatus::Partial);
        assert!(!lenient.is_valid());
        assert!(
            !lenient.errors.is_empty(),
            "the finding is kept, not dropped"
        );
    }

    #[test]
    fn strict_policy_rejects_locally_incomplete_nodes() {
        let mut model = clean_model();
        model.class.methods[0].body.as_mut().unwrap().expressions[0].expression_type =
            JavaTypeRef::unknown();
        let standard = JavaSemanticModelValidator::new(ValidationPolicy::Standard).validate(&model);
        assert_eq!(standard.status, SemanticModelStatus::Partial);
        assert!(standard.errors.is_empty());
        let strict = JavaSemanticModelValidator::new(ValidationPolicy::Strict).validate(&model);
        assert_eq!(strict.status, SemanticModelStatus::Invalid);
        assert!(
            strict.errors.iter().any(|issue| issue
                .message
                .contains("strict policy rejects incomplete node")),
            "{strict:?}"
        );
        assert!(strict.incomplete_nodes.is_empty());
    }

    #[test]
    fn reports_are_deterministic() {
        let mut degraded = clean_model();
        degraded.class.methods[0].body.as_mut().unwrap().statements[0].status =
            SemanticNodeStatus::Partial;
        let validator = JavaSemanticModelValidator::default();
        let once = validator.validate(&degraded);
        let twice = validator.validate(&degraded);
        assert_eq!(once, twice, "the same model must report the same findings");
        // Two independently built but equivalent models agree, and the
        // finding order is the sort order, not the discovery order.
        let mut rebuilt = clean_model();
        rebuilt.class.methods[0].body.as_mut().unwrap().statements[0].status =
            SemanticNodeStatus::Partial;
        assert_eq!(validator.validate(&rebuilt), once);
        let node_ids: Vec<&str> = once
            .errors
            .iter()
            .map(|issue| issue.node_id.as_deref().unwrap_or_default())
            .collect();
        assert!(
            node_ids.windows(2).all(|pair| pair[0] <= pair[1]),
            "findings must be sorted: {node_ids:?}"
        );
        let clean = JavaSemanticModelValidator::default().validate(&clean_model());
        assert_eq!(clean.status, SemanticModelStatus::Valid);
        assert_eq!(clean.issue_count(), 0);
    }

    #[test]
    fn transfers_must_target_an_existing_control_of_the_right_kind() {
        let mut model = clean_model();
        {
            let body = model.class.methods[0].body.as_mut().unwrap();
            // A conditional is not a loop, so `continue` is illegal there.
            let conditional = JavaControlSemantic {
                control_id: control_id("if", 0),
                control_kind: JavaControlKind::Conditional,
                condition: Some(expr_id(1)),
                body: vec![stmt_id(0, 1)],
                parent_control: None,
                source_blocks: vec!["@0".to_string()],
                origin: analysis(3),
                status: SemanticNodeStatus::Complete,
            };
            body.controls = vec![conditional];
            body.transfers = vec![
                JavaControlTransfer {
                    transfer_kind: ControlTransferKind::Continue,
                    target_control_id: control_id("if", 0),
                    label: None,
                    statement_id: stmt_id(0, 2),
                },
                JavaControlTransfer {
                    transfer_kind: ControlTransferKind::Break,
                    target_control_id: control_id("switch", 9),
                    label: None,
                    statement_id: stmt_id(0, 2),
                },
            ];
        }
        let result = JavaSemanticModelValidator::default().validate(&model);
        assert!(has_category(&result, SemanticValidationCategory::Control));
        let messages: Vec<&str> = result
            .errors
            .iter()
            .map(|issue| issue.message.as_str())
            .collect();
        assert!(
            messages
                .iter()
                .any(|text| text.contains("continue targets")),
            "{messages:?}"
        );
        assert!(
            messages
                .iter()
                .any(|text| text.contains("targets missing control")),
            "{messages:?}"
        );
        let dangling: Vec<String> =
            dangling_transfers(model.class.methods[0].body.as_ref().unwrap())
                .iter()
                .map(JavaControlId::as_str)
                .map(str::to_string)
                .collect();
        assert_eq!(dangling, vec![control_id("switch", 9).as_str().to_string()]);
    }

    #[test]
    fn scope_parent_cycles_and_unbacked_declarations_are_detected() {
        let mut model = clean_model();
        {
            let body = model.class.methods[0].body.as_mut().unwrap();
            let outer = scope_id("method", "@0");
            let inner = scope_id("block", "@4");
            body.scopes[0].children = vec![inner.clone()];
            body.scopes[0].parent_scope = Some(inner.clone());
            body.scopes.push(JavaScopeSemantic {
                scope_id: inner.clone(),
                parent_scope: Some(outer.clone()),
                declarations: vec![SemanticIdBuilder::declaration_id(
                    OWNER, "variable", "ghost", "0",
                )],
                children: Vec::new(),
                scope_kind: ScopeKind::Block,
            });
        }
        let result = JavaSemanticModelValidator::default().validate(&model);
        assert!(has_category(&result, SemanticValidationCategory::Scope));
        let messages: Vec<&str> = result
            .errors
            .iter()
            .map(|issue| issue.message.as_str())
            .collect();
        assert!(
            messages.iter().any(|text| text.contains("parent cycle")),
            "{messages:?}"
        );
        assert!(
            messages
                .iter()
                .any(|text| text.contains("that no variable owns")),
            "{messages:?}"
        );
    }

    #[test]
    fn variable_declaration_references_resolve_against_the_declaration_table() {
        let mut model = clean_model();
        let foreign = SemanticIdBuilder::declaration_id(OWNER, "variable", "elsewhere", "0");
        model.class.methods[0].body.as_mut().unwrap().variables[0].declaration_id =
            Some(foreign.clone());
        let result = JavaSemanticModelValidator::default().validate(&model);
        assert!(
            result
                .errors
                .iter()
                .any(|issue| issue.message.contains("outside the declaration table")),
            "{result:?}"
        );
        // The same identifier registered as a declaration resolves cleanly.
        let mut model = clean_model();
        model.declaration_table.register(
            &foreign,
            DeclarationRef {
                kind: DeclarationKind::LocalVariable,
                owner: Some(OWNER.to_string()),
                name: Some("x".to_string()),
            },
        );
        model.class.methods[0].body.as_mut().unwrap().variables[0].declaration_id =
            Some(foreign.clone());
        model.record_provenance(
            foreign.as_str(),
            metadata("local-variable-table"),
            SemanticNodeStatus::Complete,
            Vec::new(),
        );
        let result = JavaSemanticModelValidator::default().validate(&model);
        assert_eq!(result.status, SemanticModelStatus::Valid, "{result:?}");
    }

    #[test]
    fn parameter_count_must_agree_with_the_descriptor() {
        let mut model = clean_model();
        model.class.methods[0]
            .parameters
            .push(JavaParameterSemantic {
                declaration_id: SemanticIdBuilder::declaration_id(OWNER, "parameter", "p", "0"),
                name: Some("p".to_string()),
                parameter_type: JavaTypeRef::unknown(),
                position: 0,
                modifiers: JavaModifierSet::default(),
                is_synthetic: false,
                is_mandated: false,
                name_origin: Some(metadata("method-parameters")),
                status: SemanticNodeStatus::Complete,
            });
        // `()V` declares nothing; one extra entry is only tolerable as the
        // receiver, so a second one is a contradiction.
        model.class.methods[0]
            .parameters
            .push(JavaParameterSemantic {
                declaration_id: SemanticIdBuilder::declaration_id(OWNER, "parameter", "q", "1"),
                name: Some("q".to_string()),
                parameter_type: JavaTypeRef::unknown(),
                position: 1,
                modifiers: JavaModifierSet::default(),
                is_synthetic: false,
                is_mandated: false,
                name_origin: Some(metadata("method-parameters")),
                status: SemanticNodeStatus::Complete,
            });
        let result = JavaSemanticModelValidator::default().validate(&model);
        assert!(
            result
                .errors
                .iter()
                .any(|issue| issue.message.contains("descriptor declares")),
            "{result:?}"
        );
    }

    #[test]
    fn incomplete_bodies_degrade_without_being_rejected() {
        // A method without a body is pending, not broken: recovery has not
        // attempted it yet, so no family may report a violation for it.
        let mut model = clean_model();
        let method_id = model.class.methods[0].method_id.clone();
        model.class.methods[0].body = None;
        model.method_bodies.retain(|id| id != &method_id);
        model.class.methods[0].status = SemanticNodeStatus::Partial;
        model.record_provenance(
            method_id.as_str(),
            metadata("code"),
            SemanticNodeStatus::Partial,
            vec![SemanticUncertainty::new(
                UncertaintyReason::MissingMetadata,
                "no code attribute",
                vec![SourceOrigin::metadata("code")],
            )],
        );
        let result = JavaSemanticModelValidator::default().validate(&model);
        assert_eq!(result.status, SemanticModelStatus::Partial, "{result:?}");
    }

    #[test]
    fn families_map_to_distinct_codes_and_stages() {
        let codes: Vec<&'static str> = categories()
            .iter()
            .map(|category| category.code())
            .collect();
        let mut unique = codes.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), 9, "every family needs its own code");
        assert_eq!(codes[0], codes::RCV_MDL_001);
        assert_eq!(codes[8], codes::RCV_MDL_009);
        assert_eq!(
            SemanticValidationCategory::Expression.stage(),
            RecoveryStage::Expression
        );
        assert_eq!(
            SemanticValidationCategory::Control.stage(),
            RecoveryStage::ControlFlow
        );
        // Model validation is not a pipeline stage: identity findings are
        // attributed to the stage that produced the input.
        assert_eq!(
            SemanticValidationCategory::Identity.stage(),
            RecoveryStage::Adapt
        );
    }

    #[test]
    fn issues_convert_to_diagnostics_with_the_family_code() {
        let mut model = clean_model();
        model.class.methods[0].body.as_mut().unwrap().expressions[0].operands = vec![expr_id(99)];
        let result = JavaSemanticModelValidator::default().validate(&model);
        let diagnostics = result.to_diagnostics();
        assert!(!diagnostics.is_empty());
        // Every model finding carries a `CV-RCV-MDL-*` code: the dangling
        // reference itself is an identity finding, while the arity break it
        // causes stays in the expression family. Both share the code table,
        // neither borrows an upstream code (§15.2, contract §8).
        assert!(
            diagnostics
                .iter()
                .all(|diagnostic| diagnostic.code.starts_with("CV-RCV-MDL-")),
            "{diagnostics:?}"
        );
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == codes::RCV_MDL_001)
        );
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == codes::RCV_MDL_004)
        );
        assert!(
            diagnostics
                .iter()
                .all(|diagnostic| !diagnostic.message.is_empty())
        );
        assert!(
            diagnostics
                .iter()
                .all(|diagnostic| diagnostic.ast_node.is_some()),
            "a finding must point at the node it found"
        );
        assert!(diagnostics.iter().all(RecoveryDiagnostic::is_blocking));
    }

    #[test]
    fn report_helpers_list_the_broken_identifiers() {
        let model = clean_model();
        let body = model.class.methods[0].body.as_ref().unwrap();
        assert_eq!(statement_tags(body), vec!["declaration", "return"]);
        assert_eq!(expression_tags(body), vec!["literal"]);
        assert!(control_kinds(body).is_empty());
        assert!(unresolved_variables(body).is_empty());
        assert!(unused_scopes(body).is_empty());
        assert_eq!(kinds_present(&model), vec!["primitive", "void"]);
        // A reference to an unallocated variable is reported, not guessed.
        let mut broken = clean_body(JavaTypeRef::unknown());
        broken.expressions.push(JavaExpressionSemantic::new(
            expr_id(5),
            JavaExpressionKind::VariableReference {
                variable: Some(var_id(9, 9)),
                name: None,
            },
            JavaTypeRef::unknown(),
            Vec::new(),
            analysis(5),
            SemanticNodeStatus::Complete,
        ));
        broken.statements[0].expressions.push(expr_id(5));
        let unresolved: Vec<String> = unresolved_variables(&broken)
            .iter()
            .map(JavaVariableId::as_str)
            .map(str::to_string)
            .collect();
        assert_eq!(unresolved, vec![var_id(9, 9).as_str().to_string()]);
    }
}
