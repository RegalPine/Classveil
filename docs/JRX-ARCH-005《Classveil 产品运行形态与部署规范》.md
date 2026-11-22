# JRX-ARCH-005《Classveil 产品运行形态与部署规范》

| 属性 | 内容 |
|---|---|
| 规范编号 | JRX-ARCH-005 |
| 规范名称 | Classveil 产品运行形态与部署规范 |
| 产品名称 | Classveil |
| 产品形态 | Desktop + CLI + Agent Skill |
| 规范版本 | V1.0 |
| 规范状态 | 正式规范 |
| 所属系列 | JRX-ARCH |
| 上位规范 | JRX-ARCH-001、JRX-ARCH-002、JRX-ARCH-003、JRX-ARCH-004 |
| 技术方向 | Rust + egui/eframe + clap + SQLite |
| 目标平台 | Windows / macOS / Linux |
| 编写日期 | 2026-11-22 |

---

# 1. 规范目的

本规范定义 Classveil 产品运行形态、进程模型、部署模式、工作空间、任务执行方式、本地存储布局、应用生命周期和平台发布策略。

目标是建立统一的运行模型，使 Classveil 在桌面用户、命令行用户和 Agent 自动化用户之间保持一致的核心行为。

本规范需要解决：

- Desktop 与 CLI 是否共享运行时。
- CLI 是否依赖 Desktop。
- Skill 如何调用 Classveil。
- 分析任务在哪里执行。
- 任务是否可以并行。
- 工作空间如何组织。
- 数据库与工件如何部署。
- 临时数据如何管理。
- 应用退出时如何处理正在执行的任务。
- 不同操作系统如何安装与升级。
- 如何避免运行模式之间产生重复实现。

---

# 2. 运行形态定义

Classveil 定义三种正式产品运行形态。

| 运行形态 | 名称 | 主要用户 | 运行方式 |
|---|---|---|---|
| Desktop | Classveil Desktop | 人类用户 | GUI 应用 |
| CLI | Classveil CLI | 开发人员、脚本、自动化 | 命令行 |
| Skill | Classveil Agent Skill | AI Agent | Skill + CLI |

三种形态不是三套独立产品，而是同一产品核心的不同访问方式。

## 2.1 运行形态统一架构

```mermaid
flowchart TB
    subgraph Access["Access Layer"]
        D[Desktop]
        C[CLI]
        S[Agent Skill]
    end

    subgraph App["Application Layer"]
        F[Application Facade]
        U[Use Cases]
        T[Task Coordinator]
    end

    subgraph Core["Core Engine"]
        A[Artifact Engine]
        B[Class File Engine]
        E[Bytecode Engine]
        J[JVM Semantic Engine]
        I[IR Engine]
        R[Analysis Engines]
        X[Decompiler Engine]
        G[Java Source Generator]
    end

    subgraph Infrastructure["Infrastructure"]
        DB[(SQLite)]
        FS[File System]
        LOG[Logging]
    end

    D --> F
    C --> F
    S --> C
    F --> U
    U --> T
    T --> Core
    U --> DB
    U --> FS
    U --> LOG
```

## 2.2 统一核心原则

必须遵循：

1. Desktop 不实现反编译算法。
2. CLI 不实现反编译算法。
3. Skill 不实现反编译算法。
4. 所有形态共享 Application Services。
5. 所有形态共享 Engine。
6. 所有形态共享领域模型与任务模型。
7. 不允许针对 Desktop、CLI、Agent 分别开发反编译流程。
8. 不允许因不同入口导致分析结果不一致。

---

# 3. Desktop 运行形态

## 3.1 产品定位

Classveil Desktop 是面向人类用户的主要交互产品。

主要承担：

- 文件导入。
- 工件浏览。
- Workspace 管理。
- Project 管理。
- 反编译操作。
- 分析任务管理。
- 程序结构导航。
- 代码阅读。
- 分析结果查看。
- 报告导出。
- 配置管理。

Desktop 使用 Rust + egui/eframe 构建。

## 3.2 Desktop 运行模型

Classveil Desktop 采用单应用进程模型。

```mermaid
flowchart TB
    A[Classveil Desktop Process]

    A --> B[Presentation]
    A --> C[Application]
    A --> D[Domain]
    A --> E[Engine]
    A --> F[Infrastructure]
    A --> G[Platform]

    B --> C
    C --> D
    C --> E
    C --> F
    C --> G
```

Desktop 默认不启动独立服务端进程。

## 3.3 Desktop 主线程约束

GUI 主线程负责：

- UI 绘制。
- 用户交互。
- UI 状态更新。
- 轻量级事件处理。

GUI 主线程不得直接执行：

- 大型 JAR 解压。
- 大规模 Class 文件解析。
- 全项目反编译。
- 大型图构建。
- 全量索引。
- 长时间分析任务。
- 大规模数据导入。

这些任务必须进入后台执行环境。

## 3.4 后台任务执行

Desktop 应通过统一 Task Coordinator 管理后台任务。

```mermaid
flowchart LR
    UI[Desktop UI]
    TC[Task Coordinator]
    Q[Task Queue]
    W[Worker Pool]
    E[Engine]
    R[Task Result]

    UI --> TC
    TC --> Q
    Q --> W
    W --> E
    E --> R
    R --> TC
    TC --> UI
```

后台任务应具备：

- 任务标识。
- 任务类型。
- 任务状态。
- 任务进度。
- 任务取消能力。
- 错误信息。
- 结果引用。
- 开始时间。
- 完成时间。

---

# 4. CLI 运行形态

## 4.1 CLI 定位

CLI 是 Classveil 的自动化入口和独立操作接口。

CLI 命令：

`classveil`

CLI 面向：

- 开发人员。
- 批处理。
- CI/CD 环境。
- Shell 自动化。
- Agent 调用。
- 脚本调用。
- 非 GUI 环境。

## 4.2 CLI 独立运行

CLI 必须可以独立运行。

不得要求：

- 安装 Desktop。
- 启动 GUI。
- 连接 Desktop。
- 依赖 UI 状态。
- 使用 GUI 专属组件。
- 依赖桌面窗口环境。

CLI 与 Desktop 共用应用服务及核心引擎，但拥有独立 Presentation Adapter。

## 4.3 CLI 运行架构

```mermaid
flowchart TB
    A[CLI Command]
    B[Argument Parser]
    C[Command Handler]
    D[Application Facade]
    E[Application Services]
    F[Core Engine]

    A --> B --> C --> D --> E --> F
```

## 4.4 CLI 输出模式

CLI 支持以下输出模式：

| 输出模式 | 用途 |
|---|---|
| Human-readable | 人类阅读 |
| JSON | 自动化处理 |
| JSONL | 流式任务输出 |
| Plain Text | 管道处理 |
| File Output | 结果导出 |

CLI 必须支持稳定的机器可读输出契约。

## 4.5 CLI 命令原则

CLI 命令应采用：

- 命令语义清晰。
- 参数稳定。
- 结果结构化。
- 错误码明确。
- 不依赖交互式 UI。
- 可在脚本中执行。
- 默认行为安全。

初期命令能力围绕：

- `artifact`
- `workspace`
- `project`
- `decompile`
- `analyze`
- `search`
- `report`
- `task`
- `config`

本规范不冻结具体命令参数；命令体系由后续 CLI 专项规范定义。

---

# 5. Agent Skill 运行形态

## 5.1 Skill 定位

Classveil Agent Skill 是 Agent 使用 Classveil 的操作指导与工作流规范。

Skill 名称：

`classveil-java-analysis`

Skill 运行依赖：

- Agent Runtime。
- Skill 文件。
- Classveil CLI。
- 本地文件访问权限（由 Agent 环境授权）。

## 5.2 Skill 运行模式

```mermaid
sequenceDiagram
    participant A as Agent Runtime
    participant S as Classveil Skill
    participant C as Classveil CLI
    participant U as Application Services
    participant E as Engine

    A->>S: Load Skill
    S->>A: Instructions & Workflow
    A->>C: Execute Command
    C->>U: Application Request
    U->>E: Analysis
    E-->>U: Result
    U-->>C: Application Result
    C-->>A: Structured Output
    A->>A: Interpret & Continue
```

## 5.3 Skill 与 CLI 的关系

Skill 必须通过 CLI 执行实际产品操作。

禁止：

- Skill 直接访问 SQLite。
- Skill 直接修改内部分析模型。
- Skill 重新实现反编译流程。
- Skill 绕过 CLI 执行核心任务。
- Skill 自行解析字节码以替代 Classveil。
- Skill 依赖外部反编译工具生成源码。

## 5.4 Agent 任务编排

Agent 可以基于 CLI 组织多阶段分析流程，例如：

1. 导入目标 JAR。
2. 识别工件结构。
3. 反编译目标包。
4. 检索关键类。
5. 分析类之间的调用关系。
6. 识别入口与关键业务逻辑。
7. 生成逆向分析报告。

上述步骤的执行由 Classveil 提供能力，Agent 负责工作流编排和分析解释。

---

# 6. 进程与执行模型

## 6.1 初期进程架构

Classveil V1 采用：

**单产品进程 + 后台任务线程池 + 独立 CLI 进程模式。**

Desktop：

- 一个 GUI 主进程。
- 一个后台任务调度器。
- 多个受控 Worker。
- 无强制独立 Server。

CLI：

- 每次命令启动一个 CLI 进程。
- 命令通过 Application Services 执行。
- 默认完成任务后退出。
- 支持特定长时间运行任务模式。

## 6.2 进程模型图

```mermaid
flowchart TB
    subgraph DesktopProcess["Desktop Process"]
        UI[GUI Main Thread]
        APP[Application Runtime]
        TC[Task Coordinator]
        WP[Worker Pool]
        ENG[Core Engine]

        UI --> APP
        APP --> TC
        TC --> WP
        WP --> ENG
    end

    subgraph CLIProcess["CLI Process"]
        CMD[CLI]
        CA[Application Runtime]
        CE[Core Engine]

        CMD --> CA
        CA --> CE
    end

    DB[(Shared Workspace DB)]
    FS[Workspace File Storage]

    APP --> DB
    APP --> FS
    CA --> DB
    CA --> FS
```

## 6.3 进程隔离原则

初期不采用复杂微服务架构。

禁止在 V1 过度引入：

- 多个本地服务。
- 服务发现。
- RPC 微服务。
- 容器编排。
- 必需的网络通信。
- 强制后台守护服务。

后续如果需要跨进程任务执行、安全隔离或多 Agent 并发，再通过架构演进引入独立 Worker Process。

---

# 7. 任务执行模型

## 7.1 任务类型

Classveil 任务分为：

| 任务类型 | 示例 |
|---|---|
| Import Task | JAR / ZIP 导入 |
| Parse Task | Class 文件解析 |
| Decompile Task | 类 / 包 / 工件反编译 |
| Analysis Task | CFG / DFG / 类型分析 |
| Index Task | 搜索索引构建 |
| Search Task | 程序检索 |
| Report Task | 分析报告生成 |
| Export Task | 结果导出 |

## 7.2 Task Lifecycle

```mermaid
stateDiagram-v2
    [*] --> Pending
    Pending --> Running
    Pending --> Cancelled
    Running --> Completed
    Running --> Failed
    Running --> Cancelled
    Running --> Paused
    Paused --> Running
    Paused --> Cancelled
    Completed --> [*]
    Failed --> [*]
    Cancelled --> [*]
```

## 7.3 任务调度原则

- 任务统一提交。
- 任务统一标识。
- 任务统一状态管理。
- 任务统一取消机制。
- 任务统一进度报告。
- 任务统一错误模型。
- 任务可按类型配置并发限制。
- 不允许 UI 直接创建无管理线程执行核心分析。

## 7.4 并发控制

任务调度必须考虑：

- CPU 密集型任务。
- IO 密集型任务。
- 内存密集型任务。
- 大型工件。
- 同一工件重复任务。
- 任务依赖关系。
- 用户取消操作。

并发数量不得简单设置为无限制的 CPU 核心数量。

需要根据任务资源类型配置不同执行策略。

## 7.5 任务取消

取消任务应支持：

- Pending 状态直接取消。
- Running 状态发出取消请求。
- Engine 在安全执行点检查取消状态。
- Worker 尽可能释放临时资源。
- 不破坏原始工件。
- 不留下不可识别的半成品结果。

任务取消不是强制终止线程。

---

# 8. Workspace 运行模型

## 8.1 Workspace 定义

Workspace 是 Classveil 的本地工作空间。

Workspace 包含：

- Project。
- Artifact。
- Analysis Task。
- Analysis Result。
- Index。
- Configuration。
- History。
- Export Reference。

Workspace 不是 Java 项目本身，而是 Classveil 管理逆向分析过程的上下文。

## 8.2 Workspace 组织结构

```mermaid
flowchart TB
    W[Workspace]
    P[Projects]
    A[Artifacts]
    T[Tasks]
    R[Analysis Results]
    I[Index]
    C[Configuration]
    H[History]

    W --> P
    W --> A
    W --> T
    W --> R
    W --> I
    W --> C
    W --> H
```

## 8.3 Workspace 运行原则

- Workspace 可以独立创建。
- Workspace 可以独立打开。
- Workspace 可以关闭。
- Workspace 可以备份。
- Workspace 可以恢复。
- Workspace 可以迁移。
- Workspace 可以通过 CLI 访问。
- Workspace 不绑定 Desktop UI。
- Workspace 不要求 Git。
- Workspace 不要求 Maven。
- Workspace 不要求 Gradle。

## 8.4 Workspace 并发访问

V1 不承诺多个 Desktop 实例同时写入同一 Workspace。

必须提供：

- Workspace Lock。
- 写入访问控制。
- 数据库事务。
- 文件写入协调。
- 异常退出恢复机制。

多个 CLI 进程同时操作同一 Workspace 的行为需通过锁与事务机制控制；不得默认认为并发写入安全。

---

# 9. 本地部署模式

## 9.1 默认部署模式

Classveil V1 采用：

**Local Native Application Deployment。**

用户安装或解压产品后，所有核心能力在本地运行。

不需要：

- 云服务。
- 远程服务器。
- 网络认证。
- 外部数据库服务。
- 容器运行时。
- Java Runtime。
- 在线反编译服务。

## 9.2 部署结构

```mermaid
flowchart TB
    subgraph LocalMachine["User Machine"]
        CV[Classveil]
        DB[(SQLite)]
        WS[Workspace]
        TMP[Temporary Storage]
        CFG[Configuration]
        LOG[Logs]

        CV --> DB
        CV --> WS
        CV --> TMP
        CV --> CFG
        CV --> LOG
    end
```

## 9.3 离线能力

Classveil 的核心逆向分析功能必须支持完全离线运行。

离线状态下：

- 工件导入可用。
- Class 文件解析可用。
- 反编译可用。
- 程序结构分析可用。
- 程序关系分析可用。
- 本地搜索可用。
- 报告生成可用。

外部依赖下载、联网项目解析和在线文档查询不属于核心运行要求。

---

# 10. 本地数据布局

## 10.1 数据目录原则

Classveil 必须区分：

- Application Data。
- Workspace Data。
- Cache Data。
- Temporary Data。
- Export Data。

数据目录不应全部混合。

## 10.2 推荐目录布局

```text
Classveil/
├── app/
│   ├── classveil
│   └── resources/
│
├── data/
│   ├── workspaces/
│   │   └── default/
│   │       ├── workspace.db
│   │       ├── artifacts/
│   │       ├── sources/
│   │       ├── analysis/
│   │       ├── indexes/
│   │       └── reports/
│   │
│   ├── cache/
│   ├── temp/
│   ├── config/
│   └── logs/
│
└── exports/
```

实际部署时，应遵循操作系统标准目录约定，不要求使用上述根目录名称。

## 10.3 数据分类

| 数据 | 归属 | 持久性 |
|---|---|---|
| 原始工件 | Workspace | 持久 |
| Class 元数据 | Workspace DB | 持久 |
| 分析结果 | Workspace | 持久 |
| 反编译源码 | Workspace | 持久 |
| 搜索索引 | Workspace | 可重建 |
| 临时解析数据 | Temp | 短期 |
| 缓存 | Cache | 可清理 |
| 日志 | Application Data | 可配置保留 |
| 导出文件 | Export | 用户管理 |

## 10.4 临时数据

临时数据必须：

- 与正式数据隔离。
- 具备清理机制。
- 具备生命周期管理。
- 不用于唯一保存分析结果。
- 在异常退出后能够识别并回收。
- 不在清理时删除用户数据。

---

# 11. 任务资源管理

## 11.1 资源类型

Classveil 任务执行主要受以下资源影响：

- CPU。
- 内存。
- 文件 IO。
- 磁盘空间。
- 文件数量。
- 工件复杂度。
- 分析图规模。

## 11.2 资源限制

系统必须提供资源控制策略：

| 资源 | 控制策略 |
|---|---|
| CPU | 并发任务限制 |
| Memory | 分析资源预算 |
| Disk | 临时空间检查 |
| Archive | 解压限制 |
| Task Duration | 超时策略 |
| Worker | 最大执行数 |
| Queue | 排队与拒绝策略 |
| Output | 输出大小限制 |

## 11.3 资源失败

当资源不足时，系统应：

1. 检测资源不足。
2. 评估任务是否可启动。
3. 返回可解释错误。
4. 避免系统级崩溃。
5. 保留可恢复的任务状态。
6. 清理已产生的临时资源。

---

# 12. 应用生命周期

## 12.1 Desktop 生命周期

```mermaid
stateDiagram-v2
    [*] --> Startup
    Startup --> Initialize
    Initialize --> WorkspaceSelection
    WorkspaceSelection --> Ready
    Ready --> RunningTasks
    RunningTasks --> Ready
    Ready --> Shutdown
    RunningTasks --> ShutdownRequest
    ShutdownRequest --> TaskResolution
    TaskResolution --> Shutdown
    Shutdown --> [*]
```

## 12.2 启动过程

Desktop 启动流程：

1. 初始化 Platform Services。
2. 初始化配置。
3. 初始化日志。
4. 初始化存储基础设施。
5. 初始化 Application Services。
6. 初始化 Task Coordinator。
7. 加载 Workspace 状态。
8. 初始化 UI。
9. 进入 Ready 状态。

## 12.3 关闭过程

应用关闭时：

- 停止接收新任务。
- 通知任务协调器。
- 处理正在执行的任务。
- 保存任务状态。
- 释放资源。
- 清理可回收临时文件。
- 关闭数据库。
- 关闭日志。
- 退出进程。

## 12.4 退出策略

用户退出时应允许：

- 立即退出并取消任务。
- 等待任务完成后退出。
- 在安全条件允许时保存可恢复状态。

V1 不保证关闭应用后后台任务继续运行。

---

# 13. CLI 生命周期

CLI 生命周期：

```mermaid
flowchart TD
    A[Process Start]
    B[Parse Arguments]
    C[Initialize Runtime]
    D[Resolve Workspace]
    E[Execute Command]
    F[Output Result]
    G[Shutdown Runtime]
    H[Process Exit]

    A --> B --> C --> D --> E --> F --> G --> H
```

CLI 必须：

- 保持启动成本合理。
- 不初始化 GUI。
- 只初始化当前命令需要的模块。
- 支持标准输出与标准错误分离。
- 具有稳定退出码。
- 在任务完成后释放资源。
- 支持非交互环境。

对于长时间运行任务，应支持进度输出、取消信号处理以及任务结果落盘策略。

---

# 14. 安装与发布形态

## 14.1 Desktop 发布

初期支持：

- Windows 安装包。
- macOS 应用包。
- Linux 分发包。

具体安装技术由后续技术架构与发布规范确定。

## 14.2 CLI 发布

CLI 应能够独立分发。

允许：

- 独立下载。
- 与 Desktop 同包。
- PATH 配置。
- 脚本调用。

CLI 不依赖 GUI 组件。

## 14.3 Skill 发布

Skill 以独立 Markdown 文件及必要资源发布。

Skill 安装不应修改 Classveil 核心运行时。

## 14.4 版本一致性

Desktop 与 CLI 应共享同一产品版本体系。

Skill 应声明兼容的 CLI 版本范围。

版本信息应至少包括：

- Product Version。
- Build Version。
- Engine Version。
- CLI Version。
- Skill Version。
- Workspace Schema Version。

---

# 15. 升级与迁移

## 15.1 产品升级

升级必须考虑：

- 可执行文件升级。
- 配置兼容性。
- Workspace Schema 兼容性。
- 分析结果兼容性。
- 索引重建。
- 缓存迁移。
- 用户数据保护。

## 15.2 Workspace 迁移

Workspace 数据结构发生变化时：

- 记录 Schema Version。
- 执行迁移前检查。
- 支持事务性迁移。
- 提供迁移错误信息。
- 避免不可逆数据修改。
- 对重要数据提供备份或恢复策略。

## 15.3 兼容性原则

产品升级不得默认删除：

- 原始工件。
- 用户导入文件。
- 已生成源码。
- 已生成报告。
- 用户配置。

可重建的索引可以根据版本变化进行重建。

---

# 16. 多平台运行约束

## 16.1 平台一致性

不同操作系统应保持一致的：

- 核心反编译结果。
- 任务模型。
- Workspace 模型。
- 数据模型。
- CLI 命令行为。
- 分析结果语义。
- 错误语义。

## 16.2 平台差异

允许存在平台差异的能力：

- 窗口行为。
- 文件选择器。
- 安装方式。
- 系统目录。
- 文件权限。
- 系统通知。
- 字体渲染。
- 系统集成。

## 16.3 平台适配边界

```mermaid
flowchart TB
    A[Classveil Application]
    B[Platform Abstraction]
    C[Windows]
    D[macOS]
    E[Linux]

    A --> B
    B --> C
    B --> D
    B --> E
```

平台差异不得侵入 Domain 与核心 Engine。

---

# 17. 部署安全约束

Classveil 的运行环境必须遵循安全默认原则。

### 17.1 安全默认行为

- 不自动执行目标程序。
- 不自动执行构建脚本。
- 不自动访问网络。
- 不自动下载依赖。
- 不自动修改原始工件。
- 不自动覆盖用户源码。
- 不默认提升权限。
- 不将临时数据写入未知目录。
- 不无限消耗资源。
- 不自动启动外部工具。

### 17.2 工件处理安全

所有输入工件视为不可信内容。

执行以下防护：

- Archive Entry 验证。
- 路径穿越防护。
- 文件大小限制。
- 解压缩资源限制。
- 深度限制。
- 解析错误隔离。
- 临时文件安全管理。
- 输出路径验证。

---

# 18. 运行模式决策

Classveil V1 正式冻结以下运行模式：

| 模式 | 是否支持 | 说明 |
|---|---|---|
| Desktop Local Mode | 是 | 主交互模式 |
| CLI Local Mode | 是 | 独立命令模式 |
| Agent Skill Mode | 是 | Agent 通过 CLI 调用 |
| Offline Mode | 是 | 核心能力完全离线 |
| Server Mode | 否 | 暂不提供 |
| Cloud Mode | 否 | 不属于 V1 |
| Distributed Analysis | 否 | 暂不支持 |
| Remote Worker | 否 | 暂不支持 |
| Headless CLI | 是 | 无 GUI 环境执行 |
| Multi-user Shared Workspace | 否 | 暂不承诺 |
| Background Daemon | 否 | V1 不需要 |

---

# 19. 架构验收标准

Classveil V1 运行与部署架构应满足：

- [ ] Desktop 是独立桌面应用。
- [ ] CLI 可以独立运行。
- [ ] CLI 不依赖 GUI。
- [ ] Skill 通过 CLI 操作产品。
- [ ] 三种入口共享 Application Services。
- [ ] 核心 Engine 不重复实现。
- [ ] GUI 主线程不执行重型任务。
- [ ] 后台任务具有统一调度。
- [ ] 任务支持状态管理与取消。
- [ ] Workspace 是统一分析上下文。
- [ ] Workspace 数据支持 CLI 与 Desktop 使用。
- [ ] 数据库与工件文件分离。
- [ ] 临时数据有清理机制。
- [ ] 产品支持离线运行。
- [ ] 产品初期无需 Server。
- [ ] 产品初期无需 Cloud。
- [ ] 产品初期无需 Distributed Worker。
- [ ] 支持 Windows、macOS、Linux 规划。
- [ ] 安装与升级保护用户数据。
- [ ] 不执行不可信 Java 程序。
- [ ] 多平台核心分析行为保持一致。

---

# 20. 架构决策冻结

| 决策编号 | 决策内容 |
|---|---|
| ADR-JRX-005-01 | Classveil V1 采用 Desktop + CLI + Agent Skill 三种运行形态 |
| ADR-JRX-005-02 | 三种形态共享 Application Services 和 Core Engine |
| ADR-JRX-005-03 | Desktop 采用单进程应用模型 |
| ADR-JRX-005-04 | CLI 独立运行，不依赖 Desktop |
| ADR-JRX-005-05 | Agent Skill 通过 CLI 接入 |
| ADR-JRX-005-06 | 核心分析任务采用后台执行模式 |
| ADR-JRX-005-07 | V1 不采用强制 Server / Daemon 架构 |
| ADR-JRX-005-08 | V1 采用本地原生应用部署 |
| ADR-JRX-005-09 | Workspace 是统一项目分析上下文 |
| ADR-JRX-005-10 | SQLite 与文件系统分离存储 |
| ADR-JRX-005-11 | V1 支持离线分析 |
| ADR-JRX-005-12 | V1 不提供云端分析与分布式分析 |
| ADR-JRX-005-13 | 多平台通过 Platform Abstraction 隔离 |
| ADR-JRX-005-14 | 产品升级不得破坏用户工件与分析结果 |
| ADR-JRX-005-15 | 核心任务受资源预算与安全策略控制 |

---

# 21. 后续规范

下一份也是本系列最后一份规范：

**JRX-ARCH-006《Classveil 产品架构约束与演进规范》**

将统一冻结：

- 架构强制约束。
- 模块依赖规则。
- 核心自主性约束。
- 技术演进边界。
- 架构变更流程。
- 兼容性原则。
- 技术债管理。
- 架构质量保障。
- 架构决策记录机制。
- 产品演进阶段。

完成 ARCH-006 后，JRX-ARCH 系列正式结束，不再继续扩展产品定义类规范，进入后续实际架构设计阶段。

---

# 22. JRX-ARCH 系列进度

| 编号 | 规范名称 | 状态 |
|---|---|---|
| JRX-ARCH-001 | 产品定义与定位规范 | ✅ 已完成 |
| JRX-ARCH-002 | 产品能力体系与功能域划分规范 | ✅ 已完成 |
| JRX-ARCH-003 | 产品总体架构规范 | ✅ 已完成 |
| JRX-ARCH-004 | 产品边界与外部系统关系规范 | ✅ 已完成 |
| JRX-ARCH-005 | 产品运行形态与部署规范 | ✅ 已完成 |
| JRX-ARCH-006 | 产品架构约束与演进规范 | ⏳ 下一份 |

**JRX-ARCH 系列剩余 1 份规范。**

下一步直接生成 JRX-ARCH-006，完成产品架构系列收敛与冻结。
