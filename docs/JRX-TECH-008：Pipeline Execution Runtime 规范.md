# JRX-TECH-008：Pipeline Execution Runtime 规范

- **规范编号**：JRX-TECH-008
- **规范名称**：Pipeline Execution Runtime 规范
- **所属产品**：Classveil
- **所属系列**：JRX-TECH 技术架构与工程实现系列
- **版本**：1.0
- **状态**：设计基线
- **适用范围**：Core Engine、Pipeline Runtime、Analysis Stage、Task Runtime
- **上游规范**：JRX-TECH-001 至 JRX-TECH-007
- **核心关联规范**：JRX-CORE-001、JRX-CORE-005 至 JRX-CORE-012

---

## 1. 规范目标

本规范定义 Classveil Core Engine 内部 Pipeline Execution Runtime 的架构与运行规则。

Classveil 的反编译不是单一算法调用，而是由 Class 文件解析、字节码建模、JVM 语义分析、控制流分析、数据流分析、类型推断、语义恢复、AST 构建和源码生成等多个阶段组成的计算过程。

Pipeline Runtime 负责将这些计算阶段组织成可调度、可观察、可取消、可恢复部分结果的执行图。

本规范重点解决：

1. Pipeline 的结构模型。
2. Stage 的定义与生命周期。
3. Stage 之间的依赖关系。
4. DAG 执行图构建与校验。
5. Stage 调度和并行执行。
6. Stage 输入输出的数据传递。
7. Stage 失败隔离和降级。
8. Pipeline 进度和事件传播。
9. Pipeline 与 Task Runtime 的协作。
10. Pipeline 与资源管理、取消机制的集成。

本规范不重新定义各分析阶段的算法和语义，这些内容由 JRX-CORE 系列负责。

## 2. Pipeline Runtime 定位

### 2.1 两级运行时模型

Classveil 采用两级运行时：

| 运行时 | 管理对象 | 核心职责 |
|---|---|---|
| Task Runtime | 应用级 Task | 提交、排队、任务生命周期、并发控制 |
| Pipeline Runtime | Engine Pipeline | Stage 依赖、执行顺序、阶段并行、结果传递 |

一个 Task 通常对应一个主要 Engine Pipeline。

```mermaid id="t6qf8u"
flowchart TB
    APP["Application Services"]
    TASK["Task Runtime"]
    ENGINE["Core Engine Facade"]
    PIPE["Pipeline Runtime"]
    STAGE1["Class Parsing"]
    STAGE2["Bytecode Modeling"]
    STAGE3["Semantic Analysis"]
    STAGE4["AST Construction"]
    STAGE5["Source Generation"]

    APP --> TASK
    TASK --> ENGINE
    ENGINE --> PIPE
    PIPE --> STAGE1
    STAGE1 --> STAGE2
    STAGE2 --> STAGE3
    STAGE3 --> STAGE4
    STAGE4 --> STAGE5
```

### 2.2 职责边界

Pipeline Runtime 负责：

- Pipeline Definition。
- Pipeline Validation。
- Stage Registry。
- Dependency Graph。
- Ready Stage Selection。
- Stage Execution。
- Stage Result Management。
- Failure Propagation。
- Cancellation Propagation。
- Pipeline Progress。
- Pipeline Diagnostics。
- Pipeline Completion。

Pipeline Runtime 不负责：

- Application Task Queue。
- Desktop 和 CLI 交互。
- SQLite 访问。
- 具体反编译算法。
- Java AST 语义定义。
- 产物最终持久化位置。
- 分布式执行。

## 3. 设计原则

| 原则 | 说明 |
|---|---|
| DAG First | Pipeline 使用有向无环依赖图 |
| Explicit Dependencies | Stage 依赖必须显式定义 |
| Deterministic Scheduling | 调度规则必须明确 |
| Bounded Parallelism | 并行执行数量有界 |
| Typed Stage Contract | Stage 使用强类型输入输出 |
| Immutable Result Sharing | 优先共享不可变结果 |
| Failure Isolation | 局部失败不默认终止全部流程 |
| Cooperative Cancellation | 支持安全检查点取消 |
| Resource Awareness | Stage 执行受资源预算约束 |
| Observable Execution | Pipeline 和 Stage 状态可观察 |

## 4. Pipeline 模型

### 4.1 Pipeline 定义

Pipeline 表示一组具有明确依赖关系的 Stage。

```rust
pub struct PipelineDefinition {
    pub pipeline_id: PipelineId,
    pub version: PipelineVersion,
    pub stages: Vec<StageDefinition>,
    pub dependencies: Vec<StageDependency>,
    pub profile: AnalysisProfile,
}
```

Pipeline Definition 描述执行计划，不包含运行时可变状态。

### 4.2 Pipeline 实例

Pipeline Instance 表示某个任务实际运行的一次 Pipeline。

```rust
pub struct PipelineInstance {
    pub pipeline_id: PipelineId,
    pub execution_id: ExecutionId,
    pub state: PipelineState,
}
```

Definition 与 Instance 必须分离：

- Definition 可以复用。
- Instance 不共享运行时可变状态。
- 不同 Task 必须拥有独立的 Pipeline Instance。
- Definition 不得保存某个任务的执行结果。

### 4.3 Pipeline 状态

```rust
pub enum PipelineState {
    Created,
    Validating,
    Ready,
    Running,
    Cancelling,
    Completed,
    CompletedWithWarnings,
    Partial,
    Failed,
    Cancelled,
}
```

| 状态 | 说明 |
|---|---|
| Created | Pipeline 已创建 |
| Validating | 正在校验执行图 |
| Ready | 可以执行 |
| Running | 正在执行 |
| Cancelling | 正在取消 |
| Completed | 所有必要阶段成功 |
| CompletedWithWarnings | 成功但存在警告 |
| Partial | 部分阶段结果可用 |
| Failed | 无法完成核心目标 |
| Cancelled | 已取消 |

Pipeline 状态与 Task 状态存在映射关系，但不得共用同一个状态枚举。

## 5. Stage 模型

### 5.1 Stage 定义

Stage 是 Pipeline 中最小的可调度计算单元。

```rust
pub struct StageDefinition {
    pub stage_id: StageId,
    pub stage_type: StageType,
    pub required: bool,
    pub failure_policy: StageFailurePolicy,
    pub resource_class: ResourceClass,
}
```

### 5.2 StageType

V1 Stage 类型覆盖核心反编译流程：

| Stage | 职责 |
|---|---|
| InputValidation | 输入验证 |
| ClassParsing | Class 文件解析 |
| ConstantPoolAnalysis | 常量池分析 |
| BytecodeModeling | 字节码模型构建 |
| JVMModeling | JVM 语义模型构建 |
| ControlFlowAnalysis | 控制流分析 |
| DataFlowAnalysis | 数据流分析 |
| TypeInference | 类型推断 |
| SemanticRecovery | Java 语义恢复 |
| ASTConstruction | Java AST 构建 |
| SourceGeneration | Java 源码生成 |
| QualityAssessment | 结果质量评估 |

具体阶段可以根据 Analysis Profile 选择启用。

### 5.3 Stage 生命周期

```rust
pub enum StageState {
    Pending,
    Ready,
    Running,
    Succeeded,
    SucceededWithWarnings,
    Skipped,
    Failed,
    Cancelled,
    Blocked,
}
```

状态含义：

- Pending：尚未满足依赖条件。
- Ready：依赖满足，等待执行。
- Running：正在执行。
- Succeeded：成功完成。
- SucceededWithWarnings：成功但存在警告。
- Skipped：根据配置或依赖条件跳过。
- Failed：执行失败。
- Cancelled：主动取消。
- Blocked：因依赖失败无法执行。

### 5.4 Stage 状态转换

```mermaid
stateDiagram-v2
    [*] --> Pending
    Pending --> Ready
    Pending --> Blocked
    Pending --> Skipped
    Ready --> Running
    Ready --> Cancelled
    Running --> Succeeded
    Running --> SucceededWithWarnings
    Running --> Failed
    Running --> Cancelled
    Succeeded --> [*]
    SucceededWithWarnings --> [*]
    Skipped --> [*]
    Failed --> [*]
    Blocked --> [*]
    Cancelled --> [*]
```

所有 Stage 状态转换由 Pipeline Runtime 管理。

Stage 实现不得直接修改其他 Stage 的状态。

## 6. Dependency Graph

### 6.1 图模型

Pipeline 使用 DAG（Directed Acyclic Graph）表达阶段依赖。

```mermaid
flowchart LR
    A["Class Parsing"]
    B["Constant Pool Analysis"]
    C["Bytecode Modeling"]
    D["JVM Modeling"]
    E["Control Flow Analysis"]
    F["Data Flow Analysis"]
    G["Type Inference"]
    H["Semantic Recovery"]
    I["AST Construction"]
    J["Source Generation"]
    K["Quality Assessment"]

    A --> B
    A --> C
    B --> C
    C --> D
    D --> E
    D --> F
    E --> G
    F --> G
    G --> H
    H --> I
    I --> J
    J --> K
```

该图为逻辑依赖示例，实际 Pipeline 必须根据阶段输入输出契约进行验证。

### 6.2 依赖定义

```rust
pub struct StageDependency {
    pub predecessor: StageId,
    pub successor: StageId,
    pub dependency_type: DependencyType,
}
```

```rust
pub enum DependencyType {
    Required,
    Optional,
}
```

- Required：前置阶段必须成功，后继阶段才能执行。
- Optional：前置阶段结果可用时参与计算；缺失时后继阶段必须能够按约定降级。

Optional 不表示可以忽略所有数据缺失，也不表示允许使用不完整数据伪造成功结果。

### 6.3 图校验

Pipeline 启动前必须完成：

1. Stage ID 唯一性校验。
2. Dependency 引用有效性校验。
3. 循环依赖检测。
4. 必要输入依赖检查。
5. 输出消费者匹配检查。
6. 不可达 Stage 检查。
7. Profile 与 Stage 组合校验。

检测到环路时必须拒绝执行。

### 6.4 拓扑排序

Runtime 必须支持 DAG 拓扑排序。

拓扑排序用于：

- 确定合法执行顺序。
- 识别可并行 Stage。
- 计算阶段依赖状态。
- 判断 Pipeline 是否完成。

具有多个合法执行顺序时，调度器应采用稳定的次序规则，避免不必要的执行顺序波动。

## 7. Stage Contract

### 7.1 输入输出模型

每个 Stage 必须具有明确输入和输出类型。

```rust
pub trait Stage: Send + Sync {
    type Input: Send;
    type Output: Send;

    fn execute(
        &self,
        input: Self::Input,
        context: &StageContext,
    ) -> Result<Self::Output, StageError>;
}
```

此处为同步接口概念示例。具体异步执行接口由工程实现统一决定。

### 7.2 StageContext

```rust
pub struct StageContext {
    pub execution_id: ExecutionId,
    pub stage_id: StageId,
    pub cancellation: CancellationToken,
    pub resource_budget: StageResourceBudget,
}
```

StageContext 不得包含 Presentation 层状态，也不得允许 Stage 任意访问其他 Stage 的内部状态。

### 7.3 Stage Output

Stage 输出应采用明确的数据契约：

```rust
pub struct StageOutput<T> {
    pub value: T,
    pub diagnostics: Vec<Diagnostic>,
    pub metrics: StageMetrics,
}
```

要求：

- 输出必须具有明确类型。
- 诊断与结果分离。
- 指标与业务结果分离。
- 输出原则上不可变。
- 大型输出允许采用受控的流式或句柄引用形式。

### 7.4 Stage 依赖输入

Runtime 负责把依赖 Stage 的输出组装成当前 Stage 的输入。

禁止 Stage 通过全局变量或隐式共享状态读取其他 Stage 的结果。

## 8. Stage Scheduler

### 8.1 调度职责

Scheduler 根据依赖状态选择 Ready Stage，并在资源许可范围内提交执行。

### 8.2 调度流程

```mermaid
flowchart TD
    A["Pipeline Running"]
    B["Evaluate Dependencies"]
    C{"Dependencies Satisfied?"}
    D["Mark Stage Ready"]
    E["Check Resource Budget"]
    F{"Capacity Available?"}
    G["Submit Stage"]
    H["Wait for Completion"]
    I["Update Stage State"]
    J["Reevaluate Graph"]
    K["Pipeline Finalization"]

    A --> B
    B --> C
    C -->|Yes| D
    C -->|No| J
    D --> E
    E --> F
    F -->|Yes| G
    F -->|No| H
    G --> H
    H --> I
    I --> J
    J --> B
    J --> K
```

### 8.3 并行执行

满足以下条件的 Stage 可以并行：

- 相互之间不存在依赖关系。
- 所需输入已经准备完成。
- 输出不会产生未受控的共享可变状态。
- 资源预算允许。
- 不违反 Stage 的执行约束。

### 8.4 并行度

Pipeline 并行度必须受以下因素约束：

- 全局 Engine 并行度。
- Task 资源预算。
- Stage 资源等级。
- 当前系统可用资源。
- 用户配置的资源限制。

不能简单地将所有 Ready Stage 同时提交执行。

### 8.5 调度公平性

V1 采用确定性、可解释的 Stage 调度策略：

1. 先满足依赖关系。
2. 优先调度关键路径上的 Ready Stage。
3. 同等条件下按稳定 Stage 顺序选择。
4. 避免大型非关键阶段长期占用全部执行资源。
5. 资源不足时等待，不得突破预算。

关键路径优化可以作为内部调度策略，但不得改变计算结果语义。

## 9. Stage Result Management

### 9.1 结果管理

Pipeline Runtime 负责管理 Stage 输出的生命周期和可访问性。

```rust
pub struct StageResultDescriptor {
    pub stage_id: StageId,
    pub state: StageState,
    pub output_type: OutputTypeId,
    pub result_handle: Option<ResultHandle>,
}
```

大型 Stage 输出不应被无条件复制到多个消费者。

### 9.2 结果共享

允许：

- 不可变数据共享。
- 引用计数共享。
- 明确生命周期的结果句柄。
- 只读缓存复用。

禁止：

- 未同步的共享可变状态。
- 跨 Pipeline Instance 共享可变结果。
- 结果句柄生命周期不受管理。
- 将所有 Stage 输出永久保留在内存。

### 9.3 结果清理

当某 Stage 的结果不再被任何后继阶段使用，且不属于最终交付结果时，Runtime 可以释放临时结果。

清理策略必须考虑：

- 后继 Stage 是否全部完成。
- 是否存在失败恢复需求。
- 是否需要保留诊断上下文。
- 是否需要生成最终报告。
- 是否有缓存保留要求。

## 10. Failure Isolation

### 10.1 失败策略

```rust
pub enum StageFailurePolicy {
    AbortPipeline,
    ContinueWithPartial,
    SkipDependents,
}
```

| 策略 | 行为 |
|---|---|
| AbortPipeline | 终止整个 Pipeline |
| ContinueWithPartial | 尝试使用已有结果继续 |
| SkipDependents | 阻止依赖该阶段的后继阶段 |

### 10.2 失败传播

```mermaid
flowchart TD
    A["Stage Failed"]
    B{"Failure Policy"}
    C["Abort Pipeline"]
    D["Continue with Partial"]
    E["Block Dependents"]
    F["Collect Diagnostics"]
    G["Assess Remaining Stages"]
    H["Finalize Pipeline"]

    A --> B
    B -->|Abort| C
    B -->|Partial| D
    B -->|Skip| E
    C --> F
    D --> F
    E --> F
    F --> G
    G --> H
```

### 10.3 部分成功

例如：

- Class Parsing 成功。
- Bytecode Modeling 成功。
- Control Flow Analysis 失败。
- AST Construction 仍可基于其他可用结果执行。

Runtime 必须根据依赖关系和失败策略决定后续执行，而不是将所有阶段统一视为成功或失败。

### 10.4 核心阶段失败

如果某个核心必需阶段失败，导致最终目标无法完成，则 Pipeline 应返回 Failed 或 Partial，具体取决于是否仍存在可交付结果。

失败阶段必须产生诊断，不能静默跳过。

## 11. Cancellation

### 11.1 取消传播

取消信号由 Task Runtime 提供，并传播到 Pipeline Runtime。

Pipeline Runtime 再将取消信号传播到正在执行的 Stage。

### 11.2 取消处理

- Pending Stage：取消。
- Ready Stage：不再提交。
- Running Stage：协作式取消。
- 已完成 Stage：保留结果。
- 未完成 Stage：根据安全检查点清理。
- Pipeline：进入 Cancelling，最终转为 Cancelled。

### 11.3 取消约束

- Stage 必须在适当检查点检查取消状态。
- 不得强制终止线程。
- 取消期间必须等待必要资源清理。
- 不得将未完成 Stage 标记为 Succeeded。
- 已完成且完整的结果应尽可能保留。

## 12. Resource Governance

### 12.1 资源分类

```rust
pub enum ResourceClass {
    Lightweight,
    CpuBound,
    MemoryIntensive,
    IoBound,
}
```

### 12.2 Stage 资源约束

每个 Stage 可以声明：

- CPU 并行需求。
- 内存预算。
- 临时存储预算。
- 执行时间限制。
- 是否允许并行执行。
- 是否需要独占资源。

### 12.3 资源许可

Scheduler 提交 Stage 前必须取得资源许可。

资源不足时：

- Stage 保持 Ready。
- 不得占用无界等待线程。
- 资源释放后重新评估。
- 任务取消后立即撤销未使用的资源许可。

### 12.4 防止并行放大

例如一个 Task 同时分析 10 个 Class，每个 Class 的 Pipeline 又启动 8 个 Stage。

如果没有全局资源协调，就可能形成过量线程和内存占用。

因此必须由 Task Runtime 与 Pipeline Runtime 共享或协调资源预算，而不是分别独立放大并发度。

## 13. Pipeline Events

### 13.1 事件模型

Pipeline Runtime 产生以下事件：

```rust
pub enum PipelineEvent {
    PipelineStarted,
    StageReady(StageId),
    StageStarted(StageId),
    StageProgress(StageProgress),
    StageCompleted(StageId),
    StageFailed(StageFailure),
    StageSkipped(StageId),
    PipelineProgress(PipelineProgress),
    PipelineCompleted(PipelineSummary),
    PipelineFailed(PipelineFailure),
    PipelineCancelled,
}
```

### 13.2 事件要求

- 事件必须关联 Execution ID。
- Stage 事件必须关联 Stage ID。
- Pipeline 事件必须具有单调递增序列号。
- 高频进度事件可以合并。
- 关键状态事件不得静默丢失。
- 终态事件只能出现一次。

### 13.3 进度计算

Pipeline Progress 不应简单地对 Stage 百分比取平均。

应综合考虑：

- 已完成 Stage。
- 当前执行 Stage。
- Stage 预计工作量（仅在有可靠估计时使用）。
- 未知工作量阶段。

如果无法获得可靠工作量估计，可以提供阶段计数进度，而不是制造虚假的精确百分比。

## 14. Pipeline Profiles

### 14.1 Profile 关联

Pipeline Runtime 必须支持 JRX-CORE-012 定义的 P0、P1、P2 分析档位。

| Profile | 执行目标 | Pipeline 策略 |
|---|---|---|
| P0 | 基础结构检查与快速恢复 | 最小必要阶段 |
| P1 | 常规反编译与语义恢复 | 标准阶段组合 |
| P2 | 深度分析与质量评估 | 完整分析阶段组合 |

### 14.2 Profile 构建

Profile 决定：

- 哪些 Stage 被启用。
- 哪些依赖成为必要依赖。
- 哪些分析结果需要保留。
- 哪些阶段属于最终交付目标。

Profile 不直接决定具体线程数量和内存限制。

### 14.3 Pipeline Definition 复用

相同 Profile 和相同功能配置可以复用 Pipeline Definition。

但每次任务必须创建新的 Pipeline Instance。

## 15. Incremental Execution 与 Cache

### 15.1 V1 原则

V1 支持有限的 Stage 结果缓存，但不实现复杂的跨任务增量 Pipeline。

### 15.2 缓存条件

缓存结果必须考虑：

- 输入内容摘要。
- Stage 类型。
- Stage 实现版本。
- Stage 配置摘要。
- 依赖结果摘要。
- Contract 版本。

### 15.3 缓存安全

- 不得复用不完整结果。
- 不得忽略 Stage 版本变化。
- 不得跨不同输入错误复用结果。
- 缓存结果必须通过类型和完整性校验。
- 缓存命中不得改变最终结果语义。

缓存的具体存储与淘汰策略由 JRX-TECH-010 规定。

## 16. Pipeline 与 Task Runtime 协作

### 16.1 职责对照

| 能力 | Task Runtime | Pipeline Runtime |
|---|---|---|
| 任务提交 | 负责 | 不负责 |
| 任务队列 | 负责 | 不负责 |
| 应用任务并发 | 负责 | 不负责 |
| Pipeline 创建 | 协调 | 负责 |
| Stage 依赖 | 不负责 | 负责 |
| Stage 调度 | 不负责 | 负责 |
| Stage 并行 | 不负责 | 负责 |
| 任务取消 | 发起 | 执行传播 |
| Stage 取消 | 不负责 | 负责 |
| 任务状态 | 负责 | 提供执行结果 |
| Pipeline 状态 | 不负责 | 负责 |
| 最终结果汇总 | 协调 | 提供 Pipeline Summary |

### 16.2 协作流程

```mermaid
sequenceDiagram
    participant APP as Application
    participant TASK as Task Runtime
    participant ENGINE as Engine
    participant PIPE as Pipeline Runtime
    participant STAGE as Stage Executor

    APP->>TASK: Submit Task
    TASK->>ENGINE: Execute Request
    ENGINE->>PIPE: Create Pipeline Instance
    PIPE->>PIPE: Validate DAG
    PIPE->>STAGE: Schedule Ready Stages
    STAGE-->>PIPE: Stage Results
    PIPE->>PIPE: Update Dependency Graph
    PIPE->>STAGE: Schedule Next Stages
    PIPE-->>ENGINE: Pipeline Summary
    ENGINE-->>TASK: Engine Response
    TASK-->>APP: Task Result
```

## 17. V1 实施范围

### 17.1 必须实现

- Pipeline Definition。
- Pipeline Instance。
- Stage Definition。
- Stage Lifecycle。
- DAG Dependency Graph。
- Cycle Detection。
- Topological Ordering。
- Ready Stage Selection。
- Bounded Stage Scheduler。
- Typed Stage Input/Output。
- Stage Result Management。
- Failure Policy。
- Cancellation Propagation。
- Pipeline Events。
- Pipeline Progress。
- Profile-based Pipeline Construction。
- 基础 Stage Cache 接口。

### 17.2 暂不实现

- 分布式 DAG。
- 远程 Stage Executor。
- 跨机器 Pipeline。
- 动态用户脚本 Stage。
- 第三方插件 Stage Runtime。
- 可视化 Pipeline 编辑器。
- 任意运行时动态修改 DAG。
- 复杂的自动重试策略引擎。
- 跨进程 Stage 数据共享。

## 18. 测试要求

| 测试类别 | 验证内容 |
|---|---|
| Definition Tests | Pipeline 定义合法性 |
| DAG Tests | 循环检测和拓扑排序 |
| Dependency Tests | Required / Optional 依赖 |
| Stage Lifecycle Tests | 状态转换 |
| Scheduler Tests | Ready Stage 选择 |
| Parallel Tests | 并行执行约束 |
| Result Tests | Stage 输出生命周期 |
| Failure Tests | 失败传播与隔离 |
| Cancellation Tests | 取消传播 |
| Resource Tests | 并行度与资源预算 |
| Event Tests | 事件顺序和完整性 |
| Profile Tests | P0/P1/P2 阶段组合 |
| Cache Tests | 缓存命中与失效 |

## 19. 验收标准

1. Pipeline 使用明确的 DAG 表达 Stage 依赖。
2. Pipeline Definition 与 Instance 分离。
3. 所有 Stage 具有明确输入和输出。
4. Stage 状态由 Runtime 统一管理。
5. 循环依赖在执行前被检测。
6. 无依赖冲突的 Stage 可以并行。
7. 并行度受 Task 资源预算约束。
8. Stage 输出具有明确生命周期。
9. 不同 Pipeline Instance 不共享可变状态。
10. Stage 失败支持隔离、跳过依赖和部分成功策略。
11. 取消能够传播到运行中的 Stage。
12. Pipeline 进度可以通过结构化事件观察。
13. P0/P1/P2 能够构建不同阶段组合。
14. 缓存结果具有明确失效条件。
15. Pipeline Runtime 不承担应用级任务排队。
16. Pipeline Runtime 不依赖 SQLite 或具体文件系统实现。
17. Pipeline Runtime 不依赖 Desktop、CLI 或 Agent Skill。

## 20. 设计决策汇总

| 决策项 | 最终决策 |
|---|---|
| 执行模型 | DAG Pipeline |
| 运行实例 | Definition + Instance |
| Stage | 强类型输入输出 |
| 依赖 | Required / Optional |
| 图校验 | 启动前完成 |
| 调度 | Ready Stage Scheduler |
| 并行 | 有界并行 |
| 结果共享 | 不可变共享优先 |
| 失败策略 | Abort / Partial / Skip Dependents |
| 取消 | 协作式传播 |
| 进度 | 结构化事件 |
| Profile | P0 / P1 / P2 |
| 缓存 | 有限 Stage Cache |
| 远程执行 | V1 不引入 |
| 动态 DAG | V1 不支持 |

---

**本规范结论**

JRX-TECH-008 确立 Classveil Engine 内部 Pipeline Runtime 的执行模型：使用 DAG 表达计算依赖，以强类型 Stage Contract 传递数据，以有界调度实现阶段并行，并通过失败隔离、协作式取消和资源预算管理保证大型反编译任务的可控执行。

Task Runtime 管理完整应用任务，Pipeline Runtime 管理任务内部的计算阶段。两者通过 Engine Facade 协作，不应合并为一个运行时。