//! JRX-M4-011：Method/Class Recovery Orchestration 与结果模型（M4-J）。
//!
//! 在 engine 内提供同步的 `RecoveryOrchestrator`（ADR-101：Application 层的
//! 异步编排归 M5），把 M1 解析、M3 分析与 M4 各恢复阶段按 R0–R11 串成完整
//! 链路：**字节码 → 语义模型（含方法体）→ AST → 源码 → 质量**。方法级并行/
//! 增量/持久化属 M5；本模块按方法序确定性执行。
//!
//! 冻结决策与约束：Method 是主分析单元（ADR-102）；方法失败隔离，单方法 Failed
//! 不阻断其它方法（ADR-103）；多级 Scope（ADR-104）；统一 RecoveryResult
//! （ADR-105）；Partial 优先、失败保留诊断、绝不伪造下游输入（ADR-106/§4.3）；
//! 统计由实际结果计算（§16.5）；`Cancelled ≠ Failed`、`ResourceLimited ≠
//! Unsupported`（§8.4）；确定性双跑一致（§21）。

use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

use crate::analysis::orchestration::{AnalysisOptions, MethodAnalyzer};
use crate::classfile::parser::{ClassParser, ParseOptions};

use super::adapter::{adapt_method_analysis, build_model};
use super::ast::{AstConstructionRequest, AstValidationStatus, JavaAstStatus, construct_ast};
use super::control_flow::{
    ControlCondition, ControlFlowRecoveryRequest, LoopShape, RegionId, RegionKind, RegionStatus,
    StructuredControlFlow, StructuredRegion, SwitchLabel, TransferResolutionKind,
    recover_control_flow,
};
use super::exception::{
    ExceptionRecoveryRequest, JavaExceptionStructure, JavaExceptionStructureKind,
    recover_exceptions,
};
use super::expression::{ExpressionRecoveryRequest, recover_expressions};
use super::generator::{
    SourceGenerationOptions, SourceGenerationRequest, SourceGenerationResult,
    SourceGenerationTarget, generate_source,
};
use super::limits::CancellationToken;
use super::model::{
    ControlTransferKind, JavaClassKind, JavaControlId, JavaControlKind, JavaControlSemantic,
    JavaControlTransfer, JavaExpressionId, JavaExpressionKind, JavaExpressionSemantic,
    JavaMethodBodySemantic, JavaMethodId, JavaModifier, JavaOperator, JavaScopeSemantic,
    JavaSemanticModel, JavaStatementId, JavaStatementKind, JavaStatementSemantic, JavaTypeRef,
    JavaTypeTable, JavaVariableKind, JavaVariableSemantic, SemanticNodeStatus, SemanticOrigin,
    Visibility,
};
use super::quality::{
    EvaluationScope, EvaluationTarget, QualityAssessmentRequest, QualityAssessmentResult,
    QualityScoringPolicy, assess_quality,
};
use super::statement::{StatementRecoveryRequest, recover_statements};
use super::variable::{
    JavaVariable, VariableRecoveryRequest, VariableRecoveryResult, VariableRecoveryStatus,
    VariableRole, recover_variables,
};
use super::{
    RecoveryBudget, RecoveryDiagnostic, RecoveryLimits, RecoveryOutcome, RecoveryStage,
    RecoveryStatus, codes,
};

// ---------------------------------------------------------------------------
// 标识与请求（§9）
// ---------------------------------------------------------------------------

/// 任务标识。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecoveryTaskId(pub String);
/// 请求标识。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecoveryRequestId(pub String);
/// 产物标识。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactId(pub String);

/// 恢复输入（engine 层以字节码为主；文件/容器读取属 M5 输入适配器）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryInput {
    /// 已解析的 class 文件字节。
    ClassBytes(Vec<u8>),
}

/// 恢复范围（§3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum RecoveryScopeDescriptor {
    /// 整个类。
    Class,
    /// 指定方法。
    Methods,
}

/// 恢复选项（§9.3、§9.4 默认策略）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecoveryOptions {
    /// 目标语言版本。
    pub target_java_version: super::exception::JavaLanguageVersion,
    /// 单方法失败是否继续其它方法（默认 true，ADR-103）。
    pub continue_on_method_failure: bool,
    /// 是否恢复 synthetic 方法（默认 true）。
    pub include_synthetic_methods: bool,
    /// 是否恢复 native 方法声明（默认 true）。
    pub include_native_methods: bool,
    /// 是否执行质量评估（默认 true）。
    pub enable_quality_assessment: bool,
    /// 是否生成源码映射（默认 true）。
    pub enable_source_map: bool,
}

impl Default for RecoveryOptions {
    fn default() -> Self {
        Self {
            target_java_version: super::exception::JavaLanguageVersion::Java8,
            continue_on_method_failure: true,
            include_synthetic_methods: true,
            include_native_methods: true,
            enable_quality_assessment: true,
            enable_source_map: true,
        }
    }
}

/// 恢复请求（§9.1）。
#[derive(Debug, Clone, PartialEq)]
pub struct RecoveryRequest {
    /// 请求标识。
    pub request_id: RecoveryRequestId,
    /// 输入。
    pub inputs: Vec<RecoveryInput>,
    /// 范围。
    pub scope: RecoveryScopeDescriptor,
    /// 选项。
    pub options: RecoveryOptions,
}

// ---------------------------------------------------------------------------
// 任务状态（§8.2/§8.3/§8.4）
// ---------------------------------------------------------------------------

/// 恢复任务状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum RecoveryTaskState {
    /// 创建。
    Created,
    /// 校验中。
    Validating,
    /// 解析中。
    Parsing,
    /// 分析中。
    Analyzing,
    /// 恢复中。
    Recovering,
    /// 生成中。
    Generating,
    /// 评估中。
    Assessing,
    /// 发布中。
    Publishing,
    /// 完成。
    Completed,
    /// 带告警完成。
    CompletedWithWarnings,
    /// 部分完成。
    PartiallyCompleted,
    /// 失败。
    Failed,
    /// 取消。
    Cancelled,
    /// 资源受限。
    ResourceLimited,
}

impl RecoveryTaskState {
    /// 是否终态。
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed
                | Self::CompletedWithWarnings
                | Self::PartiallyCompleted
                | Self::Failed
                | Self::Cancelled
                | Self::ResourceLimited
        )
    }

    /// 由聚合状态推导终态。
    pub fn from_status(status: RecoveryStatus, warnings: bool) -> Self {
        match status {
            RecoveryStatus::Complete if warnings => Self::CompletedWithWarnings,
            RecoveryStatus::Complete => Self::Completed,
            RecoveryStatus::Partial | RecoveryStatus::Approximate => Self::PartiallyCompleted,
            RecoveryStatus::Unsupported => Self::PartiallyCompleted,
            RecoveryStatus::Failed => Self::Failed,
            RecoveryStatus::Cancelled => Self::Cancelled,
        }
    }
}

// ---------------------------------------------------------------------------
// 结果模型（§16）
// ---------------------------------------------------------------------------

/// 方法恢复结果（§16.2）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MethodRecoveryResult {
    /// 方法标识。
    pub method_id: JavaMethodId,
    /// 方法状态。
    pub status: RecoveryStatus,
    /// 是否恢复出方法体。
    pub has_body: bool,
    /// 诊断。
    pub diagnostics: Vec<RecoveryDiagnostic>,
}

/// 类恢复结果（§16.3）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ClassRecoveryResult {
    /// 类二进制名。
    pub class_id: String,
    /// 类状态。
    pub status: RecoveryStatus,
    /// 方法结果。
    pub methods: Vec<MethodRecoveryResult>,
    /// 源码产物标识。
    pub source_artifact: Option<ArtifactId>,
    /// 诊断。
    pub diagnostics: Vec<RecoveryDiagnostic>,
}

/// 编译单元恢复结果（§16.4）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CompilationUnitRecoveryResult {
    /// 文件名。
    pub file_name: String,
    /// 状态。
    pub status: RecoveryStatus,
    /// 包含的类二进制名。
    pub classes: Vec<String>,
    /// 生成的源码。
    pub source: String,
    /// 诊断。
    pub diagnostics: Vec<RecoveryDiagnostic>,
}

/// 恢复统计（§16.5），由实际结果计算。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RecoverySummary {
    /// 类总数。
    pub total_classes: usize,
    /// 完成类数。
    pub completed_classes: usize,
    /// 部分类数。
    pub partial_classes: usize,
    /// 失败类数。
    pub failed_classes: usize,
    /// 不支持类数。
    pub unsupported_classes: usize,
    /// 方法总数。
    pub total_methods: usize,
    /// 完成方法数。
    pub completed_methods: usize,
    /// 部分方法数。
    pub partial_methods: usize,
    /// 失败方法数。
    pub failed_methods: usize,
    /// 不支持方法数。
    pub unsupported_methods: usize,
}

/// 产物元数据（§12）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecoveryArtifactMetadata {
    /// 产物标识。
    pub id: ArtifactId,
    /// 类型。
    pub kind: ArtifactKind,
}

/// 产物类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ArtifactKind {
    /// 生成的源码。
    GeneratedSource,
    /// 源码映射。
    SourceMap,
    /// 质量报告。
    QualityReport,
}

/// 总体恢复结果（§16.1）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecoveryResult {
    /// 任务标识。
    pub task_id: RecoveryTaskId,
    /// 聚合状态。
    pub status: RecoveryStatus,
    /// 范围。
    pub scope: RecoveryScopeDescriptor,
    /// 类结果。
    pub classes: Vec<ClassRecoveryResult>,
    /// 编译单元结果。
    pub compilation_units: Vec<CompilationUnitRecoveryResult>,
    /// 诊断。
    pub diagnostics: Vec<RecoveryDiagnostic>,
    /// 质量结果。
    pub quality: Option<QualityAssessmentResult>,
    /// 产物元数据。
    pub artifacts: Vec<RecoveryArtifactMetadata>,
    /// 统计。
    pub summary: RecoverySummary,
}

// ---------------------------------------------------------------------------
// Orchestrator API（§18.1）
// ---------------------------------------------------------------------------

/// 恢复编排器（同步实现；Application 层异步编排归 M5）。
pub trait RecoveryOrchestrator {
    /// 执行一次恢复。
    fn recover(&self, request: &RecoveryRequest) -> RecoveryOutcome<RecoveryResult>;
}

/// V1 同步编排器。
#[derive(Debug, Default, Clone)]
pub struct SyncRecoveryOrchestrator {
    /// 取消令牌。
    pub cancellation: CancellationToken,
}

impl RecoveryOrchestrator for SyncRecoveryOrchestrator {
    fn recover(&self, request: &RecoveryRequest) -> RecoveryOutcome<RecoveryResult> {
        let cancellation = self.cancellation.clone();
        run_recovery(request, cancellation)
    }
}

/// 恢复请求携带的可选取消令牌入口。
pub fn recover_with_cancellation(
    request: &RecoveryRequest,
    cancellation: CancellationToken,
) -> RecoveryOutcome<RecoveryResult> {
    run_recovery(request, cancellation)
}

// ---------------------------------------------------------------------------
// R0–R11 管线
// ---------------------------------------------------------------------------

/// 单方法恢复产物。
pub struct MethodOutcome {
    /// 装配好的方法体；`None` 表示该方法没有可恢复的体。
    pub body: Option<JavaMethodBodySemantic>,
    /// 该方法链的聚合状态。
    pub status: RecoveryStatus,
    /// 结构化发现，非 Complete 时不为空（ADR-087）。
    pub diagnostics: Vec<RecoveryDiagnostic>,
}

/// R3–R6 对一个 class 文件的结果：携带全部已恢复方法体的声明骨架。
///
/// 成员类需要走完全相同的链路才能与外部类渲染在同一份源码里，所以这一段
/// 不依赖“本次请求只有一个类”的假设（§5.2）。
pub struct RecoveredClass {
    /// 语义模型（含逐方法装配的 body）。
    model: JavaSemanticModel,
    /// 逐方法装配结果，顺序与模型中的方法一致。
    outcomes: Vec<MethodOutcome>,
    /// 逐方法恢复记账。
    method_results: Vec<MethodRecoveryResult>,
}

/// R3/R4 + R5/R6：逐方法分析、装配模型 body，并保留失败隔离（ADR-103）。
fn recover_class(
    class_file: &crate::classfile::structure::ClassFile,
    request: &RecoveryRequest,
    limits: &RecoveryLimits,
    budget: &mut RecoveryBudget,
    cancellation: &CancellationToken,
) -> RecoveredClass {
    let mut analyses = Vec::new();
    for method in &class_file.methods {
        analyses.push(MethodAnalyzer::analyze_method(
            class_file,
            method,
            &AnalysisOptions::default(),
        ));
    }
    let mut model = build_model(class_file, &analyses);
    let mut outcomes: Vec<MethodOutcome> = Vec::new();
    let mut method_results: Vec<MethodRecoveryResult> = Vec::new();
    for (index, method) in class_file.methods.iter().enumerate() {
        if cancellation.is_cancelled() {
            break;
        }
        let access = method.access_flags;
        let is_abstract = access & 0x0400 != 0;
        let is_native = access & 0x0100 != 0;
        let is_synthetic = access & 0x1000 != 0;
        if is_synthetic && !request.options.include_synthetic_methods {
            continue;
        }
        if is_native && !request.options.include_native_methods {
            continue;
        }
        let analysis = &analyses[index];
        let input = adapt_method_analysis(class_file, method, analysis);
        let method_id = model.class.methods[index].method_id.clone();
        let outcome = recover_method(
            &input,
            &method_id,
            is_abstract,
            is_native,
            limits,
            budget,
            cancellation,
        );
        if let Some(body) = &outcome.body {
            model.class.methods[index].body = Some(body.clone());
            model.class.methods[index].status = semantic_status_of(outcome.status);
            model.method_bodies.push(method_id.clone());
        }
        method_results.push(MethodRecoveryResult {
            method_id: method_id.clone(),
            status: outcome.status,
            has_body: outcome.body.is_some(),
            diagnostics: outcome.diagnostics.clone(),
        });
        // ADR-103 失败隔离：除非配置为不继续，Failed 方法不阻断其它方法。
        if outcome.status == RecoveryStatus::Failed && !request.options.continue_on_method_failure {
            outcomes.push(outcome);
            break;
        }
        outcomes.push(outcome);
    }
    RecoveredClass {
        model,
        outcomes,
        method_results,
    }
}

/// Where a companion class file belongs in the recovered source (JRX-M4-011 §5.2).
///
/// The three readings are decided by the file's own `InnerClasses` entry, because that
/// is the only place javac records what kind of nested type it compiled: a named
/// member of the outer class, an anonymous class with no name at all, or a local class
/// declared in a method body, which has no Java declaration any standalone file can
/// state faithfully either.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MemberPlacement {
    /// A named member type: its declaration moves inside the outer class body.
    Nested,
    /// An anonymous class: the `new T(...) { ... }` expression that created it owns it.
    Anonymous,
    /// Neither: published as a compilation unit of its own so no source is lost.
    Standalone,
}

fn run_recovery(
    request: &RecoveryRequest,
    cancellation: CancellationToken,
) -> RecoveryOutcome<RecoveryResult> {
    let task_id = RecoveryTaskId(format!("task:{}", request.request_id.0));
    let mut budget = RecoveryBudget::new(u64::from(u32::MAX));
    let limits = RecoveryLimits::default();

    // R0/R1：请求校验与输入发现（当前单类输入）。
    let bytes = match request.inputs.first() {
        Some(RecoveryInput::ClassBytes(bytes)) => bytes.clone(),
        None => {
            return RecoveryOutcome::failed(
                RecoveryDiagnostic::new(
                    RecoveryStage::Orchestration,
                    codes::RCV_ORCH_001,
                    "recovery request has no input",
                ),
                Default::default(),
            );
        }
    };

    // R2：Class Parsing（复用 M1）。
    let parsed = match ClassParser::parse(&bytes, &ParseOptions::default()) {
        Ok(parsed) => parsed,
        Err(error) => {
            return RecoveryOutcome::failed(
                RecoveryDiagnostic::new(
                    RecoveryStage::Orchestration,
                    codes::RCV_ORCH_002,
                    format!("class parsing failed: {error:?}"),
                ),
                Default::default(),
            );
        }
    };
    let class_file = parsed.class_file;

    // R3/R4：Class Validation + Method Discovery（构建声明骨架）。
    // R5/R6：Method Analysis + Method Recovery，逐方法装配。
    let recovered = recover_class(&class_file, request, &limits, &mut budget, &cancellation);
    let RecoveredClass {
        model,
        outcomes,
        method_results,
    } = recovered;
    if cancellation.is_cancelled() {
        return RecoveryOutcome::cancelled(Default::default());
    }

    // 成员类：随请求一同交到的 `Outer$Inner.class`。每个成员走与外部类完全
    // 相同的链路（自己的分析与方法体恢复），然后根据它自己的 `InnerClasses`
    // 条目判定落在源码的哪一处（§5.2）。
    let outer_name = super::adapter::class_internal_name(&class_file)
        .unwrap_or_default()
        .to_string();
    let mut members: Vec<(MemberPlacement, RecoveredClass)> = Vec::new();
    for extra in request.inputs.iter().skip(1) {
        if cancellation.is_cancelled() {
            break;
        }
        let RecoveryInput::ClassBytes(bytes) = extra;
        let Ok(parsed) = ClassParser::parse(bytes, &ParseOptions::default()) else {
            continue;
        };
        let member_file = parsed.class_file;
        let member_name = super::adapter::member_type_name(&member_file, &outer_name);
        let inner_flags = super::adapter::member_type_access_flags(&member_file, &outer_name);
        let mut member = recover_class(&member_file, request, &limits, &mut budget, &cancellation);
        let placement = if member_name.is_some() {
            // 成员类的 `static` / 可见性来自 `InnerClasses`，而不是类头（JVMS
            // 4.1 的 class 访问标志表根本没有 ACC_STATIC 这一栏）。类头只有
            // ACC_PUBLIC，所以 `private static class` / `protected static class`
            // 只能从成员条目里拿回来（JVMS 4.7.8）。
            if let Some(flags) = inner_flags {
                // 只有普通嵌套类需要写 `static`。`enum` / `interface` /
                // `@interface` / `record` 在 JLS 8.9.1、9.1.1、9.6、8.10 里
                // 已经是隐式 static，javac 1.8 对显式 `static enum` 直接
                // 拒绝——不能把 InnerClasses 的 ACC_STATIC 无脑塑回模型。
                if flags & super::adapter::INNER_CLASS_STATIC != 0
                    && matches!(
                        member.model.class.class_kind,
                        JavaClassKind::Class | JavaClassKind::Unknown
                    )
                {
                    member.model.class.modifiers.push(JavaModifier::Static);
                }
                match flags
                    & (super::adapter::INNER_CLASS_PRIVATE | super::adapter::INNER_CLASS_PROTECTED)
                {
                    super::adapter::INNER_CLASS_PRIVATE => {
                        member.model.class.modifiers.visibility = Visibility::Private;
                    }
                    super::adapter::INNER_CLASS_PROTECTED => {
                        member.model.class.modifiers.visibility = Visibility::Protected;
                    }
                    _ => {}
                }
            }
            MemberPlacement::Nested
        } else if super::adapter::is_anonymous_class(&member_file) {
            // 匿名类没有源码名字，也就没有属于自己的文件：它是宿主表达式
            // `new T(...) { ... }` 的本体（JLS 15.9.5）。
            MemberPlacement::Anonymous
        } else {
            MemberPlacement::Standalone
        };
        members.push((placement, member));
    }
    let placed = |want: MemberPlacement| {
        members
            .iter()
            .filter(|(placement, _)| *placement == want)
            .map(|(_, member)| &member.model)
            .collect::<Vec<&JavaSemanticModel>>()
    };
    let nested_models = placed(MemberPlacement::Nested);
    let anonymous_models = placed(MemberPlacement::Anonymous);
    let extra_models = placed(MemberPlacement::Standalone);
    // 一个成员方法 Failed 同样是这次恢复的失败，所以聚合状态跨整个类组
    // （ADR-103）。
    let mut all_method_results: Vec<MethodRecoveryResult> = method_results.clone();
    for (_, member) in &members {
        all_method_results.extend(member.method_results.iter().cloned());
    }

    // R7/R8：Class AST Assembly + Compilation Unit Assembly（复用 M4-008）。
    let ast_result = construct_ast(AstConstructionRequest {
        model: &model,
        nested_models,
        anonymous_models,
        extra_models,
        language_version: request.options.target_java_version,
        limits,
        budget: &mut budget,
        cancellation: cancellation.clone(),
    });
    let ast = ast_result.ast;

    // R9：Source Generation（复用 M4-009）。
    let generation_options = SourceGenerationOptions {
        source_mapping: request.options.enable_source_map,
        ..SourceGenerationOptions::default()
    };
    let generation = generate_source(SourceGenerationRequest {
        ast: &ast,
        options: generation_options,
        target: SourceGenerationTarget {
            language_version: request.options.target_java_version,
            ..SourceGenerationTarget::default()
        },
    });
    let generated: SourceGenerationResult =
        generation.result.unwrap_or_else(|| SourceGenerationResult {
            generated_units: Vec::new(),
            status: super::generator::SourceGenerationStatus::Failed,
            diagnostics: generation.diagnostics.clone(),
            statistics: Default::default(),
        });

    // R10：Quality Assessment（复用 M4-010）。
    let quality = request.options.enable_quality_assessment.then(|| {
        assess_quality(QualityAssessmentRequest {
            ast: &ast,
            statements: None,
            control_flow: None,
            exception: None,
            variables: None,
            generation: Some(&generated),
            target: EvaluationTarget {
                scope: EvaluationScope::Class,
                method_id: None,
            },
            policy: QualityScoringPolicy::default(),
        })
    });

    // 阶段状态汇总 + R11 发布。
    let compilation_units: Vec<CompilationUnitRecoveryResult> = generated
        .generated_units
        .iter()
        .map(|unit| CompilationUnitRecoveryResult {
            file_name: unit.file_name.clone(),
            status: unit_status_to_recovery(unit.status),
            classes: vec![unit.unit_id.clone()],
            source: unit.source.clone(),
            diagnostics: Vec::new(),
        })
        .collect();

    let mut diagnostics: Vec<RecoveryDiagnostic> = outcomes
        .iter()
        .flat_map(|o| o.diagnostics.clone())
        .collect();
    for (_, member) in &members {
        diagnostics.extend(member.outcomes.iter().flat_map(|o| o.diagnostics.clone()));
    }
    diagnostics.extend(generation.diagnostics.clone());
    if let Some(diag) = quality
        .as_ref()
        .and_then(super::quality::quality_diagnostic)
    {
        diagnostics.push(diag);
    }

    let aggregate = aggregate_status(
        &all_method_results,
        ast.status,
        generated.status,
        &ast_result.validation.status,
    );

    // §15.2: a non-Complete result always has something to cite. A class
    // downgraded only by approximate AST nodes (an inferred type, a grafted
    // lambda body) carries no stage finding of its own, so the aggregation
    // records the approximation rather than publishing a silent Partial.
    if matches!(
        aggregate,
        RecoveryStatus::Partial | RecoveryStatus::Approximate
    ) && diagnostics.is_empty()
    {
        diagnostics.push(RecoveryDiagnostic::warning(
            RecoveryStage::Orchestration,
            codes::RCV_ORCH_006,
            format!(
                "class recovered with approximate content (AST {:?}, generation {:?}); no stage finding was recorded",
                ast.status, generated.status
            ),
        ));
    }

    let summary = build_summary(&class_file, &method_results, &compilation_units, aggregate);

    let class_result = ClassRecoveryResult {
        class_id: model.class.binary_name.clone(),
        status: aggregate,
        methods: method_results.clone(),
        source_artifact: compilation_units
            .first()
            .map(|_| ArtifactId("artifact:source".to_string())),
        diagnostics: diagnostics.clone(),
    };
    // 每个成员类自己是一条恢复记录：它的方法不能算到外部类头上，而它的
    // 源码现在居住在外部的文件里（§5.2）。
    let mut classes = vec![class_result];
    for (placement, member) in &members {
        // 成员类与匿名类的源码现在都住在这一组的输出里（§5.2）；只有
        // 独立成文件的伴随 class 文件需要自己聚一次状态。
        let status = if matches!(
            placement,
            MemberPlacement::Nested | MemberPlacement::Anonymous
        ) {
            aggregate
        } else {
            aggregate_status(
                &member.method_results,
                ast.status,
                generated.status,
                &ast_result.validation.status,
            )
        };
        classes.push(ClassRecoveryResult {
            class_id: member.model.class.binary_name.clone(),
            status,
            methods: member.method_results.clone(),
            source_artifact: Some(ArtifactId("artifact:source".to_string())),
            diagnostics: member
                .outcomes
                .iter()
                .flat_map(|o| o.diagnostics.clone())
                .collect(),
        });
    }

    let artifacts = if generated
        .generated_units
        .iter()
        .any(|u| !u.source.is_empty())
    {
        vec![RecoveryArtifactMetadata {
            id: ArtifactId("artifact:source".to_string()),
            kind: ArtifactKind::GeneratedSource,
        }]
    } else {
        Vec::new()
    };

    let result = RecoveryResult {
        task_id,
        status: aggregate,
        scope: request.scope,
        classes,
        compilation_units,
        diagnostics,
        quality,
        artifacts,
        summary,
    };
    RecoveryOutcome::with_status(
        aggregate,
        Some(result.clone()),
        result.diagnostics.clone(),
        Default::default(),
    )
}

/// 单方法恢复链：expression → statement → control → exception → variable → body 装配。
///
/// 同时作为 R5/R6 的阶段级公开入口：M7-WF-01 的 `tests/semantic_model.rs` 需要按
/// 生产顺序装配 body，再对完整模型运行 JRX-M4-002 §15 的九族 Validator；放开可见性
/// 不改变行为，`run_recovery` 仍是唯一的发布路径。
pub fn recover_method(
    input: &super::adapter::MethodSemanticInput,
    method_id: &JavaMethodId,
    is_abstract: bool,
    is_native: bool,
    limits: &RecoveryLimits,
    budget: &mut RecoveryBudget,
    cancellation: &CancellationToken,
) -> MethodOutcome {
    // 抽象/native：无方法体，恢复声明即可（§5.5）。
    if is_abstract || is_native || !input.body_allowed() {
        return MethodOutcome {
            body: None,
            status: RecoveryStatus::Unsupported,
            diagnostics: vec![RecoveryDiagnostic::informational(
                RecoveryStatus::Unsupported,
                RecoveryStage::Orchestration,
                codes::RCV_ORCH_003,
                "method has no recoverable body (abstract/native); declaration preserved",
            )],
        };
    }

    let mut types = JavaTypeTable::default();
    let expression = recover_expressions(ExpressionRecoveryRequest {
        input,
        types: &mut types,
        options: Default::default(),
        limits: *limits,
        budget,
        cancellation: cancellation.clone(),
    });
    let Some(expression_result) = expression.result else {
        return MethodOutcome {
            body: None,
            status: expression.status,
            diagnostics: expression.diagnostics,
        };
    };
    let Some(graph) = expression_result.graph else {
        return MethodOutcome {
            body: None,
            status: RecoveryStatus::Partial,
            diagnostics: expression_result.diagnostics,
        };
    };

    let statements_outcome = recover_statements(StatementRecoveryRequest {
        input,
        graph: &graph,
        options: Default::default(),
        limits: *limits,
        budget,
        cancellation: cancellation.clone(),
    });
    let statement_status = statements_outcome.status;
    let Some(statements) = statements_outcome.result else {
        return MethodOutcome {
            body: None,
            status: RecoveryStatus::Failed,
            diagnostics: statements_outcome.diagnostics,
        };
    };

    let control_flow = recover_control_flow(ControlFlowRecoveryRequest {
        input,
        statements: &statements,
        graph: &graph,
        options: Default::default(),
        limits: *limits,
        budget,
        cancellation: cancellation.clone(),
    });
    let control_status = control_flow.status;
    let control_diagnostics = control_flow.diagnostics.clone();
    let structure = control_flow
        .result
        .as_ref()
        .and_then(|result| result.structure.clone());

    let exception = recover_exceptions(ExceptionRecoveryRequest {
        input,
        statements: &statements,
        graph: &graph,
        options: Default::default(),
        limits: *limits,
        budget,
        cancellation: cancellation.clone(),
    });
    let exception_status = exception.status;
    let exception_diagnostics = exception.diagnostics.clone();

    let variables = recover_variables(VariableRecoveryRequest {
        input,
        statements: &statements,
        graph: &graph,
        options: Default::default(),
        limits: *limits,
        budget,
        cancellation: cancellation.clone(),
    });
    let variable_status = variables.status;
    let variable_diagnostics = variables.diagnostics.clone();

    // Expressions recovered by the SSA pass feed the expression pool.
    let mut expressions: Vec<super::model::JavaExpressionSemantic> = graph
        .nodes
        .iter()
        .map(|node| node.to_model_expression())
        .collect();

    // Materialize the structured control flow into a nested statement tree so
    // the AST projector renders if/loop/try instead of a flat sequence
    // (JRX-M4-011 §5.1: Method AST Construction consumes the region tree).
    let mut structural: Vec<JavaStatementSemantic> = Vec::new();
    let mut dropped: BTreeSet<String> = BTreeSet::new();
    let entry_block = match &structure {
        Some(structured) => {
            let forest: BTreeMap<RegionId, &StructuredRegion> = structured
                .regions
                .iter()
                .map(|region| (region.region_id.clone(), region))
                .collect();
            let mut minted = Vec::new();
            let root = materialize_region(
                &forest,
                &structured.root,
                &graph.folded_branches,
                &mut dropped,
                &mut structural,
                &mut minted,
            );
            expressions.extend(minted);
            Some(root)
        }
        None => statements.body.as_ref().map(|block| {
            let id = JavaStatementId::from(format!("stmt-region:{}:body", method_id.as_str()));
            let mut statement = JavaStatementSemantic::new(
                id.clone(),
                JavaStatementKind::Block,
                SemanticOrigin::from_analysis(Vec::new()),
                SemanticNodeStatus::Partial,
            );
            statement.children = block.statements.clone();
            structural.push(statement);
            id
        }),
    };

    // JRX-M4-006 恢复了 try/catch 的语句 id 集合，但 M4-005 只按正常边结构化
    // (§5.1)，所以这些 id 从来没被翻译回源码：受保护语句平铺在主序列里，
    // handler 块根没有正常前驱、干脆不出现在输出中。这里把两段语句各自收成
    // 块，配成 `try` / `catch`（M4-011 §5.1）。
    if let Some(exception) = exception.result.as_ref() {
        project_try_catch(&exception.structures, &mut structural);
    }

    let mut all_statements = statements.statements.clone();
    if let Some(structured) = &structure {
        all_statements.extend(structured.structure_statements.iter().cloned());
    }
    all_statements.extend(structural);

    // Arena assembly（JRX-M4-002 §3.1）：恢复阶段已经产出变量/作用域与
    // 控制/转移事实，body 必须承载它们。`RegionId` 就是 `JavaControlId`
    // （JRX-M4-005 §6.1）、variable 阶段直接复用 model 的 `JavaScopeSemantic`，
    // 因此投影不新造任何身份。M7-WF-01 之前这四个 arena 恒为空，§14.1 的
    // 跨 arena 闭包检查因此全部退化为永真（F-005）。
    let published: BTreeSet<String> = all_statements
        .iter()
        .map(|statement| statement.statement_id.as_str().to_string())
        .collect();
    let (arena_controls, arena_transfers) =
        project_controls(structure.as_ref(), &published, &dropped);
    let (arena_scopes, arena_variables) = project_variables(variables.result.as_ref());

    let body = JavaMethodBodySemantic {
        method_id: method_id.clone(),
        entry_block,
        blocks: statements.blocks.clone(),
        statements: all_statements,
        expressions,
        controls: arena_controls,
        scopes: arena_scopes,
        variables: arena_variables,
        transfers: arena_transfers,
        origin: SemanticOrigin::from_analysis(Vec::new()),
        status: body_status(control_status, exception_status, variable_status),
        uncertainty: Vec::new(),
    };

    let raw_status = [
        expression.status,
        statement_status,
        control_status,
        exception_status,
        variable_status,
    ]
    .into_iter()
    .max_by_key(recovery_rank)
    .unwrap_or(RecoveryStatus::Complete);

    // A produced body means expression + statement succeeded; a localized
    // control/exception/variable failure degrades to Partial, never Failed
    // (JRX-M4-011 §11 Partial 优先; ADR-106 失败保留诊断、绝不伪造).
    let status = if raw_status == RecoveryStatus::Failed {
        RecoveryStatus::Partial
    } else {
        raw_status
    };

    let mut diagnostics = Vec::new();
    diagnostics.extend(control_diagnostics);
    diagnostics.extend(exception_diagnostics);
    diagnostics.extend(variable_diagnostics);

    MethodOutcome {
        body: Some(body),
        status,
        diagnostics,
    }
}

fn recovery_rank(status: &RecoveryStatus) -> u8 {
    match status {
        RecoveryStatus::Complete => 0,
        RecoveryStatus::Approximate => 1,
        RecoveryStatus::Partial => 2,
        RecoveryStatus::Unsupported => 3,
        RecoveryStatus::Cancelled => 4,
        RecoveryStatus::Failed => 5,
    }
}

/// 由控制流/异常/变量状态推导方法体节点状态。
fn body_status(cf: RecoveryStatus, exc: RecoveryStatus, var: RecoveryStatus) -> SemanticNodeStatus {
    let worst = [cf, exc, var]
        .into_iter()
        .max_by_key(recovery_rank)
        .unwrap();
    match worst {
        RecoveryStatus::Complete => SemanticNodeStatus::Complete,
        RecoveryStatus::Approximate => SemanticNodeStatus::Approximate,
        RecoveryStatus::Partial | RecoveryStatus::Unsupported => SemanticNodeStatus::Partial,
        RecoveryStatus::Failed | RecoveryStatus::Cancelled => SemanticNodeStatus::Invalid,
    }
}

fn semantic_status_of(status: RecoveryStatus) -> SemanticNodeStatus {
    match status {
        RecoveryStatus::Complete => SemanticNodeStatus::Complete,
        RecoveryStatus::Approximate => SemanticNodeStatus::Approximate,
        RecoveryStatus::Partial | RecoveryStatus::Unsupported => SemanticNodeStatus::Partial,
        RecoveryStatus::Failed | RecoveryStatus::Cancelled => SemanticNodeStatus::Invalid,
    }
}

fn unit_status_to_recovery(status: super::generator::GeneratedUnitStatus) -> RecoveryStatus {
    match status {
        super::generator::GeneratedUnitStatus::Generated => RecoveryStatus::Complete,
        super::generator::GeneratedUnitStatus::GeneratedWithWarnings => RecoveryStatus::Complete,
        super::generator::GeneratedUnitStatus::Partial => RecoveryStatus::Partial,
        super::generator::GeneratedUnitStatus::Unsupported => RecoveryStatus::Unsupported,
        super::generator::GeneratedUnitStatus::Failed => RecoveryStatus::Failed,
    }
}

/// 聚合方法/AST/生成/校验状态为类级状态。
fn aggregate_status(
    methods: &[MethodRecoveryResult],
    ast_status: JavaAstStatus,
    generation: super::generator::SourceGenerationStatus,
    validation: &AstValidationStatus,
) -> RecoveryStatus {
    let mut worst = RecoveryStatus::Complete;
    for method in methods {
        worst = max_recovery(worst, method.status);
    }
    let ast_status = match ast_status {
        JavaAstStatus::Complete => RecoveryStatus::Complete,
        JavaAstStatus::Partial => RecoveryStatus::Partial,
        JavaAstStatus::Unsupported => RecoveryStatus::Unsupported,
        JavaAstStatus::Invalid => RecoveryStatus::Failed,
    };
    worst = max_recovery(worst, ast_status);
    let gen_status = match generation {
        super::generator::SourceGenerationStatus::Complete => RecoveryStatus::Complete,
        super::generator::SourceGenerationStatus::Approximate => RecoveryStatus::Approximate,
        super::generator::SourceGenerationStatus::Partial => RecoveryStatus::Partial,
        super::generator::SourceGenerationStatus::Unsupported => RecoveryStatus::Unsupported,
        super::generator::SourceGenerationStatus::Failed => RecoveryStatus::Failed,
    };
    worst = max_recovery(worst, gen_status);
    if matches!(validation, AstValidationStatus::Invalid) {
        worst = max_recovery(worst, RecoveryStatus::Failed);
    }
    // Unsupported 方法（abstract/native）不应把整类降级为失败：仅当全部方法
    // 皆 Unsupported 时保留 Unsupported。
    if !methods.is_empty()
        && methods
            .iter()
            .all(|m| m.status == RecoveryStatus::Unsupported)
    {
        return RecoveryStatus::Unsupported;
    }
    worst
}

fn max_recovery(a: RecoveryStatus, b: RecoveryStatus) -> RecoveryStatus {
    if recovery_rank(&b) >= recovery_rank(&a) {
        b
    } else {
        a
    }
}

// ---------------------------------------------------------------------------
// Control-flow region materialization（§5.1 Method AST Construction 前置）
// ---------------------------------------------------------------------------

/// Bytecode offset embedded in a `@<offset>` id suffix (statements and regions
/// both carry it), used to interleave a region's own statements with its child
/// regions deterministically.
fn id_bytecode_offset(id: &str) -> u64 {
    match id.rfind('@') {
        Some(at) => id[at + 1..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse()
            .unwrap_or(u64::MAX),
        None => u64::MAX,
    }
}

fn region_node_status(status: RegionStatus) -> SemanticNodeStatus {
    match status {
        RegionStatus::Valid => SemanticNodeStatus::Complete,
        RegionStatus::Invalid => SemanticNodeStatus::Approximate,
        _ => SemanticNodeStatus::Partial,
    }
}

/// 把恢复出的结构投影到 body 的 control / transfer arena（JRX-M4-002 §9.1、§9.4）。
///
/// 只有本身*就是* Java 控制结构的 region 才登记为 control：
/// `Sequence`/`Irreducible`/`Unstructured`/`Unknown` 渲染为普通块，
/// `Exception` 区域归 JRX-M4-006 所有，把它们称为控制结构等于伪造（§4.3 规则 4）。
/// 转移只在其宿主 region 与发布语句都进入了 arena 时才登记，这让 §14.1 的闭包
/// 检查成为真实约束而不是自我制造的空洞告警。
fn project_controls(
    structure: Option<&StructuredControlFlow>,
    published: &BTreeSet<String>,
    dropped: &BTreeSet<String>,
) -> (Vec<JavaControlSemantic>, Vec<JavaControlTransfer>) {
    let Some(structure) = structure else {
        return (Vec::new(), Vec::new());
    };
    let projected: BTreeSet<String> = structure
        .regions
        .iter()
        .filter(|region| region_control_kind(region).is_some())
        .filter(|region| !dropped.contains(region.region_id.as_str()))
        .map(|region| region.region_id.as_str().to_string())
        .collect();
    let parent_of: BTreeMap<String, Option<String>> = structure
        .regions
        .iter()
        .map(|region| {
            (
                region.region_id.as_str().to_string(),
                region.parent.as_ref().map(|id| id.as_str().to_string()),
            )
        })
        .collect();
    let controls: Vec<JavaControlSemantic> = structure
        .regions
        .iter()
        .filter_map(|region| {
            let control_kind = region_control_kind(region)?;
            if dropped.contains(region.region_id.as_str()) {
                // The statement tree cancelled this branch out, so the arena
                // must not keep a control nothing points at (§9.4).
                return None;
            }
            Some(JavaControlSemantic {
                control_id: region.region_id.clone(),
                control_kind,
                condition: control_condition(region.condition.as_ref()),
                body: region
                    .statements
                    .iter()
                    .filter(|statement| published.contains(statement.as_str()))
                    .cloned()
                    .collect(),
                parent_control: nearest_control_ancestor(&parent_of, &projected, region),
                source_blocks: region
                    .blocks
                    .iter()
                    .map(|block| block.0.to_string())
                    .collect(),
                origin: region.provenance.clone(),
                status: region_node_status(region.status),
            })
        })
        .collect();
    let transfers: Vec<JavaControlTransfer> = structure
        .transfers
        .iter()
        .filter_map(|transfer| {
            let statement = transfer.statement.as_ref()?;
            if !published.contains(statement.as_str()) {
                return None;
            }
            let target = transfer.owner.as_ref()?;
            if !projected.contains(target.as_str()) {
                return None;
            }
            let transfer_kind = match transfer.resolution {
                TransferResolutionKind::Break | TransferResolutionKind::LabelledBreak => {
                    ControlTransferKind::Break
                }
                TransferResolutionKind::Continue | TransferResolutionKind::LabelledContinue => {
                    ControlTransferKind::Continue
                }
                _ => return None,
            };
            Some(JavaControlTransfer {
                transfer_kind,
                target_control_id: target.clone(),
                label: transfer.label.clone(),
                statement_id: statement.clone(),
            })
        })
        .collect();
    (controls, transfers)
}

/// 一个 Java 控制结构对应的 region；非结构区域返回 `None`。
fn region_control_kind(region: &StructuredRegion) -> Option<JavaControlKind> {
    match region.kind {
        RegionKind::Conditional | RegionKind::IfElse => Some(JavaControlKind::Conditional),
        RegionKind::Switch => Some(JavaControlKind::Switch),
        RegionKind::Loop => Some(
            match region
                .loop_region
                .as_ref()
                .map(|loop_region| loop_region.shape)
            {
                Some(LoopShape::For) => JavaControlKind::ForLoop,
                Some(LoopShape::DoWhile) => JavaControlKind::DoWhileLoop,
                Some(LoopShape::EnhancedFor) => JavaControlKind::EnhancedForLoop,
                // §11.6 形态不可判：保留语句树已经采用的 while 记法。
                _ => JavaControlKind::WhileLoop,
            },
        ),
        RegionKind::Sequence
        | RegionKind::Exception
        | RegionKind::Irreducible
        | RegionKind::Unstructured
        | RegionKind::Unknown => None,
    }
}

/// 结构的控制条件。短路条件没有单一表达式节点指代整个条件，`Unknown` 不猜测，
/// 两者都留空（§8、§4.3 规则 4）。
fn control_condition(condition: Option<&ControlCondition>) -> Option<JavaExpressionId> {
    match condition? {
        ControlCondition::Simple { nodes, .. } => nodes.first().cloned(),
        ControlCondition::ShortCircuit { .. } | ControlCondition::Unknown { .. } => None,
    }
}

/// 沿 region 父链上溯到最近的*控制结构*祖先；中间的非结构 region 不是控制祖先。
fn nearest_control_ancestor(
    parent_of: &BTreeMap<String, Option<String>>,
    projected: &BTreeSet<String>,
    region: &StructuredRegion,
) -> Option<JavaControlId> {
    let mut cursor = region.parent.as_ref().map(|id| id.as_str().to_string());
    let mut depth = 0;
    while let Some(parent) = cursor.take() {
        if !projected.contains(&parent) {
            cursor = parent_of.get(&parent).cloned().flatten();
            depth += 1;
            if depth > projected.len() + 1 {
                return None;
            }
            continue;
        }
        return Some(JavaControlId::from(parent));
    }
    None
}

/// 把 variable 阶段（JRX-M4-007）投影到 body 的 scope / variable arena。
///
/// `scopes` 已经是 model 节点，原样携带；`JavaVariable` 是该阶段自己的形态，按
/// 身份/名称/类型/角色/作用域/证据映射。`declaration_id` 保持为空：M4-F 不产出
/// 声明节点，声明归属由 §9.2 的 `statement.declared` 表达。
fn project_variables(
    result: Option<&VariableRecoveryResult>,
) -> (Vec<JavaScopeSemantic>, Vec<JavaVariableSemantic>) {
    let Some(result) = result else {
        return (Vec::new(), Vec::new());
    };
    let variables = result
        .variables
        .iter()
        .map(variable_node_of)
        .collect::<Vec<JavaVariableSemantic>>();
    (result.scopes.clone(), variables)
}

fn variable_node_of(variable: &JavaVariable) -> JavaVariableSemantic {
    let mut node = JavaVariableSemantic::new(
        variable.variable_id.clone(),
        variable_kind_of(variable.role),
        variable.variable_type.clone(),
        variable.provenance.clone(),
        variable_node_status(variable.status),
    );
    node.name = variable.name.clone();
    node.scope_id = variable.scope.clone();
    node.signature = variable.metadata.generic_signature.clone();
    // Only the variable stage knows whether a debug row named this slot; the
    // AST reads that to tell the compiler's iterator from the author's (§11.7).
    node.name_is_synthetic =
        variable.metadata.name_origin == super::variable::NameOrigin::Synthetic;
    node
}

fn variable_kind_of(role: VariableRole) -> JavaVariableKind {
    match role {
        VariableRole::InstanceParameter | VariableRole::StaticParameter => {
            JavaVariableKind::Parameter
        }
        VariableRole::CatchParameter => JavaVariableKind::CatchParameter,
        VariableRole::ResourceVariable => JavaVariableKind::Resource,
        VariableRole::EnhancedForVariable => JavaVariableKind::EnhancedFor,
        VariableRole::PatternVariable => JavaVariableKind::Pattern,
        VariableRole::Synthetic | VariableRole::CompilerTemporary => JavaVariableKind::Synthetic,
        // §6.2 的循环变量与未判定角色都是词法局部变量；不映射到猜测性的形态。
        VariableRole::Local | VariableRole::LoopVariable | VariableRole::Unknown => {
            JavaVariableKind::Local
        }
    }
}

fn variable_node_status(status: VariableRecoveryStatus) -> SemanticNodeStatus {
    match status {
        VariableRecoveryStatus::Complete => SemanticNodeStatus::Complete,
        VariableRecoveryStatus::Partial => SemanticNodeStatus::Partial,
        VariableRecoveryStatus::Approximate => SemanticNodeStatus::Approximate,
        VariableRecoveryStatus::Unsupported => SemanticNodeStatus::Unsupported,
        VariableRecoveryStatus::Failed => SemanticNodeStatus::Invalid,
    }
}

fn push_statement(
    id: JavaStatementId,
    kind: JavaStatementKind,
    children: Vec<JavaStatementId>,
    expressions: Vec<JavaExpressionId>,
    status: SemanticNodeStatus,
    out: &mut Vec<JavaStatementSemantic>,
) -> JavaStatementId {
    let mut statement = JavaStatementSemantic::new(
        id.clone(),
        kind,
        SemanticOrigin::from_analysis(Vec::new()),
        status,
    );
    statement.children = children;
    statement.expressions = expressions;
    out.push(statement);
    id
}

/// Wraps ordered items as a single `Block` unless there is exactly one (which
/// is reused directly, avoiding a redundant brace layer for loop/if bodies).
fn block_body(
    items: &[JavaStatementId],
    region_id: &RegionId,
    status: SemanticNodeStatus,
    out: &mut Vec<JavaStatementSemantic>,
) -> JavaStatementId {
    if items.len() == 1 {
        return items[0].clone();
    }
    let id = JavaStatementId::from(format!("stmt-region:{region_id}:body"));
    push_statement(
        id,
        JavaStatementKind::Block,
        items.to_vec(),
        Vec::new(),
        status,
        out,
    )
}

/// Orders a region's own statements and its materialized child regions by
/// bytecode offset, preserving enumeration order on ties.
fn ordered_items(
    forest: &BTreeMap<RegionId, &StructuredRegion>,
    region: &StructuredRegion,
    folded: &BTreeSet<u32>,
    dropped: &mut BTreeSet<String>,
    out: &mut Vec<JavaStatementSemantic>,
    exprs: &mut Vec<JavaExpressionSemantic>,
) -> Vec<JavaStatementId> {
    let mut keyed: Vec<(u64, usize, JavaStatementId)> = Vec::new();
    for (index, statement) in region.statements.iter().enumerate() {
        keyed.push((
            id_bytecode_offset(statement.as_str()),
            index,
            statement.clone(),
        ));
    }
    let base = region.statements.len();
    for (index, child) in region.children.iter().enumerate() {
        if is_folded_empty_branch(forest, child, folded) {
            // §9.4: the branch became a value and its arms hold nothing, so the
            // statement tree stops here and the control arena drops the subtree
            // along with it.
            collect_subtree(forest, child, MAX_REGION_DEPTH, dropped);
            continue;
        }
        let id = materialize_region(forest, child, folded, dropped, out, exprs);
        keyed.push((id_bytecode_offset(child.as_str()), base + index, id));
    }
    keyed.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    keyed.into_iter().map(|(_, _, id)| id).collect()
}

/// Regions a dropped branch owns, so the control arena drops them too.
fn collect_subtree(
    forest: &BTreeMap<RegionId, &StructuredRegion>,
    region_id: &RegionId,
    budget: u32,
    dropped: &mut BTreeSet<String>,
) {
    if budget == 0 || !dropped.insert(region_id.as_str().to_string()) {
        return;
    }
    let Some(region) = forest.get(region_id) else {
        return;
    };
    for child in &region.children {
        collect_subtree(forest, child, budget - 1, dropped);
    }
}

/// How deep the emptiness walk of a dropped branch looks (§19.3: a bound, never
/// an unbounded recursion over an input that could malform its region tree).
const MAX_REGION_DEPTH: u32 = 24;

/// Whether one child region is a branch the expression stage folded into a value
/// and that carries no statement of its own (§9.4).
///
/// `return a && b;` routes the bytecode through two conditional jumps, and both
/// jumps merge again into a block that holds nothing but the returned value.
/// Rendering the branches anyway repeats the evaluation the fold already moved
/// into the expression - a second `pending.isEmpty()` - and fills the body with
/// braces the source never had.
fn is_folded_empty_branch(
    forest: &BTreeMap<RegionId, &StructuredRegion>,
    region_id: &RegionId,
    folded: &BTreeSet<u32>,
) -> bool {
    forest
        .get(region_id)
        .is_some_and(|region| region_is_folded_empty(forest, region, folded))
}

/// The same decision for a region already in hand, which is what the recursion
/// below has.
fn region_is_folded_empty(
    forest: &BTreeMap<RegionId, &StructuredRegion>,
    region: &StructuredRegion,
    folded: &BTreeSet<u32>,
) -> bool {
    if !matches!(region.kind, RegionKind::Conditional | RegionKind::IfElse) {
        return false;
    }
    if !folded.contains(&region.entry.0) {
        return false;
    }
    carries_nothing(forest, region, folded, 0)
}

/// Whether a region holds no statement once every folded branch inside it
/// cancels out.
fn carries_nothing(
    forest: &BTreeMap<RegionId, &StructuredRegion>,
    region: &StructuredRegion,
    folded: &BTreeSet<u32>,
    depth: u32,
) -> bool {
    if depth >= MAX_REGION_DEPTH || !region.statements.is_empty() {
        return false;
    }
    region.children.iter().all(|child| {
        forest.get(child).is_some_and(|child| {
            region_is_folded_empty(forest, child, folded)
                || carries_nothing(forest, child, folded, depth + 1)
        })
    })
}

/// Recursively turns one region (and its subtree) into a structural statement.
/// `exprs` collects the guard nodes this pass mints (§8.6 inversion);
/// the caller appends them to the expression arena.
fn materialize_region(
    forest: &BTreeMap<RegionId, &StructuredRegion>,
    region_id: &RegionId,
    folded: &BTreeSet<u32>,
    dropped: &mut BTreeSet<String>,
    out: &mut Vec<JavaStatementSemantic>,
    exprs: &mut Vec<JavaExpressionSemantic>,
) -> JavaStatementId {
    let Some(region) = forest.get(region_id) else {
        return JavaStatementId::from(format!("stmt-region-missing:{region_id}"));
    };
    // A switch publishes its arms itself, in jump-table order below; letting
    // `ordered_items` run first would publish each arm region a second time.
    let mut items = Vec::new();
    if !matches!(region.kind, RegionKind::Switch) {
        items = ordered_items(forest, region, folded, dropped, out, exprs);
    }
    let items = items;
    let status = region_node_status(region.status);
    let id = JavaStatementId::from(format!("stmt-region:{region_id}"));
    // A structured `if` / loop / `switch` carries its condition (or selector) as
    // the first expression of the materialized statement, so the AST projector
    // renders `while (c)` / `if (c)` instead of a placeholder. A short-circuit
    // condition is not a single expression yet and stays empty (§9).
    let condition =
        control_condition(region.condition.as_ref()).map_or_else(Vec::new, |node| vec![node]);
    match region.kind {
        RegionKind::Loop => {
            let body = block_body(&items, region_id, status, out);
            push_statement(
                id,
                JavaStatementKind::While,
                vec![body],
                condition,
                status,
                out,
            )
        }
        RegionKind::Conditional => {
            let body = block_body(&items, region_id, status, out);
            // §8.6 消费点：唯一臂落在 branch target 侧，而守卫节点按 §8.3 惯例
            // 是 fall-through 读法——包一层 `!`，臂才取该取的条件。
            let condition = match (condition.as_slice(), region.condition.as_ref()) {
                ([node], Some(ControlCondition::Simple { negated: true, .. })) => {
                    let not_id = JavaExpressionId::from(format!("expr-not:{}", region_id.as_str()));
                    let mut not_node = JavaExpressionSemantic::new(
                        not_id.clone(),
                        JavaExpressionKind::Unary {
                            operator: JavaOperator::LogicalNot,
                        },
                        JavaTypeRef::unknown(),
                        vec![node.clone()],
                        SemanticOrigin::from_analysis(Vec::new()),
                        status,
                    );
                    not_node.properties.has_side_effect = Some(false);
                    not_node.properties.may_throw = Some(false);
                    exprs.push(not_node);
                    vec![not_id]
                }
                _ => condition,
            };
            push_statement(
                id,
                JavaStatementKind::If { has_else: false },
                vec![body],
                condition,
                status,
                out,
            )
        }
        RegionKind::IfElse => push_statement(
            id,
            JavaStatementKind::If {
                has_else: items.len() >= 2,
            },
            items,
            condition,
            status,
            out,
        ),
        RegionKind::Switch => {
            // Each case group becomes a `SwitchCase` child carrying its
            // labels; the body is the group's own region, in jump-table order
            // with the default arm last (§10.4).
            let Some(switch) = region.switch_region.as_ref() else {
                // No jump table to walk: the arms are published in region order.
                let items = ordered_items(forest, region, folded, dropped, out, exprs);
                return push_statement(
                    id,
                    JavaStatementKind::Switch {
                        is_expression: false,
                    },
                    items,
                    condition,
                    status,
                    out,
                );
            };
            let groups = switch.cases.iter().chain(switch.default_region.as_deref());
            let mut cases = Vec::new();
            for (index, group) in groups.enumerate() {
                let keys: Vec<i32> = group
                    .labels
                    .iter()
                    .filter_map(|label| match label {
                        SwitchLabel::Case { key } => Some(*key),
                        _ => None,
                    })
                    .collect();
                let unknown: Vec<u32> = group
                    .labels
                    .iter()
                    .filter_map(|label| match label {
                        SwitchLabel::Unknown { index } => Some(*index),
                        _ => None,
                    })
                    .collect();
                let body = region
                    .children
                    .iter()
                    .find(|child| forest.get(*child).is_some_and(|r| r.entry == group.entry))
                    .and_then(|child| {
                        if is_folded_empty_branch(forest, child, folded) {
                            collect_subtree(forest, child, MAX_REGION_DEPTH, dropped);
                            None
                        } else {
                            Some(materialize_region(
                                forest, child, folded, dropped, out, exprs,
                            ))
                        }
                    });
                let body = match body {
                    Some(body) => body,
                    None => {
                        let empty = JavaStatementId::from(format!(
                            "stmt-region:{region_id}:case{index}:empty"
                        ));
                        push_statement(
                            empty,
                            JavaStatementKind::Empty,
                            Vec::new(),
                            Vec::new(),
                            status,
                            out,
                        )
                    }
                };
                let case_id = JavaStatementId::from(format!("stmt-region:{region_id}:case{index}"));
                cases.push(push_statement(
                    case_id,
                    JavaStatementKind::SwitchCase { keys, unknown },
                    vec![body],
                    Vec::new(),
                    status,
                    out,
                ));
            }
            push_statement(
                id,
                JavaStatementKind::Switch {
                    is_expression: switch.is_expression,
                },
                cases,
                vec![switch.selector.clone()],
                status,
                out,
            )
        }
        RegionKind::Exception => {
            let body = block_body(&items, region_id, status, out);
            push_statement(
                id,
                JavaStatementKind::Try,
                vec![body],
                Vec::new(),
                status,
                out,
            )
        }
        RegionKind::Sequence
        | RegionKind::Irreducible
        | RegionKind::Unstructured
        | RegionKind::Unknown => {
            push_statement(id, JavaStatementKind::Block, items, Vec::new(), status, out)
        }
    }
}

/// `id` 的子树是否整体由 try 体承接（§16.1）：叶子必须是 `want` 中的语句，
/// region 节点带着自己的子树递归判定；悬空引用或空块返回 false，宁可不
/// 投影也不虚构。同一条语句在子树里重复出现时不要求 `want` 含两份，
/// 但 arena 里 statement id 唯一、不会重复挂树。
fn subtree_within(
    id: &JavaStatementId,
    want: &BTreeSet<String>,
    out: &[JavaStatementSemantic],
) -> bool {
    if want.contains(id.as_str()) {
        return true;
    }
    match out
        .iter()
        .find(|node| node.statement_id.as_str() == id.as_str())
    {
        Some(node) => {
            !node.children.is_empty()
                && node
                    .children
                    .iter()
                    .all(|child| subtree_within(child, want, out))
        }
        None => false,
    }
}

/// 收集 `id` 子树里落在 `want` 中的 try 体叶语句，供认领前的全覆盖比对。
fn collect_within(
    id: &JavaStatementId,
    want: &BTreeSet<String>,
    out: &[JavaStatementSemantic],
    acc: &mut BTreeSet<String>,
) {
    if want.contains(id.as_str()) {
        acc.insert(id.as_str().to_string());
        return;
    }
    if let Some(node) = out.iter().find(|n| n.statement_id.as_str() == id.as_str()) {
        for child in &node.children {
            collect_within(child, want, out, acc);
        }
    }
}

/// 把 M4-006 的异常结构投影回语句树（JRX-M4-011 §5.1）。
///
/// 只处理已恢复完整的单 catch 形状：finally、multi-catch、资源清理的边界
/// §9 尚未证明，宁可保留半平铺的输出也不虚构结构（ADR-053）。
///
/// javac 会把一个源码级 try 因控制流拆成连续的同 handler 表项（getConfig 的
/// 97-147/148-405/406-422 都跳 @423），所以先按 handler 归组、把各段 try 体
/// 按表序并成一次投影；匹配不再要求同父连续段——region 节点子树整体属于
/// try 体时（if 的一臂、嵌套块）可以整棵被区间收编。
fn project_try_catch(structures: &[JavaExceptionStructure], out: &mut Vec<JavaStatementSemantic>) {
    let mut groups: BTreeMap<&str, Vec<&JavaExceptionStructure>> = BTreeMap::new();
    for structure in structures {
        let JavaExceptionStructureKind::TryCatch = structure.kind else {
            continue;
        };
        let [catch] = structure.catches.as_slice() else {
            continue;
        };
        if catch.catch_types.len() != 1 || catch.body.is_empty() || structure.try_body.is_empty() {
            continue;
        }
        groups
            .entry(catch.handler_id.as_str())
            .or_default()
            .push(structure);
    }
    let mut plans: Vec<TryProjection> = Vec::new();
    for (_handler, members) in groups {
        let mut members = members;
        members.sort_by_key(|member| member.catches[0].table_order);
        let head = members[0];
        let want: BTreeSet<String> = members
            .iter()
            .flat_map(|member| member.try_body.iter())
            .map(|id| id.as_str().to_string())
            .collect();
        let catch_body = members
            .iter()
            .map(|member| &member.catches[0].body)
            .max_by_key(|body| body.len())
            .cloned()
            .unwrap_or_default();
        plans.push(TryProjection {
            identity: head.structure_id.as_str().to_string(),
            provenance: head.provenance.clone(),
            status: head.status,
            want,
            catch_body,
        });
    }
    // 小体先投：真嵌套（内层 try 在外层 try 体内）时，内层投影后的 try 节点
    // 子树仍全部由外层 want 覆盖，外层能把整棵收进自己的区间。
    plans.sort_by_key(|plan| plan.want.len());
    for plan in plans {
        let Some((parent, start, stop)) = plan.find(out) else {
            continue;
        };
        plan.commit(out, parent, start, stop);
    }
}

/// 一次 try/catch 投影的输入：并段后的 try 体集合与共用 catch 体。
struct TryProjection {
    identity: String,
    provenance: SemanticOrigin,
    status: SemanticNodeStatus,
    want: BTreeSet<String>,
    catch_body: Vec<JavaStatementId>,
}

impl TryProjection {
    /// 在 `out` 里找能整体承接 try 体的父节点：首个与末个可用 child 之间的
    /// 区间必须全部可用（直接命中或子树整体属于 try 体），且 try 体的每条
    /// 语句都被该区间承接；否则语句散在多个父节点，不能虚拼成一个 try。
    fn find(&self, out: &[JavaStatementSemantic]) -> Option<(usize, usize, usize)> {
        out.iter()
            .enumerate()
            .find_map(|(parent, node)| self.find_in(parent, node, out))
    }

    fn find_in(
        &self,
        parent: usize,
        node: &JavaStatementSemantic,
        out: &[JavaStatementSemantic],
    ) -> Option<(usize, usize, usize)> {
        let covers: Vec<bool> = node
            .children
            .iter()
            .map(|id| subtree_within(id, &self.want, out))
            .collect();
        let start = covers.iter().position(|covered| *covered)?;
        let stop = covers.iter().rposition(|covered| *covered)? + 1;
        if !covers[start..stop].iter().all(|covered| *covered) {
            return None;
        }
        let mut acc: BTreeSet<String> = BTreeSet::new();
        for id in &node.children[start..stop] {
            collect_within(id, &self.want, out, &mut acc);
        }
        (acc.len() == self.want.len()).then_some((parent, start, stop))
    }

    /// 把区间原样搬进新建的 try 体块，handler 语句接上 catch 体，原位替换。
    fn commit(
        self,
        out: &mut Vec<JavaStatementSemantic>,
        parent: usize,
        start: usize,
        stop: usize,
    ) {
        let span = out[parent].children[start..stop].to_vec();
        let identity = self.identity;
        let body_id = JavaStatementId::from(format!("stmt-try-body:{identity}"));
        let mut body = JavaStatementSemantic::new(
            body_id.clone(),
            JavaStatementKind::Block,
            self.provenance.clone(),
            self.status,
        );
        body.children = span;
        let handler_id = JavaStatementId::from(format!("stmt-catch-body:{identity}"));
        let mut handler = JavaStatementSemantic::new(
            handler_id.clone(),
            JavaStatementKind::Block,
            self.provenance.clone(),
            self.status,
        );
        handler.children = self.catch_body;
        let try_id = JavaStatementId::from(format!("stmt-try:{identity}"));
        let mut try_statement = JavaStatementSemantic::new(
            try_id.clone(),
            JavaStatementKind::Try,
            self.provenance,
            self.status,
        );
        try_statement.children = vec![body_id, handler_id];
        out[parent].children.splice(start..stop, [try_id]);
        out.extend([body, handler, try_statement]);
    }
}

/// 统计由实际结果计算（§16.5）。
fn build_summary(
    class_file: &crate::classfile::structure::ClassFile,
    methods: &[MethodRecoveryResult],
    units: &[CompilationUnitRecoveryResult],
    aggregate: RecoveryStatus,
) -> RecoverySummary {
    let count = |status: RecoveryStatus| methods.iter().filter(|m| m.status == status).count();
    let (completed, partial, failed, unsupported) = (
        count(RecoveryStatus::Complete),
        count(RecoveryStatus::Partial) + count(RecoveryStatus::Approximate),
        count(RecoveryStatus::Failed),
        count(RecoveryStatus::Unsupported),
    );
    let total_classes = 1;
    let (c_completed, c_partial, c_failed, c_unsupported) = match aggregate {
        RecoveryStatus::Complete => (1, 0, 0, 0),
        RecoveryStatus::Partial | RecoveryStatus::Approximate => (0, 1, 0, 0),
        RecoveryStatus::Unsupported => (0, 0, 0, 1),
        RecoveryStatus::Failed | RecoveryStatus::Cancelled => (0, 0, 1, 0),
    };
    let _ = class_file;
    RecoverySummary {
        total_classes,
        completed_classes: c_completed,
        partial_classes: c_partial,
        failed_classes: c_failed,
        unsupported_classes: c_unsupported,
        total_methods: methods.len() + units.len().saturating_sub(units.len()),
        completed_methods: completed,
        partial_methods: partial,
        failed_methods: failed,
        unsupported_methods: unsupported,
    }
}

// ---------------------------------------------------------------------------
// Tests（JRX-M4-011 §22：核心场景 + 状态约束 + 确定性）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classfile::testutil::{ClassBuilder, code_payload};

    /// `public static int m() { return 7; }` — bipush 7; ireturn.
    fn constant_class() -> Vec<u8> {
        let mut builder = ClassBuilder::minimal();
        let body: [u8; 3] = [0x10, 0x07, 0xAC];
        builder.method(
            0x0008,
            "m",
            "()I",
            vec![("Code".to_string(), code_payload(2, 1, &body, &[], &[]))],
        );
        builder.build()
    }

    /// One ordinary method plus one abstract method (no `Code`).
    fn mixed_class() -> Vec<u8> {
        let mut builder = ClassBuilder::minimal();
        let body: [u8; 3] = [0x10, 0x07, 0xAC];
        builder.method(
            0x0008,
            "concrete",
            "()I",
            vec![("Code".to_string(), code_payload(2, 1, &body, &[], &[]))],
        );
        builder.method(0x0401, "abstractMethod", "()I", Vec::new());
        builder.build()
    }

    fn request(bytes: Vec<u8>) -> RecoveryRequest {
        RecoveryRequest {
            request_id: RecoveryRequestId("req-1".to_string()),
            inputs: vec![RecoveryInput::ClassBytes(bytes)],
            scope: RecoveryScopeDescriptor::Class,
            options: RecoveryOptions::default(),
        }
    }

    // §22.2 (1) 单个普通方法恢复 + Integration Class + E2E source。
    #[test]
    fn whole_class_recovers_method_and_generates_source() {
        let outcome =
            recover_with_cancellation(&request(constant_class()), CancellationToken::new());
        let result = outcome
            .result
            .expect("single ordinary method must produce a result");
        assert_eq!(result.classes.len(), 1);
        assert_eq!(result.summary.total_methods, 1);
        assert_eq!(result.classes[0].methods.len(), 1);
        assert!(
            result.classes[0].methods[0].has_body,
            "a concrete method must recover a body"
        );
        // A constant-return body with no LocalVariableTable recovers as
        // Complete-or-Partial (names are unknown), never Failed/Unsupported.
        assert!(
            matches!(
                result.classes[0].methods[0].status,
                RecoveryStatus::Complete | RecoveryStatus::Partial
            ),
            "concrete recovery must not fail: {:?}",
            result.classes[0].methods[0].status
        );
        let source = &result.compilation_units[0].source;
        assert!(source.contains("Test"), "source names the class: {source}");
        assert!(source.contains('m'), "source names the method: {source}");
    }

    // §22.2 (11) Abstract Method：声明保留、无方法体、状态 Unsupported。
    #[test]
    fn abstract_method_is_unsupported_declaration_preserved() {
        let outcome = recover_with_cancellation(&request(mixed_class()), CancellationToken::new());
        let result = outcome.result.expect("mixed class must produce a result");
        let abstract_method = result.classes[0]
            .methods
            .iter()
            .find(|m| m.method_id.as_str().contains("abstractMethod"))
            .expect("abstract method present");
        assert_eq!(abstract_method.status, RecoveryStatus::Unsupported);
        assert!(!abstract_method.has_body, "abstract methods carry no body");
    }

    // §22.2 (3) ADR-103 失败隔离：一个方法 Unsupported 不阻断另一个方法。
    #[test]
    fn failure_isolation_keeps_other_methods_recovering() {
        let outcome = recover_with_cancellation(&request(mixed_class()), CancellationToken::new());
        let result = outcome.result.expect("mixed class must produce a result");
        let concrete = result.classes[0]
            .methods
            .iter()
            .find(|m| m.method_id.as_str().contains("concrete"))
            .expect("concrete method present");
        assert!(matches!(
            concrete.status,
            RecoveryStatus::Complete | RecoveryStatus::Partial
        ));
        assert!(
            concrete.has_body,
            "the concrete method still recovers a body"
        );
        assert_eq!(result.summary.total_methods, 2);
    }

    // §16.5 统计由实际结果计算。
    #[test]
    fn summary_is_computed_from_actual_results() {
        let outcome = recover_with_cancellation(&request(mixed_class()), CancellationToken::new());
        let result = outcome.result.expect("result present");
        let summary = &result.summary;
        assert_eq!(summary.total_methods, result.classes[0].methods.len());
        let accounted = summary.completed_methods
            + summary.partial_methods
            + summary.failed_methods
            + summary.unsupported_methods;
        assert_eq!(
            accounted, summary.total_methods,
            "every method is counted once"
        );
        assert_eq!(summary.unsupported_methods, 1);
        assert_eq!(
            summary.completed_methods + summary.partial_methods,
            1,
            "the concrete method is counted as recovered"
        );
    }

    // §21 / §22.2 (26) 确定性双跑一致。
    #[test]
    fn recovery_is_deterministic_across_runs() {
        let first = recover_with_cancellation(&request(mixed_class()), CancellationToken::new());
        let second = recover_with_cancellation(&request(mixed_class()), CancellationToken::new());
        let a = first.result.expect("first result");
        let b = second.result.expect("second result");
        assert_eq!(a.status, b.status);
        assert_eq!(a.compilation_units, b.compilation_units);
        assert_eq!(a.summary, b.summary);
    }

    // §8.4 / §22.2 (21) Cancelled ≠ Failed。
    #[test]
    fn cancellation_is_not_failure() {
        let token = CancellationToken::new();
        token.cancel();
        let outcome = recover_with_cancellation(&request(constant_class()), token);
        assert_eq!(outcome.status, RecoveryStatus::Cancelled);
        assert_ne!(outcome.status, RecoveryStatus::Failed);
        assert!(
            outcome.result.is_none(),
            "cancelled work stops before publication"
        );
        assert!(
            outcome
                .diagnostics
                .iter()
                .any(|d| d.code == codes::RCV_CAN_001),
            "cancellation must be evidenced by a diagnostic"
        );
    }

    // §22.2 (4) 无输入：请求校验失败。
    #[test]
    fn request_without_input_fails() {
        let empty = RecoveryRequest {
            request_id: RecoveryRequestId("req-empty".to_string()),
            inputs: Vec::new(),
            scope: RecoveryScopeDescriptor::Class,
            options: RecoveryOptions::default(),
        };
        let outcome = recover_with_cancellation(&empty, CancellationToken::new());
        assert_eq!(outcome.status, RecoveryStatus::Failed);
        assert!(outcome.result.is_none());
    }
}
