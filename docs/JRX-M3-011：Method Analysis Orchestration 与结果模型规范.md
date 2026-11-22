# JRX-M3-011：Method Analysis Orchestration 与结果模型规范

- **规范编号**：JRX-M3-011
- **规范名称**：Method Analysis Orchestration 与结果模型规范
- **所属系列**：JRX-M3 — IR & Analysis
- **版本**：1.0
- **状态**：Architecture Specification
- **适用产品**：Classveil
- **技术基线**：Rust
- **前置规范**：
  - JRX-TECH-006《Application Services 架构规范》
  - JRX-TECH-007《Task Runtime 架构规范》
  - JRX-TECH-008《Pipeline Execution Runtime 规范》
  - JRX-TECH-009《Resource & Cancellation Runtime 规范》
  - JRX-TECH-010《Cache & Persistence Architecture》
  - JRX-M1-009《Class Foundation 测试与验收规范》
  - JRX-M2-010《JVM Semantic Foundation 测试与验收规范》
  - JRX-M3-001 至 JRX-M3-010
- **后续规范**：
  - JRX-M3-012《M3 测试与验收规范》

---

## 1. 目的

本规范定义 Classveil 的 Method Analysis Orchestration。

M1 建立 Java Class 文件结构模型，M2 建立 JVM 静态语义模型，M3 建立 CFG、IR、SSA 和数据流分析能力。

这些能力必须通过统一编排机制形成完整的方法级分析结果。

本规范解决：

1. 分析阶段如何组织。
2. 分析阶段之间如何依赖。
3. 哪些阶段可以并行。
4. 阶段失败如何传播。
5. 如何表达 Partial 和 Unsupported。
6. 如何执行取消和资源限制。
7. 如何复用分析结果。
8. 如何生成统一的 Method Analysis Result。
9. 如何向 M4 提供稳定接口。

本规范不重新定义 CFG、IR、SSA、Dataflow 或 Type Analysis 的内部算法。

## 2. 设计原则

### 2.1 编排与分析分离

Orchestrator 负责：

- 组织任务。
- 管理依赖。
- 传递上下文。
- 处理结果。
- 管理资源。
- 生成最终状态。

具体分析算法由既有 Analysis Services 执行。

### 2.2 单一事实来源

同一个 Method Analysis 过程中的：

- CFG。
- Method IR。
- SSA。
- Def-Use。
- Dataflow。
- Type Analysis。

必须共享一致的 Method Identity、Graph Identity、IR Identity 和 Analysis Context。

禁止各阶段私自重新构建不同版本的 CFG 或 IR。

### 2.3 显式依赖

每个阶段必须声明：

- 输入。
- 输出。
- 前置依赖。
- 资源需求。
- 可取消性。
- 失败策略。
- 缓存策略。

不得依赖隐式执行顺序。

### 2.4 结果状态不可伪造

如果阶段没有成功完成，不得将整体结果标记为 Complete。

### 2.5 可重复执行

相同输入、相同配置和相同分析环境应产生语义一致的结果。

不得依赖随机迭代顺序、HashMap 遍历顺序或不稳定的任务完成顺序。

---

## 3. 分析范围

### 3.1 输入

Method Analysis 输入包括：

- Class Model。
- Method Model。
- Code Attribute。
- Bytecode Instruction Stream。
- Exception Table。
- Constant Pool。
- M2 Semantic Context。
- Method Descriptor。
- 可用 Class Metadata。
- Analysis Configuration。

### 3.2 输出

主要输出：

- Method CFG。
- Method IR。
- SSA Method。
- Def-Use Index。
- Dominance Information。
- Loop Information。
- Dataflow Results。
- Type Analysis Results。
- Diagnostics。
- Stage Execution Records。
- Overall Analysis Status。

### 3.3 范围边界

本规范以单个 Method 为主要编排单元。

以下能力不在本篇定义：

- 跨方法全程序数据流分析。
- Call Graph 构建算法。
- 跨 Class 全局类型推断。
- Java AST 构建。
- Java 源码生成。
- 项目级依赖解析。
- 目标程序执行。

M4 可以基于本篇结果进一步执行源码恢复。

---

## 4. 总体架构

```mermaid
flowchart TD
    A["Method Analysis Request"] --> B["Analysis Input Validation"]
    B --> C["Analysis Context Builder"]
    C --> D["Method Analysis Orchestrator"]

    D --> E["M2 Semantic Validation"]
    E --> F["CFG Construction"]
    F --> G["Dominance Analysis"]
    F --> H["Loop Analysis"]

    F --> I["Method IR Lifting"]
    I --> J["SSA Construction"]
    J --> K["Def-Use Construction"]

    J --> L["Dataflow Analysis"]
    K --> L
    L --> M["Type Analysis"]

    H --> N["Result Aggregation"]
    K --> N
    L --> N
    M --> N
    G --> N

    N --> O["Method Analysis Result"]
    O --> P["M4 Analysis Contract"]
```

说明：

- M2 Semantic Validation 是 M3 分析的输入质量依据。
- CFG 是后续图分析的基础。
- Dominance 和 Loop Analysis 可在 CFG 完成后独立执行。
- IR Lifting 依赖 CFG 和 M2 语义结果。
- SSA 依赖 IR 和 Dominance。
- Def-Use 依赖 SSA。
- Dataflow 根据具体分析类型选择 CFG、IR 或 SSA 视图。
- Type Analysis 依赖 SSA、类型约束和 M3-009 Dataflow Framework。
- 最终由 Result Aggregator 汇总各阶段结果。

---

## 5. Method Analysis Pipeline

### 5.1 阶段定义

| Stage ID | 阶段 | 主要输入 | 主要输出 |
|---|---|---|---|
| ST-001 | Input Validation | Method Model | Validated Input |
| ST-002 | Context Preparation | Class/Method Metadata | Analysis Context |
| ST-003 | Semantic Validation | M1/M2 Models | Semantic Validation Result |
| ST-004 | CFG Construction | Instructions/Exception Table | CFG |
| ST-005 | Dominance Analysis | CFG | Dominance Result |
| ST-006 | Loop Analysis | CFG/Dominance | Loop Result |
| ST-007 | Method IR Lifting | CFG/M2 Semantics | Method IR |
| ST-008 | SSA Construction | IR/Dominance | SSA Method |
| ST-009 | Def-Use Construction | SSA | Def-Use Index |
| ST-010 | Dataflow Analysis | CFG/IR/SSA | Dataflow Results |
| ST-011 | Type Analysis | SSA/Type Context | Type Result |
| ST-012 | Result Aggregation | Stage Results | Method Analysis Result |

### 5.2 依赖关系

```mermaid
flowchart TD
    A["ST-001 Input Validation"] --> B["ST-002 Context Preparation"]
    B --> C["ST-003 Semantic Validation"]
    C --> D["ST-004 CFG Construction"]

    D --> E["ST-005 Dominance"]
    D --> F["ST-007 IR Lifting"]

    E --> G["ST-006 Loop Analysis"]
    E --> H["ST-008 SSA Construction"]
    F --> H

    H --> I["ST-009 Def-Use"]
    H --> J["ST-010 Dataflow"]
    I --> J

    J --> K["ST-011 Type Analysis"]
    K --> L["ST-012 Aggregation"]

    G --> L
    I --> L
    J --> L
```

### 5.3 阶段依赖约束

必须遵循以下依赖：

1. CFG 必须在 Method IR Lifting 之前完成。
2. Dominance 必须在 SSA Construction 之前完成。
3. SSA 必须在 Def-Use Construction 之前完成。
4. Type Analysis 必须在 SSA 和必要类型输入可用后执行。
5. Result Aggregation 不得修改底层分析结果的语义。
6. 任意阶段不得绕过其前置依赖。

### 5.4 并行执行

在输入和依赖满足的前提下：

- Dominance 与部分 CFG 只读验证可以并行。
- Loop Analysis 依赖 Dominance。
- IR Lifting 与独立的 Dominance 分析可以并行。
- Def-Use 与不依赖 Def-Use 的独立 SSA 检查可以并行。
- Dataflow 分析可以按不同 Analysis Definition 并行。
- Type Analysis 不得早于其必需的 SSA 输入。

并行执行不得改变结果语义和确定性。

V1 不要求对单个 Method 的所有阶段强制并行。

---

## 6. Analysis Context

### 6.1 目的

Analysis Context 是一次 Method Analysis 的共享环境。

```rust
pub struct MethodAnalysisContext {
    pub analysis_id: AnalysisId,
    pub class_id: ClassId,
    pub method_id: MethodId,
    pub input_fingerprint: AnalysisFingerprint,
    pub config: MethodAnalysisConfig,
    pub resources: AnalysisResourceBudget,
}
```

### 6.2 Context 内容

| 内容 | 说明 |
|---|---|
| Analysis Identity | 当前分析唯一标识 |
| Class Identity | 所属 Class |
| Method Identity | 当前 Method |
| Input Fingerprint | 输入内容指纹 |
| Configuration | 分析配置 |
| Class Metadata | 类型层次查询所需元数据 |
| Semantic Context | M2 静态语义上下文 |
| Resource Budget | 资源预算 |
| Cancellation Token | 取消控制 |
| Diagnostics Collector | 诊断收集器 |
| Cache Context | 缓存上下文 |

### 6.3 Context 生命周期

Context 由 Orchestrator 创建。

所有 Stage 共享只读 Context，阶段特有状态应由 Stage Input 或 Stage Execution Context 表达。

不得在某个 Stage 中修改全局分析配置。

### 6.4 Identity

```rust
pub struct AnalysisId(pub Uuid);
pub struct ClassId(pub Uuid);
pub struct MethodId(pub Uuid);
```

实际项目必须统一 Identity 规范，不能由不同 Crate 分别发明不兼容的 Method ID。

---

## 7. Analysis Stage Contract

### 7.1 Stage Definition

```rust
pub struct AnalysisStageDefinition {
    pub stage_id: AnalysisStageId,
    pub dependencies: Vec<AnalysisStageId>,
    pub required_inputs: Vec<AnalysisArtifactKind>,
    pub produced_outputs: Vec<AnalysisArtifactKind>,
    pub resource_class: ResourceClass,
    pub cache_policy: StageCachePolicy,
    pub failure_policy: StageFailurePolicy,
}
```

### 7.2 Stage Executor

```rust
pub trait AnalysisStageExecutor: Send + Sync {
    fn definition(&self) -> &AnalysisStageDefinition;

    fn execute(
        &self,
        context: &StageExecutionContext,
        inputs: &StageInputs,
    ) -> Result<StageExecutionResult, StageExecutionError>;
}
```

### 7.3 输入输出约束

每个 Stage 必须声明输入和输出类型。

不允许通过全局变量、隐式文件路径或未声明的数据库查询传递阶段数据。

### 7.4 Artifact Kind

```rust
pub enum AnalysisArtifactKind {
    ValidatedMethod,
    SemanticValidation,
    ControlFlowGraph,
    DominanceResult,
    LoopAnalysisResult,
    MethodIr,
    SsaMethod,
    DefUseIndex,
    DataflowResult,
    TypeAnalysisResult,
}
```

### 7.5 Artifact Identity

每个 Artifact 必须包含：

- Artifact ID。
- Method ID。
- Analysis ID。
- Producer Stage。
- Input Fingerprint。
- Artifact Version。
- Completeness Status。

下游 Stage 不得仅凭文件存在就认为 Artifact 有效。

---

## 8. Stage Execution Result

### 8.1 结果结构

```rust
pub struct StageExecutionResult {
    pub stage_id: AnalysisStageId,
    pub status: StageStatus,
    pub outputs: Vec<AnalysisArtifactRef>,
    pub diagnostics: Vec<AnalysisDiagnostic>,
    pub metrics: StageMetrics,
}
```

### 8.2 Stage Status

```rust
pub enum StageStatus {
    Completed,
    Partial,
    Unsupported,
    Skipped,
    Failed,
    Cancelled,
}
```

### 8.3 状态说明

| 状态 | 说明 |
|---|---|
| Completed | 阶段成功完成 |
| Partial | 阶段产生部分结果 |
| Unsupported | 输入包含当前不支持的语义 |
| Skipped | 阶段因配置或依赖策略未执行 |
| Failed | 阶段发生错误 |
| Cancelled | 阶段被取消 |

### 8.4 Skipped 约束

Skipped 必须说明原因。

例如：

- 用户关闭了可选 Loop Analysis。
- 依赖阶段失败。
- 当前 Method 不具备该阶段所需输入。
- 当前配置不要求执行该阶段。

Skipped 不等于 Completed。

### 8.5 Partial 结果

Partial 可以携带可用 Artifact。

但必须标记：

- 已完成范围。
- 未完成范围。
- 失败或不支持的原因。
- 下游允许使用的能力范围。

---

## 9. Failure Propagation

### 9.1 目的

避免一个阶段失败后，后续阶段继续消费无效结果。

### 9.2 失败策略

```rust
pub enum StageFailurePolicy {
    FailFast,
    ContinueIndependent,
    ProducePartial,
    SkipDependents,
}
```

### 9.3 策略说明

| 策略 | 行为 |
|---|---|
| FailFast | 当前分析流程终止 |
| ContinueIndependent | 继续执行不依赖失败阶段的任务 |
| ProducePartial | 尽可能保留有效部分结果 |
| SkipDependents | 跳过依赖失败 Artifact 的阶段 |

### 9.4 依赖失败示例

如果 CFG Construction 失败：

- Dominance 必须跳过。
- Loop Analysis 必须跳过。
- IR Lifting 不得消费无效 CFG。
- 与 CFG 无关的输入诊断仍可以保留。

如果 Dominance 失败：

- SSA Construction 不得直接使用不完整 Dominance。
- 独立 IR Lifting 可以继续。
- 其他不依赖 Dominance 的分析可以继续。

如果 Type Analysis 失败：

- 已完成 CFG、IR、SSA、Def-Use 可以保留。
- Overall Result 可以是 Partial，而不是直接丢弃所有结果。

### 9.5 失败分类

必须区分：

- Input Invalid。
- Semantic Invalid。
- Unsupported。
- Resource Limit。
- Internal Error。
- Cancelled。
- Dependency Failed。

---

## 10. Method Analysis Result

### 10.1 总体结果

```rust
pub struct MethodAnalysisResult {
    pub analysis_id: AnalysisId,
    pub method_id: MethodId,
    pub status: MethodAnalysisStatus,
    pub stages: Vec<StageExecutionResult>,
    pub artifacts: Vec<AnalysisArtifactRef>,
    pub diagnostics: Vec<AnalysisDiagnostic>,
    pub metrics: MethodAnalysisMetrics,
}
```

### 10.2 Overall Status

```rust
pub enum MethodAnalysisStatus {
    Complete,
    Partial,
    Unsupported,
    Failed,
    Cancelled,
}
```

### 10.3 状态计算

Overall Status 必须由 Stage Status 和 Artifact 完整性统一计算。

基本规则：

1. 必需阶段全部 Completed，且必需 Artifact 完整，才能为 Complete。
2. 存在可用结果但某些阶段 Partial 或 Skipped，整体为 Partial。
3. 核心语义不受支持，导致无法形成目标分析结果时为 Unsupported。
4. 不可恢复的核心错误为 Failed。
5. 用户或系统取消分析为 Cancelled。
6. 不能因为最后一个 Stage 成功就将整体标记为 Complete。
7. 不允许把 Unsupported 阶段忽略后静默标记 Complete。

### 10.4 Required 与 Optional Stage

```rust
pub enum StageRequirement {
    Required,
    Optional,
}
```

必需阶段由 Analysis Profile 决定。

Optional Stage 被 Skipped 不一定使整体 Partial，但必须在结果中保留该状态。

### 10.5 Result Completeness

```rust
pub struct ResultCompleteness {
    pub required_stages_complete: bool,
    pub required_artifacts_complete: bool,
    pub unsupported_semantics_present: bool,
    pub unresolved_dependencies_present: bool,
}
```

---

## 11. Analysis Profile

### 11.1 目的

不同分析需求可以使用不同的 Profile。

### 11.2 Profile 定义

```rust
pub enum AnalysisProfile {
    Structural,
    ControlFlow,
    IntermediateRepresentation,
    FullMethodAnalysis,
}
```

### 11.3 Profile 说明

| Profile | 能力 |
|---|---|
| Structural | 输入校验、M2 语义验证 |
| ControlFlow | Structural + CFG + Dominance + Loop |
| IntermediateRepresentation | ControlFlow + IR + SSA |
| FullMethodAnalysis | IntermediateRepresentation + Def-Use + Dataflow + Type Analysis |

### 11.4 Profile 不改变语义

Profile 只决定执行范围。

不能因为选择较轻量的 Profile，就改变 CFG、IR 或类型分析的定义。

### 11.5 Profile 配置

```rust
pub struct MethodAnalysisConfig {
    pub profile: AnalysisProfile,
    pub include_exception_edges: bool,
    pub enable_loop_analysis: bool,
    pub enable_def_use: bool,
    pub enable_dataflow: bool,
    pub enable_type_analysis: bool,
    pub resource_budget: AnalysisResourceBudget,
}
```

具体组合必须经过配置校验。

---

## 12. Analysis Task DAG

### 12.1 DAG 模型

一次 Method Analysis 由有向无环依赖图组织。

```text
AnalysisTaskDAG
  Nodes:
    Stage Execution
  Edges:
    Stage Dependency
```

### 12.2 DAG 不变量

- 不允许循环依赖。
- 每个 Stage 只能消费已完成或符合 Partial Contract 的依赖。
- 所有依赖必须在执行前解析。
- 每个 Stage 只执行一次，除非显式重试策略允许。
- 同一 Artifact 不得由多个 Stage 无约束地竞争写入。

### 12.3 DAG Validation

在执行前检查：

1. Stage Identity 唯一。
2. Dependency 存在。
3. 不存在循环。
4. Input/Output 类型匹配。
5. Required Stage 完整。
6. Profile 与 DAG 一致。
7. 资源预算合法。

### 12.4 Scheduler

Scheduler 负责：

- Ready Stage 识别。
- 依赖状态检查。
- 资源分配。
- 执行调度。
- 完成状态更新。
- 取消传播。
- 结果收集。

具体 Task Runtime 复用 JRX-TECH-007/008，不重新实现任务调度系统。

---

## 13. Resource Budget

### 13.1 预算模型

```rust
pub struct AnalysisResourceBudget {
    pub max_duration: Option<Duration>,
    pub max_memory_bytes: Option<u64>,
    pub max_artifacts: Option<usize>,
    pub max_iterations: Option<usize>,
    pub max_parallel_stages: usize,
}
```

### 13.2 资源类型

| 资源 | 说明 |
|---|---|
| CPU | 分析计算时间 |
| Memory | 阶段和 Artifact 内存 |
| Disk | 持久化 Artifact |
| Iteration | 固定点迭代次数 |
| Parallelism | 同时运行的 Stage |
| Artifact Count | 结果数量 |

### 13.3 超限行为

资源超限时：

- 停止相关 Stage。
- 记录 Resource Limit Diagnostic。
- 保留已经完成的有效 Artifact。
- 将受影响 Stage 标记为 Partial 或 Failed。
- 禁止将未完成的分析标记为 Completed。

### 13.4 资源隔离

单个 Method 的资源消耗不得无限影响整个 Application。

资源控制必须复用 JRX-TECH-009。

---

## 14. Cancellation

### 14.1 取消来源

- 用户主动取消。
- Application 关闭。
- Task Runtime 超时。
- 资源预算耗尽。
- 上游依赖失败触发策略取消。

### 14.2 取消传播

```mermaid
flowchart TD
    A["Cancellation Requested"] --> B["Orchestrator"]
    B --> C["Stop Scheduling"]
    B --> D["Notify Running Stages"]
    D --> E["Stage Cancellation"]
    E --> F["Release Temporary Resources"]
    F --> G["Preserve Completed Artifacts"]
    G --> H["Publish Cancelled Result"]
```

### 14.3 取消约束

- 不允许发布伪造的 Complete Result。
- 不允许遗留未关闭的临时文件。
- 不允许破坏已完成的持久化 Artifact。
- Cancellation 必须是可重复调用的幂等操作。

---

## 15. Cache 与 Analysis Fingerprint

### 15.1 目的

减少重复分析。

### 15.2 Fingerprint

```rust
pub struct AnalysisFingerprint {
    pub input_hash: ContentHash,
    pub configuration_hash: ContentHash,
    pub engine_version: String,
    pub schema_version: String,
}
```

### 15.3 Fingerprint 内容

至少包含：

- Class 文件内容指纹。
- Method 内容指纹。
- Exception Table。
- 影响分析结果的配置。
- M2/M3 模型版本。
- Type Hierarchy Metadata 版本。
- 分析引擎版本。

### 15.4 缓存分层

| 缓存 | 依赖 |
|---|---|
| Semantic Validation Cache | M1/M2 输入与版本 |
| CFG Cache | Method Code、Exception Table、CFG 策略 |
| Dominance Cache | CFG Fingerprint |
| IR Cache | CFG、M2 Semantic Context |
| SSA Cache | IR、Dominance |
| Def-Use Cache | SSA |
| Dataflow Cache | Analysis Definition、CFG/IR/SSA |
| Type Cache | SSA、Type Hierarchy、Type Configuration |

### 15.5 缓存失效

以下变化必须使相关缓存失效：

- Class 内容变化。
- Method Descriptor 变化。
- Exception Table 变化。
- CFG Policy 变化。
- Type Hierarchy Metadata 变化。
- Analysis Engine 版本变化。
- Artifact Schema 变化。

### 15.6 Partial Result Cache

Partial Artifact 可以缓存，但必须：

- 保存原始状态。
- 记录未完成原因。
- 记录资源限制和诊断。
- 不得被当作 Complete Artifact 命中。

### 15.7 缓存实现边界

缓存存储复用 JRX-TECH-010 和 JRX-TECH-011。

本规范只定义分析层的缓存键、依赖和失效语义。

---

## 16. Diagnostics 与 Observability

### 16.1 Diagnostic

```rust
pub struct AnalysisDiagnostic {
    pub diagnostic_id: DiagnosticId,
    pub stage_id: AnalysisStageId,
    pub severity: DiagnosticSeverity,
    pub code: String,
    pub message: String,
    pub method_id: MethodId,
    pub bytecode_offset: Option<u32>,
}
```

### 16.2 诊断来源

- M1 Class Validation。
- M2 Semantic Validation。
- CFG Builder。
- IR Lifter。
- SSA Builder。
- Def-Use Builder。
- Dataflow Engine。
- Type Analyzer。
- Orchestrator。

### 16.3 诊断保留

聚合器不得丢弃原始诊断来源。

可以建立统一索引，但必须保留原始 Diagnostic Identity。

### 16.4 Metrics

```rust
pub struct MethodAnalysisMetrics {
    pub total_duration: Duration,
    pub stage_count: usize,
    pub completed_stage_count: usize,
    pub partial_stage_count: usize,
    pub failed_stage_count: usize,
    pub skipped_stage_count: usize,
    pub artifact_count: usize,
}
```

指标用于性能评估和问题排查，不用于推断分析正确性。

---

## 17. M4 Integration Contract

### 17.1 M4 输入

M4 通过 Method Analysis Result 获取：

- CFG。
- Method IR。
- SSA Method。
- Def-Use Index。
- Dominance Result。
- Loop Result。
- Dataflow Results。
- Type Analysis Result。
- Diagnostics。
- Overall Status。

### 17.2 输入完整性

M4 必须先检查：

- Method Analysis Status。
- Artifact Completeness。
- Stage Status。
- Unsupported Semantics。
- Type Confidence。
- Source Mapping。

### 17.3 M4 使用策略

| 输入状态 | M4 行为 |
|---|---|
| Complete | 正常使用 |
| Partial | 使用已确认范围，标记不完整 |
| Unsupported | 进入降级恢复策略 |
| Failed | 不使用受影响 Artifact |
| Cancelled | 不视为完整分析结果 |

### 17.4 不可违反的边界

M4 不得假定所有 Method 都有完整 SSA 或 Type Result。

M4 必须支持局部分析能力缺失的情况。

---

## 18. API 设计

### 18.1 Orchestrator

```rust
pub struct MethodAnalysisOrchestrator {
    scheduler: Arc<dyn AnalysisScheduler>,
    registry: Arc<AnalysisStageRegistry>,
    result_aggregator: Arc<AnalysisResultAggregator>,
}
```

### 18.2 Analyze API

```rust
impl MethodAnalysisOrchestrator {
    pub fn analyze(
        &self,
        request: MethodAnalysisRequest,
        context: MethodAnalysisContext,
    ) -> Result<MethodAnalysisResult, AnalysisOrchestrationError>;
}
```

### 18.3 Request

```rust
pub struct MethodAnalysisRequest {
    pub method_id: MethodId,
    pub profile: AnalysisProfile,
    pub config: MethodAnalysisConfig,
}
```

### 18.4 Registry

```rust
pub trait AnalysisStageRegistry {
    fn get(
        &self,
        stage_id: &AnalysisStageId,
    ) -> Option<Arc<dyn AnalysisStageExecutor>>;

    fn all(
        &self,
    ) -> Vec<Arc<dyn AnalysisStageExecutor>>;
}
```

### 18.5 Aggregator

```rust
pub struct AnalysisResultAggregator;

impl AnalysisResultAggregator {
    pub fn aggregate(
        &self,
        context: &MethodAnalysisContext,
        stages: &[StageExecutionResult],
    ) -> MethodAnalysisResult;
}
```

以上为逻辑接口示意，具体类型、错误体系和异步执行形式必须遵循 JRX-TECH-004、005、006、007、008。

---

## 19. 测试规范

### 19.1 Unit Tests

| 编号 | 测试 |
|---|---|
| UT-001 | Stage Definition |
| UT-002 | Stage Dependency |
| UT-003 | DAG Validation |
| UT-004 | Stage Status |
| UT-005 | Result Aggregation |
| UT-006 | Overall Status |
| UT-007 | Fingerprint |
| UT-008 | Cache Invalidation |

### 19.2 Integration Tests

- IT-001：完整 Structural Profile。
- IT-002：ControlFlow Profile。
- IT-003：IntermediateRepresentation Profile。
- IT-004：FullMethodAnalysis Profile。
- IT-005：CFG 失败后的依赖跳过。
- IT-006：Dominance 失败后的独立任务继续。
- IT-007：IR Partial。
- IT-008：SSA Unsupported。
- IT-009：Dataflow Iteration Limit。
- IT-010：Type Analysis Partial。
- IT-011：异常控制流。
- IT-012：资源预算耗尽。
- IT-013：用户取消。
- IT-014：缓存命中。
- IT-015：缓存失效。
- IT-016：Partial Artifact 缓存。
- IT-017：M4 Contract。

### 19.3 DAG Tests

- DAG 无循环。
- 缺失依赖。
- 重复 Stage。
- 依赖类型不匹配。
- 多个 Ready Stage。
- 依赖失败。
- 部分依赖。
- 可选 Stage 跳过。
- 取消传播。
- 并行完成顺序不同但结果语义一致。

### 19.4 Regression Tests

建立固定 Method Analysis Regression Corpus。

每个样本必须保存：

- 输入 Class。
- Method Identity。
- Analysis Profile。
- 配置指纹。
- 预期 Stage 状态。
- 预期 Artifact 类型。
- 关键诊断。
- 关键结构断言。

不要求固定内部内存地址或不稳定序列化顺序。

---

## 20. 验收标准

- [ ] Method Analysis Pipeline 定义完成。
- [ ] 12 个 Stage 定义完成。
- [ ] Stage Dependency 定义完成。
- [ ] Analysis Context 定义完成。
- [ ] Stage Contract 定义完成。
- [ ] Artifact Identity 定义完成。
- [ ] Analysis Task DAG 定义完成。
- [ ] DAG Validation 定义完成。
- [ ] Failure Propagation 定义完成。
- [ ] Partial/Unsupported/Skipped 状态定义完成。
- [ ] Overall Status 计算规则完成。
- [ ] Analysis Profile 定义完成。
- [ ] Resource Budget 集成完成。
- [ ] Cancellation 集成完成。
- [ ] Fingerprint 定义完成。
- [ ] Cache Invalidation 定义完成。
- [ ] Diagnostics 聚合完成。
- [ ] Metrics 定义完成。
- [ ] M4 Contract 定义完成。
- [ ] Unit Tests 通过。
- [ ] Integration Tests 通过。
- [ ] DAG Tests 通过。
- [ ] Regression Tests 通过。
- [ ] 不执行目标 Java 程序。
- [ ] 不引入重复的 Analysis Engine。

规范完成不等于代码实现和验收通过。

---

## 21. 交付物

| 编号 | 交付物 |
|---|---|
| DEL-001 | Method Analysis Pipeline |
| DEL-002 | Analysis Stage Registry |
| DEL-003 | Stage Definition |
| DEL-004 | Analysis Context |
| DEL-005 | Analysis Task DAG |
| DEL-006 | DAG Validator |
| DEL-007 | Stage Executor Contract |
| DEL-008 | Stage Execution Result |
| DEL-009 | Failure Propagation |
| DEL-010 | Method Analysis Result |
| DEL-011 | Analysis Profile |
| DEL-012 | Resource Budget Integration |
| DEL-013 | Cancellation Integration |
| DEL-014 | Analysis Fingerprint |
| DEL-015 | Cache Dependency Model |
| DEL-016 | Result Aggregator |
| DEL-017 | Diagnostic Aggregator |
| DEL-018 | Metrics Model |
| DEL-019 | M4 Integration Contract |
| DEL-020 | Integration Test Suite |

---

## 22. 架构决策记录

### JRX-M3-ADR-098：统一 Method Analysis Orchestrator

**决策**：使用统一 Orchestrator 编排所有方法级分析阶段。

**原因**：避免不同分析入口分别实现阶段依赖和结果管理。

### JRX-M3-ADR-099：分析算法与编排分离

**决策**：Orchestrator 不实现具体分析算法。

**原因**：降低组件耦合，便于单独测试和替换阶段实现。

### JRX-M3-ADR-100：采用 Analysis Task DAG

**决策**：分析阶段通过 DAG 管理依赖。

**原因**：支持依赖验证、局部并行和失败传播。

### JRX-M3-ADR-101：统一 Stage Status

**决策**：所有阶段采用统一状态模型。

**原因**：避免 Partial、Unsupported 和 Failed 被错误混淆。

### JRX-M3-ADR-102：统一 Method Analysis Result

**决策**：所有 Profile 输出统一结果结构。

**原因**：降低 Desktop、CLI 和 M4 的集成复杂度。

### JRX-M3-ADR-103：Analysis Profile 控制执行范围

**决策**：使用 Profile 选择分析深度。

**原因**：满足轻量分析、结构分析和完整方法分析等不同需求。

### JRX-M3-ADR-104：缓存基于内容与配置指纹

**决策**：缓存依赖输入内容、配置、引擎和模型版本。

**原因**：防止旧分析结果被错误复用。

### JRX-M3-ADR-105：Partial Artifact 允许保留

**决策**：允许缓存和交付 Partial Artifact，但必须显式标记。

**原因**：提高不完整或复杂字节码场景下的可用性。

### JRX-M3-ADR-106：统一资源与取消机制

**决策**：复用 Task Runtime、Pipeline Runtime 和 Resource Runtime。

**原因**：避免重复建设调度、取消和资源治理能力。

### JRX-M3-ADR-107：M4 通过统一结果模型消费分析结果

**决策**：M4 不直接依赖各分析阶段的内部实现。

**原因**：保持 M3 和 M4 的架构边界。

### JRX-M3-ADR-108：V1 以单 Method 编排为核心

**决策**：V1 不在本规范内建立跨方法全程序分析系统。

**原因**：保持 M3 的能力范围清晰，避免过早引入 Call Graph 和全程序数据流复杂度。

---

## 23. M3 系列收敛

完成本规范后，M3 进入最后一篇：

**JRX-M3-012《M3 测试与验收规范》**

该规范统一覆盖：

1. CFG 测试。
2. Exception-aware CFG 测试。
3. Dominance 与 Post-Dominance。
4. Loop Analysis。
5. Method IR Lifting。
6. SSA 与 Phi。
7. Def-Use。
8. Dataflow Framework。
9. Type Analysis。
10. Method Analysis Orchestration。
11. Differential Testing。
12. Fuzz Testing。
13. Regression Corpus。
14. Performance Benchmark。
15. M3 验收门禁。
16. M4 Integration Contract。

**M3 系列完成后不再新增 M3 架构规范。**