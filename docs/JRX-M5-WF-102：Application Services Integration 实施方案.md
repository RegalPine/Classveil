# JRX-M5-WF-102：Application Services Integration 实施方案

> 顶注（2026-12-01，JRX-TECH-010 ADR-012）：八大 Application Services 的仓库端口已全部改接
> `classveil-application` 内的内存适配器（`Memory*`），不再存在 SQLite / 文件实现；端口划分、
> 服务职责与 `ServiceDependencies` 装配契约不变。因此本方案中“服务写入共享存储 / 重启后仍可查”
> 的描述不再成立。

- **项目**：Classveil
- **阶段**：M5 — Application Ready
- **工作包**：WF-102
- **名称**：Application Services Integration
- **版本**：1.0
- **状态**：Implementation Specification
- **前置工作包**：JRX-M5-WF-101
- **依据规范**：JRX-TECH-004、005、006、007、008、009、010、011、012、017

---

## 1. 实施目标

建立统一的 Application Services 层，将 Classveil 的核心能力转换为稳定、可调用、可测试的应用用例。

完成后，系统必须具备：

1. Project Application Service。
2. Input Application Service。
3. Decompile Application Service。
4. Task Application Service。
5. Result Application Service。
6. Artifact Application Service。
7. Diagnostics Application Service。
8. Configuration Application Service。
9. 统一请求和响应模型。
10. 统一错误模型。
11. 统一依赖 Port。
12. 明确事务和资源管理边界。

### 1.1 核心设计原则

- Application Service 面向用户用例，不面向底层技术组件。
- Desktop、CLI 和 Agent Skill 共用同一应用服务契约。
- Application Service 不直接操作 SQLite。
- Application Service 不直接操作操作系统文件接口。
- Application Service 不重新实现 M1–M4 算法。
- Application Service 不依赖 UI 类型。
- Application Service 不依赖 CLI 参数类型。
- 所有外部副作用通过 Port 完成。
- 所有请求、响应和错误均具有明确的版本演进策略。

---

## 2. Application Services 总体架构

```mermaid
flowchart TD
    subgraph Presentation["Presentation Layer"]
        Desktop["Desktop"]
        CLI["CLI"]
    end

    Skill["Agent Skill"] --> CLI

    subgraph Application["Application Services"]
        Project["Project Service"]
        Input["Input Service"]
        Decompile["Decompile Service"]
        Task["Task Service"]
        Result["Result Service"]
        Artifact["Artifact Service"]
        Diagnostics["Diagnostics Service"]
        Configuration["Configuration Service"]
    end

    subgraph Ports["Application Ports"]
        ProjectRepo["Project Repository"]
        InputRepo["Input Repository"]
        TaskRepo["Task Repository"]
        ResultRepo["Result Repository"]
        ArtifactRepo["Artifact Repository"]
        ConfigRepo["Configuration Repository"]
        RuntimePort["Runtime Port"]
        EnginePort["Engine Port"]
    end

    Desktop --> Application
    CLI --> Application

    Project --> ProjectRepo
    Input --> InputRepo
    Decompile --> EnginePort
    Decompile --> RuntimePort
    Task --> TaskRepo
    Result --> ResultRepo
    Artifact --> ArtifactRepo
    Configuration --> ConfigRepo
```

### 2.1 分层职责

| 层次 | 职责 |
|---|---|
| Presentation | 参数转换、交互和结果展示 |
| Application | 用例编排、权限边界、事务协调 |
| Domain | 项目、任务、结果等业务规则 |
| Engine | 字节码分析和源码恢复 |
| Infrastructure | Repository、Storage、Database 等实现 |

Application Services 是产品业务用例的统一入口。

---

## 3. 服务边界与职责

### 3.1 服务清单

| 服务 | 主要职责 | 不负责 |
|---|---|---|
| ProjectApplicationService | 项目生命周期 | 反编译 |
| InputApplicationService | 输入登记、扫描、验证 | JVM 语义分析 |
| DecompileApplicationService | 创建和提交反编译任务 | 具体反编译算法 |
| TaskApplicationService | 任务查询、取消和状态管理 | 重新执行分析 |
| ResultApplicationService | 结果查询和聚合 | 源码生成 |
| ArtifactApplicationService | Artifact 查询、读取和导出 | 反编译 |
| DiagnosticsApplicationService | 诊断查询和聚合 | 诊断规则重复实现 |
| ConfigurationApplicationService | 配置读取、验证和更新 | 配置界面展示 |

### 3.2 服务之间的调用原则

- Decompile Service 可以调用 Project、Input 和 Task 相关能力。
- Task Service 管理任务生命周期。
- Result Service 读取已发布结果。
- Artifact Service 访问 Artifact Storage。
- Diagnostics Service 读取统一诊断记录。
- Configuration Service 维护配置状态。
- 禁止服务之间形成循环依赖。

复杂用例应通过 Application Use Case Coordinator 编排，而不是让多个服务互相调用形成隐式依赖链。

---

## 4. 公共应用模型

### 4.1 标识符

所有应用级实体使用稳定 ID。

```rust
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ProjectId(pub String);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct InputId(pub String);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TaskId(pub String);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ResultId(pub String);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ArtifactId(pub String);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DiagnosticId(pub String);
```

ID 的生成必须使用统一机制，不允许由 UI 或 CLI 各自生成不同格式。

### 4.2 分页模型

```rust
pub struct PageRequest {
    pub offset: u64,
    pub limit: u32,
}

pub struct Page<T> {
    pub items: Vec<T>,
    pub total: u64,
    pub offset: u64,
    pub limit: u32,
    pub has_more: bool,
}
```

要求：

- 限制最大分页大小。
- 排序规则必须确定。
- 默认排序必须稳定。
- 不允许通过无界查询加载全部历史任务。

### 4.3 时间模型

应用层统一使用 UTC 时间戳表示持久化时间。

展示层负责本地时区转换。

---

## 5. ProjectApplicationService

### 5.1 职责

管理 Classveil 项目。

Project 表示一组相关输入、任务、结果和 Artifact 的逻辑工作空间。

### 5.2 用例

| 用例 | 操作 |
|---|---|
| 创建项目 | create_project |
| 查询项目 | get_project |
| 更新项目 | update_project |
| 删除项目 | delete_project |
| 项目列表 | list_projects |
| 项目统计 | get_project_summary |

### 5.3 请求模型

```rust
pub struct CreateProjectRequest {
    pub name: String,
    pub description: Option<String>,
    pub workspace_path: Option<PathBuf>,
}

pub struct UpdateProjectRequest {
    pub project_id: ProjectId,
    pub name: Option<String>,
    pub description: Option<String>,
}
```

### 5.4 响应模型

```rust
pub struct ProjectDto {
    pub id: ProjectId,
    pub name: String,
    pub description: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
```

### 5.5 规则

- 项目名称不能为空。
- 同一项目空间内必须执行名称冲突检查。
- 删除项目不得默认删除其外部原始输入。
- Artifact 清理必须采用显式策略。
- 项目删除应检查关联任务状态。
- 运行中的任务不能被无条件物理删除。

---

## 6. InputApplicationService

### 6.1 职责

管理反编译输入及其元数据。

支持：

- 单个 Class。
- JAR。
- ZIP。
- Class 目录。
- 后续可扩展的输入适配器。

### 6.2 用例

```text
register_input
inspect_input
validate_input
scan_archive
list_inputs
get_input
remove_input
```

### 6.3 请求模型

```rust
pub struct RegisterInputRequest {
    pub project_id: ProjectId,
    pub source: InputSource,
    pub options: InputOptions,
}

pub enum InputSource {
    ClassFile(PathBuf),
    Archive(PathBuf),
    Directory(PathBuf),
}

pub struct InputOptions {
    pub recursive: bool,
    pub include_inner_classes: bool,
    pub maximum_entries: Option<usize>,
}
```

### 6.4 响应模型

```rust
pub struct InputDto {
    pub id: InputId,
    pub project_id: ProjectId,
    pub source_kind: InputSourceKind,
    pub source_name: String,
    pub class_count: Option<u64>,
    pub status: InputStatus,
}
```

### 6.5 设计约束

- 输入登记与实际输入扫描应分离。
- 原始文件默认只读。
- 不得修改用户输入。
- Archive Entry 必须保留来源路径。
- 输入扫描结果应可追溯。
- 输入文件变化时应检测 Hash 或文件元数据变化。
- 输入验证失败不得自动生成成功的 Input DTO。

---

## 7. DecompileApplicationService

### 7.1 职责

负责提交反编译用例，协调输入、任务、Pipeline 和结果发布。

这是 Application Services 中最重要的业务服务。

### 7.2 用例

```text
submit_decompile
submit_batch_decompile
preview_decompile
validate_decompile_request
```

### 7.3 请求模型

```rust
pub struct DecompileRequest {
    pub project_id: ProjectId,
    pub input_id: InputId,
    pub options: DecompileOptions,
}

pub struct DecompileOptions {
    pub target_java_version: Option<u16>,
    pub generate_source: bool,
    pub generate_source_map: bool,
    pub generate_quality_report: bool,
    pub partial_generation_policy: PartialGenerationPolicy,
}
```

### 7.4 响应模型

```rust
pub struct DecompileSubmission {
    pub task_id: TaskId,
    pub accepted_at: DateTime<Utc>,
    pub status: TaskStatus,
}
```

### 7.5 提交流程

```mermaid
sequenceDiagram
    participant P as Presentation
    participant D as DecompileService
    participant I as InputService
    participant T as TaskService
    participant R as TaskRuntime
    participant E as EnginePipeline

    P->>D: submit_decompile
    D->>I: validate_input
    I-->>D: InputValidated
    D->>T: create_task
    T-->>D: TaskCreated
    D->>R: enqueue_task
    R-->>D: Accepted
    D-->>P: DecompileSubmission
    R->>E: execute_pipeline
    E-->>R: PipelineResult
    R->>T: update_task_state
```

### 7.6 重要约束

- 提交任务与执行任务分离。
- 提交成功不代表反编译成功。
- 任务 ID 必须在任务入队前确定。
- 入队失败不得留下无法解释的 Queued 任务。
- 任务状态更新必须具有一致性。
- 同一输入可重复反编译，但不能意外覆盖既有结果。
- 批量任务必须明确整体状态和子任务状态。

---

## 8. TaskApplicationService

### 8.1 职责

管理任务生命周期。

### 8.2 用例

```text
get_task
list_tasks
cancel_task
get_task_progress
get_task_history
```

### 8.3 DTO

```rust
pub struct TaskDto {
    pub id: TaskId,
    pub project_id: ProjectId,
    pub input_id: InputId,
    pub status: TaskStatus,
    pub progress: TaskProgress,
    pub created_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub completed_at: Option<DateTime<Utc>>,
}
```

```rust
pub struct TaskProgress {
    pub current_stage: Option<String>,
    pub completed_units: Option<u64>,
    pub total_units: Option<u64>,
    pub percentage: Option<f32>,
}
```

### 8.4 规则

- 百分比未知时使用 None。
- 不得通过估算产生虚假精确进度。
- 取消请求与任务最终状态分离。
- 终态任务不能重新进入 Running。
- 取消必须具有幂等性。
- 查询任务不能触发任务执行。

---

## 9. ResultApplicationService

### 9.1 职责

查询和组织反编译结果。

### 9.2 用例

```text
get_result
get_class_results
get_method_results
get_source_result
get_quality_assessment
list_results
```

### 9.3 DTO

```rust
pub struct DecompileResultDto {
    pub id: ResultId,
    pub task_id: TaskId,
    pub status: ResultStatus,
    pub class_count: u64,
    pub successful_class_count: u64,
    pub partial_class_count: u64,
    pub failed_class_count: u64,
    pub artifact_ids: Vec<ArtifactId>,
}
```

### 9.4 结果状态

```rust
pub enum ResultStatus {
    Complete,
    CompleteWithWarnings,
    Partial,
    Failed,
}
```

任务状态和结果状态必须分别管理。

### 9.5 规则

- 结果只允许读取已发布数据。
- 部分结果必须明确标记。
- Class 和 Method 结果必须能够独立查询。
- 不得因部分 Method 成功而将整个 Class 标记为 Complete。
- 结果统计必须与底层结果一致。

---

## 10. ArtifactApplicationService

### 10.1 职责

统一管理生成文件和元数据。

### 10.2 用例

```text
get_artifact
list_artifacts
read_artifact
export_artifact
verify_artifact
```

### 10.3 DTO

```rust
pub struct ArtifactDto {
    pub id: ArtifactId,
    pub result_id: ResultId,
    pub kind: ArtifactKind,
    pub media_type: String,
    pub size: u64,
    pub content_hash: String,
    pub created_at: DateTime<Utc>,
}
```

### 10.4 Artifact 类型

```rust
pub enum ArtifactKind {
    JavaSource,
    SourceMap,
    QualityReport,
    DiagnosticReport,
    TaskManifest,
    ClassMetadata,
}
```

### 10.5 规则

- Artifact ID 不等于文件路径。
- 读取必须通过 Artifact Storage Port。
- 导出目标路径必须执行安全校验。
- Hash 校验失败不得返回完整可信 Artifact。
- Artifact 内容不能通过 SQLite 大字段长期存储。
- 不允许无条件覆盖既有 Artifact。

---

## 11. DiagnosticsApplicationService

### 11.1 职责

查询和聚合任务诊断。

### 11.2 用例

```text
list_diagnostics
get_diagnostic
get_diagnostic_summary
```

### 11.3 查询条件

```rust
pub struct DiagnosticQuery {
    pub task_id: Option<TaskId>,
    pub class_id: Option<String>,
    pub method_id: Option<String>,
    pub severity: Option<DiagnosticSeverity>,
    pub stage: Option<String>,
    pub page: PageRequest,
}
```

### 11.4 诊断摘要

```rust
pub struct DiagnosticSummary {
    pub error_count: u64,
    pub warning_count: u64,
    pub info_count: u64,
    pub highest_severity: Option<DiagnosticSeverity>,
}
```

### 11.5 规则

- 保留底层诊断代码。
- 不重复推导 Engine 诊断。
- 支持按 Task、Class、Method 查询。
- 支持分页。
- 不得因摘要聚合而丢失原始诊断。

---

## 12. ConfigurationApplicationService

### 12.1 职责

提供统一配置查询、验证和更新入口。

### 12.2 用例

```text
get_configuration
validate_configuration
update_configuration
reset_configuration
```

### 12.3 规则

- 区分运行时配置与启动配置。
- 不允许在未验证时持久化配置。
- 修改启动级配置应明确提示是否需要重启。
- 运行中的任务使用其提交时确定的配置快照。
- 不得因为更新全局配置而改变正在执行任务的参数。
- 敏感配置不得出现在普通查询输出中。

---

## 13. Application Ports

### 13.1 Port 分类

| Port | 职责 |
|---|---|
| ProjectRepository | 项目持久化 |
| InputRepository | 输入元数据 |
| TaskRepository | 任务元数据 |
| ResultRepository | 结果元数据 |
| ArtifactRepository | Artifact 元数据 |
| ConfigurationRepository | 配置持久化 |
| ArtifactStoragePort | Artifact 文件读写 |
| TaskRuntimePort | 任务提交与取消 |
| PipelineExecutionPort | 核心流水线执行 |
| ClockPort | 时间来源 |
| IdGeneratorPort | ID 生成 |
| DiagnosticRepository | 诊断持久化 |

### 13.2 Port 示例

```rust
pub trait TaskRepository: Send + Sync {
    fn create(
        &self,
        task: NewTask,
    ) -> Result<TaskId, RepositoryError>;

    fn find(
        &self,
        task_id: &TaskId,
    ) -> Result<Option<TaskRecord>, RepositoryError>;

    fn update_status(
        &self,
        task_id: &TaskId,
        transition: TaskTransition,
    ) -> Result<(), RepositoryError>;
}
```

具体接口应遵循 JRX-TECH-005 的 Contract 设计，并根据实际异步运行时采用一致的异步调用方式。

### 13.3 依赖方向

```text
Presentation
    ↓
Application Services
    ↓
Application Ports
    ↑
Infrastructure Adapters
```

Application 不得直接依赖 SQLite、具体文件系统实现或 gpui。

---

## 14. 事务边界与一致性

### 14.1 事务原则

一个应用用例可以跨越多个 Port，但不能假设文件系统与 SQLite 共享同一个 ACID 事务。

### 14.2 任务提交一致性

任务提交至少包含：

1. 验证输入。
2. 创建任务记录。
3. 提交任务队列。
4. 确认任务接受状态。

必须明确处理数据库成功、入队失败的情况。

建议采用持久化任务队列或 Outbox/Dispatch 状态机制，避免出现任务记录已创建但任务永远没有被调度的情况。

### 14.3 Artifact 发布一致性

建议流程：

```text
Write Temporary Artifact
        ↓
Calculate Hash
        ↓
Validate Artifact
        ↓
Prepare Metadata
        ↓
Atomic File Publish
        ↓
Commit Metadata
        ↓
Mark Artifact Available
```

若元数据提交失败，应保留可恢复信息或清理未发布文件。

### 14.4 幂等性

以下操作应支持幂等：

- cancel_task。
- verify_artifact。
- get_result。
- get_task。
- configuration validation。

任务提交是否允许幂等重试，应通过显式 Request ID 或 Idempotency Key 定义，不能简单根据输入文件 Hash 合并用户主动创建的不同任务。

---

## 15. 错误模型

### 15.1 ApplicationError

```rust
pub enum ApplicationError {
    Validation(ValidationError),
    NotFound(NotFoundError),
    Conflict(ConflictError),
    Repository(RepositoryError),
    Storage(StorageError),
    Runtime(RuntimeError),
    Engine(EngineError),
    Cancelled,
    ResourceLimited(ResourceLimitError),
    Internal(InternalError),
}
```

### 15.2 错误分类

| 分类 | 示例 |
|---|---|
| Validation | 输入无效、参数非法 |
| NotFound | 项目或任务不存在 |
| Conflict | 任务状态冲突 |
| Repository | 数据持久化失败 |
| Storage | Artifact 读取失败 |
| Runtime | 队列已满、Runtime 停止 |
| Engine | Pipeline 执行错误 |
| Cancelled | 操作已取消 |
| ResourceLimited | 资源限制触发 |
| Internal | 未分类内部错误 |

### 15.3 错误契约

错误响应必须包含：

- 稳定错误码。
- 错误分类。
- 用户可理解的消息。
- 可选关联 ID。
- 是否可重试。
- 原始错误诊断引用。

不得向 CLI JSON 输出泄露数据库连接凭证或内部敏感信息。

---

## 16. Application Services 装配

### 16.1 依赖装配

```mermaid
flowchart TD
    A["Infrastructure Adapters"] --> B["Application Ports"]
    B --> C["Service Constructors"]
    C --> D["ApplicationServices"]
    D --> E["ApplicationContext"]
    E --> F["Desktop"]
    E --> G["CLI"]
```

### 16.2 装配要求

- 所有依赖显式传入。
- 不使用全局可变 Service Locator。
- 不允许循环构造。
- Repository 生命周期由 Application Context 管理。
- Runtime 生命周期由 Bootstrap 管理。
- Service 应尽量保持无状态。
- 请求级状态不得存入长期共享 Service 字段。

---

## 17. 测试方案

### 17.1 单元测试

- 请求验证。
- DTO 转换。
- 状态转换。
- 服务编排。
- 错误映射。
- 分页边界。
- 幂等行为。

### 17.2 集成测试

- Project 创建和查询。
- Input 登记和扫描。
- Decompile 任务提交。
- Task 查询与取消。
- Result 查询。
- Artifact 读取和导出。
- Diagnostics 查询。
- Configuration 更新。

### 17.3 契约测试

每个 Port 必须具备契约测试。

Infrastructure Adapter 的实现必须满足相同的输入输出和错误语义。

### 17.4 多入口一致性

使用同一测试样本分别通过 CLI 和 Desktop 调用 Application Services。

验证：

- 任务参数一致。
- Pipeline 配置一致。
- 结果状态一致。
- Artifact Hash 一致。
- 诊断信息一致。

### 17.5 测试矩阵

| 编号 | 场景 | 验收标准 |
|---|---|---|
| APP-SVC-001 | 创建项目 | 成功 |
| APP-SVC-002 | 登记 Class | 成功 |
| APP-SVC-003 | 登记 JAR | 成功 |
| APP-SVC-004 | 提交反编译 | 获得 Task ID |
| APP-SVC-005 | 查询任务 | 状态准确 |
| APP-SVC-006 | 取消任务 | 状态正确 |
| APP-SVC-007 | 查询结果 | 结果一致 |
| APP-SVC-008 | 读取 Artifact | Hash 正确 |
| APP-SVC-009 | 查询诊断 | 分页正确 |
| APP-SVC-010 | 更新配置 | 验证通过 |
| APP-SVC-011 | Runtime 不可用 | 明确错误 |
| APP-SVC-012 | 数据库失败 | 不产生虚假成功 |
| APP-SVC-013 | 重复取消 | 幂等 |
| APP-SVC-014 | 重复任务提交 | 符合幂等策略 |
| APP-SVC-015 | CLI/Desktop 对照 | 结果一致 |

---

## 18. 实施任务清单

| 编号 | 实施任务 | 优先级 |
|---|---|---|
| SVC-T001 | 建立公共 ID 类型 | P0 |
| SVC-T002 | 建立分页和时间模型 | P0 |
| SVC-T003 | 建立公共 DTO 规范 | P0 |
| SVC-T004 | 建立 ApplicationError | P0 |
| SVC-T005 | 定义 Application Ports | P0 |
| SVC-T006 | 实现 Project Service | P0 |
| SVC-T007 | 实现 Input Service | P0 |
| SVC-T008 | 实现 Decompile Service | P0 |
| SVC-T009 | 实现 Task Service | P0 |
| SVC-T010 | 实现 Result Service | P0 |
| SVC-T011 | 实现 Artifact Service | P0 |
| SVC-T012 | 实现 Diagnostics Service | P0 |
| SVC-T013 | 实现 Configuration Service | P0 |
| SVC-T014 | 实现事务协调 | P0 |
| SVC-T015 | 实现 Service Assembly | P0 |
| SVC-T016 | 完成服务集成测试 | P0 |

---

## 19. WF-102 完成标准

- [ ] 八类 Application Services 已建立。
- [ ] 公共请求和响应模型已建立。
- [ ] Application Ports 已建立。
- [ ] Infrastructure Adapter 可以注入。
- [ ] ApplicationError 已统一。
- [ ] 事务边界明确。
- [ ] 任务提交一致性得到保障。
- [ ] Artifact 发布一致性得到保障。
- [ ] 多入口共享服务。
- [ ] 单元测试通过。
- [ ] 集成测试通过。
- [ ] 契约测试通过。

**WF-102 的完成标准是服务实现与测试验收，而不是只完成接口定义。**

---

## 20. 后续工作

下一工作包：

**JRX-M5-WF-103《Input Management 实施方案》**

重点实现 Class、JAR、ZIP 和目录输入的统一管理，包括：

- 输入来源模型。
- 文件与容器识别。
- Archive Entry 索引。
- 输入校验。
- ZIP 安全防护。
- 输入 Hash 与变更检测。
- 大型 JAR 流式处理。
- 输入元数据持久化。
- 输入管理测试与验收。

M5 仍按原定 12 个工作包推进，不增加新的并行规范系列。