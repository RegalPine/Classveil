# JRX-TECH-001 Classveil 技术架构总体设计规范

| 文档属性 | 内容 |
|---|---|
| 文档编号 | JRX-TECH-001 |
| 文档名称 | Classveil 技术架构总体设计规范 |
| 所属系列 | JRX-TECH 技术架构与工程实现系列 |
| 版本 | V1.0 |
| 状态 | 正式规范 |
| 产品名称 | Classveil |
| Desktop | Classveil Desktop |
| CLI | classveil |
| Agent Skill | classveil-java-analysis |
| 技术基线 | Rust + egui/eframe + clap + SQLite |

---

## 1. 文档目的

本规范定义 Classveil 的总体技术架构，建立从产品架构到工程实现的统一技术基线。

本规范重点解决以下问题：

1. 如何将既定产品架构映射为可实施的 Rust 技术架构。
2. 如何组织 Desktop、CLI 和 Agent Skill 三种产品入口。
3. 如何确保三种入口共享同一套 Application Services 和 Core Engine。
4. 如何划分 Domain、Engine、Infrastructure 和 Platform 的技术职责。
5. 如何定义组件之间的依赖关系、调用方向和数据交换边界。
6. 如何确保离线运行、跨平台、安全隔离和资源治理要求落实到工程架构。
7. 如何为后续 Workspace、Crate、API、Runtime 和持久化设计建立统一约束。

本规范不重复定义产品功能、Java 字节码语义、IR、控制流分析、数据流分析和反编译算法。这些内容分别由 JRX-ARCH 和 JRX-CORE 系列管理。

## 2. 总体技术架构原则

### 2.1 架构原则

| 编号 | 原则 | 具体要求 |
|---|---|---|
| TAP-001 | Rust-first | 产品核心实现采用 Rust |
| TAP-002 | Core-centric | 以自研 Core Engine 为核心 |
| TAP-003 | Shared Application | Desktop、CLI 共用 Application Services |
| TAP-004 | Engine Independence | Engine 不依赖 UI、CLI 和 Agent |
| TAP-005 | Domain Isolation | Domain 不依赖具体 Engine 实现 |
| TAP-006 | Port-driven Infrastructure | Infrastructure 通过接口实现外部能力 |
| TAP-007 | Local-first | 用户数据与分析过程默认保留在本地 |
| TAP-008 | Offline-first | 核心功能不依赖网络 |
| TAP-009 | Cross-platform | Windows、macOS、Linux 保持一致的核心行为 |
| TAP-010 | Security by Design | 对不可信 Java 输入实施安全解析和资源约束 |
| TAP-011 | Observable Execution | 任务、阶段、诊断和错误均可观测 |
| TAP-012 | Deterministic Core | 核心分析尽可能保证相同输入和配置产生一致结果 |

### 2.2 架构约束

必须遵守：

- UI 不直接调用 Engine 内部实现。
- CLI 不直接调用 Engine 内部实现。
- Agent Skill 不实现反编译业务逻辑。
- Core Engine 不依赖 SQLite。
- Core Engine 不依赖 egui/eframe。
- Core Engine 不依赖 clap。
- Core Engine 不集成 LLM。
- Domain 不依赖具体存储实现。
- Infrastructure 不反向控制 Domain 和 Engine。
- Platform 层不得承载 Java 反编译业务规则。
- 不允许为 Desktop、CLI 和 Agent 分别实现三套业务流程。

## 3. 技术选型基线

### 3.1 技术栈

| 技术领域 | 技术选型 | 主要职责 |
|---|---|---|
| 系统语言 | Rust | 核心系统开发 |
| GUI | gpui | Desktop 渲染后端、事件循环与键位表 |
| GUI Event Pump | futures | 后台结果回流主循环的 channel 与 Stream |
| CLI | clap | 命令行参数解析 |
| 数据库 | SQLite | 项目、任务、配置和元数据 |
| 数据访问 | Rust SQLite 驱动与 Repository 抽象 | 持久化访问 |
| 序列化 | serde | 内部数据交换和配置序列化 |
| 异步执行 | Tokio（按需引入） | I/O 和异步任务协调 |
| 日志 | tracing | 结构化日志与诊断 |
| 错误处理 | thiserror / anyhow（分层使用） | 领域错误与应用错误 |
| 测试 | Rust Test + 集成测试 | 单元、组件和端到端验证 |
| 构建 | Cargo | Workspace 和依赖管理 |

具体依赖版本、Crate 选择及依赖治理规则由后续技术规范确定。

### 3.2 技术选型约束

**Rust**

- 核心领域模型、字节码处理、分析算法及源码生成全部采用 Rust。
- 优先使用安全 Rust。
- 不允许通过不必要的 `unsafe` 绕过数据边界和生命周期约束。
- 对必须使用 `unsafe` 的场景，必须提供安全性说明和专项测试。

**gpui**

- 仅用于 Desktop 表现层。
- UI 组件不得直接承担业务编排。
- GUI 状态不得成为领域状态的唯一来源。
- 长时间运行的分析任务不得阻塞 UI 主线程。

**clap**

- 仅用于 CLI 参数、子命令和命令行交互。
- 命令处理通过 Application Services 执行业务用例。
- CLI 不得直接访问 Engine 内部模块。

**SQLite**

- 用于项目元数据、任务记录、分析配置、索引和历史记录。
- 不用于存储大型源码文件、完整字节码文件或大型分析产物。
- 数据库访问必须通过 Infrastructure 层提供的 Repository 或 Storage Port。

## 4. 总体架构

### 4.1 六层技术架构

Classveil 采用六层架构：

1. Presentation Layer：产品交互入口。
2. Application Layer：应用用例和流程编排。
3. Domain Layer：核心业务概念和领域规则。
4. Engine Layer：Java 静态分析与反编译计算核心。
5. Infrastructure Layer：持久化、文件访问、缓存等基础设施实现。
6. Platform Layer：操作系统适配、进程环境和平台能力。

```mermaid
flowchart TB
    subgraph P["Presentation Layer"]
        GUI["Desktop / gpui"]
        CLI["CLI / clap"]
        SKILL["Agent Skill"]
    end

    subgraph A["Application Layer"]
        API["Application Facade"]
        UC["Use Cases"]
        CO["Application Coordinator"]
        TASK["Task Management"]
    end

    subgraph D["Domain Layer"]
        MODEL["Domain Models"]
        RULE["Domain Rules"]
        PORT["Domain Ports"]
    end

    subgraph E["Engine Layer"]
        ORCH["Decompilation Orchestrator"]
        CLASS["Class File Processing"]
        BYTE["Bytecode Model"]
        JVM["JVM Semantic Model"]
        IR["Intermediate Representation"]
        ANALYSIS["Static Analysis"]
        AST["Java AST"]
        CODEGEN["Source Generator"]
    end

    subgraph I["Infrastructure Layer"]
        DB["SQLite Persistence"]
        FS["Artifact Storage"]
        CACHE["Cache"]
        LOG["Diagnostics"]
    end

    subgraph PL["Platform Layer"]
        OS["OS Abstraction"]
        PATH["Path & Filesystem"]
        ENV["Platform Environment"]
    end

    GUI --> API
    CLI --> API
    SKILL --> CLI

    API --> UC
    UC --> CO
    CO --> TASK
    CO --> D
    CO --> E

    D --> PORT
    I --> PORT

    E --> ORCH
    ORCH --> CLASS
    CLASS --> BYTE
    BYTE --> JVM
    JVM --> IR
    IR --> ANALYSIS
    ANALYSIS --> AST
    AST --> CODEGEN

    I --> DB
    I --> FS
    I --> CACHE
    I --> LOG

    I --> PL
```

说明：

- 图中箭头表示主要调用或实现关系，不代表所有组件之间都可以任意依赖。
- Domain Port 由 Domain 或 Application 定义，Infrastructure 提供实现。
- Engine 作为独立计算核心，不应依赖 Application、Presentation 或具体 Infrastructure。
- Application 负责将 Engine 的计算能力转化为产品用例。

### 4.2 各层职责

| 层 | 核心职责 | 不承担的职责 |
|---|---|---|
| Presentation | 用户交互、命令解析、展示 | 反编译算法、持久化业务规则 |
| Application | 用例执行、任务编排、事务协调 | Java 字节码底层分析 |
| Domain | 领域实体、值对象、规则和约束 | UI、数据库驱动、平台 API |
| Engine | Class 解析、语义分析、反编译和源码生成 | 用户交互、项目管理、数据库管理 |
| Infrastructure | SQLite、文件存储、缓存、日志实现 | 领域决策和反编译算法 |
| Platform | 操作系统差异和环境适配 | 产品业务用例 |

## 5. 核心组件架构

### 5.1 组件划分

总体技术架构划分为以下组件。

| 组件编号 | 组件名称 | 所属层 | 主要职责 |
|---|---|---|---|
| CMP-001 | Desktop Presentation | Presentation | 图形交互 |
| CMP-002 | CLI Presentation | Presentation | 命令行交互 |
| CMP-003 | Agent Skill Adapter | Presentation | Agent 使用指引和调用约定 |
| CMP-004 | Application Facade | Application | 统一应用 API |
| CMP-005 | Use Case Services | Application | 产品用例实现 |
| CMP-006 | Task Coordinator | Application | 任务生命周期管理 |
| CMP-007 | Domain Services | Domain | 领域规则执行 |
| CMP-008 | Domain Model | Domain | 领域对象和状态 |
| CMP-009 | Core Engine | Engine | 反编译计算核心 |
| CMP-010 | Persistence Adapter | Infrastructure | SQLite 持久化 |
| CMP-011 | Artifact Adapter | Infrastructure | 分析产物存储 |
| CMP-012 | Cache Adapter | Infrastructure | 缓存管理 |
| CMP-013 | Diagnostics Adapter | Infrastructure | 日志与诊断 |
| CMP-014 | Platform Adapter | Platform | OS 适配 |

### 5.2 Application Facade

Application Facade 是所有本地产品入口访问业务能力的统一边界。

主要职责：

- 提供稳定的应用服务 API。
- 统一接收请求和返回结果。
- 进行输入校验和权限边界检查（如未来引入相关能力）。
- 调用对应 Use Case。
- 统一任务创建和执行管理。
- 统一错误转换。
- 提供任务状态和诊断查询接口。

接口示意：

```rust
pub trait ClassveilApplication {
    fn inspect_class(
        &self,
        request: InspectClassRequest,
    ) -> Result<InspectClassResponse, ApplicationError>;

    fn decompile(
        &self,
        request: DecompileRequest,
    ) -> Result<TaskHandle, ApplicationError>;

    fn get_task(
        &self,
        task_id: TaskId,
    ) -> Result<TaskSnapshot, ApplicationError>;

    fn cancel_task(
        &self,
        task_id: TaskId,
    ) -> Result<(), ApplicationError>;
}
```

说明：

- 上述代码为概念性接口示例。
- 实际实现可采用具体结构体、异步方法或组合接口。
- 不应为了形式统一而将所有服务强行设计为单一 Trait。
- Application API 的完整契约由 JRX-TECH-004 定义。

### 5.3 Core Engine

Core Engine 是 Classveil 的技术核心，负责 Java 程序静态分析与源码恢复。

核心能力：

- Class 文件解析。
- Constant Pool 解析。
- 字节码模型构建。
- JVM 语义建模。
- IR 构建。
- 控制流分析。
- 数据流分析。
- 类型推断。
- Java 语义恢复。
- Java AST 构建。
- Java 源码生成。
- 反编译协调和质量评估。

Engine 输入：

- Class 文件或受支持的归档输入。
- 分析配置。
- 运行约束。
- 可选的上下文元数据。

Engine 输出：

- 解析模型。
- 中间表示。
- 分析结果。
- Java AST。
- Java 源码。
- 诊断信息。
- 质量评估报告。

Engine 不负责：

- 创建用户项目。
- 管理用户工作区。
- 管理 SQLite。
- 管理 UI 状态。
- 解析 CLI 参数。
- 调用 LLM。
- 执行被分析的 Java 程序。

## 6. 三种产品入口的统一架构

### 6.1 入口结构

Classveil 提供三种使用入口：

| 入口 | 产品形态 | 交互方式 | 业务执行方式 |
|---|---|---|---|
| Desktop | Classveil Desktop | GUI | Application Services |
| CLI | classveil | 命令行 | Application Services |
| Agent Skill | classveil-java-analysis | Agent 指令 | CLI |

三种入口不得分别实现反编译流程。

```mermaid
flowchart TB
    USER["Human User"]
    AGENT["AI Agent"]

    subgraph ENTRY["Product Entry Points"]
        DESKTOP["Classveil Desktop"]
        CLI["classveil CLI"]
        SKILL["classveil-java-analysis Skill"]
    end

    subgraph APP["Shared Application"]
        FACADE["Application Facade"]
        USECASE["Use Case Services"]
        TASK["Task Coordinator"]
    end

    ENGINE["Self-developed Core Engine"]
    INFRA["Infrastructure Services"]

    USER --> DESKTOP
    USER --> CLI
    AGENT --> SKILL
    SKILL --> CLI

    DESKTOP --> FACADE
    CLI --> FACADE
    FACADE --> USECASE
    USECASE --> TASK
    TASK --> ENGINE
    USECASE --> INFRA
```

### 6.2 Desktop

Desktop 负责：

- 项目和文件管理界面。
- Class 文件浏览。
- 反编译任务提交。
- 任务状态展示。
- 源码查看。
- 反编译结果浏览。
- 诊断和质量报告展示。
- 配置管理。

Desktop 通过 Application Facade 访问应用能力。

GUI 线程不得执行长时间的反编译计算。耗时任务由任务运行时执行，GUI 通过状态查询或事件通知刷新界面。

### 6.3 CLI

CLI 负责：

- 单文件分析。
- 归档文件分析。
- 批量反编译。
- 输出目录控制。
- 分析配置选择。
- 任务状态查询。
- 诊断报告导出。
- 退出状态和机器可读输出。

CLI 需要同时支持：

- 面向人的可读输出。
- 面向 Agent 和脚本的结构化输出。

建议提供 JSON 输出模式，但具体命令、参数及输出 Schema 由 JRX-TECH-014 定义。

### 6.4 Agent Skill

Agent Skill 是 Agent 使用 Classveil 的操作说明和任务协作契约。

Skill 负责：

- 说明工具适用范围。
- 指导 Agent 识别 Java 分析任务。
- 指导 Agent 选择 CLI 命令。
- 约定输入和输出目录。
- 解释诊断报告。
- 指导 Agent 处理失败和部分结果。
- 规范分析结果的引用与呈现。

Skill 不负责：

- 实现 Class 文件解析。
- 实现反编译算法。
- 实现独立任务调度。
- 实现数据库访问。
- 替代 CLI。
- 引入另一套业务 API。

## 7. 核心数据流

### 7.1 标准反编译流程

```mermaid
sequenceDiagram
    participant U as User/Agent
    participant P as Presentation
    participant A as Application
    participant T as Task Coordinator
    participant E as Core Engine
    participant I as Infrastructure

    U->>P: Submit Decompile Request
    P->>A: DecompileRequest
    A->>A: Validate Request
    A->>I: Persist Task Metadata
    A->>T: Create Task
    T->>E: Execute Decompilation
    E->>E: Parse Class
    E->>E: Build IR
    E->>E: Analyze Semantics
    E->>E: Generate Java AST
    E->>E: Generate Source
    E-->>T: Engine Result
    T->>I: Store Artifacts
    T->>I: Update Task State
    T-->>A: Task Completed
    A-->>P: Task Result
    P-->>U: Display Result
```

### 7.2 输入数据流

输入数据包括：

| 输入类型 | 说明 | 处理要求 |
|---|---|---|
| `.class` | 单个 Java Class 文件 | 解析前校验大小和结构 |
| `.jar` | Java 归档 | 归档目录和条目检查 |
| `.zip` | 支持的归档容器 | 限制解压规模和嵌套深度 |
| Directory | Class 文件目录 | 受控遍历 |
| Configuration | 分析配置 | Schema 校验和默认值管理 |

输入文件始终视为不可信数据。

不得通过执行目标程序验证分析结果。

### 7.3 输出数据流

输出数据包括：

- Java 源码文件。
- 反编译质量报告。
- 分析诊断报告。
- Class 结构信息。
- 分析元数据。
- 任务执行记录。

输出路径必须经过规范化和安全校验，避免路径穿越、覆盖非目标文件和意外写入工作区之外的位置。

## 8. 工程模块总体划分

### 8.1 Workspace 组织方向

Classveil 采用 Cargo Workspace 管理工程。

初步划分为：

```text
classveil/
├── Cargo.toml
├── Cargo.lock
├── rust-toolchain.toml
├── crates/
│   ├── classveil-domain/
│   ├── classveil-engine/
│   ├── classveil-application/
│   ├── classveil-infrastructure/
│   ├── classveil-platform/
│   ├── classveil-cli/
│   └── classveil-desktop/
├── skills/
│   └── classveil-java-analysis/
├── tests/
├── docs/
└── scripts/
```

该结构是总体方向，不是最终 Crate 清单。

后续 JRX-TECH-002 和 JRX-TECH-003 分别定义 Workspace 结构与 Crate 边界。

### 8.2 模块职责

| 模块 | 主要职责 |
|---|---|
| classveil-domain | 领域模型、领域规则、领域接口 |
| classveil-engine | Java 静态分析与反编译核心 |
| classveil-application | 应用用例、任务编排、服务 API |
| classveil-infrastructure | SQLite、文件存储、缓存等实现 |
| classveil-platform | 操作系统适配 |
| classveil-cli | 命令行入口 |
| classveil-desktop | 桌面图形入口 |

Agent Skill 作为独立文档和集成资产管理，不作为 Rust 业务 Crate。

### 8.3 模块依赖方向

```mermaid
flowchart BT
    DOMAIN["Domain"]
    ENGINE["Engine"]
    APPLICATION["Application"]
    INFRA["Infrastructure"]
    PLATFORM["Platform"]
    CLI["CLI"]
    DESKTOP["Desktop"]

    APPLICATION --> DOMAIN
    APPLICATION --> ENGINE
    INFRA --> DOMAIN
    INFRA --> APPLICATION
    INFRA --> PLATFORM
    CLI --> APPLICATION
    DESKTOP --> APPLICATION
```

补充约束：

1. Domain 不依赖其他 Classveil 业务 Crate。
2. Engine 不依赖 Application、Presentation 和 Infrastructure。
3. Application 可以依赖 Domain 和 Engine 的公开契约。
4. Infrastructure 可以依赖其实现所需的 Domain/Application 契约。
5. CLI 和 Desktop 只依赖 Application 的公开 API。
6. 不允许通过循环依赖解决模块协作问题。

## 9. 数据与存储架构

### 9.1 存储分类

Classveil 采用 SQLite + 文件系统的组合存储架构。

| 数据类别 | 存储方式 | 示例 |
|---|---|---|
| 项目元数据 | SQLite | 项目名称、路径、配置 |
| 任务元数据 | SQLite | 任务 ID、状态、时间 |
| 分析索引 | SQLite | Class 索引、归档索引 |
| 分析配置 | SQLite / 配置文件 | Pipeline Profile |
| 反编译源码 | 文件系统 | `.java` |
| 原始输入 | 用户原始位置或受控副本 | `.class`、`.jar` |
| 分析产物 | 文件系统 | IR、报告、诊断文件 |
| 缓存 | 文件系统或内存 | 可复用分析结果 |

### 9.2 存储边界

- SQLite 负责元数据和索引。
- 文件系统负责大型二进制及文本产物。
- Application 负责协调元数据和产物生命周期。
- Infrastructure 负责具体读写实现。
- Engine 不直接操作数据库和用户目录。
- 缓存数据必须可以安全重建。

### 9.3 一致性要求

当任务执行涉及数据库和文件系统时，必须处理两者之间无法天然共享事务的问题。

建议采用以下流程：

1. 创建任务记录，状态为 Pending。
2. 执行分析任务。
3. 将产物写入临时目录。
4. 校验产物完整性。
5. 将产物提交至最终位置。
6. 更新数据库中的产物引用和任务状态。
7. 失败时保留必要诊断，并执行清理或恢复。

对于进程异常退出的情况，系统应能够识别未完成任务和未提交产物，并在下次启动时执行恢复检查。

具体数据表、迁移、Repository 和 Artifact 生命周期由后续规范定义。

## 10. 执行架构

### 10.1 任务执行原则

反编译任务具有计算密集、耗时较长、输入规模差异明显等特点。

因此必须建立独立的任务执行机制。

核心要求：

- GUI 主线程与分析任务隔离。
- 任务具备明确生命周期。
- 支持任务取消。
- 支持资源限制。
- 支持阶段级进度。
- 支持失败隔离。
- 支持部分结果。
- 支持诊断信息聚合。

### 10.2 任务生命周期

```mermaid
stateDiagram-v2
    [*] --> Pending
    Pending --> Queued
    Queued --> Running
    Running --> Completed
    Running --> Failed
    Running --> Cancelling
    Cancelling --> Cancelled
    Pending --> Cancelled
    Queued --> Cancelled
    Failed --> [*]
    Completed --> [*]
    Cancelled --> [*]
```

任务状态模型应统一应用于 Desktop、CLI 和 Agent。

任务执行机制与 Pipeline Runtime 的详细设计分别由 JRX-TECH-007、JRX-TECH-008 和 JRX-TECH-009 负责。

### 10.3 同步与异步边界

建议遵循：

- 纯计算核心优先采用同步、可组合的计算接口。
- 文件、数据库等 I/O 根据实际需求采用异步或阻塞任务封装。
- 不因使用异步运行时而将所有 Engine API 强制改为 async。
- 不允许在 GUI 主线程执行长时间阻塞任务。
- 对 CPU 密集型工作采用受控并行执行机制。

是否引入 Tokio 及其使用范围，应在具体 Runtime 设计中进一步确定。

## 11. 安全架构

### 11.1 输入安全

Java Class、JAR 和 ZIP 均属于不可信输入。

必须防范：

- 畸形 Class 文件。
- 非法 Constant Pool 引用。
- 异常属性长度。
- 超大数组和集合。
- ZIP Bomb。
- 恶意目录结构。
- 超深嵌套归档。
- 超大方法和异常控制流。
- 极端复杂度导致的资源耗尽。

### 11.2 资源治理

必须设置可配置的资源边界：

| 资源 | 控制目标 |
|---|---|
| 单文件大小 | 限制输入规模 |
| 归档展开规模 | 限制解压总量 |
| 归档条目数 | 限制条目数量 |
| 嵌套深度 | 限制递归解析深度 |
| 分析时间 | 限制单任务运行时间 |
| 内存 | 限制任务内存消耗 |
| 并行度 | 限制同时运行任务数量 |
| 输出规模 | 限制源码和报告总量 |

具体阈值不在本规范中固定，应根据平台能力、输入规模和用户配置定义。

### 11.3 执行隔离

Classveil V1 不执行目标 Java 程序。

不得为了获取反编译信息而：

- 启动目标 Java 主类。
- 调用目标程序的静态初始化逻辑。
- 加载目标 Class 到 JVM 执行。
- 执行目标 JAR 中的代码。
- 通过反射触发目标程序行为。

所有分析均基于静态文件内容和内部语义模型。

## 12. 跨平台技术架构

### 12.1 支持平台

| 平台 | 目标 |
|---|---|
| Windows | 支持 |
| macOS | 支持 |
| Linux | 支持 |

### 12.2 跨平台原则

- 核心 Engine 不感知操作系统差异。
- 路径处理统一使用跨平台抽象。
- 文件名大小写差异必须纳入测试。
- 文件权限和原子写入行为必须考虑平台差异。
- GUI 和 CLI 的业务行为保持一致。
- 平台专属代码集中在 Platform 层。
- 不得将平台专属逻辑散布在 Engine 中。

### 12.3 平台适配边界

Platform 层可以提供：

- 应用数据目录。
- 配置目录。
- 缓存目录。
- 临时目录。
- 文件系统能力。
- 系统路径处理。
- 平台信息。
- 文件锁和进程级资源能力（如确有需要）。

不得在 Platform 层实现 Java 反编译业务逻辑。

## 13. 可观测性架构

系统必须能够解释：

- 用户提交了什么任务。
- 任务使用了什么配置。
- Pipeline 执行到哪个阶段。
- 哪个阶段发生了错误。
- 哪些 Class 成功恢复。
- 哪些结果属于部分恢复。
- 质量评估为何得到当前结果。
- 任务是否受到资源限制。
- 任务为何取消或失败。

### 13.1 诊断分类

| 分类 | 示例 |
|---|---|
| Input Diagnostic | 文件格式错误、归档损坏 |
| Parse Diagnostic | Class 结构异常 |
| Semantic Diagnostic | JVM 语义无法完整恢复 |
| Analysis Diagnostic | 控制流或数据流分析受限 |
| Decompilation Diagnostic | 源码恢复失败 |
| Quality Diagnostic | 结果质量不足 |
| Resource Diagnostic | 超时、内存限制 |
| Runtime Diagnostic | 任务执行异常 |

### 13.2 诊断关联

每条诊断信息应尽可能关联：

- Task ID。
- Input Artifact ID。
- Class Identifier。
- Pipeline Stage。
- Diagnostic Code。
- Severity。
- Source Location。
- 可选的上下文信息。

日志和诊断信息必须避免不必要地暴露用户文件内容和敏感路径。

## 14. 测试架构要求

技术架构必须支持分层测试。

| 测试层次 | 验证对象 |
|---|---|
| Unit Test | 领域规则、解析算法、分析算法 |
| Component Test | Engine 子系统、Application Services |
| Integration Test | SQLite、文件系统、任务运行时 |
| Contract Test | Application API、Engine API |
| CLI E2E | CLI 参数和命令行为 |
| Desktop E2E | GUI 核心工作流 |
| Cross-platform Test | Windows/macOS/Linux 行为 |
| Security Test | 畸形输入、资源耗尽和路径安全 |
| Regression Test | 反编译结果和历史缺陷 |

反编译结果测试必须建立可重复的输入样本和质量基准。

测试不能仅以“生成了 Java 文件”作为成功标准，还应评价：

- 语法有效性。
- 结构完整性。
- 语义恢复程度。
- 诊断完整性。
- 质量评分。
- 不同版本输入的兼容性。

## 15. 构建与发布架构

### 15.1 构建形态

Classveil 至少提供：

1. Desktop 可执行应用。
2. CLI 可执行程序。
3. Agent Skill 分发包。
4. 必要的配置和资源文件。

### 15.2 共享构建基础

Desktop 和 CLI 必须使用同一 Workspace 和核心 Crate。

构建产物可以不同，但核心业务实现必须一致。

### 15.3 发布约束

- 版本号统一管理。
- Desktop 与 CLI 的版本保持兼容。
- Agent Skill 声明兼容的 CLI 版本范围。
- SQLite Schema 迁移必须可追踪。
- 发布包不得要求用户额外安装 JDK/JVM。
- 核心分析能力不得依赖网络服务。
- 发布包应包含必要的许可证和第三方依赖声明。

具体发布、安装、升级和签名规则由 JRX-TECH-018 定义。

## 16. 架构决策记录

以下决策作为后续工程设计的约束基线。

| ADR | 决策 | 结论 |
|---|---|---|
| ADR-001 | 核心语言 | Rust |
| ADR-002 | Desktop GUI | egui/eframe（M7 由 ADR-013 变更为 gpui） |
| ADR-003 | CLI 框架 | clap |
| ADR-004 | 本地元数据数据库 | SQLite |
| ADR-005 | 反编译引擎 | 完全自研 |
| ADR-006 | 多入口共享 | 共用 Application Services |
| ADR-007 | Agent 接入 | CLI + Markdown Skill |
| ADR-008 | LLM 集成 | Core Engine 不集成 LLM |
| ADR-009 | 运行模式 | Local-first、Offline-first |
| ADR-010 | 目标程序执行 | 不执行目标 Java 程序 |
| ADR-011 | 目标平台 | Windows、macOS、Linux |
| ADR-012 | 大型产物存储 | 文件系统 |
| ADR-013 | 元数据存储 | SQLite |
| ADR-014 | 分布式执行 | V1 不支持 |

## 17. 技术架构验收标准

本规范对应的技术架构设计应满足以下验收条件：

### 17.1 架构完整性

- [ ] 六层架构职责明确。
- [ ] 核心组件职责明确。
- [ ] 组件调用方向明确。
- [ ] 不存在循环依赖。
- [ ] Engine 与 Application 分离。
- [ ] Domain 与具体基础设施实现分离。

### 17.2 产品入口一致性

- [ ] Desktop 使用统一 Application API。
- [ ] CLI 使用统一 Application API。
- [ ] Agent Skill 通过 CLI 使用业务能力。
- [ ] 不存在多套反编译业务实现。
- [ ] 三种入口具有一致的任务状态定义。

### 17.3 数据和执行

- [ ] SQLite 与文件系统职责分离。
- [ ] 大型产物不直接存入 SQLite。
- [ ] 任务生命周期可追踪。
- [ ] 支持取消和失败诊断。
- [ ] 支持资源治理。
- [ ] 支持异常退出后的恢复检查。

### 17.4 安全与平台

- [ ] 不执行目标 Java 程序。
- [ ] 不可信输入具有资源限制。
- [ ] 输出路径经过安全校验。
- [ ] 核心 Engine 不依赖操作系统专属 API。
- [ ] 支持 Windows、macOS、Linux 的工程构建目标。

## 18. 与后续规范的关系

本规范只定义总体技术架构，不替代后续专项规范。

| 后续规范 | 解决的问题 |
|---|---|
| JRX-TECH-002 | Rust Workspace 组织 |
| JRX-TECH-003 | Crate 边界和依赖治理 |
| JRX-TECH-004 | Core Engine API |
| JRX-TECH-005 | Engine Contract 和数据交换 |
| JRX-TECH-006 | Application Services |
| JRX-TECH-007 | Task Runtime |
| JRX-TECH-008 | Pipeline Execution Runtime |
| JRX-TECH-009 | Resource & Cancellation Runtime |
| JRX-TECH-010 | Cache & Persistence Architecture |
| JRX-TECH-011 | SQLite 数据架构 |
| JRX-TECH-012 | Artifact Storage Architecture |
| JRX-TECH-013 | Desktop Architecture |
| JRX-TECH-014 | CLI Architecture |
| JRX-TECH-015 | Agent Skill Integration |
| JRX-TECH-016 | Logging & Diagnostics |
| JRX-TECH-017 | Testing Architecture |
| JRX-TECH-018 | Packaging & Distribution |
| JRX-TECH-019 | Cross-platform Architecture |
| JRX-TECH-020 | Engineering Roadmap & Milestones |

## 19. 规范总结

Classveil 的总体技术架构以 Rust 自研 Core Engine 为计算核心，以 Application Services 为统一业务入口，以 Domain 为业务概念和规则边界，以 Infrastructure 提供持久化及外部资源能力，以 Platform 处理操作系统差异。

Desktop、CLI 和 Agent Skill 是三种不同的产品交互形态，而不是三套独立系统。

整体架构必须坚持：

- 一个 Core Engine。
- 一套 Application Services。
- 一套任务生命周期。
- 一套领域模型。
- 一套持久化体系。
- 多种产品交互入口。

通过上述架构，Classveil 可以在不重复建设业务逻辑的前提下，持续扩展桌面交互、自动化处理和 Agent 协作能力。