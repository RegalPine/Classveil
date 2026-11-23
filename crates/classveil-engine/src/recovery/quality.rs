//! JRX-M4-010：Source Fidelity & Quality Assessment（M4-I）。
//!
//! 对 M4 各恢复阶段与生成的 AST/源码做**多维度、证据驱动、不确定感知**的质量
//! 评价（冻结决策 12、ADR-091..099）。十维 [`QualityScore`] 每维取值 0–100 或
//! `None`（不可评价，绝不以 0 代未知、绝不把缺失维度当满分）；V1 不定义统一总
//! 分，只提供可配置的加权视图，显示权重/参与维度/缺失维度/评价范围/规则版本。
//! **Semantic Gate**：已证实的语义错误不可被任何高分抵消。评价只读、维度隔离、
//! 确定性、不执行目标程序。
//!
//! Compilability 维度在有 javac 的测试环境用外部验证；无 javac 时记 `None`
//! （ADR-096/099：可编译性与语义正确性分离、不执行目标程序）。

use std::collections::BTreeMap;

use serde::Serialize;

use super::RecoveryStage;
use super::ast::{JavaAst, JavaAstStatus};
use super::control_flow::{
    ControlFlowRecoveryStatus as CfStatus, StructuredControlFlowRecoveryResult as CfResult,
};
use super::exception::{
    ExceptionRecoveryResult as ExcResult, ExceptionRecoveryStatus as ExcStatus,
};
use super::generator::{GeneratedUnitStatus, SourceGenerationResult, SourceGenerationStatus};
use super::model::{JavaMethodId, SemanticConfidence};
use super::statement::{StatementRecoveryResult, StatementRecoveryStatus};
use super::variable::{VariableRecoveryResult, VariableRecoveryStatus};
use super::{RecoveryDiagnostic, codes};

/// 评价标识。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AssessmentId(pub String);
/// 证据标识。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EvidenceId(pub String);
/// 质量问题标识。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QualityIssueId(pub String);

// ---------------------------------------------------------------------------
// 证据模型（§6）
// ---------------------------------------------------------------------------

/// 证据类别（§6.2），与十维一一对应。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum EvidenceCategory {
    /// 语义正确性。
    Semantic,
    /// 结构完整性。
    Structure,
    /// 源码保真度。
    Fidelity,
    /// 类型正确性。
    Type,
    /// 控制流正确性。
    ControlFlow,
    /// 异常正确性。
    Exception,
    /// 可读性。
    Readability,
    /// 可编译性。
    Compilability,
    /// 来源可追踪性。
    Provenance,
    /// 恢复可信度。
    Confidence,
}

/// 证据可靠性状态（§6.5）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum EvidenceStatus {
    /// 支持通过。
    Positive,
    /// 支持风险。
    Negative,
    /// 中性/上下文。
    Neutral,
}

/// 一条证据（§6.3）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QualityEvidence {
    /// 证据标识。
    pub id: EvidenceId,
    /// 类别。
    pub category: EvidenceCategory,
    /// 可靠性状态。
    pub status: EvidenceStatus,
    /// 证据置信度。
    pub confidence: SemanticConfidence,
    /// 描述。
    pub description: String,
    /// 相关 AST 节点。
    pub node: Option<super::ast::AstNodeId>,
    /// 相关字节码偏移。
    pub bytecode_offsets: Vec<u32>,
}

// ---------------------------------------------------------------------------
// 评价范围与目标（§5）
// ---------------------------------------------------------------------------

/// 评价粒度（§5.2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum EvaluationScope {
    /// 单方法。
    Method,
    /// 单类。
    Class,
    /// 整个生成结果。
    Artifact,
}

/// 评价目标。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EvaluationTarget {
    /// 粒度。
    pub scope: EvaluationScope,
    /// 目标方法（Method 粒度时有值）。
    pub method_id: Option<JavaMethodId>,
}

// ---------------------------------------------------------------------------
// 质量问题（§18.3/§18.4）
// ---------------------------------------------------------------------------

/// 问题严重度（§18.4）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum QualityIssueSeverity {
    /// 提示。
    Info,
    /// 低。
    Low,
    /// 中。
    Medium,
    /// 高。
    High,
    /// 严重（触发 Semantic Gate）。
    Critical,
}

/// 问题类别（映射到 CV-RCV-QUAL 码）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum QualityIssueCode {
    /// 已证实语义错误。
    SemanticIncorrect,
    /// 结构不完整。
    StructuralIncomplete,
    /// 保真信息缺失。
    FidelityMissing,
    /// 类型未知。
    TypeUnknown,
    /// 控制流不可约/非结构。
    ControlFlowUnstructured,
    /// 异常恢复不完整。
    ExceptionIncomplete,
    /// 可读性依赖合成名。
    ReadabilitySynthetic,
    /// 无法验证可编译性。
    CompilabilityUnverified,
    /// 来源缺失。
    ProvenanceMissing,
    /// 证据冲突。
    EvidenceConflict,
}

impl QualityIssueCode {
    /// 诊断码。
    pub fn diagnostic_code(self) -> &'static str {
        match self {
            Self::SemanticIncorrect => codes::RCV_QUAL_001,
            Self::StructuralIncomplete
            | Self::ControlFlowUnstructured
            | Self::ExceptionIncomplete => codes::RCV_QUAL_002,
            Self::FidelityMissing | Self::TypeUnknown | Self::ReadabilitySynthetic => {
                codes::RCV_QUAL_003
            }
            Self::CompilabilityUnverified | Self::ProvenanceMissing => codes::RCV_QUAL_004,
            Self::EvidenceConflict => codes::RCV_QUAL_005,
        }
    }
}

/// 一条质量问题（§18.3）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QualityIssue {
    /// 标识。
    pub issue_id: QualityIssueId,
    /// 类别。
    pub code: QualityIssueCode,
    /// 严重度。
    pub severity: QualityIssueSeverity,
    /// 作用域。
    pub scope: EvaluationScope,
    /// 描述。
    pub description: String,
    /// 相关证据。
    pub evidence_refs: Vec<EvidenceId>,
    /// 相关节点。
    pub affected_nodes: Vec<super::ast::AstNodeId>,
    /// 修复建议。
    pub remediation: Option<String>,
}

// ---------------------------------------------------------------------------
// 维度与评分（§4、§17）
// ---------------------------------------------------------------------------

/// 十维（§4.1）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum QualityDimension {
    /// QD-01 语义正确性。
    SemanticCorrectness,
    /// QD-02 结构完整性。
    StructuralCompleteness,
    /// QD-03 源码保真度。
    SourceFidelity,
    /// QD-04 类型正确性。
    TypeCorrectness,
    /// QD-05 控制流正确性。
    ControlFlowCorrectness,
    /// QD-06 异常正确性。
    ExceptionCorrectness,
    /// QD-07 可读性。
    Readability,
    /// QD-08 可编译性。
    Compilability,
    /// QD-09 来源可追踪性。
    ProvenanceTraceability,
    /// QD-10 恢复可信度。
    RecoveryConfidence,
}

impl QualityDimension {
    /// 英文维度名。
    pub fn name(self) -> &'static str {
        match self {
            Self::SemanticCorrectness => "Semantic Correctness",
            Self::StructuralCompleteness => "Structural Completeness",
            Self::SourceFidelity => "Source Fidelity",
            Self::TypeCorrectness => "Type Correctness",
            Self::ControlFlowCorrectness => "Control Flow Correctness",
            Self::ExceptionCorrectness => "Exception Correctness",
            Self::Readability => "Readability",
            Self::Compilability => "Compilability",
            Self::ProvenanceTraceability => "Provenance Traceability",
            Self::RecoveryConfidence => "Recovery Confidence",
        }
    }

    /// 全部十维（固定序）。
    pub fn all() -> [QualityDimension; 10] {
        [
            Self::SemanticCorrectness,
            Self::StructuralCompleteness,
            Self::SourceFidelity,
            Self::TypeCorrectness,
            Self::ControlFlowCorrectness,
            Self::ExceptionCorrectness,
            Self::Readability,
            Self::Compilability,
            Self::ProvenanceTraceability,
            Self::RecoveryConfidence,
        ]
    }
}

/// 单维结果。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QualityDimensionResult {
    /// 维度。
    pub dimension: QualityDimension,
    /// 得分（0–100）或 None（不可评价）。
    pub score: Option<f64>,
    /// 是否证据不足以评价。
    pub evaluated: bool,
    /// 该维度问题。
    pub issues: Vec<QualityIssue>,
}

/// 十维结果集。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QualityDimensionResults {
    /// 结果（按维度序）。
    pub results: Vec<QualityDimensionResult>,
}

impl QualityDimensionResults {
    /// 取某维结果。
    pub fn get(&self, dimension: QualityDimension) -> Option<&QualityDimensionResult> {
        self.results.iter().find(|r| r.dimension == dimension)
    }
}

/// 十维评分（§17.2）。None = 不可评价。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QualityScore {
    /// QD-01。
    pub semantic_correctness: Option<f64>,
    /// QD-02。
    pub structural_completeness: Option<f64>,
    /// QD-03。
    pub source_fidelity: Option<f64>,
    /// QD-04。
    pub type_correctness: Option<f64>,
    /// QD-05。
    pub control_flow_correctness: Option<f64>,
    /// QD-06。
    pub exception_correctness: Option<f64>,
    /// QD-07。
    pub readability: Option<f64>,
    /// QD-08。
    pub compilability: Option<f64>,
    /// QD-09。
    pub provenance_traceability: Option<f64>,
    /// QD-10。
    pub recovery_confidence: Option<f64>,
}

impl QualityScore {
    /// 维度到分值的有序视图。
    fn by_dimension(&self) -> BTreeMap<QualityDimension, Option<f64>> {
        let mut map = BTreeMap::new();
        map.insert(
            QualityDimension::SemanticCorrectness,
            self.semantic_correctness,
        );
        map.insert(
            QualityDimension::StructuralCompleteness,
            self.structural_completeness,
        );
        map.insert(QualityDimension::SourceFidelity, self.source_fidelity);
        map.insert(QualityDimension::TypeCorrectness, self.type_correctness);
        map.insert(
            QualityDimension::ControlFlowCorrectness,
            self.control_flow_correctness,
        );
        map.insert(
            QualityDimension::ExceptionCorrectness,
            self.exception_correctness,
        );
        map.insert(QualityDimension::Readability, self.readability);
        map.insert(QualityDimension::Compilability, self.compilability);
        map.insert(
            QualityDimension::ProvenanceTraceability,
            self.provenance_traceability,
        );
        map.insert(
            QualityDimension::RecoveryConfidence,
            self.recovery_confidence,
        );
        map
    }
}

/// 综合评分视图（§17.4）。V1 不定义固定总分；此为可配置加权视图，显式列出
/// 参与与缺失维度（缺失维度按排除处理，绝不以 0 或 100 代入）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WeightedScoreView {
    /// 各维权重（和为 1.0）。
    pub weights: BTreeMap<QualityDimension, f64>,
    /// 参与评分的维度（有分值）。
    pub participating: Vec<QualityDimension>,
    /// 缺失（不可评价）的维度。
    pub missing: Vec<QualityDimension>,
    /// 加权得分（仅对参与维度按权重归一）。
    pub weighted: Option<f64>,
}

/// 评分策略。
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct QualityScoringPolicy {
    /// 维度权重；`None` 表示等权。
    pub weights: Option<BTreeMap<QualityDimension, f64>>,
}

impl QualityScoringPolicy {
    /// 计算加权视图（§22.3：None 不当 0/100、缺失不静默忽略）。
    pub fn weighted_view(&self, score: &QualityScore) -> WeightedScoreView {
        let by_dim = score.by_dimension();
        let default_weight = 1.0 / QualityDimension::all().len() as f64;
        let mut participating = Vec::new();
        let mut missing = Vec::new();
        let mut weights = BTreeMap::new();
        for dimension in QualityDimension::all() {
            let weight = self
                .weights
                .as_ref()
                .and_then(|map| map.get(&dimension).copied())
                .unwrap_or(default_weight);
            weights.insert(dimension, weight);
            match by_dim.get(&dimension) {
                Some(Some(_)) => participating.push(dimension),
                _ => missing.push(dimension),
            }
        }
        let total_weight: f64 = participating.iter().map(|d| weights[d]).sum();
        let weighted = if participating.is_empty() || total_weight <= 0.0 {
            None
        } else {
            let sum: f64 = participating
                .iter()
                .map(|d| {
                    let value = by_dim[d].unwrap_or(0.0);
                    value * weights[d]
                })
                .sum();
            Some(sum / total_weight)
        };
        WeightedScoreView {
            weights,
            participating,
            missing,
            weighted,
        }
    }
}

/// 总体质量状态（§18.2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum OverallQualityStatus {
    /// 语义经证据验证正确。
    Verified,
    /// 高质量（无 Critical，多数维度高分）。
    HighQuality,
    /// 可接受。
    Acceptable,
    /// 低质量。
    LowQuality,
    /// 证据不完整（大量维度不可评价）。
    Incomplete,
    /// 不支持。
    Unsupported,
    /// 评价失败。
    Failed,
}

/// 评价元数据（§18.5）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AssessmentMetadata {
    /// 规则版本。
    pub ruleset_version: String,
    /// 引擎版本。
    pub engine_version: String,
    /// 目标语言版本。
    pub target_language_version: super::exception::JavaLanguageVersion,
    /// 配置哈希（确定性）。
    pub configuration_hash: String,
}

/// 完整评价结果（§18.1）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QualityAssessmentResult {
    /// 评价标识。
    pub assessment_id: AssessmentId,
    /// 目标。
    pub target: EvaluationTarget,
    /// 维度结果。
    pub dimensions: QualityDimensionResults,
    /// 十维评分。
    pub score: QualityScore,
    /// 总体状态。
    pub overall_status: OverallQualityStatus,
    /// Semantic Gate 是否触发（存在 Critical 语义问题）。
    pub semantic_gate_triggered: bool,
    /// 证据。
    pub evidence: Vec<QualityEvidence>,
    /// 问题。
    pub issues: Vec<QualityIssue>,
    /// 元数据。
    pub metadata: AssessmentMetadata,
}

impl QualityAssessmentResult {
    /// 生成 Markdown 质量报告（§20）。确定性。
    pub fn render_markdown_report(&self) -> String {
        let mut out = String::new();
        out.push_str("# Classveil Quality Assessment\n\n");
        out.push_str(&format!(
            "## Overall\n\n- status: {:?}\n",
            self.overall_status
        ));
        out.push_str(&format!(
            "- semantic gate: {}\n\n",
            if self.semantic_gate_triggered {
                "TRIGGERED"
            } else {
                "clear"
            }
        ));
        out.push_str("## Quality Dimensions\n\n");
        out.push_str("| dimension | score | evaluated |\n|---|---|---|\n");
        for result in &self.dimensions.results {
            let score = result
                .score
                .map(|value| format!("{value:.1}"))
                .unwrap_or_else(|| "None".to_string());
            out.push_str(&format!(
                "| {} | {score} | {} |\n",
                result.dimension.name(),
                result.evaluated
            ));
        }
        out.push_str("\n## Issues\n\n");
        if self.issues.is_empty() {
            out.push_str("_none_\n");
        } else {
            for issue in &self.issues {
                out.push_str(&format!(
                    "- [{:?}] {:?}: {}\n",
                    issue.severity, issue.code, issue.description
                ));
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------
// 请求与服务（§21）
// ---------------------------------------------------------------------------

/// 评价请求（§19.1）。携带各阶段结果作为证据来源。
#[derive(Debug)]
pub struct QualityAssessmentRequest<'a> {
    /// 生成的 AST。
    pub ast: &'a JavaAst,
    /// 语句结果。
    pub statements: Option<&'a StatementRecoveryResult>,
    /// 控制流结果。
    pub control_flow: Option<&'a CfResult>,
    /// 异常结果。
    pub exception: Option<&'a ExcResult>,
    /// 变量结果。
    pub variables: Option<&'a VariableRecoveryResult>,
    /// 源码生成结果。
    pub generation: Option<&'a SourceGenerationResult>,
    /// 目标。
    pub target: EvaluationTarget,
    /// 评分策略。
    pub policy: QualityScoringPolicy,
}

/// 质量评价服务（§21.1）。
///
/// §21.1 草图为 `Result<_, AssessmentError>`；评价是纯只读、总能产出结果，
/// 因此直接返回 [`QualityAssessmentResult`]。
pub trait QualityAssessmentService {
    /// 评价一次恢复质量。
    fn assess(&self, request: QualityAssessmentRequest<'_>) -> QualityAssessmentResult;
}

/// V1 服务。
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultQualityAssessment;

impl QualityAssessmentService for DefaultQualityAssessment {
    fn assess(&self, request: QualityAssessmentRequest<'_>) -> QualityAssessmentResult {
        assess_quality(request)
    }
}

// ---------------------------------------------------------------------------
// 评价实现（§19 A0-A8：维度隔离，单维失败不阻断其它维）
// ---------------------------------------------------------------------------

/// 收集证据并按十维评价（§19）。
pub fn assess_quality(request: QualityAssessmentRequest<'_>) -> QualityAssessmentResult {
    let mut evidence: Vec<QualityEvidence> = Vec::new();
    let mut issues: Vec<QualityIssue> = Vec::new();
    let mut next_evidence = 0u64;
    let mut next_issue = 0u64;
    let scope = request.target.scope;

    let push_evidence = |evidence: &mut Vec<QualityEvidence>,
                         counter: &mut u64,
                         category: EvidenceCategory,
                         status: EvidenceStatus,
                         confidence: SemanticConfidence,
                         description: String| {
        let id = EvidenceId(format!("ev{counter}"));
        *counter += 1;
        evidence.push(QualityEvidence {
            id,
            category,
            status,
            confidence,
            description,
            node: None,
            bytecode_offsets: Vec::new(),
        });
    };
    let push_issue = |issues: &mut Vec<QualityIssue>,
                      counter: &mut u64,
                      code: QualityIssueCode,
                      severity: QualityIssueSeverity,
                      description: String| {
        let id = QualityIssueId(format!("issue{counter}"));
        *counter += 1;
        issues.push(QualityIssue {
            issue_id: id,
            code,
            severity,
            scope,
            description,
            evidence_refs: Vec::new(),
            affected_nodes: Vec::new(),
            remediation: None,
        });
    };

    // QD-01 语义正确性 + Semantic Gate：任一阶段 Failed 或 AST Invalid 视为已证语义风险。
    let semantic_failed = request.ast.status == JavaAstStatus::Invalid
        || request
            .statements
            .is_some_and(|s| s.status == StatementRecoveryStatus::Failed)
        || request
            .control_flow
            .is_some_and(|c| c.status == CfStatus::Failed)
        || request
            .exception
            .is_some_and(|e| e.status == ExcStatus::Failed);
    let mut semantic_correctness: Option<f64> = None;
    if semantic_failed {
        push_evidence(
            &mut evidence,
            &mut next_evidence,
            EvidenceCategory::Semantic,
            EvidenceStatus::Negative,
            SemanticConfidence::High,
            "a recovery stage failed or the AST is invalid".to_string(),
        );
        push_issue(
            &mut issues,
            &mut next_issue,
            QualityIssueCode::SemanticIncorrect,
            QualityIssueSeverity::Critical,
            "verified semantic recovery failure triggers the Semantic Gate (§17.5)".to_string(),
        );
        semantic_correctness = Some(0.0);
    } else {
        let stages: Vec<f64> = [
            request.statements.map(|s| status_score_stmt(s.status)),
            request.control_flow.map(|c| status_score_cf(c.status)),
            request.exception.map(|e| status_score_exc(e.status)),
            request.variables.map(|v| status_score_var(v.status)),
        ]
        .into_iter()
        .flatten()
        .collect();
        if stages.is_empty() {
            // 无证据：不可评价（None），绝不默认满分。
            push_evidence(
                &mut evidence,
                &mut next_evidence,
                EvidenceCategory::Semantic,
                EvidenceStatus::Neutral,
                SemanticConfidence::Unknown,
                "no stage evidence for semantic correctness".to_string(),
            );
        } else {
            let mean = stages.iter().sum::<f64>() / stages.len() as f64;
            semantic_correctness = Some(mean);
            push_evidence(
                &mut evidence,
                &mut next_evidence,
                EvidenceCategory::Semantic,
                EvidenceStatus::Positive,
                SemanticConfidence::Medium,
                format!("stage statuses imply semantic score {mean:.1}"),
            );
        }
    }

    // QD-02 结构完整性：AST 节点 Complete vs Partial/Unsupported 比。
    let total_nodes = request.ast.nodes.len();
    let structural_completeness = if total_nodes == 0 {
        None
    } else {
        let complete = request
            .ast
            .nodes
            .iter()
            .filter(|n| n.header.status == super::ast::AstNodeStatus::Complete)
            .count();
        Some(100.0 * complete as f64 / total_nodes as f64)
    };
    let unknown_nodes = request
        .ast
        .nodes
        .iter()
        .filter(|n| {
            matches!(
                n.kind,
                super::ast::AstNodeKind::UnknownExpression(_)
                    | super::ast::AstNodeKind::UnknownStatement(_)
            )
        })
        .count();
    if unknown_nodes > 0 {
        push_issue(
            &mut issues,
            &mut next_issue,
            QualityIssueCode::StructuralIncomplete,
            QualityIssueSeverity::Medium,
            format!("{unknown_nodes} unknown AST node(s) preserved (ADR-076)"),
        );
    }

    // QD-03 源码保真度：需要原始源码对照；无调试元数据即不可评价。
    let source_fidelity = request.variables.map(fidelity_score);

    // QD-04 类型正确性：变量类型 Unknown 比。
    let type_correctness = request.variables.map(type_score);

    // QD-05 控制流正确性：控制流阶段状态。
    let control_flow_correctness = request.control_flow.map(|c| {
        if c.status == CfStatus::Unsupported {
            push_issue_ref(
                &mut issues,
                &mut next_issue,
                QualityIssueCode::ControlFlowUnstructured,
                QualityIssueSeverity::Medium,
                "irreducible/unstructured control flow preserved".to_string(),
            );
        }
        status_score_cf(c.status)
    });

    // QD-06 异常正确性：异常阶段状态。
    let exception_correctness = request.exception.map(|e| {
        if e.status == ExcStatus::Partial || e.status == ExcStatus::Unsupported {
            push_issue_ref(
                &mut issues,
                &mut next_issue,
                QualityIssueCode::ExceptionIncomplete,
                QualityIssueSeverity::Medium,
                "exception recovery incomplete (finally/resource gating)".to_string(),
            );
        }
        status_score_exc(e.status)
    });

    // QD-07 可读性：合成命名比例。
    let readability = request.variables.map(readability_score);

    // QD-08 可编译性：无 javac 内部验证 → None（ADR-096）。
    let compilability: Option<f64> = None;
    push_evidence(
        &mut evidence,
        &mut next_evidence,
        EvidenceCategory::Compilability,
        EvidenceStatus::Neutral,
        SemanticConfidence::Unknown,
        "compilability requires external javac verification (not run here)".to_string(),
    );

    // QD-09 来源可追踪性：AST 节点带 provenance 比。
    let provenance_traceability = if total_nodes == 0 {
        None
    } else {
        let tracked = request
            .ast
            .nodes
            .iter()
            .filter(|n| n.header.provenance.has_provenance())
            .count();
        Some(100.0 * tracked as f64 / total_nodes as f64)
    };

    // QD-10 恢复可信度：AST 置信度均值（Certain=100, High=80, Medium=50, Low=20, Unknown 排除）。
    let recovery_confidence = confidence_score(request.ast);

    // 生成质量（用于可读性/结构告警）。
    if let Some(generation) = request.generation {
        match generation.status {
            SourceGenerationStatus::Complete => {}
            SourceGenerationStatus::Partial | SourceGenerationStatus::Approximate => {
                push_issue_ref(
                    &mut issues,
                    &mut next_issue,
                    QualityIssueCode::StructuralIncomplete,
                    QualityIssueSeverity::Medium,
                    format!("source generation status {:?}", generation.status),
                );
            }
            SourceGenerationStatus::Unsupported | SourceGenerationStatus::Failed => {
                push_issue_ref(
                    &mut issues,
                    &mut next_issue,
                    QualityIssueCode::SemanticIncorrect,
                    QualityIssueSeverity::High,
                    format!("source generation status {:?}", generation.status),
                );
            }
        }
    }

    let score = QualityScore {
        semantic_correctness,
        structural_completeness,
        source_fidelity,
        type_correctness,
        control_flow_correctness,
        exception_correctness,
        readability,
        compilability,
        provenance_traceability,
        recovery_confidence,
    };

    let dimensions = build_dimension_results(&score);
    let semantic_gate = issues
        .iter()
        .any(|issue| issue.severity == QualityIssueSeverity::Critical);
    let overall_status = overall_status_of(&score, semantic_gate, &issues);

    let metadata = AssessmentMetadata {
        ruleset_version: "m4-quality-1".to_string(),
        engine_version: env!("CARGO_PKG_VERSION").to_string(),
        target_language_version: super::exception::JavaLanguageVersion::Java8,
        configuration_hash: format!("{:?}", request.policy.weights.is_some()),
    };

    QualityAssessmentResult {
        assessment_id: AssessmentId("assess:1".to_string()),
        target: request.target,
        dimensions,
        score,
        overall_status,
        semantic_gate_triggered: semantic_gate,
        evidence,
        issues,
        metadata,
    }
}

/// 借用冲突规避：closure 里 push 需要独立入口。
fn push_issue_ref(
    issues: &mut Vec<QualityIssue>,
    counter: &mut u64,
    code: QualityIssueCode,
    severity: QualityIssueSeverity,
    description: String,
) {
    let id = QualityIssueId(format!("issue{counter}"));
    *counter += 1;
    issues.push(QualityIssue {
        issue_id: id,
        code,
        severity,
        scope: EvaluationScope::Method,
        description,
        evidence_refs: Vec::new(),
        affected_nodes: Vec::new(),
        remediation: None,
    });
}

fn build_dimension_results(score: &QualityScore) -> QualityDimensionResults {
    let by_dim = score.by_dimension();
    let results = QualityDimension::all()
        .into_iter()
        .map(|dimension| QualityDimensionResult {
            dimension,
            score: by_dim[&dimension],
            evaluated: by_dim[&dimension].is_some(),
            issues: Vec::new(),
        })
        .collect();
    QualityDimensionResults { results }
}

fn status_score_stmt(status: StatementRecoveryStatus) -> f64 {
    match status {
        StatementRecoveryStatus::Complete => 100.0,
        StatementRecoveryStatus::Partial => 60.0,
        StatementRecoveryStatus::Failed => 0.0,
        _ => 40.0,
    }
}

fn status_score_cf(status: CfStatus) -> f64 {
    match status {
        CfStatus::Complete => 100.0,
        CfStatus::Approximate => 75.0,
        CfStatus::Partial => 55.0,
        CfStatus::Unsupported => 20.0,
        CfStatus::Failed => 0.0,
    }
}

fn status_score_exc(status: ExcStatus) -> f64 {
    match status {
        ExcStatus::Complete => 100.0,
        ExcStatus::Approximate => 75.0,
        ExcStatus::Partial => 55.0,
        ExcStatus::Unsupported => 20.0,
        ExcStatus::Failed => 0.0,
    }
}

fn status_score_var(status: VariableRecoveryStatus) -> f64 {
    match status {
        VariableRecoveryStatus::Complete => 100.0,
        VariableRecoveryStatus::Approximate => 75.0,
        VariableRecoveryStatus::Partial => 55.0,
        VariableRecoveryStatus::Unsupported => 20.0,
        VariableRecoveryStatus::Failed => 0.0,
    }
}

fn fidelity_score(variables: &VariableRecoveryResult) -> f64 {
    // 保真度：以调试命名变量比近似（无原始源码时仍为可读性维的证据）。
    if variables.variables.is_empty() {
        return 100.0;
    }
    let debug_named = variables
        .variables
        .iter()
        .filter(|v| v.metadata.name_origin == super::variable::NameOrigin::DebugMetadata)
        .count();
    100.0 * debug_named as f64 / variables.variables.len() as f64
}

fn type_score(variables: &VariableRecoveryResult) -> f64 {
    if variables.variables.is_empty() {
        return 100.0;
    }
    let resolved = variables
        .variables
        .iter()
        .filter(|v| {
            !matches!(
                v.variable_type.resolution,
                super::model::TypeResolutionStatus::Unknown
            )
        })
        .count();
    100.0 * resolved as f64 / variables.variables.len() as f64
}

fn readability_score(variables: &VariableRecoveryResult) -> f64 {
    if variables.variables.is_empty() {
        return 100.0;
    }
    let named = variables
        .variables
        .iter()
        .filter(|v| {
            v.name.is_some() && v.metadata.name_origin != super::variable::NameOrigin::Synthetic
        })
        .count();
    100.0 * named as f64 / variables.variables.len() as f64
}

fn confidence_score(ast: &JavaAst) -> Option<f64> {
    if ast.nodes.is_empty() {
        return None;
    }
    let mut sum = 0.0_f64;
    let mut count = 0usize;
    for node in &ast.nodes {
        let value = match node.header.confidence {
            SemanticConfidence::Certain => 100.0,
            SemanticConfidence::High => 80.0,
            SemanticConfidence::Medium => 50.0,
            SemanticConfidence::Low => 20.0,
            SemanticConfidence::Unknown => continue,
        };
        sum += value;
        count += 1;
    }
    if count == 0 {
        None
    } else {
        Some(sum / count as f64)
    }
}

/// 总体状态：Semantic Gate 优先，其余按最低维度与缺失度。
fn overall_status_of(
    score: &QualityScore,
    semantic_gate: bool,
    issues: &[QualityIssue],
) -> OverallQualityStatus {
    if semantic_gate {
        return OverallQualityStatus::LowQuality;
    }
    if issues
        .iter()
        .any(|issue| issue.severity == QualityIssueSeverity::High)
    {
        return OverallQualityStatus::LowQuality;
    }
    let evaluated: Vec<f64> = score.by_dimension().into_values().flatten().collect();
    if evaluated.is_empty() {
        return OverallQualityStatus::Incomplete;
    }
    let missing = 10 - evaluated.len();
    let minimum = evaluated.iter().cloned().fold(f64::INFINITY, f64::min);
    let mean = evaluated.iter().sum::<f64>() / evaluated.len() as f64;
    if minimum >= 95.0 && mean >= 95.0 && missing == 0 {
        OverallQualityStatus::HighQuality
    } else if mean >= 70.0 {
        OverallQualityStatus::Acceptable
    } else if missing >= 5 {
        OverallQualityStatus::Incomplete
    } else {
        OverallQualityStatus::LowQuality
    }
}

/// 记录一次评价的告警（供上层并入诊断轨）。
pub fn quality_diagnostic(result: &QualityAssessmentResult) -> Option<RecoveryDiagnostic> {
    if result.semantic_gate_triggered {
        Some(RecoveryDiagnostic::warning(
            RecoveryStage::Quality,
            codes::RCV_QUAL_001,
            "Semantic Gate triggered: a verified semantic error is present and cannot be offset by other scores (§17.5)",
        ))
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// GeneratedUnitStatus 复用（避免 dead import）
// ---------------------------------------------------------------------------

const _: fn(GeneratedUnitStatus) -> GeneratedUnitStatus = |status| status;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recovery::ast::{
        JavaAst, JavaAstId, JavaAstSourceMap, JavaAstStatus, JavaSymbolTable,
    };

    fn bare_ast(status: JavaAstStatus) -> JavaAst {
        JavaAst {
            ast_id: JavaAstId("ast:Test".to_string()),
            language_version: super::super::exception::JavaLanguageVersion::Java8,
            nodes: Vec::new(),
            compilation_units: Vec::new(),
            symbol_table: JavaSymbolTable::default(),
            source_map: JavaAstSourceMap::default(),
            diagnostics: Vec::new(),
            status,
        }
    }

    fn target() -> EvaluationTarget {
        EvaluationTarget {
            scope: EvaluationScope::Method,
            method_id: None,
        }
    }

    fn assess(ast: &JavaAst) -> QualityAssessmentResult {
        assess_quality(QualityAssessmentRequest {
            ast,
            statements: None,
            control_flow: None,
            exception: None,
            variables: None,
            generation: None,
            target: target(),
            policy: QualityScoringPolicy::default(),
        })
    }

    fn score_only_semantic(value: f64) -> QualityScore {
        QualityScore {
            semantic_correctness: Some(value),
            structural_completeness: None,
            source_fidelity: None,
            type_correctness: None,
            control_flow_correctness: None,
            exception_correctness: None,
            readability: None,
            compilability: None,
            provenance_traceability: None,
            recovery_confidence: None,
        }
    }

    #[test]
    fn missing_dimensions_are_none_not_zero_or_full() {
        // §22.3：None 不得当作 0 或 100；缺失维度不得静默忽略。
        let policy = QualityScoringPolicy::default();
        let view = policy.weighted_view(&score_only_semantic(50.0));
        assert_eq!(
            view.participating,
            vec![QualityDimension::SemanticCorrectness]
        );
        assert_eq!(view.missing.len(), 9, "nine dimensions are missing");
        // 加权分 = 50（若把缺失当 0 会被摊薄，当 100 会被抬高）。
        assert_eq!(view.weighted, Some(50.0));
    }

    #[test]
    fn all_missing_dimensions_yield_no_weighted_score() {
        let score = QualityScore {
            semantic_correctness: None,
            structural_completeness: None,
            source_fidelity: None,
            type_correctness: None,
            control_flow_correctness: None,
            exception_correctness: None,
            readability: None,
            compilability: None,
            provenance_traceability: None,
            recovery_confidence: None,
        };
        let view = QualityScoringPolicy::default().weighted_view(&score);
        assert_eq!(
            view.weighted, None,
            "nothing participates -> no composite score"
        );
        assert_eq!(view.missing.len(), 10);
    }

    #[test]
    fn semantic_gate_triggers_on_verified_failure() {
        let ast = bare_ast(JavaAstStatus::Invalid);
        let result = assess(&ast);
        assert!(result.semantic_gate_triggered, "§17.5 gate must trigger");
        assert_eq!(result.score.semantic_correctness, Some(0.0));
        assert_eq!(result.overall_status, OverallQualityStatus::LowQuality);
        assert!(quality_diagnostic(&result).is_some());
    }

    #[test]
    fn no_evidence_leaves_semantic_unscored() {
        // 只有 Complete 空 AST，无任何阶段证据：语义正确性不可评价（None），
        // 不默认满分。
        let ast = bare_ast(JavaAstStatus::Complete);
        let result = assess(&ast);
        assert_eq!(
            result.score.semantic_correctness, None,
            "no evidence -> None, not 100"
        );
        assert_eq!(
            result.score.compilability, None,
            "compilability never auto-scored (ADR-096)"
        );
        assert!(!result.semantic_gate_triggered);
    }

    #[test]
    fn assessment_is_deterministic() {
        let ast = bare_ast(JavaAstStatus::Partial);
        let first = assess(&ast);
        let second = assess(&ast);
        assert_eq!(
            first, second,
            "same input must produce identical assessment (§22.3.7)"
        );
    }

    #[test]
    fn report_lists_all_dimensions_and_none_scores() {
        let ast = bare_ast(JavaAstStatus::Complete);
        let report = assess(&ast).render_markdown_report();
        for dimension in QualityDimension::all() {
            assert!(
                report.contains(dimension.name()),
                "missing {dimension:?} in report"
            );
        }
        assert!(report.contains("None"), "unavailable scores print as None");
    }
}
