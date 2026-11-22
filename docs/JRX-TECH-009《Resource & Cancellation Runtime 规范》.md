# JRX-TECH-009《Resource & Cancellation Runtime 规范》

- **规范编号**：JRX-TECH-009
- **规范名称**：Resource & Cancellation Runtime Specification
- **所属系列**：JRX-TECH
- **版本**：1.0
- **状态**：设计基线
- **适用产品**：Classveil / Classveil Desktop / classveil CLI
- **技术基线**：Rust
- **前置规范**：
  - JRX-TECH-007《Task Runtime 架构规范》
  - JRX-TECH-008《Pipeline Execution Runtime 规范》
- **后续规范**：
  - JRX-TECH-010《Cache & Persistence Architecture》

---

## 1. 概述

### 1.1 建设背景

Classveil 的核心工作负载包括：

- Java Class 文件解析。
- JAR、WAR 等归档文件扫描。
- 字节码解析与模型构建。
- 控制流和数据流分析。
- 类型推断与 Java 语义恢复。
- AST 构建与源码生成。
- 大规模项目批量反编译。
- 多任务并行分析。

上述工作负载可能持续消耗 CPU、内存、临时磁盘空间、文件句柄和线程资源。

如果缺乏统一治理机制，可能产生：

1. 多个 Task 同时执行导致系统资源耗尽。
2. Pipeline Stage 并发数量失控。
3. 大型归档文件解压导致内存暴涨。
4. 分析取消后仍残留临时资源。
5. Task 超时但内部 Stage 继续执行。
6. 异常退出导致临时文件和资源许可未释放。
7. Desktop 与 CLI 使用不同的资源控制策略。
8. 用户无法判断资源消耗和任务阻塞原因。

因此，需要建立独立于具体 Engine Stage 的 Resource & Cancellation Runtime。

### 1.2 建设目标

| 目标 | 说明 |
|---|---|
| 统一资源管理 | Task、Pipeline、Stage 使用统一资源治理机制 |
| 资源预算 | 支持 CPU、内存、临时存储等资源预算 |
| 并发控制 | 防止并行任务超出系统承载能力 |
| 资源许可 | 资源申请、授予、释放具有明确生命周期 |
| 取消传播 | 支持从 Task 到 Pipeline、Stage 的层级取消 |
| 超时治理 | 支持 Deadline 和 Timeout |
| 资源回收 | 保证正常结束、失败和取消后的资源清理 |
| 可观测性 | 记录资源使用、等待、拒绝和回收情况 |
| 跨平台 | 统一 Windows、macOS、Linux 行为 |

### 1.3 非目标

本规范不负责：

- Task 生命周期与状态机定义。
- Pipeline DAG 与 Stage 调度算法。
- SQLite 数据表设计。
- Cache 数据结构和淘汰算法。
- Artifact 文件组织和持久化格式。
- 操作系统级强制 CPU 配额。
- 通用 Rust 内存分配器的强制内存限制。
- 进程级沙箱和容器资源隔离。

上述职责分别由相关规范或操作系统能力承担。

---

## 2. 总体架构

### 2.1 架构定位

Resource & Cancellation Runtime 是 Application Runtime 与 Pipeline Runtime 共用的基础运行时服务。

它不执行反编译业务，也不直接决定 Stage 的执行顺序。

其职责是：

- 管理资源预算。
- 管理资源许可。
- 管理取消令牌。
- 传播 Deadline。
- 提供资源使用上下文。
- 管理资源生命周期。
- 记录资源治理事件。

### 2.2 架构图

```mermaid
flowchart TB
    subgraph Application["Application Runtime"]
        TR["Task Runtime"]
    end

    subgraph Pipeline["Pipeline Runtime"]
        PR["Pipeline Scheduler"]
        SR["Stage Runtime"]
    end

    subgraph Runtime["Resource & Cancellation Runtime"]
        RM["Resource Manager"]
        BM["Budget Manager"]
        LM["Lease Manager"]
        CM["Cancellation Manager"]
        DM["Deadline Manager"]
        RMGR["Resource Registry"]
        EM["Resource Event Manager"]
    end

    subgraph Resources["Managed Resources"]
        CPU["CPU Permits"]
        MEM["Memory Budget"]
        TMP["Temporary Storage"]
        BUF["Buffers"]
        THR["Execution Permits"]
        FH["File Handles"]
    end

    TR --> RM
    TR --> CM
    PR --> RM
    PR --> CM
    SR --> RM
    SR --> CM

    RM --> BM
    RM --> LM
    RM --> RMGR
    CM --> DM
    CM --> EM
    RM --> EM

    BM --> CPU
    BM --> MEM
    BM --> TMP
    LM --> BUF
    LM --> THR
    RMGR --> FH
```

### 2.3 核心组件

| 组件 | 职责 |
|---|---|
| ResourceManager | 资源治理统一入口 |
| BudgetManager | 资源预算管理 |
| LeaseManager | 资源许可生命周期管理 |
| CancellationManager | 取消令牌及传播 |
| DeadlineManager | Deadline 和 Timeout 管理 |
| ResourceRegistry | 资源注册和清理登记 |
| ResourceEventManager | 资源事件与诊断 |

### 2.4 设计原则

1. 资源治理集中管理，禁止业务模块自行建立无界资源池。
2. 资源申请必须明确资源类型、数量和所属上下文。
3. 资源许可必须具有明确释放路径。
4. 取消传播采用协作式机制。
5. 资源清理必须与业务逻辑解耦。
6. 资源预算采用层级继承和约束收紧机制。
7. 资源管理不能阻塞核心调度线程。
8. 资源治理必须可观测、可测试。

---

## 3. 资源分类模型

### 3.1 资源分类

Classveil 将运行时资源划分为以下类别。

| 资源类别 | Resource Type | 治理方式 |
|---|---|---|
| CPU 并发资源 | CpuPermit | 并发许可 |
| 内存预算 | MemoryBudget | 预算记账与受控分配 |
| 临时磁盘 | TemporaryStorage | 配额和受控分配 |
| 执行线程 | ExecutionPermit | 有界线程池 |
| 文件句柄 | FileHandle | 句柄计数和生命周期管理 |
| 内存缓冲区 | Buffer | 预算分配和释放 |
| 临时文件 | TemporaryFile | 注册、关闭、删除 |
| 分析上下文 | AnalysisContext | 生命周期绑定 |
| 外部进程资源 | ExternalProcess | V1 不支持目标程序执行 |

### 3.2 资源属性

每种资源必须具有以下基础属性：

| 属性 | 类型 | 说明 |
|---|---|---|
| resource_id | UUID | 资源标识 |
| resource_type | Enum | 资源类型 |
| owner_task_id | Optional UUID | 所属 Task |
| owner_pipeline_id | Optional UUID | 所属 Pipeline |
| owner_stage_id | Optional String | 所属 Stage |
| allocated_amount | Numeric | 已分配数量 |
| created_at | Timestamp | 创建时间 |
| lifecycle_state | Enum | 生命周期状态 |
| release_policy | Enum | 释放策略 |

### 3.3 资源生命周期

```mermaid
stateDiagram-v2
    [*] --> Requested
    Requested --> Granted
    Requested --> Rejected
    Requested --> Waiting
    Waiting --> Granted
    Waiting --> Cancelled
    Granted --> InUse
    InUse --> Releasing
    Releasing --> Released
    InUse --> Expired
    Expired --> Releasing
    Rejected --> [*]
    Cancelled --> [*]
    Released --> [*]
```

资源许可生命周期：

1. Requested：发起申请。
2. Waiting：等待资源。
3. Granted：获得许可。
4. InUse：实际使用。
5. Releasing：正在释放。
6. Released：释放完成。
7. Rejected：申请被拒绝。
8. Cancelled：等待期间被取消。
9. Expired：资源许可超过有效期或上下文已失效。

---

## 4. Resource Budget 模型

### 4.1 预算定义

Resource Budget 表示某个运行上下文能够使用的资源上限。

预算可以定义在：

- Application。
- Task。
- Pipeline。
- Stage。

预算必须满足父子约束。

子级预算不能突破父级剩余预算。

### 4.2 预算结构

```rust
pub struct ResourceBudget {
    pub cpu_permits: Option<u32>,
    pub memory_bytes: Option<u64>,
    pub temporary_storage_bytes: Option<u64>,
    pub file_handles: Option<u32>,
    pub execution_permits: Option<u32>,
}
```

说明：

- `None` 表示继承上级约束，不表示无限制。
- 子级预算可以进一步缩小父级预算。
- 子级预算不能提高父级允许的最大值。
- 所有数值必须经过合法性校验。

### 4.3 预算继承

```mermaid
flowchart TD
    A["Application Budget"] --> B["Task Budget"]
    B --> C["Pipeline Budget"]
    C --> D["Stage Budget"]

    A1["系统资源上限"] --> A
    B1["任务资源约束"] --> B
    C1["分析流程约束"] --> C
    D1["阶段资源约束"] --> D
```

有效预算遵循：

\[
B_{effective} = \min(B_{parent}, B_{local})
\]

当本级未定义某项预算时，继承父级有效预算。

### 4.4 预算分配规则

资源申请时必须同时检查：

1. Application 可用预算。
2. Task 可用预算。
3. Pipeline 可用预算。
4. Stage 可用预算。
5. 当前资源实际可用情况。

资源申请只有在全部约束满足时才能获得许可。

### 4.5 预算使用模型

```rust
pub struct ResourceUsage {
    pub cpu_permits_in_use: u32,
    pub memory_bytes_in_use: u64,
    pub temporary_storage_bytes_in_use: u64,
    pub file_handles_in_use: u32,
    pub execution_permits_in_use: u32,
}
```

预算使用量必须通过统一资源管理接口更新。

禁止业务模块绕过 ResourceManager 修改预算计数。

---

## 5. CPU 并发资源治理

### 5.1 设计原则

CPU 资源在 V1 中采用并发许可控制，而不是操作系统级 CPU 时间配额。

CPU Permit 表示允许同时运行的 CPU 密集型工作单元数量。

它不代表 CPU 核心的独占权，也不保证每个工作单元获得固定 CPU 时间。

### 5.2 并发许可

```rust
pub struct CpuPermitRequest {
    pub requested_permits: u32,
    pub priority: ResourcePriority,
}

pub enum ResourcePriority {
    Interactive,
    Normal,
    Background,
}
```

### 5.3 资源申请策略

| 场景 | 处理策略 |
|---|---|
| 资源充足 | 立即授予 |
| 资源不足 | 进入等待队列 |
| 等待期间取消 | 取消申请 |
| 等待超时 | 返回超时错误 |
| 预算超限 | 拒绝申请 |
| 系统关闭 | 拒绝新申请 |

优先级调度不得造成低优先级任务永久饥饿。

建议采用优先级队列结合等待时间补偿机制。

### 5.4 CPU 资源边界

- 不允许 Stage 私自创建无界线程。
- 不允许每个 Task 创建独立的无限制线程池。
- CPU 密集型工作必须经过许可控制。
- IO 操作不得长期占用 CPU Permit。
- 许可释放后才能允许其他工作进入执行区间。

---

## 6. 内存资源治理

### 6.1 设计原则

Classveil 不宣称能够通过通用 Rust Allocator 强制限制所有内存分配。

V1 采用以下机制：

1. 内存预算记账。
2. 受控 Buffer 分配。
3. 大对象分配前估算。
4. 分块解析。
5. 流式读取。
6. 分析结果生命周期控制。
7. 超限时拒绝、降级或取消。

### 6.2 内存分配接口

```rust
pub struct MemoryRequest {
    pub requested_bytes: u64,
    pub purpose: MemoryPurpose,
}

pub enum MemoryPurpose {
    ClassFileBuffer,
    ArchiveEntryBuffer,
    BytecodeModel,
    ControlFlowGraph,
    DataFlowState,
    TypeInferenceState,
    AstModel,
    SourceGeneration,
}
```

### 6.3 受控缓冲区

```rust
pub struct ManagedBuffer {
    buffer: Vec<u8>,
    lease: MemoryLease,
}
```

ManagedBuffer 的生命周期与 MemoryLease 绑定。

当 ManagedBuffer 被释放时，对应预算自动归还。

实际实现中必须避免：

- 缓冲区已释放但预算没有归还。
- 缓冲区被重复释放。
- 预算归还超过实际申请量。
- 通过克隆操作绕过内存预算。

### 6.4 大文件处理

对于大型 JAR 或 Class 文件，应优先采用：

- 流式读取。
- 分块解压。
- 限制单个归档条目大小。
- 限制解压后总大小。
- 限制压缩比异常的条目。
- 避免一次性构建全部中间对象。

### 6.5 内存超限策略

| 场景 | 策略 |
|---|---|
| 预算不足 | 等待或拒绝申请 |
| 可回收缓存占用过高 | 请求缓存释放 |
| 分析中持续增长 | 触发预算检查 |
| 不可恢复超限 | 取消当前任务 |
| 大对象无法分配 | 返回资源不足错误 |

缓存回收与资源治理之间通过接口协作，具体缓存淘汰机制由 TECH-010 定义。

---

## 7. 临时存储资源治理

### 7.1 设计原则

临时存储必须通过统一接口申请和释放。

禁止 Engine Stage 任意向系统临时目录写入未登记文件。

### 7.2 临时存储预算

```rust
pub struct StorageRequest {
    pub expected_bytes: u64,
    pub purpose: StoragePurpose,
}

pub enum StoragePurpose {
    ArchiveExtraction,
    IntermediateArtifact,
    AnalysisSnapshot,
    SourceGeneration,
    TemporaryIndex,
}
```

### 7.3 临时存储管理接口

```rust
pub trait TemporaryStorageManager {
    fn reserve(
        &self,
        request: StorageRequest,
        context: &ResourceContext,
    ) -> Result<StorageLease, ResourceError>;

    fn release(
        &self,
        lease_id: &ResourceLeaseId,
    ) -> Result<(), ResourceError>;
}
```

实际写入量超过预留量时，必须追加申请预算。

禁止直接突破已授予的存储许可。

### 7.4 临时文件管理

每个临时文件必须登记：

- 所属 Task。
- 所属 Pipeline。
- 所属 Stage。
- 资源许可 ID。
- 文件用途。
- 预计大小。
- 实际大小。
- 生命周期状态。

### 7.5 临时文件清理

清理策略：

1. Stage 正常结束时释放 Stage 临时资源。
2. Pipeline 结束时释放 Pipeline 临时资源。
3. Task 结束时清理 Task 级临时资源。
4. 应用退出时执行全局清理。
5. 异常退出后通过启动恢复扫描识别遗留文件。

对于需要保留的最终分析结果，必须通过 Artifact Storage 正式提交，不能依赖临时文件保留。

---

## 8. 文件句柄与执行资源

### 8.1 文件句柄治理

文件句柄采用 RAII 和受控句柄包装器管理。

```rust
pub struct ManagedFile {
    file: std::fs::File,
    lease: FileHandleLease,
}
```

约束：

- 打开文件前申请句柄许可。
- 文件关闭后释放许可。
- 不允许绕过资源管理器无限打开文件。
- 归档文件读取应采用受控句柄数量。
- 文件句柄泄漏必须能够通过诊断信息发现。

### 8.2 执行线程治理

所有受控执行线程必须属于统一执行资源池。

禁止：

```rust
std::thread::spawn(|| {
    // Stage 内部随意创建无界执行线程
});
```

允许通过统一的执行资源接口提交任务。

### 8.3 线程池约束

| 约束 | 要求 |
|---|---|
| 线程数量 | 有明确上限 |
| 任务队列 | 有界 |
| 线程生命周期 | 由 Runtime 管理 |
| 任务取消 | 支持协作式取消 |
| 异常处理 | 不得导致线程池整体崩溃 |
| 关闭行为 | 支持有序关闭 |

---

## 9. Resource Lease 管理

### 9.1 定义

Resource Lease 是资源管理器授予调用方的资源使用许可。

Lease 必须与具体资源申请绑定。

### 9.2 核心结构

```rust
pub struct ResourceLeaseId(pub uuid::Uuid);

pub struct ResourceLease {
    pub id: ResourceLeaseId,
    pub resource_type: ResourceType,
    pub granted_amount: u64,
}
```

### 9.3 Lease 生命周期

```mermaid
flowchart TD
    A["Request"] --> B{"Budget Available?"}
    B -->|No| C["Wait / Reject"]
    B -->|Yes| D["Grant Lease"]
    D --> E["Resource In Use"]
    E --> F["Explicit Release"]
    E --> G["Context Cancelled"]
    E --> H["Context Finished"]
    F --> I["Return Budget"]
    G --> I
    H --> I
```

### 9.4 自动释放

Rust 实现必须利用 RAII 保证正常作用域退出时资源许可得到释放。

```rust
{
    let lease = resource_manager.acquire_memory(
        request,
        &context,
    )?;

    // 使用受控资源
}

// Lease 自动释放
```

需要特别说明：

- `Drop` 适合执行同步、非阻塞的资源登记释放。
- `Drop` 不得执行阻塞 IO。
- `Drop` 不得等待异步任务完成。
- 复杂临时文件删除、文件系统清理等操作必须提供显式异步或同步清理流程。
- 资源清理失败必须记录诊断信息，并进入后续恢复机制。

---

## 10. Cancellation Runtime

### 10.1 设计目标

Cancellation Runtime 负责建立统一取消机制，使取消请求能够从 Task 层传播到 Pipeline 和 Stage。

取消属于协作式取消。

Runtime 不保证能够瞬时中止正在运行的 Rust 代码。

### 10.2 取消层级

```mermaid
flowchart TD
    A["Task Cancellation"]
    A --> B["Pipeline Cancellation"]
    B --> C["Stage Cancellation"]
    C --> D["Stage Operation"]
    D --> E["Parser"]
    D --> F["Control Flow Analysis"]
    D --> G["Data Flow Analysis"]
    D --> H["Type Inference"]
    D --> I["Source Generation"]
```

### 10.3 取消令牌

```rust
pub struct CancellationContext {
    token: CancellationToken,
}
```

每个 Task 拥有根 CancellationToken。

Pipeline 从 Task 派生子令牌。

Stage 从 Pipeline 派生子令牌。

子令牌可以观察父令牌的取消状态。

### 10.4 取消传播规则

| 取消来源 | 传播范围 |
|---|---|
| 用户取消 Task | 全部 Pipeline 和 Stage |
| Task 超时 | 全部 Pipeline 和 Stage |
| Pipeline 失败策略要求终止 | 当前 Pipeline 下属 Stage |
| Stage 局部超时 | 当前 Stage |
| 应用关闭 | 所有活动 Task |
| 系统资源严重超限 | 按治理策略取消相关上下文 |

局部 Stage 取消默认不影响其他独立 Pipeline。

具体失败传播仍遵循 TECH-008 的 FailurePolicy。

### 10.5 取消原因

```rust
pub enum CancellationReason {
    UserRequested,
    TaskTimeout,
    PipelineTimeout,
    StageTimeout,
    ResourceLimitExceeded,
    ApplicationShutdown,
    ParentCancelled,
    InternalFailure,
}
```

取消原因必须沿传播链保留原始来源。

子级可以记录传播原因，但不得随意覆盖根取消原因。

---

## 11. Cancellation Checkpoint

### 11.1 设计原则

所有长时间运行的计算流程必须设置取消检查点。

检查点应位于：

- Class 文件读取循环。
- 归档文件遍历循环。
- 字节码指令遍历循环。
- CFG 构建循环。
- 数据流迭代循环。
- 类型推断迭代循环。
- AST 构建循环。
- 源码生成循环。

### 11.2 接口

```rust
pub trait CancellationCheck {
    fn is_cancelled(&self) -> bool;

    fn check_cancelled(
        &self,
    ) -> Result<(), CancellationError>;
}
```

### 11.3 检查方式

```rust
for instruction in instructions {
    context.check_cancelled()?;

    process_instruction(instruction)?;
}
```

### 11.4 检查点要求

| 工作类型 | 检查要求 |
|---|---|
| 文件读取 | 每个读取批次 |
| 归档扫描 | 每个条目 |
| 字节码遍历 | 定期检查 |
| 图分析 | 每个主要迭代轮次 |
| 类型推断 | 每轮迭代 |
| 源码生成 | 每个类型或方法 |
| 批量任务 | 每个子任务 |

对于单次耗时较长且无法中断的操作，必须明确记录其最大不可取消执行区间。

---

## 12. Deadline 与 Timeout

### 12.1 统一 Deadline

Deadline 表示某个运行上下文最晚允许继续执行的时间点。

与简单 Timeout 相比，Deadline 可以跨层传播，避免每一层重新计算完整超时时间。

### 12.2 Deadline 继承

```mermaid
flowchart TD
    A["Task Deadline"]
    A --> B["Pipeline Deadline"]
    B --> C["Stage Deadline"]
    C --> D["Operation Deadline"]
```

子级 Deadline 不得晚于父级 Deadline。

\[
D_{effective} = \min(D_{parent}, D_{local})
\]

### 12.3 时间模型

内部应使用单调时钟计算超时，避免系统时间调整导致超时判断错误。

持久化或日志中的时间戳可以使用 UTC 时间。

### 12.4 Timeout 类型

| 类型 | 作用范围 |
|---|---|
| Task Timeout | 整个应用任务 |
| Pipeline Timeout | 单个分析 Pipeline |
| Stage Timeout | 单个计算阶段 |
| Resource Wait Timeout | 等待资源许可 |
| Shutdown Timeout | 应用关闭等待 |

### 12.5 超时处理

超时触发后：

1. 生成 Timeout 事件。
2. 标记对应 CancellationToken。
3. 向下传播取消。
4. 停止新的资源申请。
5. 等待执行单元到达取消检查点。
6. 执行资源清理。
7. 汇总取消和清理结果。

---

## 13. Resource Context

### 13.1 定义

ResourceContext 是资源治理上下文。

它将资源预算、取消令牌、Deadline 和任务归属信息组合起来，供 Task、Pipeline 和 Stage 使用。

### 13.2 数据结构

```rust
pub struct ResourceContext {
    pub task_id: TaskId,
    pub pipeline_id: Option<PipelineId>,
    pub stage_id: Option<StageId>,

    pub budget: ResourceBudget,
    pub cancellation: CancellationContext,
    pub deadline: Option<Deadline>,
}
```

### 13.3 上下文派生

```rust
impl ResourceContext {
    pub fn child_for_pipeline(
        &self,
        pipeline_id: PipelineId,
        budget: ResourceBudget,
    ) -> Result<Self, ResourceError>;

    pub fn child_for_stage(
        &self,
        stage_id: StageId,
        budget: ResourceBudget,
    ) -> Result<Self, ResourceError>;
}
```

派生上下文必须：

- 继承父级 CancellationToken。
- 继承父级 Deadline。
- 继承父级资源约束。
- 保留 Task 归属。
- 记录新的 Pipeline 或 Stage 标识。
- 不允许突破父级预算。

---

## 14. 资源注册与清理

### 14.1 Resource Registry

Resource Registry 负责跟踪运行时资源。

登记对象包括：

- Resource Lease。
- 临时文件。
- 临时目录。
- 文件句柄。
- 受控 Buffer。
- 需要显式关闭的资源对象。

### 14.2 资源登记接口

```rust
pub trait ResourceRegistry {
    fn register(
        &self,
        resource: ResourceDescriptor,
    ) -> Result<ResourceId, ResourceError>;

    fn mark_releasing(
        &self,
        id: &ResourceId,
    ) -> Result<(), ResourceError>;

    fn mark_released(
        &self,
        id: &ResourceId,
    ) -> Result<(), ResourceError>;
}
```

### 14.3 清理优先级

| 优先级 | 资源 | 清理方式 |
|---|---|---|
| P0 | 运行线程和执行许可 | 停止新任务并等待退出 |
| P0 | 文件句柄 | 关闭 |
| P0 | 内存 Lease | 归还预算 |
| P1 | 临时 Buffer | 释放 |
| P1 | 临时文件 | 删除 |
| P1 | 临时目录 | 删除 |
| P2 | 可恢复缓存 | 根据缓存策略处理 |

### 14.4 清理失败处理

资源清理失败不能直接被忽略。

必须：

1. 记录资源 ID。
2. 记录所属 Task/Pipeline/Stage。
3. 记录清理错误。
4. 标记资源为 CleanupFailed。
5. 根据资源类型决定是否重试。
6. 将可恢复的清理工作留给启动恢复流程。

### 14.5 清理保证

Classveil 的清理保证分为三个级别：

| 级别 | 保证 |
|---|---|
| 正常执行 | 通过 RAII 和显式清理释放资源 |
| 可控取消 | 通过协作式取消及清理流程释放资源 |
| 进程崩溃 | 通过下次启动恢复扫描处理遗留临时资源 |

不能承诺进程崩溃时所有资源都能即时清理。

---

## 15. Shutdown 资源治理

### 15.1 关闭流程

```mermaid
flowchart TD
    A["Application Shutdown"]
    A --> B["Stop New Task Submission"]
    B --> C["Cancel Active Tasks"]
    C --> D["Cancel Pipeline and Stage"]
    D --> E["Wait for Execution Units"]
    E --> F["Release Resource Leases"]
    F --> G["Cleanup Temporary Resources"]
    G --> H["Persist Diagnostics"]
    H --> I["Shutdown Resource Runtime"]
```

### 15.2 Shutdown 阶段

| 阶段 | 说明 |
|---|---|
| Admission Control | 禁止新资源申请和新任务提交 |
| Cancellation | 取消活动任务 |
| Drain | 等待执行单元退出 |
| Release | 释放资源许可 |
| Cleanup | 清理临时资源 |
| Diagnostics | 保存必要诊断 |
| Termination | 关闭运行时组件 |

### 15.3 Shutdown Timeout

Shutdown 必须具有明确的等待上限。

超时后：

- 记录仍未退出的执行单元。
- 记录未释放的资源。
- 不再接受新的任务。
- 尽可能完成非阻塞清理。
- 不允许通过无限等待阻塞应用退出。

---

## 16. Resource Event 与诊断

### 16.1 事件类型

```rust
pub enum ResourceEventType {
    ResourceRequested,
    ResourceGranted,
    ResourceRejected,
    ResourceReleased,
    ResourceWaitStarted,
    ResourceWaitFinished,
    BudgetExceeded,
    CancellationRequested,
    CancellationPropagated,
    CancellationObserved,
    DeadlineExceeded,
    CleanupStarted,
    CleanupCompleted,
    CleanupFailed,
}
```

### 16.2 事件字段

| 字段 | 说明 |
|---|---|
| event_id | 事件 ID |
| event_type | 事件类型 |
| task_id | Task ID |
| pipeline_id | Pipeline ID |
| stage_id | Stage ID |
| resource_type | 资源类型 |
| resource_amount | 资源数量 |
| reason | 原因 |
| timestamp | 事件时间 |
| duration | 持续时间 |
| result | 执行结果 |

### 16.3 资源诊断指标

至少提供：

- CPU Permit 使用量。
- CPU Permit 等待数量。
- 内存预算使用量。
- 内存预算拒绝次数。
- 临时存储使用量。
- 文件句柄使用量。
- 活动 Lease 数量。
- 资源等待时长。
- 取消请求数量。
- 取消响应时长。
- 清理失败数量。
- 未释放资源数量。

### 16.4 诊断边界

Resource Runtime 负责提供结构化资源事件和指标。

具体日志格式、日志等级、日志文件管理和诊断导出由 JRX-TECH-016《Logging & Diagnostics》定义。

---

## 17. 错误模型

### 17.1 错误分类

```rust
pub enum ResourceError {
    BudgetExceeded,
    ResourceUnavailable,
    ResourceWaitTimeout,
    InvalidRequest,
    LeaseNotFound,
    LeaseAlreadyReleased,
    ResourceRegistrationFailed,
    CleanupFailed,
    RuntimeShuttingDown,
    InternalError,
}
```

取消错误：

```rust
pub enum CancellationError {
    Cancelled {
        reason: CancellationReason,
    },
    DeadlineExceeded,
    ParentCancelled,
}
```

### 17.2 错误处理原则

| 错误 | 默认处理 |
|---|---|
| BudgetExceeded | 拒绝申请或触发降级 |
| ResourceUnavailable | 等待或拒绝 |
| ResourceWaitTimeout | 返回超时 |
| InvalidRequest | 立即拒绝 |
| LeaseNotFound | 记录一致性错误 |
| CleanupFailed | 记录并进入恢复流程 |
| RuntimeShuttingDown | 拒绝新申请 |
| Cancelled | 终止当前执行路径 |
| DeadlineExceeded | 触发取消传播 |

### 17.3 错误与 Pipeline 关系

资源错误通过 Stage 执行结果返回 Pipeline Runtime。

Pipeline Runtime 根据 TECH-008 定义的 FailurePolicy 决定：

- 终止当前 Stage。
- 跳过可选 Stage。
- 终止 Pipeline。
- 保留部分结果。
- 标记 Task 为失败或取消。

Resource Runtime 不直接决定业务分析结果是否有效。

---

## 18. 与其他模块的接口边界

### 18.1 Task Runtime

| Task Runtime | Resource Runtime |
|---|---|
| 创建 Task | 提供 Task 资源上下文 |
| 管理 Task 状态 | 管理 Task 资源预算 |
| 接收用户取消 | 执行取消传播 |
| 管理 Task Timeout | 提供 Deadline |
| 管理 Task 生命周期 | 管理资源回收 |

### 18.2 Pipeline Runtime

| Pipeline Runtime | Resource Runtime |
|---|---|
| 调度 Stage | 授予 Stage 资源许可 |
| 管理 DAG | 不参与 DAG 决策 |
| 处理 Stage 结果 | 管理 Stage 资源生命周期 |
| 执行 FailurePolicy | 提供资源错误与取消原因 |

### 18.3 Cache Runtime

Resource Runtime 提供内存预算与资源申请能力。

Cache Runtime 负责：

- 缓存数据组织。
- 缓存命中策略。
- 淘汰策略。
- 缓存一致性。
- 持久化缓存。

### 18.4 Artifact Storage

Resource Runtime 提供临时存储预算和资源许可。

Artifact Storage 负责：

- Artifact 目录结构。
- 正式产物写入。
- 产物提交。
- 产物读取。
- 产物删除。
- 产物生命周期。

---

## 19. Rust 工程实现约束

### 19.1 所有权与生命周期

必须优先采用 Rust 所有权模型保证资源生命周期。

推荐：

- RAII。
- Arc。
- AtomicBool 或等价取消状态。
- Channel。
- 有界 Semaphore。
- 受控 Buffer。
- 显式 Cleanup API。

### 19.2 并发安全

资源管理器必须保证：

- 并发申请不会超额授予。
- 资源释放具有幂等性或明确的重复释放错误语义。
- 预算更新具有原子性。
- 取消传播具有线程安全性。
- Registry 状态不会发生不可恢复的不一致。

### 19.3 异步边界

如果采用异步 Runtime：

- 不得在异步执行器中执行长时间阻塞清理。
- 不得在 Drop 中等待异步任务。
- 需要异步清理的资源必须提供显式 `async cleanup()`。
- 异步清理必须具有超时和错误处理。
- 不得因清理任务数量无限增长而耗尽执行资源。

### 19.4 模块结构建议

```text
crates/
├── classveil-resource/
│   └── src/
│       ├── lib.rs
│       ├── manager.rs
│       ├── budget/
│       │   ├── mod.rs
│       │   └── manager.rs
│       ├── lease/
│       │   ├── mod.rs
│       │   └── lifecycle.rs
│       ├── cancellation/
│       │   ├── mod.rs
│       │   ├── token.rs
│       │   ├── propagation.rs
│       │   └── reason.rs
│       ├── deadline/
│       │   ├── mod.rs
│       │   └── manager.rs
│       ├── registry/
│       │   ├── mod.rs
│       │   └── cleanup.rs
│       ├── context/
│       │   ├── mod.rs
│       │   └── resource_context.rs
│       ├── events/
│       │   ├── mod.rs
│       │   └── event.rs
│       └── error.rs
```

该结构为逻辑建议，实际 Crate 划分必须服从 TECH-002 和 TECH-003 已定义的 Workspace 与依赖边界。

---

## 20. 测试与验收标准

### 20.1 单元测试

| 测试项 | 验收要求 |
|---|---|
| 预算计算 | 正确计算父子预算 |
| 资源申请 | 不超额授予 |
| 资源释放 | 正确归还预算 |
| 重复释放 | 具有明确错误语义 |
| 取消传播 | 子级能感知父级取消 |
| 局部取消 | 不影响无关 Pipeline |
| Deadline | 正确继承最早 Deadline |
| 资源注册 | 注册状态一致 |
| 清理失败 | 能够记录并恢复 |
| Shutdown | 不接受新的资源申请 |

### 20.2 并发测试

必须验证：

1. 多线程同时申请资源时不会超额授予。
2. 多线程同时释放资源时预算不会发生负数或重复归还。
3. 资源等待队列在取消后能正确移除等待者。
4. 父级取消能够传播到所有子级。
5. 同一资源不能被两个互斥许可同时占用。
6. Runtime 关闭时不发生死锁。

### 20.3 压力测试

至少覆盖：

| 场景 | 目标 |
|---|---|
| 大型 JAR | 内存预算有效 |
| 多个并行 Pipeline | CPU Permit 有效 |
| 大量归档条目 | 临时存储受控 |
| 高频资源申请 | 许可状态一致 |
| 大量取消请求 | 取消传播稳定 |
| 长时间分析 | 不持续泄漏资源 |
| 应用退出 | 能够有序释放资源 |

### 20.4 故障注入

必须覆盖：

- 资源申请期间取消。
- 资源授予后立即取消。
- 文件写入失败。
- 临时文件删除失败。
- Stage 执行期间 Task 超时。
- Pipeline 执行期间应用关闭。
- 资源清理期间发生异常。
- 多个子 Stage 同时申请资源。

### 20.5 最终验收

以下条件全部满足后方可认定规范实现完成：

- [ ] Task、Pipeline、Stage 使用统一 ResourceContext。
- [ ] CPU 并发许可具有明确上限。
- [ ] 内存预算具有受控分配机制。
- [ ] 临时存储具有配额控制。
- [ ] 文件句柄具有生命周期管理。
- [ ] 所有资源 Lease 具有释放路径。
- [ ] CancellationToken 支持层级传播。
- [ ] Deadline 能够跨层继承。
- [ ] 长时间计算具有取消检查点。
- [ ] 临时资源具有登记和清理机制。
- [ ] 支持异常清理诊断。
- [ ] Shutdown 能够执行资源回收。
- [ ] 不存在未经治理的无界线程和资源队列。
- [ ] 通过并发、压力和故障注入测试。

---

## 21. 技术决策记录

| 决策编号 | 决策 | 结论 |
|---|---|---|
| JRX-TECH-009-ADR-001 | 资源治理模式 | 集中式 ResourceManager |
| JRX-TECH-009-ADR-002 | 资源预算模型 | 层级预算继承 |
| JRX-TECH-009-ADR-003 | CPU 治理方式 | 并发许可 |
| JRX-TECH-009-ADR-004 | 内存治理方式 | 预算记账与受控分配 |
| JRX-TECH-009-ADR-005 | 临时存储治理 | 配额与资源许可 |
| JRX-TECH-009-ADR-006 | 资源释放 | RAII + 显式清理 |
| JRX-TECH-009-ADR-007 | 取消机制 | 协作式层级取消 |
| JRX-TECH-009-ADR-008 | 超时机制 | 单调时钟 Deadline |
| JRX-TECH-009-ADR-009 | 清理机制 | Resource Registry |
| JRX-TECH-009-ADR-010 | 异常恢复 | 启动恢复扫描 |

---

## 22. 本规范结论

JRX-TECH-009 建立 Classveil 统一资源与取消运行时。

核心架构形成以下职责关系：

- Task Runtime 管理应用任务。
- Pipeline Runtime 管理分析阶段执行。
- Resource Runtime 管理资源预算、许可和回收。
- Cancellation Runtime 管理取消传播与 Deadline。
- Resource Registry 管理资源登记和清理。
- Cache Runtime 管理缓存策略。
- Artifact Storage 管理正式分析产物。

通过上述边界，Classveil 可以在大型 Java 工程分析、多 Pipeline 并行执行、资源不足、用户取消和应用关闭等场景下保持可控的运行行为。

**本规范完成后，Resource & Cancellation Runtime 作为 Classveil 统一运行时基础设施进入技术架构基线。**