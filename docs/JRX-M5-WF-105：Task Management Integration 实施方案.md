# JRX-M5-WF-105：Task Management Integration 实施方案

> 顶注（2026-12-01，JRX-TECH-010 ADR-012）：本工作包的 Task/TaskEvent 仓库已换为内存适配器：
> 任务与事件不落库，无 Outbox、无启动恢复扫描，任务列表只反映当前进程提交过的运行；进程退出
> 后历史任务不显示也不可查。状态机、调度与取消语义不变。

- **项目**：Classveil
- **阶段**：M5 — Application Ready
- **工作包**：WF-105
- **名称**：Task Management Integration
- **版本**：1.0
- **状态**：Implementation Specification
- **前置工作包**：WF-101 Application Bootstrap、WF-102 Application Services Integration、WF-104 Pipeline Integration
- **依据规范**：JRX-TECH-006、JRX-TECH-007、JRX-TECH-008、JRX-TECH-009、JRX-TECH-011、JRX-TECH-017

---

## 1. 实施目标

建立统一的 Task Management 能力，使 Classveil 可以可靠地创建、调度、执行、监控、取消和恢复反编译任务。

完成后必须具备：

1. Task Domain Model。
2. Task State Machine。
3. Task Application Service。
4. Task Repository。
5. Task Scheduler。
6. Task Queue。
7. Task Dispatcher。
8. Task Runtime Integration。
9. Pipeline Runtime Integration。
10. Task Progress。
11. Task Cancellation。
12. Task Recovery。
13. Task History。
14. 并发控制。
15. Task Diagnostics。
16. Task Integration Tests。

### 1.1 核心职责划分

| 组件 | 职责 |
|---|---|
| Task Management | 管理任务生命周期 |
| Task Scheduler | 决定任务何时执行 |
| Task Queue | 管理待调度任务 |
| Task Dispatcher | 将任务交给执行器 |
| Task Runtime | 提供执行环境和资源控制 |
| Pipeline Runtime | 执行反编译阶段 |
| Engine | 完成实际分析和源码恢复 |
| Result Service | 管理任务结果 |
| Artifact Service | 管理任务输出文件 |

Task Management 不得重新实现 Pipeline、Engine 或 Resource Runtime。

---

## 2. 总体架构

```mermaid
flowchart TD
    A["Desktop / CLI"] --> B["Task Application Service"]
    B --> C["Task Domain"]
    B --> D["Task Repository"]
    B --> E["Task Scheduler"]

    E --> F["Task Queue"]
    F --> G["Task Dispatcher"]
    G --> H["Task Runtime"]

    H --> I["Pipeline Runtime"]
    I --> J["M1-M4 Engine"]

    J --> K["Pipeline Result"]
    K --> L["Result Application Service"]
    L --> M["Artifact Application Service"]

    H --> N["Task Progress"]
    H --> O["Cancellation Runtime"]

    N --> B
    O --> H
    D --> P["SQLite"]
```

### 2.1 架构约束

- Desktop 与 CLI 使用同一 Task Application Service。
- Task 状态以持久化记录为准。
- Queue 是调度机制，不是任务数据的唯一存储。
- Task Runtime 不持有长期业务状态。
- Pipeline 不直接修改 Task Repository。
- Task 与 Pipeline 使用明确的接口通信。
- 取消必须通过 Cancellation Runtime 传播。
- SQLite 保存 Task Metadata，不保存大型 IR、源码或 Class 内容。

---

## 3. Task Domain Model

### 3.1 Task 定义

Task 表示用户提交的一次完整处理请求。

一个 Task 可以处理：

- 单个 `.class` 文件。
- 一个 `.jar` 文件。
- 一个 `.zip` 文件。
- 一个目录。
- 多个独立输入对象（仅在 Application Service 明确支持批量提交时）。

Task 与 Input、Pipeline、Result、Artifact 之间必须建立可追踪关系。

### 3.2 Task 类型

```rust
pub enum TaskType {
    DecompileClass,
    DecompileArchive,
    DecompileDirectory,
    BatchDecompile,
}
```

TaskType 用于业务分类，不决定 Engine 算法。

### 3.3 Task 实体

```rust
pub struct Task {
    pub id: TaskId,
    pub task_type: TaskType,
    pub status: TaskStatus,
    pub input_snapshot_id: InputSnapshotId,
    pub pipeline_version: String,
    pub configuration: TaskConfiguration,
    pub progress: TaskProgress,
    pub created_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub completed_at: Option<DateTime<Utc>>,
    pub failure: Option<TaskFailure>,
}
```

### 3.4 Task ID

使用稳定、全局唯一的 TaskId。

要求：

- 不使用数据库自增 ID 作为公共业务 ID。
- Task ID 在创建时生成。
- Desktop、CLI、日志和 Artifact 使用相同 Task ID。
- 重试必须明确是原 Task 的恢复还是新的 Task。

---

## 4. Task State Machine

### 4.1 状态定义

```rust
pub enum TaskStatus {
    Created,
    Queued,
    Dispatching,
    Running,
    Cancelling,
    Completed,
    CompletedWithWarnings,
    Partial,
    Failed,
    Cancelled,
    ResourceLimited,
}
```

### 4.2 状态转换

```mermaid
stateDiagram-v2
    [*] --> Created
    Created --> Queued
    Queued --> Dispatching
    Dispatching --> Running

    Queued --> Cancelled
    Dispatching --> Cancelled

    Running --> Cancelling
    Cancelling --> Cancelled

    Running --> Completed
    Running --> CompletedWithWarnings
    Running --> Partial
    Running --> Failed
    Running --> ResourceLimited

    Cancelling --> Failed
```

最后一条转换仅适用于取消过程中发生了无法安全恢复的执行错误，并且错误已经明确取代取消请求成为最终结果。正常取消仍必须进入 Cancelled。

### 4.3 状态转换规则

| 当前状态 | 允许转换 |
|---|---|
| Created | Queued、Failed |
| Queued | Dispatching、Cancelled、Failed |
| Dispatching | Running、Cancelled、Failed |
| Running | Cancelling、Completed、CompletedWithWarnings、Partial、Failed、ResourceLimited |
| Cancelling | Cancelled、Failed |
| 终态 | 不允许普通状态转换 |

### 4.4 状态一致性

- 状态转换必须经过统一 Domain 方法。
- 不允许 Application Service 随意覆盖状态。
- 不允许终态 Task 恢复为 Running。
- 恢复执行必须经过 Recovery Workflow。
- 所有状态转换必须记录事件和时间。

### 4.5 终态

以下为终态：

- Completed。
- CompletedWithWarnings。
- Partial。
- Failed。
- Cancelled。
- ResourceLimited。

终态不可直接重新执行。

---

## 5. Task Configuration

### 5.1 配置模型

```rust
pub struct TaskConfiguration {
    pub pipeline_configuration: PipelineConfiguration,
    pub execution_policy: TaskExecutionPolicy,
    pub resource_limits: ResourceBudget,
}
```

### 5.2 TaskExecutionPolicy

```rust
pub struct TaskExecutionPolicy {
    pub priority: TaskPriority,
    pub max_parallel_classes: usize,
    pub max_parallel_methods: usize,
    pub retry_policy: RetryPolicy,
}
```

### 5.3 优先级

```rust
pub enum TaskPriority {
    Low,
    Normal,
    High,
}
```

V1 使用有限优先级，不提供用户自定义无限等级。

### 5.4 配置快照

Task 创建时必须保存配置快照。

后续全局配置变化不得静默改变已经创建的 Task。

---

## 6. Task Application Service

### 6.1 职责

Task Application Service 提供统一的任务用例入口：

- Create Task。
- Submit Task。
- Get Task。
- List Tasks。
- Cancel Task。
- Get Task Progress。
- Get Task History。

### 6.2 接口

```rust
pub trait TaskApplicationService: Send + Sync {
    fn create_task(
        &self,
        request: CreateTaskRequest,
    ) -> Result<Task, ApplicationError>;

    fn submit_task(
        &self,
        task_id: TaskId,
    ) -> Result<(), ApplicationError>;

    fn get_task(
        &self,
        task_id: TaskId,
    ) -> Result<Option<Task>, ApplicationError>;

    fn cancel_task(
        &self,
        task_id: TaskId,
    ) -> Result<(), ApplicationError>;
}
```

长时间执行不得发生在 `create_task` 或 `submit_task` 的同步请求路径中。

### 6.3 CreateTaskRequest

```rust
pub struct CreateTaskRequest {
    pub task_type: TaskType,
    pub input_snapshot_id: InputSnapshotId,
    pub configuration: TaskConfiguration,
}
```

### 6.4 Submit Task

提交任务时必须保证：

1. Task 已创建。
2. Input Snapshot 有效。
3. Pipeline Definition 有效。
4. Resource Budget 合法。
5. Task 状态允许提交。
6. 调度记录可持久化。

---

## 7. Task Repository

### 7.1 Repository Contract

```rust
pub trait TaskRepository: Send + Sync {
    fn insert(&self, task: &Task) -> Result<(), RepositoryError>;

    fn find_by_id(
        &self,
        id: &TaskId,
    ) -> Result<Option<Task>, RepositoryError>;

    fn update(
        &self,
        task: &Task,
        expected_version: u64,
    ) -> Result<(), RepositoryError>;

    fn list(
        &self,
        query: TaskQuery,
    ) -> Result<TaskPage, RepositoryError>;
}
```

### 7.2 并发更新

使用乐观锁防止 Task 状态被并发覆盖。

每次状态修改必须检查预期版本。

```rust
pub struct TaskVersion {
    pub value: u64,
}
```

更新冲突必须返回明确的 ConcurrencyConflict，不得静默覆盖。

### 7.3 SQLite 表设计

#### `tasks`

| 字段 | 类型 | 说明 |
|---|---|---|
| id | TEXT | Task ID |
| task_type | TEXT | 任务类型 |
| status | TEXT | 当前状态 |
| input_snapshot_id | TEXT | 输入快照 |
| pipeline_version | TEXT | Pipeline 版本 |
| configuration_json | TEXT | 配置快照 |
| progress_json | TEXT | 当前进度 |
| failure_json | TEXT | 失败信息 |
| version | INTEGER | 乐观锁版本 |
| created_at | TEXT | 创建时间 |
| started_at | TEXT | 开始时间 |
| completed_at | TEXT | 完成时间 |

#### `task_events`

| 字段 | 类型 | 说明 |
|---|---|---|
| id | TEXT | Event ID |
| task_id | TEXT | Task ID |
| sequence | INTEGER | 事件序号 |
| event_type | TEXT | 事件类型 |
| payload_json | TEXT | 事件数据 |
| occurred_at | TEXT | 事件时间 |

#### `task_dispatches`

| 字段 | 类型 | 说明 |
|---|---|---|
| id | TEXT | Dispatch ID |
| task_id | TEXT | Task ID |
| dispatch_status | TEXT | Dispatch 状态 |
| attempt | INTEGER | 调度尝试次数 |
| available_at | TEXT | 可调度时间 |
| dispatched_at | TEXT | 调度时间 |
| last_error | TEXT | 最近错误 |

建议建立索引：

- `tasks(status, created_at)`。
- `tasks(input_snapshot_id)`。
- `task_events(task_id, sequence)`。
- `task_dispatches(dispatch_status, available_at)`。
- `task_dispatches(task_id)`。

### 7.4 事务约束

Task 创建与 Dispatch Outbox 记录必须在同一 SQLite 事务内提交。

不能出现 Task 已提交但没有任何可恢复调度记录的情况。

---

## 8. Task Queue

### 8.1 设计原则

V1 不引入 Kafka、RabbitMQ 或独立消息服务。

使用本地持久化 Dispatch Records 和内存调度队列实现任务调度。

### 8.2 Queue 职责

- 保存待调度任务引用。
- 按优先级和提交时间排序。
- 避免重复分发。
- 支持取消待执行任务。
- 支持进程重启后的队列重建。

### 8.3 Queue Item

```rust
pub struct TaskQueueItem {
    pub task_id: TaskId,
    pub priority: TaskPriority,
    pub available_at: DateTime<Utc>,
    pub sequence: u64,
}
```

### 8.4 排序规则

默认：

1. High 优先级。
2. Normal 优先级。
3. Low 优先级。
4. 同优先级按提交顺序。

必须避免低优先级任务无限期饥饿，可在后续版本引入 Aging 策略。

---

## 9. Task Scheduler

### 9.1 职责

Scheduler 决定何时分发任务，不负责执行 Pipeline。

### 9.2 调度流程

```mermaid
sequenceDiagram
    participant A as Task Service
    participant R as SQLite Repository
    participant S as Scheduler
    participant Q as Queue
    participant D as Dispatcher
    participant T as Task Runtime

    A->>R: Persist Task + Dispatch Record
    S->>R: Load Dispatchable Tasks
    S->>Q: Enqueue Task Reference
    Q->>D: Next Task
    D->>R: Claim Dispatch
    D->>T: Submit Execution
    T-->>D: Accepted
    D->>R: Mark Dispatch Accepted
```

### 9.3 调度约束

- Scheduler 必须支持有限并发。
- 不允许重复领取同一个 Dispatch Record。
- 调度失败必须留下可重试记录。
- 已取消任务不得再次进入执行队列。
- 资源不足时可以暂缓调度。
- 调度状态必须可恢复。

### 9.4 单进程约束

Classveil V1 是本地应用。

不需要为分布式多节点调度设计复杂的 Leader Election 或分布式锁。

但仍必须使用 SQLite 事务和乐观锁保证本地并发安全。

---

## 10. Task Dispatcher

### 10.1 职责

Dispatcher 将 Task 转换成 Runtime Execution Request。

### 10.2 接口

```rust
pub trait TaskDispatcher: Send + Sync {
    fn dispatch(
        &self,
        task: Task,
    ) -> Result<DispatchResult, DispatchError>;
}
```

### 10.3 Dispatch 流程

1. 获取 Task。
2. 检查 Task 状态。
3. 检查 Input Snapshot。
4. 检查 Pipeline Definition。
5. 检查资源预算。
6. 原子领取 Dispatch Record。
7. 将 Task 标记为 Dispatching。
8. 提交 Task Runtime。
9. 接收 Runtime Accepted。
10. 标记 Task 为 Running。

如果 Runtime 提交失败，必须恢复可重试状态或记录明确的 Failed 状态，不能遗留无限期 Dispatching。

---

## 11. Task Runtime Integration

### 11.1 职责

Task Runtime 提供任务执行环境：

- 工作线程。
- 并发限制。
- 资源预算。
- Cancellation Token。
- 执行上下文。
- 执行结果回传。

### 11.2 执行接口

```rust
pub struct TaskExecutionContext {
    pub task_id: TaskId,
    pub cancellation: CancellationToken,
    pub resource_budget: ResourceBudget,
}

pub trait TaskExecutor: Send + Sync {
    fn execute(
        &self,
        context: TaskExecutionContext,
    ) -> Result<TaskExecutionResult, TaskExecutionError>;
}
```

### 11.3 Runtime 边界

Task Runtime 不持久化完整业务对象。

执行所需数据由 Application Service 和 Repository 提供。

Runtime 执行完成后将结果交回 Application 层，由 Application 层统一更新状态。

---

## 12. Pipeline Runtime Integration

### 12.1 集成关系

Task Runtime 调用 WF-104 Pipeline Runtime。

```mermaid
flowchart TD
    A["Task Dispatcher"] --> B["Task Runtime"]
    B --> C["Task Executor"]
    C --> D["Pipeline Application Service"]
    D --> E["Pipeline Planner"]
    E --> F["Pipeline Executor"]
    F --> G["M1-M4 Engines"]
    G --> H["Pipeline Result"]
    H --> I["Task Result Mapping"]
    I --> J["Task State Update"]
```

### 12.2 执行请求

```rust
pub struct PipelineTaskRequest {
    pub task_id: TaskId,
    pub input_snapshot_id: InputSnapshotId,
    pub configuration: PipelineConfiguration,
    pub cancellation: CancellationToken,
    pub resource_budget: ResourceBudget,
}
```

### 12.3 结果映射

| Pipeline Status | Task Status |
|---|---|
| Completed | Completed |
| CompletedWithWarnings | CompletedWithWarnings |
| Partial | Partial |
| Failed | Failed |
| Cancelled | Cancelled |
| ResourceLimited | ResourceLimited |

Task 层不得重新解释 Engine 的语义分析结果。

---

## 13. Task Progress

### 13.1 设计原则

进度必须来自真实执行事件。

不允许用固定时间间隔递增百分比制造虚假进度。

### 13.2 TaskProgress

```rust
pub struct TaskProgress {
    pub phase: TaskPhase,
    pub completed_classes: u64,
    pub total_classes: Option<u64>,
    pub completed_methods: u64,
    pub total_methods: Option<u64>,
    pub active_stage: Option<StageId>,
    pub message: Option<String>,
}
```

### 13.3 TaskPhase

```rust
pub enum TaskPhase {
    Queued,
    PreparingInput,
    ParsingClasses,
    AnalyzingBytecode,
    BuildingIr,
    RecoveringSource,
    GeneratingSource,
    AssessingQuality,
    PublishingArtifacts,
    Finalizing,
}
```

### 13.4 百分比策略

只有在总工作量已知且统计口径稳定时，才能提供百分比。

例如：

- Archive 扫描完成后，可以得到 Class 数量。
- Method 数量统计完成后，可以提供 Method 处理进度。
- Stage 数量不能直接等同于实际计算工作量。

如果总量未知，UI 应展示阶段名称和已完成数量，而不是伪造百分比。

### 13.5 Progress Event

```rust
pub struct TaskProgressEvent {
    pub task_id: TaskId,
    pub phase: TaskPhase,
    pub completed: u64,
    pub total: Option<u64>,
    pub active_class_id: Option<ClassId>,
    pub active_method_id: Option<MethodId>,
    pub stage_id: Option<StageId>,
    pub occurred_at: DateTime<Utc>,
}
```

进度事件可以在内存中高频聚合，持久化采用节流策略；关键状态转换必须立即持久化。

---

## 14. Task Cancellation

### 14.1 用户操作

允许：

- 取消 Queued Task。
- 取消 Dispatching Task。
- 取消 Running Task。

终态任务不允许取消。

### 14.2 取消流程

```mermaid
sequenceDiagram
    participant U as User
    participant A as Task Service
    participant R as Repository
    participant C as Cancellation Runtime
    participant T as Task Runtime
    participant P as Pipeline

    U->>A: Cancel Task
    A->>R: Update Status to Cancelling
    A->>C: Request Cancellation
    C->>T: Cancel Token
    T->>P: Propagate Cancellation
    P-->>T: Stop Execution
    T-->>A: Execution Stopped
    A->>R: Update Status to Cancelled
```

Queued Task 可在未启动执行时直接进入 Cancelled。

Running Task 必须经过协作式取消，不允许直接杀死工作线程。

### 14.3 取消后清理

- 释放未完成的临时资源。
- 保留已发布 Artifact。
- 保留诊断和执行记录。
- 清理不完整的临时 Artifact。
- 不删除用户原始输入。

---

## 15. Task Recovery

### 15.1 恢复目标

应用意外退出或操作系统关闭后，能够正确处理未完成任务。

### 15.2 启动恢复扫描

```mermaid
flowchart TD
    A["Application Startup"] --> B["Load Non-terminal Tasks"]
    B --> C["Inspect Dispatch Records"]
    C --> D{"Task State"}
    D -->|"Queued"| E["Rebuild Queue"]
    D -->|"Dispatching"| F["Reconcile Dispatch"]
    D -->|"Running"| G["Mark Interrupted"]
    D -->|"Cancelling"| H["Complete Cancellation Recovery"]
    F --> I["Check Runtime Ownership"]
    I --> J["Retry or Fail"]
    G --> K["Evaluate Resume Safety"]
```

### 15.3 Interrupted Task

应用退出后，Running Task 不能默认仍在执行。

必须记录：

```rust
pub enum InterruptionReason {
    ProcessRestart,
    RuntimeFailure,
    UnexpectedShutdown,
    Unknown,
}
```

### 15.4 恢复策略

V1 采用两种策略：

**策略 A：从头重试**

适用于：

- 没有安全检查点。
- 中间状态不完整。
- 结果无法确认。
- Engine 不支持阶段恢复。

**策略 B：从安全检查点恢复**

只有满足以下条件才允许：

- 输入快照一致。
- Pipeline Version 一致。
- Engine Version 兼容。
- 已完成阶段输出已完整发布。
- Provenance 完整。
- 阶段输出可以独立验证。

### 15.5 幂等性

重试时不得重复覆盖已经成功发布的 Artifact。

使用 Task ID、Class ID、Stage ID、Artifact Version 组成幂等性判定依据。

### 15.6 V1 边界

V1 不承诺任意字节码分析阶段均可断点续跑。

默认优先采用可验证的 Class 级检查点；不满足恢复条件时重新执行当前 Class。

---

## 16. Retry Policy

### 16.1 定义

```rust
pub struct RetryPolicy {
    pub max_attempts: u32,
    pub initial_delay: Duration,
    pub max_delay: Duration,
    pub retryable_errors: Vec<TaskErrorCode>,
}
```

### 16.2 可重试错误

可能包括：

- 临时文件系统错误。
- SQLite 短暂锁冲突。
- Runtime 临时不可用。
- Artifact 临时发布失败。

### 16.3 不可重试错误

默认包括：

- 输入格式非法。
- Class 文件结构非法。
- 明确不支持的输入。
- 不可恢复的 Engine 错误。
- 用户主动取消。

### 16.4 重试约束

- 不允许无上限重试。
- 不允许自动重试永久性错误。
- 每次重试记录 Attempt。
- 重试不能改变原始配置快照。
- 重试必须满足幂等性要求。

---

## 17. Task History

### 17.1 历史记录

Task History 保存：

- Task 创建。
- Task 提交。
- Dispatch。
- Stage 开始。
- Stage 完成。
- Task 状态变化。
- 用户取消。
- 自动重试。
- 恢复过程。
- 最终完成或失败。

### 17.2 事件模型

```rust
pub struct TaskEvent {
    pub id: TaskEventId,
    pub task_id: TaskId,
    pub sequence: u64,
    pub event_type: TaskEventType,
    pub payload: serde_json::Value,
    pub occurred_at: DateTime<Utc>,
}
```

### 17.3 事件类型

```rust
pub enum TaskEventType {
    TaskCreated,
    TaskQueued,
    TaskDispatching,
    TaskStarted,
    TaskProgressUpdated,
    TaskCancellationRequested,
    TaskCancelled,
    TaskCompleted,
    TaskFailed,
    TaskPartial,
    TaskResourceLimited,
    TaskInterrupted,
    TaskRetryScheduled,
    TaskRecovered,
}
```

### 17.4 事件约束

- Event Sequence 在同一个 Task 内单调递增。
- 状态变化与事件写入应处于同一数据库事务。
- 高频进度事件允许合并。
- 关键生命周期事件不得丢失。
- 事件只追加，不允许普通业务流程修改历史记录。

---

## 18. Application Bootstrap 集成

WF-101 创建的 ApplicationContext 必须注册：

```rust
pub struct TaskSubsystem {
    pub task_service: Arc<dyn TaskApplicationService>,
    pub repository: Arc<dyn TaskRepository>,
    pub scheduler: Arc<dyn TaskScheduler>,
    pub dispatcher: Arc<dyn TaskDispatcher>,
    pub runtime: Arc<dyn TaskRuntime>,
}
```

启动顺序：

1. 初始化 SQLite。
2. 初始化 Task Repository。
3. 初始化 Task Event Repository。
4. 初始化 Dispatch Repository。
5. 初始化 Resource Runtime。
6. 初始化 Cancellation Runtime。
7. 初始化 Pipeline Runtime。
8. 执行 Task Recovery。
9. 启动 Task Scheduler。
10. 开放 Desktop/CLI Task 接口。

关闭顺序：

1. 停止接受新任务。
2. 停止 Scheduler。
3. 根据关闭策略处理正在执行的任务。
4. 触发协作式取消或等待安全完成。
5. 持久化 Task 状态。
6. 关闭 Runtime。
7. 关闭 SQLite。

---

## 19. 测试方案

### 19.1 Unit Tests

- Task Domain Model。
- Task State Machine。
- Task Configuration。
- Retry Policy。
- Task Progress。
- Task Event。
- Task Version。
- 状态转换合法性。

### 19.2 Repository Tests

- Task CRUD。
- 乐观锁。
- Event Sequence。
- 事务一致性。
- Dispatch Record。
- 分页和过滤。
- SQLite 并发访问。

### 19.3 Runtime Integration Tests

- Queue Dispatch。
- Scheduler 并发限制。
- Dispatcher 重复领取保护。
- Pipeline Runtime 调用。
- Cancellation Propagation。
- Resource Budget。
- Retry。
- Task Recovery。

### 19.4 Failure Injection Tests

模拟：

- Task 创建事务中断。
- Dispatch Record 创建失败。
- Runtime 提交失败。
- Pipeline 执行崩溃。
- SQLite 短暂锁冲突。
- Artifact 发布失败。
- 用户取消。
- 进程异常退出。
- 任务完成后进程退出、状态尚未回写。

### 19.5 测试矩阵

| 编号 | 测试场景 | 验收标准 |
|---|---|---|
| TASK-001 | 创建 Task | 状态正确 |
| TASK-002 | 提交 Task | Dispatch 持久化 |
| TASK-003 | Queue 调度 | 不重复分发 |
| TASK-004 | 并发执行 | 不超过资源限制 |
| TASK-005 | Pipeline 集成 | 正确执行 |
| TASK-006 | 进度更新 | 数据真实 |
| TASK-007 | 取消 Queued Task | 正确终止 |
| TASK-008 | 取消 Running Task | 协作式停止 |
| TASK-009 | Task Retry | 幂等 |
| TASK-010 | Process Restart | 正确恢复 |
| TASK-011 | Task History | 事件连续 |
| TASK-012 | 乐观锁冲突 | 不覆盖状态 |
| TASK-013 | Dispatch Failure | 可恢复 |
| TASK-014 | Runtime Failure | 状态明确 |
| TASK-015 | Resource Limited | 正确终态 |
| TASK-016 | Multi-Class Task | Class 结果隔离 |
| TASK-017 | Task Shutdown | 安全关闭 |
| TASK-018 | CLI Task Execution | 共用 Task Service |

---

## 20. 实施任务清单

| 编号 | 任务 | 优先级 |
|---|---|---|
| TASK-T001 | 建立 Task Domain Model | P0 |
| TASK-T002 | 建立 Task State Machine | P0 |
| TASK-T003 | 建立 Task Configuration | P0 |
| TASK-T004 | 实现 Task Repository | P0 |
| TASK-T005 | 实现 Task Event Repository | P0 |
| TASK-T006 | 实现 Dispatch Repository | P0 |
| TASK-T007 | 实现 Task Application Service | P0 |
| TASK-T008 | 实现 Task Queue | P0 |
| TASK-T009 | 实现 Task Scheduler | P0 |
| TASK-T010 | 实现 Task Dispatcher | P0 |
| TASK-T011 | 接入 Task Runtime | P0 |
| TASK-T012 | 接入 Pipeline Runtime | P0 |
| TASK-T013 | 实现 Task Progress | P0 |
| TASK-T014 | 接入 Cancellation Runtime | P0 |
| TASK-T015 | 实现 Retry Policy | P1 |
| TASK-T016 | 实现 Task Recovery | P0 |
| TASK-T017 | 实现 Task History | P0 |
| TASK-T018 | 实现 Application Bootstrap 集成 | P0 |
| TASK-T019 | 实现 Failure Injection Tests | P0 |
| TASK-T020 | 完成 Task Integration Tests | P0 |

---

## 21. WF-105 完成标准

- [ ] Task Domain Model 完成。
- [ ] Task State Machine 完成。
- [ ] Task Repository 完成。
- [ ] Task Event Repository 完成。
- [ ] Dispatch Repository 完成。
- [ ] Task Application Service 完成。
- [ ] Task Queue 完成。
- [ ] Task Scheduler 完成。
- [ ] Task Dispatcher 完成。
- [ ] Task Runtime 集成完成。
- [ ] Pipeline Runtime 集成完成。
- [ ] Task Progress 完成。
- [ ] Task Cancellation 完成。
- [ ] Retry Policy 完成。
- [ ] Task Recovery 完成。
- [ ] Task History 完成。
- [ ] SQLite 事务一致性测试通过。
- [ ] 并发调度测试通过。
- [ ] 进程异常退出恢复测试通过。
- [ ] 单 Class 和多 Class 任务测试通过。
- [ ] Desktop/CLI 共用 Task Service 验证通过。

**核心验收条件：用户提交一个反编译任务后，系统能够持久化任务、自动调度、执行 Pipeline、报告真实进度、响应取消，并在应用重启后正确处理未完成任务。**

---

## 22. 下一工作包

下一工作包：

**JRX-M5-WF-106《Result Management 实施方案》**

重点实现：

- Result Domain Model。
- Task Result 与 Pipeline Result 映射。
- Class Result。
- Method Result。
- Result Repository。
- Result Query。
- Result Pagination。
- Result Filtering。
- Result Diagnostics Association。
- Result Provenance Association。
- Result History。
- Result Aggregation。
- Result Application Service。
- Result Integration Tests。

继续沿用 M5 原定 12 个工作包，不新增规范系列。