# JRX-M5-WF-108：Diagnostics Integration 实施方案

> 顶注（2026-12-01，JRX-TECH-010 ADR-012）：本方案的“采集 → 归一化 → 关联 → 查询”链仍有效，但
> 其中的持久化环节已删：诊断不再写入 SQLite（无 `diagnostics` 表、无 Repository 落盘），只进
> 内存仓库；一次性运行的诊断随信封返回（`data.diagnostics`），跨进程查询不可用。“诊断持久化
> 失败不得伪装为成功”已改为“内存仓库写入失败必须显式上报”。

- **项目**：Classveil
- **阶段**：M5 — Application Ready
- **工作包**：WF-108
- **名称**：Diagnostics Integration
- **版本**：1.0
- **状态**：Implementation Specification
- **前置工作包**：WF-101 至 WF-107
- **依据规范**：JRX-TECH-006、JRX-TECH-016、JRX-TECH-017、JRX-M1-008、JRX-M2-009、JRX-M3-011、JRX-M4-010、JRX-M4-011

---

## 1. 实施目标

建立统一 Diagnostics 子系统，负责采集、归一化、持久化、关联、查询和导出系统诊断信息。

完成后必须具备：

1. Diagnostic Domain Model。
2. Diagnostic Code Registry。
3. Diagnostic Category。
4. Diagnostic Severity。
5. Diagnostic Source。
6. Diagnostic Context。
7. Diagnostic Evidence。
8. Diagnostic Location。
9. Diagnostic Repository。
10. Diagnostic Aggregation。
11. Diagnostic Filtering。
12. Diagnostic Query。
13. Diagnostic Export。
14. Task/Class/Method/Stage 诊断关联。
15. Application Services Integration。
16. Diagnostics Integration Tests。

### 1.1 核心职责

Diagnostics 负责：

- 接收各层诊断结果。
- 将 Engine Diagnostic 转换为统一 Application Diagnostic。
- 保存诊断记录。
- 维护诊断与业务对象的关联。
- 支持多维度查询。
- 支持诊断统计与聚合。
- 提供可追溯的 Source Location。
- 导出诊断报告。
- 维护诊断规则版本。

不负责：

- 重新执行 Class 校验。
- 重新计算 JVM Frame。
- 重新执行 CFG 或 Dataflow。
- 修改 AST。
- 自动修复 Java 源码。
- 代替 Logging。
- 代替 Task State Machine。

---

## 2. Diagnostics 总体架构

```mermaid
flowchart TD
    A["M1 Class Parsing"] --> G["Diagnostic Adapter"]
    B["M2 JVM Semantic"] --> G
    C["M3 IR & Analysis"] --> G
    D["M4 Source Recovery"] --> G
    E["Application Services"] --> G

    G --> H["Diagnostic Normalizer"]
    H --> I["Diagnostic Domain"]
    I --> J["Diagnostic Repository"]
    I --> K["Diagnostic Aggregator"]

    J --> L["SQLite"]
    K --> M["Diagnostic Query Service"]
    M --> N["CLI / Desktop / Agent Skill"]
    M --> O["Diagnostic Export"]
```

### 2.1 分层职责

| 层次 | 职责 |
|---|---|
| Engine | 产生专业领域诊断 |
| Adapter | 转换不同层的诊断结构 |
| Normalizer | 统一诊断语义和字段 |
| Domain | 维护诊断实体和规则 |
| Repository | 持久化诊断 |
| Aggregator | 统计和聚合 |
| Query Service | 查询和过滤 |
| Export Service | 诊断报告导出 |
| Presentation | 展示诊断结果 |

### 2.2 核心约束

1. Engine 保留自己的诊断上下文和领域语义。
2. Application 不得丢失 Engine Diagnostic 的原始 Code 和 Evidence。
3. Diagnostic Code 必须稳定。
4. 同一个诊断事件不得因多层重复适配而产生无控制的重复记录。
5. 诊断持久化失败不得伪装为成功。
6. Diagnostic 与 Log 必须保持分离。
7. 诊断严重程度不能直接替代 Task 状态。

---

## 3. Diagnostic Domain Model

### 3.1 Diagnostic 定义

Diagnostic 表示系统在输入处理、语义分析、反编译、源码生成或应用执行过程中发现的一个问题、风险、异常状态或重要观察结果。

```rust
pub struct Diagnostic {
    pub id: DiagnosticId,
    pub code: DiagnosticCode,
    pub severity: DiagnosticSeverity,
    pub category: DiagnosticCategory,
    pub title: String,
    pub message: String,
    pub source: DiagnosticSource,
    pub context: DiagnosticContext,
    pub location: Option<DiagnosticLocation>,
    pub evidence: Vec<DiagnosticEvidence>,
    pub status: DiagnosticStatus,
    pub created_at: DateTime<Utc>,
}
```

### 3.2 DiagnosticId

```rust
pub struct DiagnosticId(pub String);
```

要求：

- 唯一。
- 不使用 Diagnostic Code 作为 ID。
- 同一 Code 可以在不同 Class、Method 或 Stage 中产生多条诊断。
- 支持跨层引用和结果追踪。

### 3.3 DiagnosticCode

```rust
pub struct DiagnosticCode(pub String);
```

Diagnostic Code 表示诊断规则，不表示诊断事件。

例如：

| Code | 含义 |
|---|---|
| CLASS-INVALID-MAGIC | Class 文件 Magic 无效 |
| CLASS-UNSUPPORTED-VERSION | Class 版本不受支持 |
| JVM-STACK-UNDERFLOW | 操作数栈下溢 |
| JVM-UNKNOWN-SEMANTIC | 指令语义无法确定 |
| IR-LIFT-PARTIAL | IR 提升不完整 |
| CFG-IRREDUCIBLE | 控制流不可约 |
| SRC-STRUCTURE-UNSUPPORTED | 源码结构无法可靠恢复 |
| SRC-GENERATION-PARTIAL | 源码生成不完整 |
| ARTIFACT-HASH-MISMATCH | Artifact Hash 不一致 |
| TASK-RESOURCE-LIMIT | Task 资源限制触发 |

以上是示例。正式 Code Registry 必须在代码中集中维护，并支持版本化。

---

## 4. Diagnostic Category

### 4.1 分类定义

```rust
pub enum DiagnosticCategory {
    Input,
    ClassParsing,
    JvmSemantic,
    ControlFlow,
    DataFlow,
    TypeAnalysis,
    SourceRecovery,
    SourceGeneration,
    QualityAssessment,
    Artifact,
    Task,
    Configuration,
    Resource,
    Internal,
}
```

分类用于查询和统计，不承担严重程度含义。

### 4.2 分类规则

- 输入读取失败属于 Input。
- Class 文件格式错误属于 ClassParsing。
- Frame 不一致属于 JvmSemantic。
- CFG 构建问题属于 ControlFlow。
- SSA 和数据流问题属于 DataFlow。
- 类型传播问题属于 TypeAnalysis。
- Java 结构恢复问题属于 SourceRecovery。
- Java 源码输出问题属于 SourceGeneration。
- Fidelity 或 Quality 问题属于 QualityAssessment。
- 文件发布和完整性问题属于 Artifact。
- Task 生命周期问题属于 Task。
- 配置无效属于 Configuration。
- 内存、磁盘和执行预算问题属于 Resource。
- 未预期的内部错误属于 Internal。

---

## 5. Diagnostic Severity

### 5.1 严重程度

```rust
pub enum DiagnosticSeverity {
    Trace,
    Info,
    Warning,
    Error,
    Fatal,
}
```

| Severity | 含义 |
|---|---|
| Trace | 辅助分析信息 |
| Info | 正常但值得记录的观察 |
| Warning | 存在风险或结果不完整 |
| Error | 当前处理单元无法正常完成 |
| Fatal | 任务或关键执行路径无法继续 |

### 5.2 Severity 与 Task Status

Severity 不直接决定 Task 状态。

例如：

- 一个 Method 出现 Error，不意味着整个 Task 必须 Failed。
- 一个 Class 出现 Warning，其他 Class 仍可 Complete。
- Fatal 通常意味着当前执行单元必须终止，但是否终止整个 Task 由 Task Failure Policy 决定。

### 5.3 诊断严重程度调整

Application 层不得随意降低 Engine 已明确报告的严重程度。

如需根据执行策略进行上下文分类，应保留：

- 原始 Severity。
- 最终展示 Severity。
- 调整原因。
- 规则版本。

---

## 6. Diagnostic Source

### 6.1 来源模型

```rust
pub enum DiagnosticSource {
    Input,
    ClassParser,
    JvmSemantic,
    IrAnalysis,
    TypeAnalysis,
    SourceRecovery,
    SourceGenerator,
    QualityAssessment,
    ArtifactManager,
    TaskRuntime,
    Application,
}
```

### 6.2 Source Identity

```rust
pub struct DiagnosticOrigin {
    pub component: DiagnosticSource,
    pub component_version: String,
    pub rule_version: String,
}
```

必须能够确定诊断来自哪个组件和哪个规则版本。

### 6.3 Engine Diagnostic Adapter

每个 Engine 子系统可以提供独立 Adapter：

```text
DiagnosticAdapter
├── ClassParserDiagnosticAdapter
├── JvmSemanticDiagnosticAdapter
├── IrAnalysisDiagnosticAdapter
├── TypeAnalysisDiagnosticAdapter
├── SourceRecoveryDiagnosticAdapter
├── SourceGeneratorDiagnosticAdapter
└── QualityAssessmentDiagnosticAdapter
```

Adapter 只做数据转换，不重新计算问题。

---

## 7. Diagnostic Context

### 7.1 上下文结构

```rust
pub struct DiagnosticContext {
    pub task_id: Option<TaskId>,
    pub result_id: Option<ResultId>,
    pub class_id: Option<ClassId>,
    pub method_id: Option<MethodId>,
    pub stage_id: Option<StageId>,
    pub artifact_id: Option<ArtifactId>,
    pub correlation_id: Option<String>,
}
```

### 7.2 关联原则

Diagnostic 可以关联：

- Task。
- Task Result。
- Class Result。
- Method Result。
- Pipeline Stage。
- Artifact。

关联关系必须反映真实来源，不得仅为填充字段而构造不存在的对象 ID。

### 7.3 上下文继承

Task Context 可以向 Pipeline Stage、Class 和 Method 传递。

下层产生诊断时，Adapter 负责补齐可确定的上下文。

不允许将上下文继承误认为诊断来源。

---

## 8. Diagnostic Location

### 8.1 位置模型

```rust
pub struct DiagnosticLocation {
    pub class_name: Option<String>,
    pub method_name: Option<String>,
    pub method_descriptor: Option<String>,
    pub bytecode_offset: Option<u32>,
    pub source_span: Option<SourceSpan>,
    pub line: Option<u32>,
    pub column: Option<u32>,
}
```

### 8.2 SourceSpan

```rust
pub struct SourceSpan {
    pub start_offset: u64,
    pub end_offset: u64,
    pub start_line: u32,
    pub start_column: u32,
    pub end_line: u32,
    pub end_column: u32,
}
```

### 8.3 定位规则

1. Class 解析诊断优先提供 Class 结构位置或 Byte Offset。
2. JVM 语义诊断优先提供 Method 和 Bytecode Offset。
3. IR 诊断可提供 Basic Block、IR Instruction 和 Bytecode Offset。
4. Source Recovery 诊断可以提供 Method、Statement 或 Expression 位置。
5. Source Generation 诊断优先关联 AST Node 和 Generated Source Span。
6. 如果无法确定精确位置，应明确缺失，不得虚构行号。

### 8.4 Source Map Integration

WF-107 管理 Source Map Artifact。

Diagnostics 通过 Artifact Reference 获取 Source Map，不复制其完整内容。

定位转换：

```text
Diagnostic
    ↓
Bytecode Offset / IR Instruction
    ↓
AST Node
    ↓
Source Map
    ↓
Generated Source Span
```

如果 Source Map 不存在或映射不完整，诊断仍然有效，但 Location 精度必须反映实际情况。

---

## 9. Diagnostic Evidence

### 9.1 证据模型

```rust
pub struct DiagnosticEvidence {
    pub evidence_type: EvidenceType,
    pub description: String,
    pub reference: Option<String>,
}
```

```rust
pub enum EvidenceType {
    BytecodeOffset,
    ClassAttribute,
    ConstantPoolEntry,
    FrameState,
    ControlFlowEdge,
    IrInstruction,
    SsaValue,
    TypeInference,
    AstNode,
    SourceSpan,
    ArtifactReference,
    ValidationRule,
}
```

### 9.2 证据原则

- Evidence 应能解释诊断产生原因。
- 不将整个 IR、CFG 或 AST 序列化到 Diagnostic Metadata。
- 大型证据内容通过 Artifact Reference 关联。
- 证据必须区分直接观察和推断结论。
- 不支持的证据不能伪装为确定事实。

### 9.3 Evidence Confidence

可增加：

```rust
pub enum EvidenceConfidence {
    Certain,
    High,
    Medium,
    Low,
    Unknown,
}
```

置信度用于解释诊断依据，不替代 Diagnostic Severity。

---

## 10. Diagnostic Status 与去重

### 10.1 状态

```rust
pub enum DiagnosticStatus {
    Active,
    Resolved,
    Suppressed,
}
```

### 10.2 去重策略

去重必须谨慎。

不能只使用 Diagnostic Code 去重，因为同一个 Method 中可能在多个 Bytecode Offset 产生相同类型问题。

推荐使用：

```text
Diagnostic Fingerprint =
    Code
  + Task ID
  + Class Identity
  + Method Identity
  + Stage Identity
  + Location
  + Relevant Evidence Identity
```

Fingerprint 用于识别可能重复的诊断，不应取代 Diagnostic ID。

### 10.3 去重边界

- 同一个事件在多个 Adapter 重复传递时应避免重复入库。
- 不同 Method 的同 Code 诊断不得合并。
- 不同 Bytecode Offset 的独立问题不得自动合并。
- 历史 Task 与新 Task 的诊断默认独立。
- 诊断聚合不等于诊断删除。

---

## 11. Diagnostic Code Registry

### 11.1 Registry 定义

```rust
pub struct DiagnosticCodeDefinition {
    pub code: DiagnosticCode,
    pub category: DiagnosticCategory,
    pub default_severity: DiagnosticSeverity,
    pub title: String,
    pub description: String,
    pub rule_version: String,
}
```

### 11.2 Registry 职责

- 统一 Code 定义。
- 防止 Code 冲突。
- 提供默认 Severity。
- 维护 Category。
- 支持规则版本。
- 提供用户可读说明。

### 11.3 Code 命名规则

推荐：

```text
{DOMAIN}-{SUBDOMAIN}-{IDENTIFIER}
```

例如：

```text
CLASS-PARSER-001
JVM-FRAME-001
CFG-BUILD-001
IR-LIFT-001
SRC-RECOVERY-001
ARTIFACT-PUBLISH-001
```

正式 Code 一经发布，不得随意重新赋予其他语义。

---

## 12. Diagnostic Repository

### 12.1 Repository Contract

```rust
pub trait DiagnosticRepository: Send + Sync {
    fn insert_batch(
        &self,
        diagnostics: &[Diagnostic],
    ) -> Result<(), RepositoryError>;

    fn find_by_id(
        &self,
        id: &DiagnosticId,
    ) -> Result<Option<Diagnostic>, RepositoryError>;

    fn query(
        &self,
        query: DiagnosticQuery,
    ) -> Result<DiagnosticPage, RepositoryError>;

    fn update_status(
        &self,
        id: &DiagnosticId,
        status: DiagnosticStatus,
        expected_version: u64,
    ) -> Result<(), RepositoryError>;

    fn count(
        &self,
        filter: DiagnosticFilter,
    ) -> Result<DiagnosticCounts, RepositoryError>;
}
```

### 12.2 SQLite 表结构

#### `diagnostics`

| 字段 | 类型 | 说明 |
|---|---|---|
| id | TEXT | Diagnostic ID |
| code | TEXT | Diagnostic Code |
| category | TEXT | Category |
| severity | TEXT | Severity |
| title | TEXT | 标题 |
| message | TEXT | 消息 |
| source | TEXT | 来源 |
| context_json | TEXT | 上下文 |
| location_json | TEXT | 定位 |
| evidence_json | TEXT | 证据 |
| fingerprint | TEXT | 去重指纹 |
| status | TEXT | 状态 |
| component_version | TEXT | 组件版本 |
| rule_version | TEXT | 规则版本 |
| created_at | TEXT | 创建时间 |
| version | INTEGER | 乐观锁版本 |

#### 索引

- `(code, created_at)`。
- `(severity, created_at)`。
- `(category, created_at)`。
- `(status, created_at)`。
- `(context_json)` 不建议直接作为高频复合查询索引。
- 对高频 Task、Class、Method 查询，应使用独立关联表和对应索引。

### 12.3 Diagnostic Context Association

增加 `diagnostic_links`：

| 字段 | 类型 | 说明 |
|---|---|---|
| diagnostic_id | TEXT | Diagnostic ID |
| owner_type | TEXT | Task/Class/Method/Stage/Result/Artifact |
| owner_id | TEXT | Owner ID |
| relation_type | TEXT | 关联类型 |
| created_at | TEXT | 创建时间 |

主键建议：

`(diagnostic_id, owner_type, owner_id, relation_type)`

采用关联表，避免将复杂上下文查询完全依赖 JSON 字段。

---

## 13. Diagnostic Aggregation

### 13.1 聚合目标

支持：

- Task 诊断统计。
- Class 诊断统计。
- Method 诊断统计。
- Pipeline Stage 诊断统计。
- Category 统计。
- Severity 统计。
- Diagnostic Code 统计。
- Active/Resolved/Suppressed 统计。

### 13.2 统计模型

```rust
pub struct DiagnosticCounts {
    pub trace: u64,
    pub info: u64,
    pub warning: u64,
    pub error: u64,
    pub fatal: u64,
    pub total: u64,
}
```

### 13.3 聚合原则

- Task 级统计可以包含所有子对象诊断。
- Class 级统计只包含该 Class 及其下属 Method 诊断。
- Method 级统计不包含同 Class 其他 Method 诊断。
- 同一 Diagnostic 通过多个关联关系出现时，统计必须按 Diagnostic ID 去重。
- 不得通过简单累加关联记录数量产生重复计数。

---

## 14. Diagnostic Query

### 14.1 查询条件

```rust
pub struct DiagnosticQuery {
    pub task_id: Option<TaskId>,
    pub class_id: Option<ClassId>,
    pub method_id: Option<MethodId>,
    pub stage_id: Option<StageId>,
    pub artifact_id: Option<ArtifactId>,
    pub categories: Vec<DiagnosticCategory>,
    pub severities: Vec<DiagnosticSeverity>,
    pub statuses: Vec<DiagnosticStatus>,
    pub codes: Vec<DiagnosticCode>,
    pub pagination: Pagination,
    pub sort: DiagnosticSort,
}
```

### 14.2 查询能力

- 按 Task 查询。
- 按 Class 查询。
- 按 Method 查询。
- 按 Stage 查询。
- 按 Category 查询。
- 按 Severity 查询。
- 按 Code 查询。
- 按 Status 查询。
- 按时间范围查询。
- 多条件组合查询。

### 14.3 分页约束

复用 WF-102 的分页契约。

- 默认 Page Size：50。
- 最大 Page Size：200。
- 排序字段使用白名单。
- 默认按创建时间倒序。
- 必须增加 Diagnostic ID 作为稳定排序条件。

---

## 15. Diagnostic Application Service

### 15.1 服务职责

```rust
pub trait DiagnosticsApplicationService: Send + Sync {
    fn ingest(
        &self,
        request: DiagnosticIngestRequest,
    ) -> Result<DiagnosticIngestResult, ApplicationError>;

    fn get(
        &self,
        id: &DiagnosticId,
    ) -> Result<Option<Diagnostic>, ApplicationError>;

    fn query(
        &self,
        query: DiagnosticQuery,
    ) -> Result<DiagnosticPage, ApplicationError>;

    fn count(
        &self,
        filter: DiagnosticFilter,
    ) -> Result<DiagnosticCounts, ApplicationError>;

    fn update_status(
        &self,
        request: UpdateDiagnosticStatusRequest,
    ) -> Result<(), ApplicationError>;

    fn export(
        &self,
        request: DiagnosticExportRequest,
    ) -> Result<ArtifactReference, ApplicationError>;
}
```

### 15.2 Ingest 流程

```mermaid
sequenceDiagram
    participant E as Engine
    participant A as Diagnostic Adapter
    participant N as Normalizer
    participant S as Diagnostics Service
    participant R as Repository
    participant D as SQLite

    E->>A: Engine Diagnostic
    A->>N: Convert
    N->>N: Validate and Normalize
    N->>S: Diagnostic Batch
    S->>S: Build Fingerprint
    S->>R: Insert Batch
    R->>D: Persist
    D-->>R: Commit
    R-->>S: Result
    S-->>E: Ingest Result
```

### 15.3 批量写入

Engine 可能在大量 Class 或 Method 中产生诊断。

必须支持批量持久化，避免每条诊断单独开启 SQLite 事务。

### 15.4 持久化失败

诊断写入失败时：

- 不得静默丢弃。
- 必须产生 Application Diagnostic 或 Logging Error。
- 在可恢复条件下允许重试。
- 不得无限制缓存诊断。
- 诊断持久化失败不得覆盖原始 Engine Failure。

---

## 16. Logging Integration

### 16.1 Diagnostic 与 Log 的区别

| 维度 | Diagnostic | Log |
|---|---|---|
| 目的 | 描述问题和结果风险 | 记录运行事件 |
| 身份 | 稳定 ID | 日志事件标识 |
| 持久化 | SQLite | 日志文件 |
| 查询 | 领域条件查询 | 文本和结构化日志查询 |
| 生命周期 | 与 Result 关联 | 按日志保留策略 |
| 用户展示 | 可操作问题 | 运行观察信息 |

### 16.2 双向关联

Diagnostic 可以引用：

- Correlation ID。
- Trace ID。
- Log Event Reference。

Log 不应复制完整 Diagnostic Evidence。

---

## 17. Artifact Integration

### 17.1 诊断报告

Diagnostics 可以导出：

- JSON。
- JSON Lines。
- 人类可读文本。

导出的 Diagnostic Report 作为 Artifact 管理。

### 17.2 Diagnostic Export Model

```rust
pub struct DiagnosticExportRequest {
    pub task_id: TaskId,
    pub format: DiagnosticExportFormat,
    pub filter: DiagnosticFilter,
}

pub enum DiagnosticExportFormat {
    Json,
    JsonLines,
    Text,
}
```

### 17.3 导出要求

- 必须记录导出条件。
- 必须记录报告版本。
- 必须保留原始 Diagnostic Code。
- 不得将内部文件系统路径暴露给用户。
- 大量诊断采用流式序列化。
- 导出结果经 WF-107 Artifact Service 发布。

---

## 18. Rust Crate 与模块建议

在现有 Workspace 和 Crate 边界基础上扩展，不得为每个模块机械创建独立 Crate。

建议模块：

```text
application/
└── src/
    ├── diagnostics/
    │   ├── domain/
    │   │   ├── diagnostic.rs
    │   │   ├── diagnostic_code.rs
    │   │   ├── severity.rs
    │   │   ├── category.rs
    │   │   ├── location.rs
    │   │   └── evidence.rs
    │   ├── application/
    │   │   ├── service.rs
    │   │   ├── ingest.rs
    │   │   ├── query.rs
    │   │   ├── aggregation.rs
    │   │   └── export.rs
    │   ├── ports/
    │   │   └── diagnostic_repository.rs
    │   └── adapters/
    │       ├── class_parser.rs
    │       ├── jvm_semantic.rs
    │       ├── ir_analysis.rs
    │       ├── source_recovery.rs
    │       └── artifact.rs
    └── ...
```

具体路径以 JRX-TECH-002 和 JRX-TECH-003 的既定 Crate 边界为准。

---

## 19. 测试方案

### 19.1 Unit Tests

- Diagnostic Domain。
- Diagnostic Code Registry。
- Severity Mapping。
- Category Mapping。
- Context Mapping。
- Location Mapping。
- Evidence Mapping。
- Fingerprint。
- Status Transition。

### 19.2 Repository Tests

- Insert。
- Batch Insert。
- Query。
- Pagination。
- Filtering。
- Count。
- Status Update。
- Optimistic Lock。
- Transaction Rollback。

### 19.3 Integration Tests

- M1 Diagnostic Adapter。
- M2 Diagnostic Adapter。
- M3 Diagnostic Adapter。
- M4 Diagnostic Adapter。
- Pipeline Diagnostic Ingestion。
- Task/Class/Method Association。
- Artifact Diagnostic Export。
- Logging Correlation。

### 19.4 测试矩阵

| 编号 | 测试场景 | 验收标准 |
|---|---|---|
| DIA-001 | Diagnostic 创建 | Domain 数据正确 |
| DIA-002 | Code Registry | Code 唯一且稳定 |
| DIA-003 | Severity Mapping | 映射正确 |
| DIA-004 | Engine Adapter | 原始语义保留 |
| DIA-005 | Context Association | 关联准确 |
| DIA-006 | Location Mapping | 不产生虚假位置 |
| DIA-007 | Evidence Mapping | 证据可追溯 |
| DIA-008 | Fingerprint | 重复事件识别准确 |
| DIA-009 | Batch Ingestion | 批量写入正确 |
| DIA-010 | Repository Query | 条件过滤正确 |
| DIA-011 | Pagination | 稳定分页 |
| DIA-012 | Aggregation | 不重复计数 |
| DIA-013 | Status Update | 状态更新正确 |
| DIA-014 | SQLite Failure | 不静默丢弃 |
| DIA-015 | Diagnostic Export | 格式正确 |
| DIA-016 | Artifact Integration | 导出报告可读取 |
| DIA-017 | Logging Correlation | 关联标识正确 |
| DIA-018 | Large Diagnostic Set | 内存和查询受控 |

---

## 20. 实施任务清单

| 编号 | 任务 | 优先级 |
|---|---|---|
| DIA-T001 | Diagnostic Domain Model | P0 |
| DIA-T002 | Diagnostic Code Registry | P0 |
| DIA-T003 | Severity 与 Category | P0 |
| DIA-T004 | Diagnostic Source | P0 |
| DIA-T005 | Diagnostic Context | P0 |
| DIA-T006 | Diagnostic Location | P0 |
| DIA-T007 | Diagnostic Evidence | P0 |
| DIA-T008 | Fingerprint 与去重 | P1 |
| DIA-T009 | Diagnostic Repository | P0 |
| DIA-T010 | SQLite Migration | P0 |
| DIA-T011 | Diagnostic Adapter | P0 |
| DIA-T012 | Diagnostic Normalizer | P0 |
| DIA-T013 | Diagnostics Application Service | P0 |
| DIA-T014 | Diagnostic Query | P0 |
| DIA-T015 | Diagnostic Aggregation | P0 |
| DIA-T016 | Diagnostic Status Management | P1 |
| DIA-T017 | Logging Integration | P0 |
| DIA-T018 | Artifact Export Integration | P0 |
| DIA-T019 | Diagnostics Integration Tests | P0 |

---

## 21. WF-108 完成标准

- [ ] Diagnostic Domain Model 完成。
- [ ] Diagnostic Code Registry 完成。
- [ ] Category 与 Severity 完成。
- [ ] Diagnostic Source 完成。
- [ ] Diagnostic Context 完成。
- [ ] Diagnostic Location 完成。
- [ ] Diagnostic Evidence 完成。
- [ ] Diagnostic Repository 完成。
- [ ] SQLite Migration 完成。
- [ ] M1–M4 Diagnostic Adapter 完成。
- [ ] Diagnostic Normalizer 完成。
- [ ] Diagnostics Application Service 完成。
- [ ] Diagnostic Query 完成。
- [ ] Diagnostic Aggregation 完成。
- [ ] Task/Class/Method/Stage 关联完成。
- [ ] Logging Integration 完成。
- [ ] Artifact Export Integration 完成。
- [ ] 批量写入测试通过。
- [ ] 诊断查询和分页测试通过。
- [ ] 诊断去重测试通过。
- [ ] 持久化故障测试通过。
- [ ] 大规模诊断数据测试通过。

**核心验收条件：完成一次反编译任务后，系统能够统一保存 M1–M4 产生的诊断，按 Task、Class、Method 和 Pipeline Stage 查询，并能够从诊断定位到相关 Bytecode Offset、IR、AST 或 Generated Source；同时能够将诊断报告导出为 Artifact。**

---

## 22. 下一工作包

下一工作包：

**JRX-M5-WF-109《CLI Integration 实施方案》**

重点实现：

- CLI Command Tree。
- Clap Command Definition。
- ApplicationContext 接入。
- Project Commands。
- Input Commands。
- Decompile Commands。
- Task Commands。
- Result Commands。
- Artifact Commands。
- Diagnostic Commands。
- Configuration Commands。
- JSON Output。
- Human-readable Output。
- Exit Code Policy。
- CLI Error Mapping。
- Progress Reporting。
- Cancellation。
- Agent Skill 调用契约。
- CLI Integration Tests。

继续沿用 M5 原定 12 个工作包，不新增规范系列。