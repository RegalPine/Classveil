# JRX-M5-WF-104：Pipeline Integration 实施方案

> 顶注（2026-12-01，JRX-TECH-010 ADR-012）：阶段编排、StageOutput 与 Artifact Reference 传递约束
> 仍有效；但“必须持久化的结果通过 Artifact Storage 保存”一句已不再成立——产物引用指向内存仓库，
> 不落磁盘对象。Stage 不得直接操作 SQLite 的约束仍作为架构门禁保留（当前无 SQLite 可操作）。

- **项目**：Classveil
- **阶段**：M5 — Application Ready
- **工作包**：WF-104
- **名称**：Pipeline Integration
- **版本**：1.0
- **状态**：Implementation Specification
- **前置工作包**：JRX-M5-WF-101、WF-102、WF-103
- **依据规范**：JRX-CORE-001 至 JRX-CORE-012、JRX-TECH-004 至 JRX-TECH-009、JRX-M1、JRX-M2、JRX-M3、JRX-M4

---

## 1. 实施目标

建立统一的反编译 Pipeline，将输入管理、Class 解析、JVM 语义分析、IR 分析、Java 源码恢复和结果生成集成为可执行的应用流程。

完成后必须具备：

1. 统一 Pipeline Definition。
2. 统一 Pipeline Context。
3. 统一 Stage Contract。
4. M1–M4 Engine Adapter。
5. Stage Dependency 管理。
6. Class 级 Pipeline。
7. Method 级 Pipeline。
8. 失败隔离和部分成功。
9. Pipeline Cancellation。
10. Resource Limits。
11. Diagnostic 和 Provenance 传递。
12. Pipeline Result Aggregation。
13. Pipeline Integration Tests。

### 1.1 核心边界

Pipeline 不承担：

- Class 文件解析算法。
- JVM 指令语义计算。
- CFG 和 SSA 构建算法。
- Java AST 恢复算法。
- Java 源码渲染算法。
- 源码质量评分算法。

这些能力由 M1–M4 Engine 提供。

Pipeline 只负责：

- 决定执行顺序。
- 提供阶段输入。
- 接收阶段输出。
- 管理执行状态。
- 传递取消信号。
- 处理失败和部分结果。
- 汇总诊断和结果。

---

## 2. 总体架构

```mermaid
flowchart TD
    A["Input Application Service"] --> B["Pipeline Application Service"]
    B --> C["Pipeline Definition"]
    C --> D["Pipeline Planner"]
    D --> E["Pipeline Executor"]

    E --> F["Input Stage"]
    F --> G["M1 Class Parser"]
    G --> H["M2 JVM Semantic"]
    H --> I["M3 IR & Analysis"]
    I --> J["M4 Source Recovery"]
    J --> K["Source Generation"]
    K --> L["Quality Assessment"]

    L --> M["Pipeline Result Aggregator"]
    M --> N["Result Application Service"]
    N --> O["Artifact Application Service"]
```

### 2.1 分层关系

| 组件 | 所属层 | 职责 |
|---|---|---|
| Pipeline Application Service | Application | 用例入口 |
| Pipeline Definition | Application | 声明执行计划 |
| Pipeline Planner | Application | 生成执行计划 |
| Pipeline Executor | Application Runtime | 执行阶段 |
| Engine Adapters | Application/Infrastructure Boundary | 适配 Engine API |
| M1–M4 Engine | Engine | 实际计算 |
| Result Aggregator | Application | 聚合结果 |
| Artifact Publisher | Application | 发布结果 |

### 2.2 架构约束

- Pipeline 不得绕过 Engine Contract。
- Stage 不得直接操作 SQLite。
- Stage 不得自行管理全局任务状态。
- Pipeline Executor 不得直接操作 UI。
- Pipeline 必须可取消。
- Pipeline 必须支持资源限制。
- Pipeline 结果必须保留阶段来源。
- 同一输入和相同配置必须具有可解释的执行结果。

---

## 3. Pipeline 执行粒度

Classveil 需要同时支持多个层级的执行粒度。

### 3.1 执行层次

```text
Input Pipeline
├── Input Validation
├── Archive / Directory Scanning
└── Class Pipeline
    ├── Class A
    │   ├── M1 Class Parsing
    │   ├── M2 JVM Semantic
    │   ├── M3 IR & Analysis
    │   └── M4 Source Recovery
    │       ├── Method A1
    │       ├── Method A2
    │       └── Method A3
    │
    └── Class B
        ├── M1 Class Parsing
        ├── M2 JVM Semantic
        ├── M3 IR & Analysis
        └── M4 Source Recovery
```

### 3.2 执行粒度

| 粒度 | 说明 |
|---|---|
| Input | 一个输入来源 |
| Archive Entry | 一个 Archive 内部条目 |
| Class | 一个 Class 文件 |
| Method | 一个方法 |
| Pipeline Stage | 一个执行阶段 |

### 3.3 设计要求

- Input 是用户提交的处理对象。
- Class 是主要反编译单元。
- Method 是 M3/M4 分析和恢复的重要粒度。
- Stage 是执行调度单元。
- 不能将所有 Method 强制串行执行。
- 不能无限制并发 Class 或 Method。

### 3.4 Class 级与 Method 级边界

M1 和 M2 的部分能力以 Class/Method 为不同作用域。

M3 和 M4 的主要分析以 Method 为核心，但仍需保留 Class 级上下文，例如：

- Class 类型信息。
- 字段信息。
- 方法签名。
- 类层级关系。
- 内部类信息。
- Bootstrap Method 元数据。

Pipeline 必须明确共享 Class Context 和独立 Method Context。

---

## 4. Pipeline Definition

### 4.1 定义模型

```rust
pub struct PipelineDefinition {
    pub pipeline_id: String,
    pub version: String,
    pub stages: Vec<StageDefinition>,
    pub execution_policy: PipelineExecutionPolicy,
    pub failure_policy: PipelineFailurePolicy,
}
```

### 4.2 Stage Definition

```rust
pub struct StageDefinition {
    pub stage_id: StageId,
    pub stage_kind: StageKind,
    pub dependencies: Vec<StageId>,
    pub execution_scope: ExecutionScope,
    pub required: bool,
}
```

### 4.3 StageKind

```rust
pub enum StageKind {
    InputResolution,
    ClassParsing,
    JvmSemanticAnalysis,
    IrLifting,
    ControlFlowAnalysis,
    DataFlowAnalysis,
    TypeAnalysis,
    JavaSemanticRecovery,
    ExpressionRecovery,
    StatementRecovery,
    StructuredControlFlowRecovery,
    ExceptionRecovery,
    VariableScopeRecovery,
    AstConstruction,
    SourceGeneration,
    QualityAssessment,
}
```

StageKind 是应用层的阶段标识，不是重新定义 Engine 内部算法。

### 4.4 ExecutionScope

```rust
pub enum ExecutionScope {
    Input,
    Class,
    Method,
    Artifact,
}
```

### 4.5 Pipeline Version

每次任务必须记录：

- Pipeline ID。
- Pipeline Version。
- Stage Definitions Version。
- Engine Version。
- 配置快照。
- 目标 Java 语言版本。

确保历史结果能够追溯执行环境。

---

## 5. Pipeline Stage Contract

### 5.1 统一接口

```rust
pub trait PipelineStage: Send + Sync {
    fn descriptor(&self) -> StageDescriptor;

    fn execute(
        &self,
        context: StageContext,
    ) -> Result<StageOutput, StageExecutionError>;
}
```

异步执行版本必须与现有 Task Runtime 采用一致的运行时和取消语义。不得为了 Stage 单独引入第二套异步运行时。

### 5.2 StageDescriptor

```rust
pub struct StageDescriptor {
    pub stage_id: StageId,
    pub stage_kind: StageKind,
    pub version: String,
    pub execution_scope: ExecutionScope,
    pub required: bool,
}
```

### 5.3 StageContext

```rust
pub struct StageContext {
    pub task_id: TaskId,
    pub input_id: InputId,
    pub class_id: Option<ClassId>,
    pub method_id: Option<MethodId>,
    pub configuration: Arc<PipelineConfiguration>,
    pub cancellation: CancellationToken,
    pub resource_budget: Arc<ResourceBudget>,
}
```

### 5.4 StageOutput

```rust
pub struct StageOutput {
    pub stage_id: StageId,
    pub status: StageStatus,
    pub artifact_refs: Vec<EngineArtifactRef>,
    pub diagnostics: Vec<EngineDiagnostic>,
    pub provenance: StageProvenance,
}
```

StageOutput 通过受控 Artifact Reference 传递大型中间数据，避免在所有阶段之间无条件复制大型对象。

---

## 6. Pipeline Context

### 6.1 设计目标

PipelineContext 是单次 Pipeline 执行期间的数据与状态容器。

### 6.2 数据结构

```rust
pub struct PipelineContext {
    pub task_id: TaskId,
    pub input_snapshot: InputSnapshot,
    pub configuration: PipelineConfiguration,
    pub class_contexts: ClassContextRegistry,
    pub stage_results: StageResultRegistry,
    pub diagnostics: DiagnosticCollector,
    pub provenance: ProvenanceCollector,
    pub cancellation: CancellationToken,
    pub resource_budget: ResourceBudget,
}
```

### 6.3 数据管理原则

- Context 不应成为无边界的大型对象仓库。
- Engine 中间数据按生命周期管理。
- 不再需要的中间数据可以释放。
- 必须持久化的结果通过 Artifact Storage 保存。
- Stage 之间只能访问契约允许的数据。
- 多 Class 和多 Method 任务必须隔离各自状态。

### 6.4 Context 作用域

```text
Task Context
├── Input Context
├── Class Context
│   ├── Class Semantic Context
│   ├── Class Metadata
│   └── Method Contexts
│       ├── Method A
│       ├── Method B
│       └── Method C
└── Result Context
```

---

## 7. M1–M4 Engine Adapter

### 7.1 设计目标

将各阶段 Engine 能力适配为统一 Pipeline Stage。

### 7.2 Adapter 结构

```text
EngineAdapters
├── M1ClassParserAdapter
├── M2JvmSemanticAdapter
├── M3AnalysisAdapter
└── M4SourceRecoveryAdapter
```

源码生成与质量评价按照 M4 既有 Engine Contract 适配，不额外创建第二套源码生成引擎。

### 7.3 M1 Adapter

输入：

- Class Byte Stream。
- Input Entry Metadata。
- Resource Budget。

输出：

- Class Model。
- Class Validation Result。
- Parser Diagnostics。

### 7.4 M2 Adapter

输入：

- M1 Class Model。
- Method Code。
- Class Semantic Context。

输出：

- JVM Semantic Model。
- Frame State。
- Semantic Validation Result。
- Diagnostics。

### 7.5 M3 Adapter

输入：

- M1 Class Model。
- M2 Semantic Model。

输出：

- CFG。
- Method IR。
- SSA。
- Def-Use / Use-Def。
- Dataflow Results。
- Type Analysis Results。

### 7.6 M4 Adapter

输入：

- M1 Class Model。
- M2 Semantic Model。
- M3 Analysis Results。

输出：

- Java Semantic Model。
- Statement/Expression Model。
- Structured Control Flow。
- Exception Structure。
- Variable & Scope。
- Java AST。
- Generated Source。
- Source Map。
- Quality Assessment。

### 7.7 复用要求

Adapter 只负责：

- 参数转换。
- Engine 调用。
- 结果封装。
- 错误映射。
- 诊断和来源关联。

不得复制 Engine 的分析算法。

---

## 8. Stage Dependency 与执行计划

### 8.1 默认依赖图

```mermaid
flowchart TD
    A["Input Resolution"] --> B["M1 Class Parsing"]
    B --> C["M2 JVM Semantic"]
    C --> D["M3 IR Lifting"]
    D --> E["M3 CFG / Dominance"]
    E --> F["M3 SSA"]
    F --> G["M3 Dataflow / Type Analysis"]
    G --> H["M4 Semantic Recovery"]
    H --> I["Expression / Statement Recovery"]
    I --> J["Structured Control Flow"]
    J --> K["Exception / Variable Recovery"]
    K --> L["AST Construction"]
    L --> M["Source Generation"]
    M --> N["Quality Assessment"]
```

实际依赖关系必须遵循 JRX-M3、JRX-M4 的既定契约。

例如：

- CFG 构建必须复用 M2 语义结果。
- SSA 构建必须复用 CFG。
- Exception Recovery 必须复用异常控制流与 Handler Frame 语义。
- AST Construction 必须消费已恢复的语义节点。
- Source Generation 必须消费 Java AST。

### 8.2 Pipeline Planner

Planner 负责：

1. 验证 Stage Definition。
2. 验证依赖关系。
3. 检查循环依赖。
4. 检查必需 Stage。
5. 构建执行拓扑。
6. 生成并行执行分组。
7. 检查资源和功能配置兼容性。

### 8.3 计划模型

```rust
pub struct PipelineExecutionPlan {
    pub pipeline_id: String,
    pub pipeline_version: String,
    pub stages: Vec<PlannedStage>,
    pub execution_groups: Vec<ExecutionGroup>,
}
```

### 8.4 Planner 验收

- 不存在循环依赖。
- 所有必需依赖均存在。
- 不允许跳过必需 Stage。
- 不允许执行顺序违反依赖关系。
- Unsupported Stage 必须有明确处理策略。

---

## 9. 执行策略

### 9.1 PipelineExecutionPolicy

```rust
pub struct PipelineExecutionPolicy {
    pub max_concurrent_classes: usize,
    pub max_concurrent_methods_per_class: usize,
    pub fail_fast: bool,
    pub continue_on_method_failure: bool,
    pub retain_intermediate_artifacts: bool,
}
```

### 9.2 并发策略

建议采用分层并发：

```text
Task Scheduler
├── Class Worker A
│   ├── Method Worker A1
│   └── Method Worker A2
├── Class Worker B
│   ├── Method Worker B1
│   └── Method Worker B2
└── Class Worker C
```

并发必须受统一 Resource Budget 约束。

不得简单地将 Class 并发数与 Method 并发数相乘后无限扩张工作线程。

### 9.3 顺序约束

- 同一个 Method 的依赖 Stage 必须按拓扑顺序执行。
- 无依赖关系的 Method 可以并行。
- Class 级元数据必须在需要它的 Method 分析之前可用。
- Class 与 Method 之间的共享对象必须明确只读或可变所有权。

---

## 10. Stage 与 Pipeline 状态

### 10.1 StageStatus

```rust
pub enum StageStatus {
    Pending,
    Ready,
    Running,
    Completed,
    CompletedWithWarnings,
    Partial,
    Unsupported,
    Failed,
    Cancelled,
    ResourceLimited,
    Skipped,
}
```

### 10.2 PipelineStatus

```rust
pub enum PipelineStatus {
    Pending,
    Running,
    Completed,
    CompletedWithWarnings,
    Partial,
    Failed,
    Cancelled,
    ResourceLimited,
}
```

### 10.3 状态传播

| Stage 状态 | 下游处理 |
|---|---|
| Completed | 按依赖继续 |
| CompletedWithWarnings | 继续并传播警告 |
| Partial | 根据依赖完整性决定是否继续 |
| Unsupported | 允许独立 Stage 继续，禁止依赖缺失数据的 Stage 执行 |
| Failed | 按失败策略隔离或终止 |
| Cancelled | 停止当前任务的后续工作 |
| ResourceLimited | 标记资源受限并停止相关工作 |
| Skipped | 必须记录跳过原因 |

### 10.4 禁止行为

- Unsupported 不能转换为 Completed。
- Partial 不能自动提升为 Complete。
- Failed 不能因为存在其他成功结果而消失。
- Skipped 不能没有原因。
- Cancelled 不能标记为 Failed。
- ResourceLimited 不能伪装为普通分析失败。

---

## 11. Failure Policy

### 11.1 PipelineFailurePolicy

```rust
pub struct PipelineFailurePolicy {
    pub class_failure_policy: ClassFailurePolicy,
    pub method_failure_policy: MethodFailurePolicy,
    pub stage_failure_policy: StageFailurePolicy,
}
```

### 11.2 失败策略

| 失败范围 | 默认处理 |
|---|---|
| Input Validation | 整个任务拒绝 |
| 单 Class M1 失败 | 隔离当前 Class |
| 单 Method M2 失败 | 标记当前 Method |
| 单 Method M3 失败 | 根据后续依赖保留部分结果 |
| 单 Method M4 失败 | 保留可用的其他 Method |
| Source Generation 失败 | 保留 AST 和诊断 |
| Quality Assessment 失败 | 保留源码，质量评价状态独立标记 |

### 11.3 Fail Fast

Fail Fast 不应默认作用于整个 JAR。

建议：

- 输入级严重错误：Fail Fast。
- Class 级失败：默认隔离当前 Class。
- Method 级失败：默认隔离当前 Method。
- 全局资源超限：停止整个任务。
- 用户取消：停止整个任务。

---

## 12. Cancellation Integration

### 12.1 取消传递

```mermaid
sequenceDiagram
    participant U as User
    participant T as Task Service
    participant P as Pipeline Executor
    participant S as Running Stage
    participant E as Engine

    U->>T: Cancel Task
    T->>P: Cancellation Request
    P->>S: Cancellation Token
    S->>E: Check Cancellation
    E-->>S: Stop Safely
    S-->>P: Cancelled Result
    P-->>T: Update Task State
```

### 12.2 取消要求

- Stage 必须在可控边界检查 Cancellation Token。
- 大型 Archive Entry 读取支持取消。
- Method 并行执行支持取消传播。
- 取消不允许破坏已经发布的 Artifact。
- 取消后保留必要诊断和任务历史。
- 已完成且成功发布的 Class 结果可以保留。

### 12.3 取消粒度

- Task。
- Class。
- Method。
- Stage。

V1 对外首先提供 Task 级取消，内部保留更细粒度取消能力。

---

## 13. Resource Budget Integration

### 13.1 资源维度

- 最大并发 Class 数。
- 最大并发 Method 数。
- 最大输入字节数。
- 最大中间 Artifact 大小。
- 最大 Method 指令数量。
- 最大 Pipeline 执行时间。
- 最大内存预算。
- 最大临时文件空间。

### 13.2 ResourceBudget

```rust
pub struct ResourceBudget {
    pub max_parallel_classes: usize,
    pub max_parallel_methods: usize,
    pub max_input_bytes: u64,
    pub max_artifact_bytes: u64,
    pub max_execution_time: Duration,
    pub max_temporary_storage_bytes: u64,
}
```

实际实现必须复用 JRX-TECH-009 Resource & Cancellation Runtime，不重复建设资源调度系统。

### 13.3 资源超限

资源超限必须：

1. 记录具体资源维度。
2. 记录触发 Stage。
3. 记录当前 Class/Method。
4. 停止受影响工作。
5. 释放可释放资源。
6. 返回 ResourceLimited。
7. 保留已安全发布的结果。

---

## 14. Diagnostic 与 Provenance

### 14.1 诊断聚合

Pipeline 负责收集各阶段诊断，不负责重新推导诊断。

诊断必须能够关联：

- Task。
- Input。
- Class。
- Method。
- Stage。
- Bytecode Offset。
- AST Node。
- Generated Source Span。

### 14.2 Provenance

```rust
pub struct StageProvenance {
    pub stage_id: StageId,
    pub stage_version: String,
    pub input_refs: Vec<EngineArtifactRef>,
    pub output_refs: Vec<EngineArtifactRef>,
    pub source_offsets: Vec<u32>,
}
```

### 14.3 来源追踪链

```text
Generated Source
    ↓
AST Node
    ↓
Recovery Result
    ↓
IR / SSA
    ↓
CFG Block
    ↓
Bytecode Instruction
    ↓
Original Class Entry
```

### 14.4 约束

- 不允许丢失原始字节码来源。
- 不允许将推断信息伪装为原始源码信息。
- 部分来源映射必须明确标记。
- Provenance 数据必须与 Artifact 生命周期保持一致。

---

## 15. Pipeline Result Aggregation

### 15.1 结果层次

```text
PipelineResult
├── Task Summary
├── Input Summary
├── Class Results
│   ├── Class A
│   │   ├── Method Results
│   │   ├── Diagnostics
│   │   └── Artifacts
│   └── Class B
│       ├── Method Results
│       ├── Diagnostics
│       └── Artifacts
├── Quality Assessment
└── Execution Metrics
```

### 15.2 结果模型

```rust
pub struct PipelineResult {
    pub task_id: TaskId,
    pub status: PipelineStatus,
    pub class_results: Vec<ClassPipelineResult>,
    pub diagnostics: Vec<EngineDiagnostic>,
    pub metrics: PipelineExecutionMetrics,
}
```

### 15.3 Class 结果

```rust
pub struct ClassPipelineResult {
    pub class_id: ClassId,
    pub status: ClassPipelineStatus,
    pub method_results: Vec<MethodPipelineResult>,
    pub artifacts: Vec<EngineArtifactRef>,
    pub diagnostics: Vec<EngineDiagnostic>,
}
```

### 15.4 聚合规则

- Class 状态不能掩盖 Method 失败。
- Task 状态不能掩盖 Class 失败。
- 成功 Class 与失败 Class 必须独立统计。
- 质量分数不得替代结果状态。
- 不允许将 Unsupported Method 计为成功恢复。

---

## 16. 中间结果与内存管理

### 16.1 中间数据分类

| 数据 | 处理策略 |
|---|---|
| Class Model | 按 Class 生命周期持有 |
| JVM Semantic Model | 按分析依赖保留 |
| CFG | 按 Method 生命周期管理 |
| SSA | 按 Method 生命周期管理 |
| Java AST | 在源码生成和结果发布期间保留 |
| Generated Source | 作为 Artifact 发布 |
| Source Map | 作为 Artifact 发布 |
| Quality Report | 作为 Artifact 发布 |

### 16.2 内存控制

- 不得将整个 JAR 的所有 Method IR 同时无限期保留。
- 已完成 Method 的中间结果可以释放。
- 必须保留的分析证据使用 Artifact。
- 并发任务之间禁止共享可变分析状态。
- 中间数据清理不得影响已发布结果。

### 16.3 Artifact Reference

大型数据优先通过 Artifact Reference 传递，而不是跨 Stage 复制完整内容。

---

## 17. 执行记录与可观测性

### 17.1 Pipeline Execution Record

每次执行记录：

- Task ID。
- Pipeline Version。
- Stage ID。
- Stage Status。
- 开始时间。
- 结束时间。
- 执行耗时。
- 输入和输出引用。
- Diagnostic Count。
- Resource Usage。
- Retry Count。

### 17.2 Metrics

至少采集：

- Class Processing Count。
- Method Processing Count。
- Stage Execution Duration。
- Stage Failure Count。
- Partial Recovery Count。
- Unsupported Count。
- Cancellation Count。
- Resource Limit Count。
- Artifact Generation Size。

### 17.3 日志要求

- 使用统一 Task ID 和 Stage ID。
- 不将完整 Class 字节码写入普通日志。
- 不将完整源码写入默认日志。
- 日志内容不替代结构化诊断。
- 不在 UI 线程执行同步日志 I/O。

---

## 18. Application Service 接口

### 18.1 PipelineApplicationService

```rust
pub trait PipelineApplicationService: Send + Sync {
    fn create_plan(
        &self,
        request: PipelinePlanRequest,
    ) -> Result<PipelineExecutionPlan, ApplicationError>;

    fn execute(
        &self,
        request: PipelineExecutionRequest,
    ) -> Result<PipelineResult, ApplicationError>;
}
```

实际任务提交通过 Task Runtime 执行；长时间运行的任务不应阻塞请求线程。

### 18.2 PipelineExecutionRequest

```rust
pub struct PipelineExecutionRequest {
    pub task_id: TaskId,
    pub input_snapshot: InputSnapshotId,
    pub configuration: PipelineConfiguration,
    pub execution_policy: PipelineExecutionPolicy,
    pub resource_limits: ResourceBudget,
}
```

### 18.3 PipelineExecutionResult

执行结果应区分：

- 已接受。
- 执行中。
- 完成。
- 部分完成。
- 失败。
- 取消。
- 资源受限。

Pipeline Application Service 与 Task Application Service 之间必须共享同一 Task ID 和状态模型。

---

## 19. 测试方案

### 19.1 Unit Tests

- Stage Definition 校验。
- Stage Dependency 排序。
- Pipeline Planner。
- Pipeline Context。
- Stage 状态转换。
- Failure Policy。
- Result Aggregation。
- Cancellation Propagation。

### 19.2 Component Tests

- M1 Adapter。
- M2 Adapter。
- M3 Adapter。
- M4 Adapter。
- Artifact Reference。
- Diagnostic Collector。
- Resource Budget。

### 19.3 Integration Tests

- 单 Class 完整 Pipeline。
- 多 Class JAR Pipeline。
- 多 Method 并行执行。
- 单 Method 失败隔离。
- 单 Class 失败隔离。
- 部分恢复。
- Unsupported Stage。
- Pipeline 取消。
- Resource Limited。
- Artifact 发布失败。
- Pipeline 重启恢复。

### 19.4 Differential Tests

使用真实 Java 编译样本。

允许使用 CFR、Vineflower、Procyon、JD-Core 等工具作为测试对照，但不得成为运行时反编译依赖。

### 19.5 测试矩阵

| 编号 | 场景 | 验收标准 |
|---|---|---|
| PIPE-001 | 单 Class Pipeline | 完整执行 |
| PIPE-002 | 多 Class Pipeline | 结果隔离 |
| PIPE-003 | 多 Method 并行 | 结果一致 |
| PIPE-004 | M1 失败 | 正确终止当前 Class |
| PIPE-005 | M2 失败 | 正确传播 |
| PIPE-006 | M3 Partial | 保留部分结果 |
| PIPE-007 | M4 Unsupported | 明确标记 |
| PIPE-008 | Source Generation | Artifact 正确 |
| PIPE-009 | Quality Assessment | 报告正确 |
| PIPE-010 | Task Cancellation | 取消有效 |
| PIPE-011 | Resource Limit | 受控停止 |
| PIPE-012 | Artifact 发布失败 | 不产生虚假成功 |
| PIPE-013 | Diagnostic Aggregation | 来源完整 |
| PIPE-014 | Provenance | 映射可追踪 |
| PIPE-015 | Pipeline 重启 | 状态可恢复 |
| PIPE-016 | JAR 批量反编译 | 端到端成功 |

---

## 20. 实施任务清单

| 编号 | 任务 | 优先级 |
|---|---|---|
| PIPE-T001 | 建立 Pipeline Definition | P0 |
| PIPE-T002 | 建立 Stage Contract | P0 |
| PIPE-T003 | 建立 Pipeline Context | P0 |
| PIPE-T004 | 实现 Pipeline Planner | P0 |
| PIPE-T005 | 实现 Pipeline Executor | P0 |
| PIPE-T006 | 实现 M1 Adapter | P0 |
| PIPE-T007 | 实现 M2 Adapter | P0 |
| PIPE-T008 | 实现 M3 Adapter | P0 |
| PIPE-T009 | 实现 M4 Adapter | P0 |
| PIPE-T010 | 实现 Stage Dependency 管理 | P0 |
| PIPE-T011 | 实现 Class/Method 分层执行 | P0 |
| PIPE-T012 | 实现状态传播 | P0 |
| PIPE-T013 | 实现 Failure Policy | P0 |
| PIPE-T014 | 接入 Cancellation Runtime | P0 |
| PIPE-T015 | 接入 Resource Budget | P0 |
| PIPE-T016 | 实现 Diagnostic Aggregation | P0 |
| PIPE-T017 | 实现 Provenance | P0 |
| PIPE-T018 | 实现 Result Aggregation | P0 |
| PIPE-T019 | 实现中间数据生命周期管理 | P0 |
| PIPE-T020 | 完成 Pipeline Integration Tests | P0 |

---

## 21. WF-104 完成标准

- [ ] Pipeline Definition 完成。
- [ ] Stage Contract 完成。
- [ ] Pipeline Context 完成。
- [ ] Pipeline Planner 完成。
- [ ] Pipeline Executor 完成。
- [ ] M1 Adapter 完成。
- [ ] M2 Adapter 完成。
- [ ] M3 Adapter 完成。
- [ ] M4 Adapter 完成。
- [ ] Class/Method 分层执行完成。
- [ ] Stage Dependency 校验完成。
- [ ] 状态传播正确。
- [ ] 部分失败隔离有效。
- [ ] Cancellation 接入完成。
- [ ] Resource Budget 接入完成。
- [ ] Diagnostic Aggregation 完成。
- [ ] Provenance 追踪完成。
- [ ] Result Aggregation 完成。
- [ ] Artifact 发布集成完成。
- [ ] 单 Class 端到端测试通过。
- [ ] 多 Class JAR 端到端测试通过。
- [ ] 取消和资源超限测试通过。

**M5 的关键验收条件：至少一个真实 Class 必须能够通过 M1–M4 完整 Pipeline，产生可追溯的 Java 源码 Artifact 和诊断结果。**

---

## 22. 后续工作

下一工作包：

**JRX-M5-WF-105《Task Management Integration 实施方案》**

重点实现：

- Task Domain Model。
- Task State Machine。
- Task Repository。
- Task Scheduler。
- Task Queue。
- Task Dispatch。
- Task Progress。
- Task Cancellation。
- Task Recovery。
- Task History。
- Task Runtime 与 Pipeline Runtime 集成。
- 并发任务和故障恢复测试。

M5 继续沿用原定 12 个工作包，不增加新的规范系列。