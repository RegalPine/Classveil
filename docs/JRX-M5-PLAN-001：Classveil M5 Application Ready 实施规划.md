# JRX-M5-PLAN-001：Classveil M5 Application Ready 实施规划

- **项目**：Classveil
- **阶段**：M5 — Application Ready
- **阶段名称**：应用集成与应用就绪
- **规划版本**：1.0
- **状态**：Implementation Plan
- **前置阶段**：M0 Engineering Foundation、M1 Class Foundation、M2 JVM Semantic、M3 IR & Analysis、M4 Java Source Recovery
- **依据规范**：JRX-TECH-001 至 JRX-TECH-020、JRX-M1、JRX-M2、JRX-M3、JRX-M4

> 顶注（2026-12-01，JRX-TECH-010 ADR-012）：本规划已实施完毕，但其中依赖持久层的目标与验收项已
> 于 2026-12-01 改判：“SQLite 初始化”、“重启后能够恢复持久化任务和结果元数据”、“Artifact 文件
> 持久化（APP-008）”、“结果文件持久化机制”——对应实现已删除，仓库全部换为会话级内存适配器。
> 服务划分、Pipeline 编排、三入口形态与“UI 不直接操作存储”的约束仍有效。

---

## 1. M5 阶段定位

### 1.1 阶段目标

M5 将 Classveil 的核心引擎能力集成为完整、统一、可调用的应用服务。

M5 完成后，系统应具备：

1. 统一的 Application Services。
2. 完整的反编译任务生命周期管理。
3. Class、JAR 等输入的应用层处理。
4. 核心 Engine Pipeline 集成。
5. 统一的任务进度、诊断和取消机制。
6. 反编译结果管理。
7. Artifact 持久化和访问。
8. CLI 完整工作流。
9. Desktop 完整工作流。
10. Agent Skill 可调用工作流。
11. 统一配置、日志和错误处理。
12. 应用层集成测试和验收能力。

### 1.2 M5 不负责的内容

| 内容 | 所属阶段 |
|---|---|
| Rust Workspace 初始化 | M0 |
| Class 文件解析 | M1 |
| JVM 语义模型 | M2 |
| CFG、IR、SSA 和数据流分析 | M3 |
| Java 源码恢复与生成 | M4 |
| 应用服务集成 | M5 |
| 桌面产品体验完善 | M6 |
| 发布与稳定性 | M7 |

M5 不重新设计 M1–M4 的核心算法，不增加新的反编译引擎，不引入 LLM，也不增加云端服务。

---

## 2. M5 总体架构

```mermaid
flowchart TD
    subgraph Entry["Application Entry"]
        CLI["CLI"]
        Desktop["Desktop"]
        Skill["Agent Skill"]
    end

    subgraph App["Application Layer"]
        API["Application Services"]
        Task["Task Management"]
        Pipeline["Pipeline Orchestration"]
        Result["Result Management"]
        Config["Configuration"]
        Diagnostics["Diagnostics"]
    end

    subgraph Core["Core Engine"]
        Input["Input Processing"]
        M1["Class Foundation"]
        M2["JVM Semantic"]
        M3["IR & Analysis"]
        M4["Source Recovery"]
    end

    subgraph Infra["Infrastructure"]
        SQLite["SQLite"]
        Storage["Artifact Storage"]
        Logging["Logging"]
        Platform["Platform Services"]
    end

    CLI --> API
    Desktop --> API
    Skill --> CLI

    API --> Task
    API --> Pipeline
    API --> Result
    API --> Config
    API --> Diagnostics

    Pipeline --> Input
    Input --> M1
    M1 --> M2
    M2 --> M3
    M3 --> M4

    Task --> SQLite
    Result --> SQLite
    Result --> Storage
    Diagnostics --> Logging
    Config --> Platform
```

### 2.1 架构约束

- Desktop 和 CLI 不直接调用 Engine 内部实现。
- Agent Skill 通过 CLI 调用，不直接访问数据库。
- 所有入口共用 Application Services。
- Application Services 不复制 Engine 算法。
- SQLite 只保存 Metadata 和索引信息。
- Artifact 内容保存在文件系统。
- Pipeline 必须支持取消、诊断和失败隔离。
- Application 层不得承担 JVM 字节码语义分析职责。

---

## 3. M5 工作包规划

M5 共划分为 12 个工作包。

| 工作包 | 编号 | 名称 | 主要交付物 |
|---|---|---|---|
| 1 | WF-101 | Application Bootstrap | 应用初始化和生命周期 |
| 2 | WF-102 | Application Services Integration | 统一应用服务 |
| 3 | WF-103 | Input Management | 输入管理与容器处理 |
| 4 | WF-104 | Pipeline Integration | M1–M4 流水线集成 |
| 5 | WF-105 | Task Management Integration | 任务生命周期管理 |
| 6 | WF-106 | Result Management | 结果查询与管理 |
| 7 | WF-107 | Artifact Integration | Artifact 管理与持久化 |
| 8 | WF-108 | Diagnostics Integration | 诊断和错误聚合 |
| 9 | WF-109 | CLI Integration | CLI 工作流 |
| 10 | WF-110 | Desktop Integration | Desktop 工作流 |
| 11 | WF-111 | Agent Skill Integration | Agent Skill 工作流 |
| 12 | WF-112 | Application Integration Testing | 集成测试与验收 |

---

## 4. WF-101：Application Bootstrap

### 4.1 目标

建立 Classveil 应用初始化和统一生命周期管理机制。

### 4.2 工作内容

- 应用配置加载。
- 工作目录初始化。
- SQLite 初始化。
- Artifact Storage 初始化。
- Logging 初始化。
- Application Services 创建。
- Task Runtime 创建。
- Pipeline Runtime 创建。
- Platform Services 注入。
- 应用关闭与资源释放。

### 4.3 初始化流程

```mermaid
flowchart TD
    A["Application Start"] --> B["Load Configuration"]
    B --> C["Initialize Platform"]
    C --> D["Initialize Logging"]
    D --> E["Initialize Database"]
    E --> F["Initialize Artifact Storage"]
    F --> G["Initialize Task Runtime"]
    G --> H["Initialize Application Services"]
    H --> I["Application Ready"]
```

### 4.4 验收标准

- 初始化顺序确定。
- 初始化失败可诊断。
- 不允许半初始化状态被误报为 Ready。
- 应用退出时资源正确释放。
- 重启后能够恢复持久化任务和结果元数据。

---

## 5. WF-102：Application Services Integration

### 5.1 目标

将核心 Engine 能力封装为统一应用服务。

### 5.2 核心服务

| 服务 | 职责 |
|---|---|
| ProjectApplicationService | 项目管理 |
| InputApplicationService | 输入管理 |
| DecompileApplicationService | 反编译任务提交 |
| TaskApplicationService | 任务管理 |
| ResultApplicationService | 结果管理 |
| ArtifactApplicationService | Artifact 管理 |
| DiagnosticsApplicationService | 诊断查询 |
| ConfigurationApplicationService | 配置管理 |

### 5.3 统一服务接口

```rust
pub trait DecompileApplicationService {
    fn submit(
        &self,
        request: DecompileRequest,
    ) -> Result<TaskId, ApplicationError>;

    fn get_result(
        &self,
        task_id: TaskId,
    ) -> Result<DecompileResult, ApplicationError>;

    fn cancel(
        &self,
        task_id: TaskId,
    ) -> Result<(), ApplicationError>;
}
```

具体实现可采用异步接口；此处接口用于表达应用服务职责，最终签名以工程实际异步运行时为准。

### 5.4 设计约束

- Application Services 面向 Use Case。
- 不暴露 Engine 内部数据结构作为公共应用 API。
- 不允许 UI 直接操作 SQLite。
- 不允许 CLI 自己编排 M1–M4。
- 所有任务入口使用统一请求模型。

---

## 6. WF-103：Input Management

### 6.1 支持输入

| 输入类型 | M5 要求 |
|---|---|
| 单个 `.class` | 必须支持 |
| `.jar` | 必须支持 |
| `.zip` | 按受控容器输入支持 |
| 目录 | 按批量输入支持 |
| 无效文件 | 必须诊断 |
| 不支持的容器 | 明确拒绝 |

### 6.2 输入处理职责

- 输入路径验证。
- 文件类型识别。
- ZIP/JAR 容器读取。
- Entry 清单生成。
- Class 文件提取或流式读取。
- 输入规模限制。
- 重复 Entry 处理。
- 路径安全检查。
- 输入元数据记录。

### 6.3 安全要求

必须防范：

- ZIP Slip。
- 路径穿越。
- ZIP Bomb。
- 超大 Entry。
- 超量 Entry。
- 重复文件名冲突。
- 符号链接越界。
- 恶意压缩数据造成资源耗尽。

不得直接将容器中的 Entry 路径拼接到 Artifact 输出路径。

### 6.4 验收标准

- 单 Class 输入可处理。
- JAR 中多个 Class 可独立处理。
- 非 Class 资源不会误认为 Class。
- 无效 Entry 能够独立诊断。
- 输入限制生效。

---

## 7. WF-104：Pipeline Integration

### 7.1 目标

建立 M1–M4 的完整反编译 Pipeline。

### 7.2 Pipeline

```mermaid
flowchart TD
    A["Input"] --> B["Class Parsing"]
    B --> C["JVM Semantic Analysis"]
    C --> D["IR Lifting"]
    D --> E["CFG / SSA / Dataflow"]
    E --> F["Expression Recovery"]
    F --> G["Statement Recovery"]
    G --> H["Control Flow Recovery"]
    H --> I["Exception Recovery"]
    I --> J["Variable & Scope Recovery"]
    J --> K["AST Construction"]
    K --> L["Source Generation"]
    L --> M["Quality Assessment"]
    M --> N["Decompile Result"]
```

### 7.3 Pipeline 设计

每个阶段必须定义：

- Input Contract。
- Output Contract。
- Execution Status。
- Diagnostics。
- Cancellation Point。
- Resource Limits。
- Failure Policy。
- Provenance。

### 7.4 失败策略

| 情况 | 处理方式 |
|---|---|
| Class 解析失败 | 当前 Class 失败 |
| Method 分析失败 | 根据策略保留其他 Method |
| 部分恢复 | 保留 Partial 结果 |
| Unsupported | 保留诊断和可用结果 |
| 任务取消 | 标记 Cancelled |
| 资源超限 | 标记 ResourceLimited |
| Artifact 写入失败 | 不发布不完整结果 |
| Quality Assessment 失败 | 保留源码结果并标记评价失败 |

### 7.5 核心约束

Pipeline 只负责阶段编排。

M1–M4 的计算逻辑必须由各自 Engine 提供。

---

## 8. WF-105：Task Management Integration

### 8.1 目标

统一管理反编译任务。

### 8.2 任务状态

```text
Created
Queued
Running
Cancelling
Completed
CompletedWithWarnings
Partial
Failed
Cancelled
ResourceLimited
```

### 8.3 任务信息

- Task ID。
- Project ID。
- Input Reference。
- Pipeline Configuration。
- Task Status。
- Progress。
- Start Time。
- End Time。
- Diagnostics Summary。
- Result Reference。
- Cancellation State。

### 8.4 任务能力

- 创建任务。
- 提交任务。
- 查询任务。
- 取消任务。
- 查询进度。
- 查询执行阶段。
- 查询诊断。
- 查询结果。
- 恢复可恢复的持久化信息。

### 8.5 验收标准

- 状态转换合法。
- 取消能够传递至 Pipeline。
- 任务失败不影响其他独立任务。
- 进度反映真实阶段，不伪造百分比。
- 重启后不将中断任务误报为 Completed。

---

## 9. WF-106：Result Management

### 9.1 目标

统一管理反编译结果。

### 9.2 结果层次

```text
Decompile Result
├── Input Result
├── Class Results
│   ├── Method Results
│   ├── Recovery Results
│   ├── AST Results
│   └── Source Results
├── Quality Assessment
├── Diagnostics
└── Artifact References
```

### 9.3 结果能力

- 查询任务结果。
- 查询 Class 结果。
- 查询 Method 结果。
- 查询源码状态。
- 查询质量报告。
- 查询失败原因。
- 查询来源映射。
- 查询 Artifact。

### 9.4 结果状态

结果状态必须与任务状态分离。

例如：

- 任务 Completed，但某些 Method 为 Unsupported。
- 任务 CompletedWithWarnings，且源码部分完整。
- 任务 Partial，但已产生可用 Artifact。
- 任务 Failed，且没有可发布的结果。

---

## 10. WF-107：Artifact Integration

### 10.1 目标

建立统一的结果文件持久化机制。

### 10.2 Artifact 类型

- Generated Java Source。
- Source Map。
- Quality Report。
- Diagnostic Report。
- Class Metadata。
- Recovery Metadata。
- Task Manifest。

### 10.3 Storage 约束

- Artifact 内容存放于文件系统。
- SQLite 保存 Artifact Metadata。
- 使用稳定 Artifact ID。
- 记录内容 Hash。
- 记录生成时间和版本。
- 通过临时文件与原子发布避免半成品。
- 支持失败清理。
- 不允许路径穿越。

### 10.4 验收标准

- Artifact 可独立读取。
- Metadata 与文件状态一致。
- 重复任务不会发生无意覆盖。
- 文件缺失能够诊断。
- 数据库与文件系统不一致能够检测。

---

## 11. WF-108：Diagnostics Integration

### 11.1 目标

统一 M1–M4 及 Application 层的诊断信息。

### 11.2 诊断来源

- Input。
- Class Parser。
- JVM Semantic。
- IR & Analysis。
- Source Recovery。
- Source Generation。
- Quality Assessment。
- Application。
- Storage。
- Platform。

### 11.3 诊断结构

```rust
pub struct ApplicationDiagnostic {
    pub diagnostic_id: String,
    pub task_id: Option<String>,
    pub class_id: Option<String>,
    pub method_id: Option<String>,
    pub stage: String,
    pub code: String,
    pub severity: DiagnosticSeverity,
    pub message: String,
    pub source_location: Option<SourceLocation>,
    pub bytecode_location: Option<BytecodeLocation>,
}
```

### 11.4 验收标准

- 诊断可关联 Task。
- 诊断可关联 Class/Method。
- 支持 Source 与 Bytecode 定位。
- 错误码稳定。
- 不丢失底层诊断来源。

---

## 12. WF-109：CLI Integration

### 12.1 目标

建立完整命令行反编译工作流。

### 12.2 命令规划

```bash
classveil --version

classveil decompile ./Example.class

classveil decompile ./application.jar

classveil decompile ./classes \
  --output ./decompiled

classveil task list

classveil task inspect <task-id>

classveil task cancel <task-id>

classveil result inspect <result-id>

classveil diagnostics <task-id>
```

### 12.3 CLI 设计要求

- 命令只负责参数解析和展示。
- 所有业务操作调用 Application Services。
- 支持 JSON 输出。
- 支持机器可读错误码。
- 支持退出码。
- 不把日志混入标准输出的数据流。
- 默认输出简洁，支持详细诊断模式。

### 12.4 Agent 友好性

CLI 必须支持稳定、可预测的：

- 命令结构。
- 参数。
- JSON Schema。
- Exit Code。
- 错误码。
- 输出格式。

---

## 13. WF-110：Desktop Integration

### 13.1 目标

将 Application Services 接入 Classveil Desktop。

### 13.2 核心工作流

```mermaid
flowchart TD
    A["Open Desktop"] --> B["Create / Open Project"]
    B --> C["Import Class or JAR"]
    C --> D["Configure Decompile"]
    D --> E["Submit Task"]
    E --> F["Monitor Progress"]
    F --> G["Inspect Results"]
    G --> H["View Java Source"]
    G --> I["View Diagnostics"]
    G --> J["View Quality Report"]
    G --> K["Export Artifacts"]
```

### 13.3 页面范围

- Project Workspace。
- Input Browser。
- Decompile Configuration。
- Task Center。
- Class Explorer。
- Java Source Viewer。
- Diagnostics Viewer。
- Quality Report Viewer。
- Artifact Export。

### 13.4 架构要求

- gpui 仅承担展示和交互。
- UI State 不作为业务持久化模型。
- 长任务不得阻塞 UI 主线程。
- UI 通过 Application Services 查询和提交任务。
- 任务进度采用事件或轮询适配机制。
- 取消操作必须有明确反馈。

---

## 14. WF-111：Agent Skill Integration

### 14.1 目标

建立 Agent 可使用的 Classveil 反编译工作流。

### 14.2 Skill 定位

Agent Skill 是操作指导和 CLI 调用规范，不是第二套业务引擎。

### 14.3 核心工作流

1. 检查 Classveil CLI 是否可用。
2. 确认输入路径。
3. 执行反编译命令。
4. 获取任务结果。
5. 查询质量报告。
6. 查看诊断信息。
7. 读取生成源码。
8. 根据结果状态向用户报告。

### 14.4 安全约束

- Agent 不得擅自执行目标 Java 程序。
- Agent 不得绕过 CLI 调用内部数据库。
- Agent 不得将 Partial 结果报告为完整恢复。
- Agent 不得将推断变量名报告为原始变量名。
- Agent 不得隐瞒 Unsupported 和质量问题。

---

## 15. WF-112：Application Integration Testing

### 15.1 测试范围

- Application Bootstrap。
- Application Services。
- Input Management。
- Pipeline Integration。
- Task Management。
- Result Management。
- Artifact Integration。
- Diagnostics。
- CLI。
- Desktop。
- Agent Skill。

### 15.2 核心测试

| 测试编号 | 测试场景 | 预期 |
|---|---|---|
| APP-001 | 启动应用 | 初始化成功 |
| APP-002 | 单 Class 反编译 | 完整工作流 |
| APP-003 | JAR 反编译 | 多 Class 处理 |
| APP-004 | 输入非法 Class | 诊断明确 |
| APP-005 | 多任务提交 | 任务隔离 |
| APP-006 | 取消任务 | 正确停止 |
| APP-007 | Method 部分失败 | 结果状态正确 |
| APP-008 | Artifact 持久化 | 可读取 |
| APP-009 | 数据库重启 | Metadata 恢复 |
| APP-010 | CLI JSON | 输出符合契约 |
| APP-011 | Desktop 交互 | UI 不阻塞 |
| APP-012 | Agent Skill | CLI 工作流可执行 |
| APP-013 | 资源超限 | 任务受控终止 |
| APP-014 | 存储故障 | 不发布半成品 |
| APP-015 | 并行与串行 | 语义结果一致 |

### 15.3 验收要求

必须使用真实 Class/JAR 样本完成端到端测试。

不能只通过 Mock Application Services 认定 M5 完成。

---

## 16. M5 实施顺序

```mermaid
flowchart TD
    A["前置阶段核查"] --> B["WF-101 Bootstrap"]
    B --> C["WF-102 Application Services"]
    C --> D["WF-103 Input Management"]
    D --> E["WF-104 Pipeline Integration"]
    E --> F["WF-105 Task Management"]
    F --> G["WF-106 Result Management"]
    G --> H["WF-107 Artifact Integration"]
    H --> I["WF-108 Diagnostics"]
    I --> J["WF-109 CLI"]
    J --> K["WF-110 Desktop"]
    K --> L["WF-111 Agent Skill"]
    L --> M["WF-112 Integration Testing"]
    M --> N["M5 Acceptance"]
```

允许在不破坏依赖关系的前提下并行开发，但必须保证工作包验收顺序和集成门禁。

---

## 17. M5 里程碑验收

### M5-1：Application Foundation

- Application Bootstrap 完成。
- Application Services 建立。
- Input Management 完成。
- Pipeline 可以被应用层调用。

### M5-2：Application Runtime

- Task Management 完成。
- Result Management 完成。
- Artifact Integration 完成。
- Diagnostics Integration 完成。

### M5-3：Application Interfaces

- CLI 完成。
- Desktop 完成。
- Agent Skill 完成。

### M5-4：Application Ready

- 完整 Pipeline 可运行。
- 端到端测试通过。
- 多入口共用 Application Services。
- Artifact 持久化可靠。
- 任务管理和取消可靠。
- 错误与诊断完整。
- 核心工作流达到验收要求。

---

## 18. M5 完成定义

M5 只有同时满足以下条件才能宣布完成：

1. 12 个工作包完成实现。
2. M1–M4 核心能力完成实际集成。
3. Desktop、CLI、Agent Skill 使用统一服务。
4. 反编译任务生命周期完整。
5. 结果和 Artifact 管理可用。
6. 关键端到端测试通过。
7. 关键回归测试通过。
8. 不存在阻断性缺陷。
9. 资源限制、取消和错误处理有效。
10. M5 验收报告完成。

**M5 完成的含义是 Application Ready，不代表产品已经达到正式发布标准。**

---

## 19. M5 工作包交付清单

| 工作包 | 实施方案 | 实现状态 | 验收状态 |
|---|---|---|---|
| WF-101 | 待展开 | 待核查 | 待验收 |
| WF-102 | 待展开 | 待核查 | 待验收 |
| WF-103 | 待展开 | 待核查 | 待验收 |
| WF-104 | 待展开 | 待核查 | 待验收 |
| WF-105 | 待展开 | 待核查 | 待验收 |
| WF-106 | 待展开 | 待核查 | 待验收 |
| WF-107 | 待展开 | 待核查 | 待验收 |
| WF-108 | 待展开 | 待核查 | 待验收 |
| WF-109 | 待展开 | 待核查 | 待验收 |
| WF-110 | 待展开 | 待核查 | 待验收 |
| WF-111 | 待展开 | 待核查 | 待验收 |
| WF-112 | 待展开 | 待核查 | 待验收 |

---

## 20. 阶段结论

M5 的核心交付不是新增算法，而是把 Classveil 的核心引擎转化为统一、可靠、可操作的应用能力。

M5 结束后，Classveil 应能够通过 Desktop、CLI 和 Agent Skill 执行同一套反编译工作流，并获得一致的任务、结果、诊断和 Artifact。

**M5 规划范围固定为 12 个工作包，不再额外扩展平行规范系列。**