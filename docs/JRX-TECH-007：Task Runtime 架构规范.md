# JRX-TECH-007：Task Runtime 架构规范

- **规范编号**：JRX-TECH-007
- **规范名称**：Task Runtime 架构规范
- **所属产品**：Classveil
- **所属系列**：JRX-TECH 技术架构与工程实现系列
- **版本**：1.0
- **状态**：设计基线
- **适用范围**：Application、Task Runtime、Engine、Event、Persistence
- **上游规范**：JRX-TECH-001 至 JRX-TECH-006
- **核心关联规范**：JRX-CORE-012《反编译协调与质量评估规范》

---

## 1. 规范目标

本规范定义 Classveil 应用级任务运行时（Task Runtime）的架构、职责、任务状态、调度模型、并发控制、取消机制和生命周期管理。

Classveil 的反编译和分析任务可能包含大量 Class 文件，执行时间和资源消耗存在较大差异。Task Runtime 必须提供统一的执行管理能力，避免 Desktop、CLI 和 Agent Skill 各自实现任务管理。

本规范重点解决：

1. 如何统一提交和管理分析任务。
2. 如何定义任务状态机和合法状态转换。
3. 如何调度多个任务。
4. 如何限制并发任务数量和资源占用。
5. 如何隔离不同任务的运行上下文。
6. 如何实现取消、超时和异常终止。
7. 如何观察任务进度和查询任务结果。
8. 如何处理任务完成与结果持久化之间的一致性。
9. 如何管理任务运行时资源和线程生命周期。

本规范只定义应用级 Task Runtime，不重新定义 Engine 内部 Pipeline、Stage、Dependency Graph 和 Scheduler。

## 2. Task Runtime 定位

### 2.1 架构位置

Task Runtime 位于 Application Layer 与 Core Engine 之间，负责应用任务的执行生命周期管理。

```mermaid
flowchart TB
    subgraph Presentation["Presentation"]
        DESKTOP["Desktop"]
        CLI["CLI"]
        SKILL["Agent Skill"]
    end

    subgraph Application["Application Layer"]
        FACADE["Application Facade"]
        USECASE["Use Cases"]
        TASKSERVICE["Task Application Service"]
    end

    subgraph Runtime["Task Runtime"]
        SUBMIT["Task Submission"]
        SCHEDULER["Task Scheduler"]
        EXECUTOR["Task Executor"]
        LIFECYCLE["Lifecycle Manager"]
        CONTEXT["Task Context"]
        EVENT["Task Event Manager"]
    end

    subgraph Core["Core Engine"]
        ENGINE["Core Engine"]
        PIPELINE["Pipeline Runtime"]
    end

    subgraph Infra["Infrastructure"]
        REPO["Task Repository"]
        RESOURCE["Resource Manager"]
    end

    DESKTOP --> FACADE
    CLI --> FACADE
    SKILL --> CLI
    FACADE --> USECASE
    USECASE --> TASKSERVICE
    TASKSERVICE --> SUBMIT
    SUBMIT --> SCHEDULER
    SCHEDULER --> EXECUTOR
    EXECUTOR --> ENGINE
    ENGINE --> PIPELINE
    EXECUTOR --> LIFECYCLE
    CONTEXT --> EXECUTOR
    LIFECYCLE --> EVENT
    LIFECYCLE --> REPO
    SCHEDULER --> RESOURCE
```

### 2.2 职责定义

| 职责 | 说明 |
|---|---|
| Task Submission | 接收应用任务提交 |
| Task Validation | 检查任务提交条件 |
| Task Scheduling | 决定任务执行时机 |
| Task Execution | 管理任务执行入口 |
| Task Lifecycle | 管理任务状态转换 |
| Task Context | 管理任务级上下文 |
| Task Cancellation | 统一取消控制 |
| Task Timeout | 管理任务超时 |
| Concurrency Control | 控制并发执行 |
| Resource Coordination | 协调任务级资源限制 |
| Event Management | 管理任务事件 |
| Task Query | 提供任务状态查询 |
| Task Recovery | 处理可恢复的任务异常状态 |

### 2.3 明确不负责的职责

Task Runtime 不负责：

- 字节码解析。
- 反编译算法。
- IR 分析。
- Engine 内部 Stage 调度。
- Engine 内部依赖图计算。
- SQLite 具体实现。
- Desktop 界面更新。
- CLI 终端输出。
- Agent 对话管理。

## 3. 设计原则

| 原则 | 说明 |
|---|---|
| Centralized Lifecycle | 任务生命周期统一管理 |
| Bounded Concurrency | 并发数量必须有界 |
| Explicit State Machine | 状态转换必须明确 |
| Cooperative Cancellation | 采用协作式取消 |
| Task Isolation | 不同任务之间相互隔离 |
| Resource Awareness | 执行前后管理资源 |
| Observable Execution | 状态和进度可查询 |
| Failure Isolation | 单任务失败不影响其他任务 |
| Predictable Shutdown | 支持有序关闭 |
| Local-first | V1 不依赖远程调度 |

## 4. Task 模型

### 4.1 Task 定义

Task 表示用户提交的一次完整应用级分析操作。

例如：

- 对单个 Class 执行反编译。
- 对一个 JAR 执行批量反编译。
- 对一个 WAR 执行结构检查。
- 对多个 Class 执行关联分析。

Task 不等同于 Engine Pipeline。

一个 Task 可以包含一次或多次 Engine 调用，但 V1 原则上采用一个 Task 对应一个主要 Engine Execution 的简单模型。

### 4.2 Task 结构

```rust
pub struct Task {
    pub task_id: TaskId,
    pub request_id: RequestId,
    pub task_type: TaskType,
    pub state: TaskState,
    pub priority: TaskPriority,
    pub created_at: Timestamp,
    pub started_at: Option<Timestamp>,
    pub completed_at: Option<Timestamp>,
}
```

任务的完整输入、配置快照和结果摘要应由相关 Contract 与持久化模型保存，不应将所有大型数据直接嵌入 Task 对象。

### 4.3 TaskType

```rust
pub enum TaskType {
    InspectClass,
    DecompileClass,
    InspectArchive,
    DecompileArchive,
    AnalyzeClass,
    AnalyzeArchive,
    ExportArtifacts,
}
```

TaskType 用于任务分类、统计和调度策略，不应承载完整的业务参数。

### 4.4 TaskPriority

V1 采用有限优先级：

```rust
pub enum TaskPriority {
    Low,
    Normal,
    High,
}
```

约束：

- 默认优先级为 Normal。
- 不提供无限制的用户自定义优先级。
- 高优先级不代表可以突破资源限制。
- 防止长期低优先级任务饥饿。
- 具体公平调度算法由 Scheduler 实现。

## 5. Task State Machine

### 5.1 状态定义

```rust
pub enum TaskState {
    Submitted,
    Queued,
    Starting,
    Running,
    Cancelling,
    Persisting,
    Completed,
    CompletedWithWarnings,
    Partial,
    Failed,
    Cancelled,
    Interrupted,
}
```

状态语义：

| 状态 | 含义 | 终态 |
|---|---|---|
| Submitted | 已接受提交 | 否 |
| Queued | 等待调度 | 否 |
| Starting | 正在准备执行 | 否 |
| Running | 正在执行 | 否 |
| Cancelling | 正在执行取消流程 | 否 |
| Persisting | 正在完成结果持久化 | 否 |
| Completed | 成功完成 | 是 |
| CompletedWithWarnings | 成功完成但存在警告 | 是 |
| Partial | 部分成功 | 是 |
| Failed | 失败 | 是 |
| Cancelled | 已取消 | 是 |
| Interrupted | 运行中断，等待恢复或人工处理 | 是 |

`Interrupted` 表示任务因进程异常退出等原因未能完成，不应直接等同于 `Failed`。

### 5.2 状态转换图

```mermaid
stateDiagram-v2
    [*] --> Submitted
    Submitted --> Queued
    Submitted --> Failed

    Queued --> Starting
    Queued --> Cancelled
    Queued --> Failed

    Starting --> Running
    Starting --> Cancelling
    Starting --> Failed

    Running --> Cancelling
    Running --> Persisting
    Running --> Failed

    Cancelling --> Persisting
    Cancelling --> Cancelled
    Cancelling --> Failed

    Persisting --> Completed
    Persisting --> CompletedWithWarnings
    Persisting --> Partial
    Persisting --> Failed
    Persisting --> Cancelled

    Completed --> [*]
    CompletedWithWarnings --> [*]
    Partial --> [*]
    Failed --> [*]
    Cancelled --> [*]
    Interrupted --> [*]
```

### 5.3 状态转换约束

1. 所有状态转换必须经过 Lifecycle Manager。
2. 不允许 Presentation 直接修改任务状态。
3. 不允许跳过必要的中间状态。
4. 终态任务不得重新进入运行状态。
5. 任务取消必须考虑已生成的结果和产物。
6. 任务状态必须与 Engine 执行状态保持语义映射。
7. 持久化失败不得伪装成 Completed。

### 5.4 Engine 与 Task 状态映射

| Engine ExecutionStatus | Task 最终状态 |
|---|---|
| Completed | Completed |
| CompletedWithWarnings | CompletedWithWarnings |
| Partial | Partial |
| Failed | Failed |
| Cancelled | Cancelled |

如果 Engine 执行完成但 Application 仍在持久化结果，Task 应保持 Persisting，直到应用级完成条件满足。

## 6. Task Submission

### 6.1 提交流程

```mermaid
sequenceDiagram
    participant P as Presentation
    participant A as Application
    participant T as Task Runtime
    participant R as Task Repository
    participant S as Scheduler

    P->>A: Submit Request
    A->>A: Validate Request
    A->>T: Submit Task
    T->>T: Create Task Context
    T->>R: Save Submitted Task
    R-->>T: Saved
    T->>S: Enqueue Task
    S-->>T: Accepted
    T-->>A: TaskSubmission
    A-->>P: Task ID + Initial State
```

### 6.2 提交结果

```rust
pub struct TaskSubmission {
    pub task_id: TaskId,
    pub state: TaskState,
    pub submitted_at: Timestamp,
}
```

提交成功只表示任务被接受，不代表 Engine 已经开始执行。

### 6.3 提交失败

以下情况可以拒绝提交：

- 请求不合法。
- 输入资源不可用。
- 超出最大排队任务数。
- 任务资源预算无法接受。
- Runtime 正在关闭。
- 存储服务不可用，无法建立必要任务记录。

拒绝提交必须返回明确错误，不得创建无法追踪的后台任务。

## 7. Task Scheduler

### 7.1 职责

Scheduler 负责管理已提交任务的执行顺序和执行许可。

它不负责 Engine 内部 Pipeline 的 Stage 调度。

### 7.2 调度模型

V1 采用本地有界任务队列：

```mermaid
flowchart TB
    SUBMIT["Task Submission"]
    QUEUE["Bounded Task Queue"]
    SELECT["Task Selector"]
    LIMIT["Concurrency Gate"]
    EXEC["Task Executor"]
    FINISH["Task Completion"]

    SUBMIT --> QUEUE
    QUEUE --> SELECT
    SELECT --> LIMIT
    LIMIT --> EXEC
    EXEC --> FINISH
    FINISH --> SELECT
```

### 7.3 调度策略

V1 推荐：

- 默认 FIFO。
- 支持有限优先级。
- 同优先级任务保持基本先来先服务。
- 对长期等待任务提供公平性保障。
- 不支持用户自定义调度插件。

### 7.4 队列限制

必须定义：

- 最大排队任务数。
- 最大运行任务数。
- 最大单任务资源预算。
- 最大任务等待时间（如产品策略启用）。
- Runtime 关闭时的排队任务处理策略。

当队列达到上限时，必须拒绝新任务或返回明确的队列满状态，不得无限积压。

## 8. 并发控制

### 8.1 并发模型

Task Runtime 与 Engine 内部并行执行必须分层管理。

| 层级 | 并发控制责任 |
|---|---|
| Task Runtime | 同时运行多少个应用任务 |
| Engine Pipeline Runtime | 单个任务内部 Stage 并行度 |
| Resource Runtime | CPU、内存和临时存储预算 |

三个层级必须协调，避免并发叠加造成资源失控。

### 8.2 全局并发限制

V1 必须支持：

- 最大并发任务数。
- 最大排队任务数。
- 最大单任务内存预算。
- 最大单任务临时存储预算。
- 最大单任务执行时间（可配置）。

并发数不得简单地根据 CPU 核心数无限放大。

### 8.3 资源预算分配

建议每个任务创建独立预算：

```rust
pub struct TaskResourceBudget {
    pub max_memory_bytes: u64,
    pub max_temporary_bytes: u64,
    pub max_execution_millis: Option<u64>,
    pub max_parallelism: usize,
}
```

预算必须与 ResourceLimits 保持一致。

### 8.4 资源隔离

不同任务之间：

- 不共享可变 Engine 内部状态。
- 不共享可变分析上下文。
- 可以共享不可变缓存数据。
- 共享资源必须有并发安全保障。
- 单任务资源超限不得直接影响其他任务。

## 9. Task Context

### 9.1 定义

TaskContext 是任务执行期间的上下文容器。

```rust
pub struct TaskContext {
    pub task_id: TaskId,
    pub request_id: RequestId,
    pub cancellation: CancellationToken,
    pub resource_budget: TaskResourceBudget,
    pub metadata: TaskMetadata,
}
```

### 9.2 上下文内容

TaskContext 可以包含：

- Task ID。
- Request ID。
- 分析配置快照。
- 资源预算。
- 取消令牌。
- 任务级事件发送端。
- 诊断关联上下文。
- 临时资源生命周期管理器。

### 9.3 上下文约束

- 每个 Task 必须拥有独立 Context。
- Context 不得包含 GUI State。
- Context 不得依赖 CLI 参数结构。
- Context 不得保存无界大型分析数据。
- Context 生命周期必须与任务执行生命周期关联。

## 10. Cancellation

### 10.1 取消模型

Classveil V1 采用协作式取消。

Cancellation Token 应能够从 Application 传播到 Task Runtime，再传播到 Engine Pipeline。

```mermaid
flowchart TD
    USER["User Cancel"]
    APP["Application"]
    TOKEN["Cancellation Token"]
    TASK["Task Runtime"]
    ENGINE["Engine"]
    PIPELINE["Pipeline Stages"]
    CLEANUP["Resource Cleanup"]
    RESULT["Preserve Completed Results"]

    USER --> APP
    APP --> TOKEN
    TOKEN --> TASK
    TASK --> ENGINE
    ENGINE --> PIPELINE
    PIPELINE --> CLEANUP
    CLEANUP --> RESULT
```

### 10.2 取消行为

- 排队任务：从队列移除并转为 Cancelled。
- Starting 任务：阻止进入后续执行阶段。
- Running 任务：传播取消信号。
- Cancelling 任务：等待协作式退出。
- Persisting 任务：根据持久化提交点决定是否完成当前必要提交。

### 10.3 取消约束

1. 不得通过强制终止线程实现正常取消。
2. Engine 必须在安全检查点响应取消。
3. 取消后必须释放任务独占资源。
4. 已完整生成并确认的产物可以保留。
5. 不完整产物不得标记为有效产物。
6. 取消请求重复执行必须安全。
7. 取消超时必须有明确诊断和恢复策略。

### 10.4 取消结果

取消后的任务可以包含部分结果。

Cancelled 表示任务终止方式为取消，不意味着没有产物。

结果摘要必须明确标识已完成、未完成和失败的条目。

## 11. Timeout

### 11.1 超时类型

| 类型 | 说明 |
|---|---|
| Queue Timeout | 等待调度时间超过限制 |
| Execution Timeout | 任务执行时间超过限制 |
| Input Timeout | 输入读取超时 |
| Artifact Timeout | 产物交付超时 |
| Shutdown Timeout | Runtime 关闭等待超时 |

### 11.2 超时策略

- 超时触发取消流程。
- 超时不得绕过资源清理。
- 超时必须产生结构化诊断。
- 超时状态与普通用户取消应可区分。
- 已生成的有效产物应尽可能保留。

V1 可以统一将执行超时映射为失败或取消类终态，但必须通过明确的终止原因字段区分。

## 12. Task Events

### 12.1 事件类型

Task Runtime 负责应用级任务事件：

```rust
pub enum TaskEvent {
    Submitted,
    Queued,
    Started,
    Progress(TaskProgress),
    Diagnostic(Diagnostic),
    ArtifactAvailable(ArtifactDescriptor),
    CancellationRequested,
    Persisting,
    Completed(TaskSummary),
    Failed(TaskFailure),
    Cancelled(TaskSummary),
    Interrupted(TaskFailure),
}
```

### 12.2 Engine Event 与 Task Event

两者职责不同：

| Engine Event | Task Event |
|---|---|
| 描述 Engine 阶段 | 描述应用任务状态 |
| 描述 Class 分析进度 | 描述任务整体进度 |
| 描述 Engine 诊断 | 关联并转发应用诊断 |
| 描述 Engine 产物生成 | 描述产物交付状态 |
| 描述 Engine 执行终态 | 描述应用任务终态 |

Task Runtime 不应简单复制所有 Engine Event。必须经过事件转换、关联和必要的节流处理。

### 12.3 事件持久化

V1 不要求将所有高频进度事件写入 SQLite。

建议持久化：

- 任务提交。
- 任务开始。
- 任务状态转换。
- 任务终态。
- 关键诊断摘要。
- 产物交付记录。

详细事件流可以在内存中维护，并按产品需要导出。

## 13. Task Query

### 13.1 查询能力

Task Runtime 必须支持：

- 根据 Task ID 查询状态。
- 查询任务摘要。
- 查询运行进度。
- 查询执行时间。
- 查询取消状态。
- 查询结果是否可用。
- 查询任务失败原因。

### 13.2 查询模型

```rust
pub struct TaskStatusView {
    pub task_id: TaskId,
    pub state: TaskState,
    pub progress: Option<TaskProgress>,
    pub created_at: Timestamp,
    pub started_at: Option<Timestamp>,
    pub completed_at: Option<Timestamp>,
    pub failure: Option<TaskFailure>,
}
```

查询模型属于应用层视图，不应直接返回内部执行器对象。

### 13.3 查询一致性

- 正在执行的任务允许返回最新已观察状态。
- 终态任务必须能够从持久化记录恢复查询。
- 不得将缓存中的过期状态覆盖更新后的持久化状态。

## 14. Runtime Shutdown

### 14.1 关闭目标

Runtime 必须能够有序关闭，避免应用退出时留下不可追踪的任务。

### 14.2 关闭流程

```mermaid
flowchart TD
    A["Shutdown Requested"]
    B["Reject New Tasks"]
    C["Stop Scheduler"]
    D["Cancel or Drain Running Tasks"]
    E["Wait for Safe Checkpoints"]
    F["Persist Task States"]
    G["Release Runtime Resources"]
    H["Shutdown Completed"]

    A --> B --> C --> D --> E --> F --> G --> H
```

### 14.3 关闭策略

V1 支持：

- Graceful Shutdown。
- Cancel Pending Tasks。
- Cooperative Cancellation for Running Tasks。
- Bounded Shutdown Wait。

应用关闭时不得默认强制中断所有线程。

### 14.4 异常退出

如果进程异常退出：

- 未完成任务不能恢复为 Running。
- 启动时应识别上次未完成的任务。
- 将其标记为 Interrupted 或进入待恢复检查状态。
- 已完成产物应保留。
- 未完成临时产物应进行清理或隔离。

V1 不要求恢复 Engine 的中间计算状态，也不承诺断点续算。

## 15. Task Persistence

### 15.1 持久化原则

Task Runtime 使用 Repository Port 管理任务记录。

SQLite 的具体表结构、索引和事务策略由 JRX-TECH-011 定义。

### 15.2 持久化内容

| 数据 | 是否持久化 |
|---|---|
| Task ID | 必须 |
| Request ID | 必须 |
| Task Type | 必须 |
| Task State | 必须 |
| 创建时间 | 必须 |
| 开始时间 | 必须 |
| 结束时间 | 必须 |
| 输入摘要 | 必须 |
| 配置快照 | 必须 |
| 结果摘要 | 完成后必须 |
| 失败原因 | 如有必须 |
| 高频进度事件 | 不要求 |
| 完整 Engine 内部状态 | 不允许 |

### 15.3 状态提交

关键状态转换必须可靠持久化。

若状态持久化失败：

- 不得向用户报告该状态已可靠保存。
- 应产生持久化诊断。
- 根据当前执行阶段决定是否继续或终止任务。
- 终态提交失败必须进入可恢复处理流程。

## 16. 并发安全与线程模型

### 16.1 基本要求

Task Runtime 必须保证：

- 多任务并发安全。
- Task Context 独立。
- Cancellation Token 线程安全。
- Event Channel 具有明确容量。
- 共享缓存只读或具备同步保护。
- Runtime Shutdown 与任务提交之间不存在竞态。

### 16.2 线程模型

V1 可以使用 Rust 标准线程或成熟的本地执行 Runtime，但必须统一封装。

不得让 Application Service 直接创建和管理大量临时线程。

推荐将执行器、线程池和并发许可封装在 Task Runtime 内部。

具体线程池和 Pipeline 内部并发策略在 JRX-TECH-008 中进一步规定。

## 17. 安全与资源治理

Task Runtime 必须执行：

1. 任务并发上限。
2. 队列长度上限。
3. 单任务资源预算。
4. 任务执行时间限制。
5. 取消响应检查。
6. 临时资源回收。
7. 任务间状态隔离。
8. 异常任务隔离。
9. 关闭期间提交保护。
10. 资源使用诊断。

任何单个任务不得无限制占用本地 CPU、内存或磁盘空间。

## 18. 测试要求

| 测试类别 | 验证内容 |
|---|---|
| State Machine Tests | 合法状态转换 |
| Submission Tests | 提交与拒绝 |
| Queue Tests | 队列上限与顺序 |
| Concurrency Tests | 最大并发约束 |
| Isolation Tests | 任务上下文隔离 |
| Cancellation Tests | 取消传播和清理 |
| Timeout Tests | 超时处理 |
| Event Tests | 事件顺序和终态唯一 |
| Persistence Tests | 状态可靠保存 |
| Shutdown Tests | 有序关闭 |
| Crash Recovery Tests | 异常退出识别 |
| Stress Tests | 大量任务压力测试 |

## 19. V1 实施范围

### 19.1 必须实现

- Task Model。
- Task State Machine。
- Task Submission。
- Bounded Task Queue。
- Task Scheduler。
- Task Executor。
- Task Context。
- Cancellation Token。
- Task Resource Budget。
- Concurrency Gate。
- Task Event。
- Task Query。
- Task Persistence Port。
- Graceful Shutdown。
- Interrupted Task Detection。

### 19.2 暂不实现

- 分布式调度。
- 多节点 Worker。
- 任务跨机器迁移。
- 任务断点续算。
- 优先级调度插件。
- DAG 级应用工作流。
- 多用户任务抢占。
- 远程任务代理。
- 独立任务服务器。
- 复杂的任务租约和分布式锁。

## 20. 验收标准

1. 所有应用级任务通过统一 Task Runtime 管理。
2. Task 状态具有明确状态机。
3. 不同任务之间具有独立执行上下文。
4. 队列和并发均有容量上限。
5. 单任务失败不会默认导致其他任务失败。
6. 取消信号能够从 Application 传播到 Engine。
7. 取消后可以保留已完成的有效结果。
8. 超时具有明确的终止原因。
9. 任务进度可以查询。
10. 任务终态具有可靠持久化机制。
11. 应用关闭时能够有序处理任务。
12. 异常退出后未完成任务不会被误判为 Running。
13. Task Runtime 不承担 Engine 内部 Pipeline 调度。
14. Desktop、CLI 和 Agent Skill 共享同一任务运行时。
15. 运行时资源使用受到明确约束。

## 21. 设计决策汇总

| 决策项 | 最终决策 |
|---|---|
| 任务模型 | 应用级 Task |
| 生命周期 | 显式状态机 |
| 调度方式 | 本地有界队列 |
| 默认调度 | FIFO |
| 优先级 | Low / Normal / High |
| 并发控制 | 全局 + 单任务预算 |
| 上下文 | 独立 TaskContext |
| 取消 | 协作式取消 |
| 超时 | 超时触发受控终止 |
| 事件 | 应用级结构化事件 |
| 查询 | TaskStatusView |
| 持久化 | Repository Port |
| 关闭 | Graceful Shutdown |
| 异常退出 | Interrupted 状态识别 |
| 分布式执行 | V1 不引入 |
| 断点续算 | V1 不实现 |

---

**本规范结论**

JRX-TECH-007 建立 Classveil 的应用级任务运行时。通过显式状态机、有界调度、任务隔离、协作式取消和可靠状态管理，使反编译和分析任务能够在 Desktop、CLI 与 Agent Skill 等入口下统一执行。

Task Runtime 管理的是完整应用任务；Engine Pipeline Runtime 管理的是单个任务内部的计算流程。两者必须保持清晰边界。