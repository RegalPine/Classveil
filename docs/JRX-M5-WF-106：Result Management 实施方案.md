# JRX-M5-WF-106：Result Management 实施方案

> 顶注（2026-12-01，JRX-TECH-010 ADR-012）：结果发布只写入内存仓库，不再产生 SQLite 结果行；
> 同一会话内可查，跨进程读回不可用。结果模型、状态聚合与一致性规则（全成或全失败）仍有效。

- **项目**：Classveil
- **阶段**：M5 — Application Ready
- **工作包**：WF-106
- **名称**：Result Management
- **版本**：1.0
- **状态**：Implementation Specification
- **前置工作包**：WF-101、WF-102、WF-104、WF-105
- **依据规范**：JRX-TECH-006、JRX-TECH-010、JRX-TECH-011、JRX-TECH-012、JRX-M3-011、JRX-M4-010、JRX-M4-011、JRX-M4-012

---

## 1. 实施目标

建立统一的 Result Management 子系统，管理 Pipeline 执行产生的结构化结果及其查询能力。

完成后必须具备：

1. Result Domain Model。
2. Task Result 与 Pipeline Result 映射。
3. Class Result。
4. Method Result。
5. Result Repository。
6. Result Query。
7. Result Pagination。
8. Result Filtering。
9. Result Diagnostics Association。
10. Result Provenance Association。
11. Result History。
12. Result Aggregation。
13. Result Application Service。
14. Result Lifecycle Management。
15. Result Integration Tests。

### 1.1 核心边界

Result Management 负责：

- 接收 Pipeline 结果。
- 建立业务结果模型。
- 管理结果索引和元数据。
- 建立 Task、Input、Class、Method 之间的关联。
- 管理诊断和来源追踪引用。
- 提供结果查询。
- 提供结果分页和过滤。
- 组织结果历史。

Result Management 不负责：

- 反编译算法。
- Java AST 恢复。
- 源码文本生成。
- 质量评分算法。
- 大型 Artifact 文件的物理存储。
- Desktop 界面展示。

源码、AST、Source Map、IR 等实际内容由 Artifact Storage 管理；Result 只保存其引用和必要的查询元数据。

---

## 2. 总体架构

```mermaid
flowchart TD
    A["Task Runtime"] --> B["Pipeline Result"]
    B --> C["Result Application Service"]
    C --> D["Result Mapper"]
    D --> E["Result Domain"]

    E --> F["Result Aggregator"]
    F --> G["Result Repository"]
    G --> H["SQLite"]

    C --> I["Artifact References"]
    C --> J["Diagnostics Association"]
    C --> K["Provenance Association"]

    L["Desktop / CLI"] --> M["Result Query Service"]
    M --> G
    M --> N["Result DTO"]
```

### 2.1 依赖关系

| 组件 | 依赖 |
|---|---|
| Result Application Service | Task、Pipeline、Artifact Contracts |
| Result Mapper | Pipeline Result Contract |
| Result Domain | 不依赖 Infrastructure |
| Result Repository | Result Domain |
| SQLite Repository | SQLite |
| Result Query Service | Result Repository |
| Result Aggregator | Pipeline Result |
| Diagnostics Association | Diagnostics Contract |
| Provenance Association | Provenance Contract |

### 2.2 架构约束

- Result Domain 不依赖 SQLite。
- Result Domain 不依赖 gpui。
- Result 不保存大型二进制内容。
- Result 不重新计算 Quality Score。
- Result 不修改 Engine 的原始分析结果。
- Result 查询不得隐式触发重新反编译。
- Result 必须保留 Task 和 Pipeline 的执行来源。
- Artifact 删除与 Result 删除必须具有明确的生命周期规则。

---

## 3. Result Domain Model

### 3.1 Result 定义

Result 表示某次反编译任务产生的结构化处理结果。

一个 Task 可以对应多个 Class Result。

一个 Class Result 可以对应多个 Method Result。

一个 Method Result 可以关联多个 Artifact、Diagnostic 和 Provenance Record。

### 3.2 结果层次

```text
Task Result
├── Task Summary
├── Input Summary
├── Class Results
│   ├── Class A Result
│   │   ├── Method A1 Result
│   │   ├── Method A2 Result
│   │   ├── Method A3 Result
│   │   ├── Class Artifacts
│   │   └── Class Diagnostics
│   └── Class B Result
│       ├── Method B1 Result
│       ├── Method B2 Result
│       └── Method B3 Result
├── Result Summary
└── Execution Metadata
```

### 3.3 Result ID

```rust
pub struct ResultId(pub String);

pub struct ClassResultId(pub String);

pub struct MethodResultId(pub String);
```

要求：

- ID 全局唯一。
- 不使用数据库自增 ID 作为公共 ID。
- Result ID 与 Task ID 不得混用。
- 同一 Task 下不同 Class Result 必须具有独立身份。
- Method Result 必须能够追溯到所属 Class Result。

### 3.4 TaskResult

```rust
pub struct TaskResult {
    pub id: ResultId,
    pub task_id: TaskId,
    pub input_snapshot_id: InputSnapshotId,
    pub status: ResultStatus,
    pub summary: ResultSummary,
    pub class_results: Vec<ClassResultSummary>,
    pub diagnostics_summary: DiagnosticsSummary,
    pub created_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
    pub version: u64,
}
```

TaskResult 是结果聚合根，不应在内存中无条件装载所有 Method 详细结果。

### 3.5 ResultStatus

```rust
pub enum ResultStatus {
    Complete,
    CompleteWithWarnings,
    Partial,
    Failed,
    Cancelled,
    ResourceLimited,
}
```

结果状态来自 Task/Pipeline 的最终执行状态映射，不允许 Result 层自行推断。

---

## 4. Class Result

### 4.1 ClassResult 定义

ClassResult 表示单个 Class 的反编译结果。

```rust
pub struct ClassResult {
    pub id: ClassResultId,
    pub task_result_id: ResultId,
    pub class_id: ClassId,
    pub class_name: Option<String>,
    pub package_name: Option<String>,
    pub status: ClassResultStatus,
    pub method_summary: MethodSummary,
    pub artifact_refs: Vec<ArtifactReference>,
    pub diagnostics_summary: DiagnosticsSummary,
    pub quality_summary: Option<QualitySummary>,
}
```

### 4.2 ClassResultStatus

```rust
pub enum ClassResultStatus {
    Complete,
    CompleteWithWarnings,
    Partial,
    Unsupported,
    Failed,
    Skipped,
}
```

### 4.3 Class Metadata

允许保存：

- Binary Class Name。
- Package Name。
- Super Class。
- Interfaces。
- Class Version。
- Access Flags。
- Field Count。
- Method Count。
- Inner Class Metadata。
- Source File Metadata（若存在）。

这些信息来自 M1 Class Model，不由 Result 层重新解析。

### 4.4 Class Result 查询

支持：

- 按 Class Name 查询。
- 按 Package 查询。
- 按状态查询。
- 按 Task 查询。
- 按 Artifact 类型查询。
- 按 Quality Status 查询。

---

## 5. Method Result

### 5.1 MethodResult 定义

```rust
pub struct MethodResult {
    pub id: MethodResultId,
    pub class_result_id: ClassResultId,
    pub method_id: MethodId,
    pub method_name: String,
    pub descriptor: String,
    pub status: MethodResultStatus,
    pub artifact_refs: Vec<ArtifactReference>,
    pub diagnostics_summary: DiagnosticsSummary,
    pub quality_summary: Option<QualitySummary>,
}
```

### 5.2 MethodResultStatus

```rust
pub enum MethodResultStatus {
    Complete,
    CompleteWithWarnings,
    Partial,
    Unsupported,
    Failed,
    Skipped,
}
```

### 5.3 Method Identity

Method 必须通过稳定的结构化身份标识。

不能只使用方法名，因为 Java 中存在方法重载。

建议使用：

```rust
pub struct MethodIdentity {
    pub class_name: String,
    pub method_name: String,
    pub descriptor: String,
}
```

Descriptor 必须保留 JVM 原始方法描述符。

### 5.4 Method Result 详细内容

MethodResult 保存查询所需元数据。

大型内容通过 ArtifactReference 获取：

- Method IR。
- SSA。
- Java Semantic Model。
- Java AST。
- Generated Source。
- Source Map。
- Quality Report。

是否保留中间 Artifact 由 Pipeline 配置和 Artifact Policy 决定。

---

## 6. Pipeline Result Mapping

### 6.1 设计目标

将 WF-104 的 PipelineResult 转换为 Result Domain Model。

### 6.2 ResultMapper

```rust
pub trait ResultMapper: Send + Sync {
    fn map(
        &self,
        pipeline_result: &PipelineResult,
    ) -> Result<TaskResultSnapshot, ResultMappingError>;
}
```

### 6.3 映射关系

| Pipeline 数据 | Result 数据 |
|---|---|
| Pipeline Task ID | Task ID |
| Pipeline Status | Result Status |
| Class Pipeline Result | Class Result |
| Method Pipeline Result | Method Result |
| Artifact References | Artifact References |
| Diagnostics | Diagnostic Associations |
| Provenance | Provenance Associations |
| Quality Assessment | Quality Summary |
| Execution Metrics | Execution Summary |

### 6.4 映射原则

- 不丢失 Unsupported 状态。
- 不将 Partial 自动提升为 Complete。
- 不重新计算质量分数。
- 不复制大型 Artifact 内容。
- 不丢失 Class 和 Method 身份。
- 保留 Pipeline Version。
- 保留 Engine Version。
- 保留输入快照标识。

### 6.5 映射失败

Result Mapping 失败时：

1. 保留 Pipeline 原始结果。
2. 记录 Result Mapping Diagnostic。
3. 不生成虚假的完整 Result。
4. 允许后续通过安全重试完成结果映射。
5. 不重复执行已经成功完成的 Engine 分析。

---

## 7. Result Aggregation

### 7.1 聚合目标

将 Class 和 Method 结果汇总为 TaskResult。

### 7.2 聚合规则

| Class 状态 | Task Result 影响 |
|---|---|
| 全部 Complete | 可为 Complete |
| 存在 Warning | 至少 CompleteWithWarnings |
| 存在 Partial | 至少 Partial |
| 存在 Unsupported | 根据任务整体完成情况决定 Partial 或 CompleteWithWarnings，并保留 Unsupported 明细 |
| 存在 Failed | 必须反映失败，不得隐藏 |
| 全部 Failed | Failed |
| 用户取消 | Cancelled |
| 全局资源限制 | ResourceLimited |

状态聚合必须同时考虑 Task 终态和各 Class 结果，不能只根据成功数量计算。

### 7.3 Aggregation Result

```rust
pub struct ResultAggregation {
    pub total_classes: u64,
    pub completed_classes: u64,
    pub partial_classes: u64,
    pub unsupported_classes: u64,
    pub failed_classes: u64,
    pub skipped_classes: u64,
    pub total_methods: u64,
    pub completed_methods: u64,
    pub partial_methods: u64,
    pub unsupported_methods: u64,
    pub failed_methods: u64,
}
```

### 7.4 统计约束

- Class 和 Method 统计分别计算。
- Method 数量不得代替 Class 数量。
- Skipped 不计为成功。
- Unsupported 不计为成功恢复。
- 不允许因某些 Method 成功而掩盖其他 Method 失败。

---

## 8. Result Repository

### 8.1 Repository Contract

```rust
pub trait ResultRepository: Send + Sync {
    fn save(
        &self,
        result: &TaskResultSnapshot,
    ) -> Result<(), ResultRepositoryError>;

    fn find_task_result(
        &self,
        task_id: &TaskId,
    ) -> Result<Option<TaskResult>, ResultRepositoryError>;

    fn find_class_result(
        &self,
        id: &ClassResultId,
    ) -> Result<Option<ClassResult>, ResultRepositoryError>;

    fn find_method_result(
        &self,
        id: &MethodResultId,
    ) -> Result<Option<MethodResult>, ResultRepositoryError>;
}
```

### 8.2 Query Interface

```rust
pub trait ResultQueryRepository: Send + Sync {
    fn search(
        &self,
        query: ResultQuery,
    ) -> Result<ResultPage, ResultRepositoryError>;

    fn list_classes(
        &self,
        query: ClassResultQuery,
    ) -> Result<ClassResultPage, ResultRepositoryError>;

    fn list_methods(
        &self,
        query: MethodResultQuery,
    ) -> Result<MethodResultPage, ResultRepositoryError>;
}
```

### 8.3 Repository 约束

- Repository 只管理结果元数据。
- 不直接读取大型 Artifact 文件。
- 不依赖 Desktop UI。
- 查询必须支持分页。
- 查询条件必须参数化。
- 排序字段必须使用白名单。
- 所有查询必须具有稳定排序规则。

---

## 9. SQLite 数据结构

### 9.1 `task_results`

| 字段 | 类型 | 说明 |
|---|---|---|
| id | TEXT | Result ID |
| task_id | TEXT | Task ID |
| input_snapshot_id | TEXT | 输入快照 |
| status | TEXT | 结果状态 |
| summary_json | TEXT | 聚合摘要 |
| diagnostics_summary_json | TEXT | 诊断摘要 |
| pipeline_version | TEXT | Pipeline 版本 |
| engine_version | TEXT | Engine 版本 |
| created_at | TEXT | 创建时间 |
| completed_at | TEXT | 完成时间 |
| version | INTEGER | 乐观锁版本 |

约束：

- `task_id` 唯一。
- TaskResult 必须关联有效 Task。
- Task 删除不得级联删除仍被引用的 Artifact。

### 9.2 `class_results`

| 字段 | 类型 | 说明 |
|---|---|---|
| id | TEXT | Class Result ID |
| task_result_id | TEXT | Task Result ID |
| class_id | TEXT | Class ID |
| class_name | TEXT | Binary Class Name |
| package_name | TEXT | Package |
| status | TEXT | 状态 |
| summary_json | TEXT | 摘要 |
| created_at | TEXT | 创建时间 |

建议建立：

- `(task_result_id, class_name)`。
- `(task_result_id, status)`。
- `(package_name)`。

### 9.3 `method_results`

| 字段 | 类型 | 说明 |
|---|---|---|
| id | TEXT | Method Result ID |
| class_result_id | TEXT | Class Result ID |
| method_id | TEXT | Method ID |
| method_name | TEXT | 方法名 |
| descriptor | TEXT | JVM Descriptor |
| status | TEXT | 状态 |
| summary_json | TEXT | 摘要 |

建议建立：

- `(class_result_id, method_name)`。
- `(class_result_id, descriptor)`。
- `(class_result_id, status)`。

### 9.4 `result_artifacts`

| 字段 | 类型 | 说明 |
|---|---|---|
| id | TEXT | Association ID |
| result_id | TEXT | Result ID |
| owner_type | TEXT | Task/Class/Method |
| owner_id | TEXT | 所属结果 ID |
| artifact_id | TEXT | Artifact ID |
| artifact_role | TEXT | Artifact 角色 |
| created_at | TEXT | 创建时间 |

### 9.5 `result_diagnostics`

| 字段 | 类型 | 说明 |
|---|---|---|
| id | TEXT | Association ID |
| result_id | TEXT | Result ID |
| owner_type | TEXT | Task/Class/Method |
| owner_id | TEXT | 所属结果 ID |
| diagnostic_id | TEXT | Diagnostic ID |
| sequence | INTEGER | 关联顺序 |

### 9.6 `result_provenance`

| 字段 | 类型 | 说明 |
|---|---|---|
| id | TEXT | Association ID |
| result_id | TEXT | Result ID |
| owner_type | TEXT | Task/Class/Method |
| owner_id | TEXT | 所属结果 ID |
| provenance_id | TEXT | Provenance ID |
| artifact_id | TEXT | 关联 Artifact |

### 9.7 数据库设计要求

- 表结构使用版本化 Migration。
- 关联字段建立必要索引。
- 结果查询避免无必要的多表全量加载。
- 大型 JSON 结果不得无限制写入 SQLite。
- 结果与 Artifact 的一致性通过 Application 层协调。

---

## 10. Result Query

### 10.1 查询能力

支持：

- 按 Task ID 查询。
- 按 Result ID 查询。
- 按 Class Name 查询。
- 按 Package 查询。
- 按 Method Name 查询。
- 按 JVM Descriptor 查询。
- 按 Result Status 查询。
- 按 Artifact Role 查询。
- 按 Diagnostic Severity 查询。
- 按时间范围查询。

### 10.2 ResultQuery

```rust
pub struct ResultQuery {
    pub task_id: Option<TaskId>,
    pub status: Option<ResultStatus>,
    pub created_after: Option<DateTime<Utc>>,
    pub created_before: Option<DateTime<Utc>>,
    pub page: PageRequest,
}
```

### 10.3 ClassResultQuery

```rust
pub struct ClassResultQuery {
    pub task_result_id: ResultId,
    pub class_name: Option<String>,
    pub package_name: Option<String>,
    pub status: Option<ClassResultStatus>,
    pub page: PageRequest,
}
```

### 10.4 MethodResultQuery

```rust
pub struct MethodResultQuery {
    pub class_result_id: ClassResultId,
    pub method_name: Option<String>,
    pub descriptor: Option<String>,
    pub status: Option<MethodResultStatus>,
    pub page: PageRequest,
}
```

### 10.5 查询安全

- 禁止直接拼接 SQL 条件。
- 排序字段采用白名单。
- 分页大小设置上限。
- 模糊查询必须控制扫描范围。
- 不允许默认返回所有 AST 或 Source Map 内容。

---

## 11. Pagination

### 11.1 统一分页模型

```rust
pub struct PageRequest {
    pub page: u64,
    pub page_size: u64,
    pub sort: Option<SortSpec>,
}

pub struct PageResult<T> {
    pub items: Vec<T>,
    pub total: u64,
    pub page: u64,
    pub page_size: u64,
}
```

### 11.2 规则

- 页码从 1 开始。
- 默认 page_size 为 50。
- 最大 page_size 为 200。
- 排序必须追加唯一 ID 作为稳定排序键。
- 对大规模结果集优先考虑基于游标的分页扩展。
- V1 先实现 SQLite 可承受范围内的偏移分页。

---

## 12. Diagnostics Association

### 12.1 关联目标

Result 必须支持诊断关联到：

- Task Result。
- Class Result。
- Method Result。

### 12.2 Diagnostic Summary

```rust
pub struct DiagnosticsSummary {
    pub total: u64,
    pub errors: u64,
    pub warnings: u64,
    pub infos: u64,
    pub unsupported: u64,
}
```

### 12.3 关联原则

- Diagnostic 本体由统一 Diagnostics 子系统管理。
- Result 只建立引用和归属关系。
- 不复制完整 Diagnostic 内容。
- 诊断查询按需要批量加载。
- 不允许丢失原始 Stage ID 和 Bytecode Offset。

---

## 13. Provenance Association

### 13.1 目标

建立 Result 与源码来源追踪数据之间的关联。

### 13.2 关联链

```text
Task Result
    ↓
Class Result
    ↓
Method Result
    ↓
Generated Source Artifact
    ↓
Source Map Artifact
    ↓
AST Node
    ↓
IR / SSA
    ↓
Bytecode Offset
```

### 13.3 设计约束

- Result 不重新生成 Source Map。
- Source Map 内容保存在 Artifact Storage。
- Result 保存 Provenance Reference。
- 查询必须能够从 Method Result 定位到 Source Map。
- Provenance 不完整时必须显示明确状态。

---

## 14. Result History

### 14.1 历史记录目标

同一个输入可能在不同配置、Engine Version 或 Pipeline Version 下被多次反编译。

Result History 必须保留不同执行产生的结果。

### 14.2 历史维度

- Task。
- Input Snapshot。
- Pipeline Version。
- Engine Version。
- Configuration Fingerprint。
- 创建时间。
- 结果状态。

### 14.3 结果覆盖策略

禁止默认使用新结果覆盖旧结果。

每次独立 Task 都创建独立 Result。

如果用户主动删除历史结果，必须通过明确的生命周期操作执行，并检查 Artifact 是否被其他 Result 引用。

---

## 15. Result Application Service

### 15.1 职责

- 接收 Pipeline Result。
- 映射 Result Domain Model。
- 保存结果元数据。
- 关联 Artifact。
- 关联 Diagnostics。
- 关联 Provenance。
- 提供查询服务。
- 提供分页服务。
- 管理 Result 生命周期。

### 15.2 接口

```rust
pub trait ResultApplicationService: Send + Sync {
    fn persist_pipeline_result(
        &self,
        request: PersistPipelineResultRequest,
    ) -> Result<ResultId, ApplicationError>;

    fn get_task_result(
        &self,
        task_id: &TaskId,
    ) -> Result<Option<TaskResult>, ApplicationError>;

    fn get_class_result(
        &self,
        id: &ClassResultId,
    ) -> Result<Option<ClassResult>, ApplicationError>;

    fn get_method_result(
        &self,
        id: &MethodResultId,
    ) -> Result<Option<MethodResult>, ApplicationError>;

    fn search(
        &self,
        query: ResultQuery,
    ) -> Result<ResultPage, ApplicationError>;
}
```

### 15.3 PersistPipelineResultRequest

```rust
pub struct PersistPipelineResultRequest {
    pub task_id: TaskId,
    pub pipeline_result: PipelineResult,
    pub publication_id: PublicationId,
}
```

Publication ID 用于识别一次结果发布操作，保证重试幂等。

---

## 16. 结果持久化一致性

### 16.1 问题

Pipeline 完成后可能出现：

- Artifact 已发布，但 Result 写入失败。
- Result 已写入，但 Artifact 不存在。
- Diagnostic 关联失败。
- Provenance 关联失败。

### 16.2 处理策略

使用 Application 层协调，不假设 SQLite 与文件系统存在跨资源原子事务。

```mermaid
sequenceDiagram
    participant P as Pipeline
    participant A as Artifact Service
    participant R as Result Service
    participant DB as SQLite

    P->>A: Publish Artifacts
    A-->>P: Published References
    P->>R: Persist Pipeline Result
    R->>DB: Begin Transaction
    R->>DB: Save Result Metadata
    R->>DB: Save Associations
    R->>DB: Commit
    DB-->>R: Committed
    R-->>P: Result ID
```

### 16.3 补偿策略

- Artifact 发布成功、Result 保存失败：保留 Artifact，记录待完成 Result Publication。
- Result 关联失败：通过 Publication ID 幂等重试。
- Artifact 缺失：标记关联异常，不允许展示为有效文件。
- 不能因为 Result 写入失败而删除可能仍被其他结果引用的 Artifact。

具体 Artifact 发布与清理策略由 WF-107 负责。

---

## 17. Result DTO

### 17.1 Application DTO

Desktop 和 CLI 不直接消费数据库 Entity。

统一提供：

- TaskResultDTO。
- ClassResultDTO。
- MethodResultDTO。
- ResultSummaryDTO。
- DiagnosticsSummaryDTO。
- QualitySummaryDTO。
- ArtifactReferenceDTO。

### 17.2 DTO 约束

- 不暴露 SQLite 内部结构。
- 不暴露 Engine 内部复杂对象。
- 不传递大型 IR/AST。
- 大型内容通过 Artifact Service 读取。
- 版本升级时保持 DTO 兼容策略。

---

## 18. 测试方案

### 18.1 Unit Tests

- Result Domain。
- Class Result。
- Method Result。
- Result Status。
- Result Aggregation。
- Result Mapper。
- Diagnostics Association。
- Provenance Association。

### 18.2 Repository Tests

- Task Result CRUD。
- Class Result 查询。
- Method Result 查询。
- 分页。
- 排序。
- 过滤。
- 事务一致性。
- 乐观锁。
- 索引有效性。

### 18.3 Integration Tests

- Pipeline Result → Task Result。
- Pipeline Result → Class Result。
- Pipeline Result → Method Result。
- Artifact Association。
- Diagnostic Association。
- Provenance Association。
- Result History。
- Result Publication Retry。

### 18.4 Failure Injection Tests

模拟：

- Pipeline Result 映射失败。
- SQLite 写入失败。
- Artifact 引用失效。
- Diagnostic 关联失败。
- Provenance 关联失败。
- 重复 Publication。
- 多次并发写入。
- 查询期间 Result 更新。

### 18.5 测试矩阵

| 编号 | 场景 | 验收标准 |
|---|---|---|
| RES-001 | Task Result 保存 | 数据完整 |
| RES-002 | Class Result 保存 | 关联正确 |
| RES-003 | Method Result 保存 | 身份唯一 |
| RES-004 | Pipeline Result Mapping | 状态正确 |
| RES-005 | Result Aggregation | 不掩盖失败 |
| RES-006 | Artifact Association | 引用有效 |
| RES-007 | Diagnostics Association | 归属正确 |
| RES-008 | Provenance Association | 可追踪 |
| RES-009 | Result Pagination | 分页正确 |
| RES-010 | Result Filtering | 过滤正确 |
| RES-011 | Result History | 历史不覆盖 |
| RES-012 | Publication Retry | 幂等 |
| RES-013 | Partial Result | 保留部分结果 |
| RES-014 | Unsupported Result | 状态不误判 |
| RES-015 | SQLite Failure | 无虚假成功 |
| RES-016 | Large Archive | 查询性能可接受 |
| RES-017 | Result Deletion | 引用安全 |

---

## 19. 实施任务清单

| 编号 | 任务 | 优先级 |
|---|---|---|
| RES-T001 | 建立 Result Domain Model | P0 |
| RES-T002 | 建立 TaskResult | P0 |
| RES-T003 | 建立 ClassResult | P0 |
| RES-T004 | 建立 MethodResult | P0 |
| RES-T005 | 建立 Result Status | P0 |
| RES-T006 | 实现 Result Mapper | P0 |
| RES-T007 | 实现 Result Aggregator | P0 |
| RES-T008 | 实现 Result Repository | P0 |
| RES-T009 | 建立 SQLite Migration | P0 |
| RES-T010 | 实现 Result Query | P0 |
| RES-T011 | 实现 Pagination | P0 |
| RES-T012 | 实现 Filtering | P0 |
| RES-T013 | 实现 Diagnostics Association | P0 |
| RES-T014 | 实现 Provenance Association | P0 |
| RES-T015 | 实现 Result History | P1 |
| RES-T016 | 实现 Result Application Service | P0 |
| RES-T017 | 实现 Publication 幂等机制 | P0 |
| RES-T018 | 实现 Artifact Reference 校验 | P0 |
| RES-T019 | 实现 Result DTO | P0 |
| RES-T020 | 完成 Result Integration Tests | P0 |

---

## 20. WF-106 完成标准

- [ ] Result Domain Model 完成。
- [ ] Task Result 完成。
- [ ] Class Result 完成。
- [ ] Method Result 完成。
- [ ] Pipeline Result Mapping 完成。
- [ ] Result Aggregation 完成。
- [ ] Result Repository 完成。
- [ ] SQLite Migration 完成。
- [ ] Result Query 完成。
- [ ] Pagination 完成。
- [ ] Filtering 完成。
- [ ] Diagnostics Association 完成。
- [ ] Provenance Association 完成。
- [ ] Result History 完成。
- [ ] Result Application Service 完成。
- [ ] Publication 幂等机制完成。
- [ ] Artifact Reference 校验完成。
- [ ] DTO 完成。
- [ ] 查询和分页测试通过。
- [ ] 结果发布失败恢复测试通过。
- [ ] 历史结果不覆盖测试通过。

**核心验收条件：一次反编译任务完成后，能够查询 Task Result、Class Result 和 Method Result，准确查看每个结果的状态，并从结果定位到对应源码、诊断、质量报告和来源追踪 Artifact。**

---

## 21. 下一工作包

下一工作包：

**JRX-M5-WF-107《Artifact Integration 实施方案》**

重点实现：

- Artifact Domain Model。
- Artifact Metadata。
- Artifact Type 与 Role。
- Artifact Lifecycle。
- Artifact Repository。
- Artifact Storage Adapter。
- Artifact Publish。
- Atomic Publish。
- Content Hash。
- Artifact Integrity Verification。
- Artifact Reference Resolution。
- Artifact Retention。
- Artifact Cleanup。
- Result 与 Artifact 一致性。
- Artifact Integration Tests。

继续使用 M5 原定 12 个工作包，不增加规范系列。