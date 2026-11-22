# JRX-ARCH-004《Classveil 产品边界与外部系统关系规范》

| 属性 | 内容 |
|---|---|
| 规范编号 | JRX-ARCH-004 |
| 规范名称 | Classveil 产品边界与外部系统关系规范 |
| 产品名称 | Classveil |
| 英文名称 | Java Reverse Engineering & Decompilation Workbench |
| 规范版本 | V1.0 |
| 规范状态 | 正式规范 |
| 所属系列 | JRX-ARCH |
| 上位规范 | JRX-ARCH-001、002、003 |
| 编写日期 | 2026-11-22 |

---

## 1. 规范目的

本规范用于明确 Classveil 产品内部能力、外部系统、第三方软件、运行环境和协作工具之间的关系。

通过边界定义，确保：

1. Classveil 核心能力具有自主性。
2. 核心反编译引擎不依赖外部反编译工具。
3. 外部环境只提供必要的协作能力。
4. 外部系统故障不会导致核心分析能力整体失效。
5. 产品在不同操作系统下保持一致的核心行为。
6. Desktop、CLI、Agent Skill 具有统一的能力边界。
7. 第三方依赖不会破坏核心引擎的可替换性和可测试性。
8. 产品长期演进不受特定外部工具或运行环境绑定。

---

## 2. 产品边界定义

### 2.1 产品内部能力

Classveil 必须将以下能力视为产品内部自主能力：

| 能力 | 内部实现要求 |
|---|---|
| 工件识别 | 自主实现 |
| JAR / ZIP 工件管理 | 自主实现 |
| Java Class 文件解析 | 自主实现 |
| 常量池解析 | 自主实现 |
| 字节码解析 | 自主实现 |
| Bytecode Model | 自主实现 |
| JVM 语义建模 | 自主实现 |
| 中间表示 IR | 自主实现 |
| 控制流分析 | 自主实现 |
| 数据流分析 | 自主实现 |
| 类型推断 | 自主实现 |
| 程序结构分析 | 自主实现 |
| 程序关系分析 | 自主实现 |
| Java 语义恢复 | 自主实现 |
| Java AST 构建 | 自主实现 |
| Java 源码生成 | 自主实现 |
| 反编译任务管理 | 自主实现 |
| 反编译结果管理 | 自主实现 |
| 项目分析 | 自主实现 |
| 程序检索 | 自主实现 |
| 程序诊断 | 自主实现 |
| 分析报告生成 | 自主实现 |

上述能力不得通过调用外部反编译器获得核心结果。

### 2.2 产品外部能力

以下能力允许由外部系统或运行环境提供：

| 能力 | 外部系统 / 环境 |
|---|---|
| 操作系统服务 | Windows / macOS / Linux |
| 文件系统 | 本地文件系统 |
| 持久化存储 | SQLite |
| Java 标准库参考 | JDK API / Java 文档 |
| Java 构建项目识别 | Maven / Gradle 项目文件 |
| 构建依赖解析 | Maven / Gradle（可选集成） |
| Java 运行环境信息 | JDK / JVM（可选） |
| 开发对照反编译 | CFR / Vineflower / Procyon（仅研发测试） |
| Agent 执行环境 | 外部 Agent Runtime |
| 版本控制 | Git（可选） |
| 文件预览与编辑 | 操作系统或内置编辑能力 |
| 系统通知 | 操作系统通知服务（可选） |

外部能力不得成为核心反编译流程的必需条件，除非该能力对应的功能本身明确依赖该外部服务。

---

## 3. 系统上下文

### 3.1 系统上下文图

```mermaid
flowchart TB
    U[用户]
    A[Agent Runtime]
    OS[Operating System]
    JDK[JDK / JVM]
    BUILD[Maven / Gradle]
    REF[External Reference Tools]
    GIT[Git]
    FS[File System]
    DB[(SQLite)]

    CV[Classveil]

    U --> CV
    A -->|CLI / Skill| CV
    OS -->|Platform Services| CV
    CV -->|Read / Write| FS
    CV -->|Metadata / Index| DB
    CV -.->|Optional Integration| JDK
    CV -.->|Optional Integration| BUILD
    CV -.->|Optional Integration| GIT
    REF -.->|R&D Comparison Only| CV
```

### 3.2 外部系统关系分类

外部系统分为五类：

| 类型 | 说明 | 依赖等级 |
|---|---|---|
| 基础运行环境 | OS、文件系统、进程环境 | 必需 |
| 数据持久化环境 | SQLite、文件存储 | 必需 |
| Java 生态系统 | JDK、Maven、Gradle | 可选 |
| 开发验证工具 | CFR、Vineflower、Procyon | 非产品运行时 |
| Agent 环境 | Agent Runtime、工具调用环境 | 可选 |

---

## 4. Classveil 核心边界

### 4.1 核心边界定义

Classveil 核心由产品自身实现，不允许依赖外部系统提供核心语义能力。

```mermaid
flowchart TB
    subgraph External["External Environment"]
        OS[Operating System]
        FS[File System]
        DB[SQLite]
        JDK[JDK]
        BUILD[Maven / Gradle]
        AGENT[Agent Runtime]
    end

    subgraph Classveil["Classveil Product"]
        subgraph Core["Autonomous Core"]
            PARSER[Class File Parser]
            BYTECODE[Bytecode Model]
            JVMSEM[JVM Semantic Model]
            IR[Intermediate Representation]
            CFG[Control Flow Analysis]
            DFG[Data Flow Analysis]
            TYPE[Type Inference]
            DECOMP[Decompilation Engine]
            AST[Java AST]
            GEN[Source Generator]
        end

        APP[Application Services]
        UI[Desktop UI]
        CLI[CLI]
        SKILL[Agent Skill]
    end

    UI --> APP
    CLI --> APP
    SKILL --> CLI
    APP --> Core

    Core --> FS
    APP --> DB
    APP --> OS

    APP -. Optional .-> JDK
    APP -. Optional .-> BUILD
    AGENT --> SKILL
```

### 4.2 自主核心不可外包能力

Classveil 不允许通过外部工具替代以下能力：

- Class 文件解析。
- 字节码语义解释。
- JVM 指令语义建模。
- 控制流恢复。
- 数据流恢复。
- 类型推断。
- 方法语义分析。
- Java 结构恢复。
- Java 代码生成。
- 反编译结果生成。

### 4.3 核心能力自主性原则

核心引擎必须满足：

- 不安装 JDK 即能执行基本反编译。
- 不安装 Maven 即能反编译普通 JAR。
- 不安装 Gradle 即能反编译普通 JAR。
- 不需要网络连接。
- 不需要调用外部反编译器。
- 不执行待分析 Java 程序。
- 不依赖 Agent 或 LLM。
- 不依赖 Desktop UI。
- 不依赖 CLI。
- 不依赖数据库来完成基本反编译语义计算。

---

## 5. 操作系统边界

### 5.1 支持操作系统

Classveil 初期支持：

| 操作系统 | 支持目标 |
|---|---|
| Windows | x64 |
| macOS | ARM64 / x64 |
| Linux | x64 / ARM64（根据发行构建目标确定） |

### 5.2 操作系统职责

操作系统提供：

- 文件系统访问。
- 进程生命周期管理。
- 线程调度。
- 内存管理。
- 窗口与图形环境。
- 系统路径管理。
- 用户权限与访问控制。
- 系统级错误反馈。

Classveil 不直接依赖特定操作系统的私有 API 来实现核心业务逻辑。

### 5.3 平台抽象

平台相关能力必须通过 Platform Layer 抽象。

```mermaid
flowchart TB
    APP[Application Services]
    PORT[Platform Interface]
    WIN[Windows Adapter]
    MAC[macOS Adapter]
    LINUX[Linux Adapter]

    APP --> PORT
    PORT --> WIN
    PORT --> MAC
    PORT --> LINUX
```

平台适配能力包括：

- 文件选择器。
- 文件路径。
- 系统目录。
- 系统通知。
- 系统剪贴板。
- 窗口管理。
- 系统环境信息。

---

## 6. Java 生态系统边界

### 6.1 JDK 定位

JDK 不属于 Classveil 核心运行时依赖。

JDK 在 Classveil 中定位为：

- Java 生态参考环境。
- 可选的项目分析辅助工具。
- 可选的 Java 版本识别来源。
- 可选的辅助验证环境。

Classveil 不要求用户安装 JDK 才能完成 Class 文件解析和反编译。

### 6.2 JVM 定位

JVM 是 Java 程序的运行环境，不是 Classveil 的核心执行环境。

Classveil 的逆向分析模型应自主实现必要的 JVM 语义，不通过启动 JVM 来获取反编译结果。

```mermaid
flowchart LR
    A[Java Class File] --> B[Classveil Parser]
    B --> C[Bytecode Model]
    C --> D[JVM Semantic Model]
    D --> E[IR]
    E --> F[Java Semantic Recovery]
    F --> G[Java Source]

    JVM[External JVM] -. Optional Validation .-> C
```

### 6.3 JDK 版本关系

Classveil 必须根据 Class 文件中的版本信息识别 Java 兼容性特征。

| 能力 | Classveil 自主处理 | 是否需要 JDK |
|---|---|---|
| Class 版本识别 | 是 | 否 |
| 常量池解析 | 是 | 否 |
| 字节码解析 | 是 | 否 |
| 基础反编译 | 是 | 否 |
| Java 语义恢复 | 是 | 否 |
| 标准库类型识别 | 是 | 否 |
| 标准库 API 辅助验证 | 是 | 可选 |
| 执行 Java 程序 | 不属于核心职责 | 外部环境负责 |

Classveil 不应因为用户本机没有对应 JDK 而拒绝分析 Class 文件。

---

## 7. Maven 与 Gradle 边界

### 7.1 构建系统定位

Maven 和 Gradle 是 Java 项目的构建与依赖管理工具。

Classveil 不承担完整的 Java 构建系统职责。

Classveil 对 Maven / Gradle 的支持定位为项目上下文解析与可选依赖分析。

### 7.2 Maven 集成边界

允许解析：

- `pom.xml`
- Group ID
- Artifact ID
- Version
- Module
- Dependency
- Dependency Scope
- Packaging
- Java Version 配置
- Source Directory
- Build Profile（必要的静态信息）

禁止将 Maven 构建流程作为反编译前置条件。

### 7.3 Gradle 集成边界

允许解析：

- `build.gradle`
- `build.gradle.kts`
- `settings.gradle`
- `settings.gradle.kts`
- Project
- Module
- Dependency Declaration
- Java Toolchain
- Source Set
- Artifact 配置

Gradle 解析不得默认执行项目脚本。

### 7.4 构建脚本安全

Maven 与 Gradle 项目中的构建脚本可能包含任意代码。

因此：

- 默认采用静态解析。
- 不自动执行构建脚本。
- 不自动执行 Gradle Wrapper。
- 不自动执行 Maven Plugin。
- 不自动下载依赖。
- 不允许静态解析失败后自动执行脚本进行补偿。
- 外部依赖解析必须由用户明确触发。
- 所有外部进程调用必须经过安全控制层。

---

## 8. 外部 Java 程序边界

### 8.1 不执行被分析程序

Classveil 核心分析流程不得执行目标 Java 程序。

```mermaid
flowchart LR
    A[Untrusted Java Artifact]
    B[Artifact Validation]
    C[Class File Parsing]
    D[Semantic Analysis]
    E[Decompiler]
    F[Source Output]

    A --> B --> C --> D --> E --> F

    X[Java Runtime]
    X -. Not Required .-> D
```

### 8.2 禁止默认行为

Classveil 禁止：

- 自动运行目标 JAR。
- 自动执行目标 Class。
- 自动调用目标程序的 Main 方法。
- 自动加载目标程序的 ClassLoader。
- 自动执行静态初始化器。
- 自动触发反射行为。
- 自动执行目标项目测试。
- 自动运行目标项目构建脚本。

### 8.3 外部执行隔离

未来如扩展程序执行验证能力，必须作为独立的可选能力域设计。

该能力需要独立评估：

- 沙箱。
- 进程权限。
- 网络限制。
- 文件系统隔离。
- CPU 时间限制。
- 内存限制。
- 执行超时。
- 输出限制。

此能力不属于当前核心反编译架构。

---

## 9. 外部反编译工具边界

### 9.1 工具定位

以下工具：

- Vineflower
- CFR
- Procyon
- Fernflower

只允许用于研发阶段的：

- 反编译结果对照。
- 正确性评估。
- 测试样本生成。
- 语义恢复差异比较。
- 性能对比。
- 回归验证。

### 9.2 产品运行时限制

上述工具不得：

- 成为正式反编译后端。
- 成为用户必须安装的依赖。
- 参与生产反编译任务。
- 为 Classveil 核心输出提供默认结果。
- 在核心引擎失败时被自动调用作为补偿。

### 9.3 研发对照架构

```mermaid
flowchart TB
    A[Test Corpus] --> B[Classveil Engine]
    A --> C[Reference Decompiler]
    B --> D[Classveil Output]
    C --> E[Reference Output]
    D --> F[Comparison Framework]
    E --> F
    F --> G[Semantic Difference Analysis]
    G --> H[Regression Report]

    subgraph R&D["R&D Environment"]
        C
        E
        F
        G
        H
    end
```

研发对照工具与正式产品运行时必须分离。

---

## 10. Agent 运行环境边界

### 10.1 Agent 定位

Agent 是 Classveil 的外部使用者，不是核心引擎组成部分。

Classveil 通过 CLI 与 Agent Skill 提供自动化分析能力。

```mermaid
flowchart LR
    A[Agent Runtime]
    B[Classveil Skill]
    C[Classveil CLI]
    D[Application Services]
    E[Core Engine]

    A --> B --> C --> D --> E
```

### 10.2 Agent 能力边界

Agent 可以：

- 发起分析任务。
- 指定输入文件。
- 查询分析结果。
- 检索类与方法。
- 请求程序结构分析。
- 请求程序关系分析。
- 生成分析报告。
- 组合多步骤逆向分析工作流。

Agent 不可以：

- 直接实现反编译逻辑。
- 绕过 Application Services 操作核心模型。
- 直接操作数据库内部结构。
- 直接修改 Engine 内部状态。
- 在 Skill 中复制核心算法。
- 将 LLM 输出视为确定性的反编译结果。

### 10.3 Skill 边界

`classveil-java-analysis` Skill 负责：

- 命令使用指导。
- 分析工作流编排。
- 输入选择指导。
- 分析结果解释。
- 结果组织。
- 任务步骤建议。

Skill 不承担：

- 字节码解析。
- 语义分析。
- 类型推断。
- Java 代码生成。
- 核心算法实现。

---

## 11. 文件系统边界

### 11.1 文件系统定位

文件系统承担 Classveil 原始工件与输出工件的存储职责。

Classveil 不应将大型二进制工件直接全部存储在 SQLite 中。

### 11.2 文件系统存储对象

| 对象 | 存储方式 |
|---|---|
| 原始 JAR | 文件系统 |
| 原始 Class | 文件系统或工件容器 |
| ZIP 工件 | 文件系统 |
| 反编译源码 | 文件系统 |
| 导出报告 | 文件系统 |
| 用户导出文件 | 文件系统 |
| 临时解析文件 | 临时文件系统 |
| 缓存工件 | 文件系统或缓存空间 |

### 11.3 文件系统访问约束

所有文件操作必须通过统一的 Artifact / Storage Abstraction。

不得：

- 在业务层散布直接文件 IO。
- 默认修改用户原始工件。
- 将分析输出覆盖至原始输入。
- 无限制解压缩。
- 无限制递归读取。
- 不校验路径便执行写操作。
- 不允许未经控制的路径穿越。

### 11.4 工件安全要求

输入工件属于不可信数据。

必须建立：

- 文件大小限制。
- 解压缩大小限制。
- 解压缩比限制。
- ZIP Entry 数量限制。
- 文件路径校验。
- 递归深度限制。
- 内存使用限制。
- 任务超时控制。
- 异常隔离。
- 临时文件清理机制。

---

## 12. SQLite 边界

### 12.1 数据库定位

SQLite 是 Classveil 本地持久化基础设施。

SQLite 不属于反编译引擎。

### 12.2 数据库职责

SQLite 负责存储：

- Workspace 元数据。
- Project 元数据。
- Artifact 元数据。
- 分析任务信息。
- 任务状态。
- 分析历史。
- 结构化分析结果。
- 检索索引元数据。
- 配置数据。
- 关系索引。
- 报告元数据。

### 12.3 数据库边界约束

核心 Engine 不允许直接依赖 SQLite。

```mermaid
flowchart TB
    A[Application Services]
    B[Repository Interfaces]
    C[SQLite Adapter]
    D[(SQLite Database)]

    A --> B --> C --> D

    E[Core Engine]
    E -. Pure Computation .-> A
```

Engine 应通过输入模型与输出模型完成分析。

分析过程中所需的数据库读取、写入、缓存和索引操作由 Application Services 或 Infrastructure 完成。

### 12.4 数据持久化原则

- 数据库损坏不得导致核心引擎无法独立测试。
- Engine 不持有数据库连接。
- Engine 不依赖数据库 Schema。
- Engine 不直接操作数据库事务。
- 数据库结构变化不得要求修改 JVM 语义核心。
- 核心分析应支持无数据库环境下的单元测试。

---

## 13. Git 边界

### 13.1 Git 定位

Git 是可选的版本控制集成能力。

Git 不属于 Classveil 核心反编译能力。

### 13.2 可选集成能力

未来可支持：

- 项目版本识别。
- 源码与反编译结果对比。
- 版本差异分析。
- 工件变更识别。
- 反编译结果变化追踪。
- 分析历史关联。

### 13.3 依赖约束

Classveil 不要求项目必须为 Git Repository。

Git 不可用时：

- 工件管理仍然可用。
- 项目分析仍然可用。
- 反编译仍然可用。
- 程序分析仍然可用。

---

## 14. 第三方依赖边界

### 14.1 依赖分类

第三方依赖分为：

| 类别 | 用途 | 约束 |
|---|---|---|
| Rust Libraries | 核心辅助能力 | 严格审查 |
| GUI Libraries | 界面构建 | 与核心隔离 |
| SQLite Libraries | 数据持久化 | Adapter 隔离 |
| Archive Libraries | ZIP / JAR 处理 | 安全审查 |
| Parsing Libraries | 辅助解析 | 不替代核心模型 |
| Serialization Libraries | 数据序列化 | 模型稳定性 |
| CLI Libraries | 命令行 | 仅 Presentation |
| Test Libraries | 测试与验证 | 不进入生产核心路径 |

### 14.2 第三方依赖原则

所有第三方依赖必须满足：

1. 具有明确用途。
2. 具有明确的依赖边界。
3. 不重复实现已有能力。
4. 不影响核心语义自主性。
5. 不将外部工具包装为自研能力。
6. 支持离线运行。
7. 能够进行版本管理。
8. 能够评估许可证。
9. 能够评估供应链风险。
10. 能够在必要时替换。

### 14.3 禁止依赖模式

```mermaid
flowchart TB
    A[Core Engine]
    B[Third Party Decompiler]
    C[Core Semantic Model]
    D[Source Generator]

    A --> B
    B --> C
    C --> D

    X[Forbidden Dependency Pattern]
```

核心引擎不得形成：

`Classveil Core → External Decompiler → Java Source`

正确模式：

`Classveil Core → Autonomous Semantic Analysis → Java Source`

---

## 15. 外部依赖可用性模型

### 15.1 依赖等级

| 等级 | 定义 | 影响 |
|---|---|---|
| D0 | 产品内自主能力 | 不受外部依赖影响 |
| D1 | 必需基础环境 | 产品运行所需 |
| D2 | 可选增强能力 | 不影响核心能力 |
| D3 | 研发辅助能力 | 仅研发和验证使用 |

### 15.2 Classveil 外部依赖分类

| 系统 / 工具 | 等级 | 核心分析影响 |
|---|---|---|
| 操作系统 | D1 | 必需平台 |
| 文件系统 | D1 | 工件读写 |
| SQLite | D1 | 产品持久化 |
| JDK | D2 | 无核心影响 |
| JVM | D2 | 无核心影响 |
| Maven | D2 | 项目上下文增强 |
| Gradle | D2 | 项目上下文增强 |
| Git | D2 | 版本分析增强 |
| Agent Runtime | D2 | 自动化增强 |
| CFR | D3 | 研发对照 |
| Vineflower | D3 | 研发对照 |
| Procyon | D3 | 研发对照 |

---

## 16. 外部系统故障处理

### 16.1 故障隔离原则

外部系统故障不得无条件传递到整个产品。

| 故障 | 影响范围 |
|---|---|
| JDK 缺失 | 不影响核心反编译 |
| JVM 缺失 | 不影响核心反编译 |
| Maven 不可用 | 不影响基础工件分析 |
| Gradle 不可用 | 不影响基础工件分析 |
| Git 不可用 | 版本关联功能不可用 |
| Agent 不可用 | GUI / CLI 可独立运行 |
| 数据库异常 | 持久化能力受限，核心引擎仍可独立运行 |
| 文件系统错误 | 当前工件读写任务失败 |
| 研发对照工具缺失 | 不影响正式产品 |

### 16.2 降级原则

Classveil 必须遵循：

- 核心能力不降级到外部反编译器。
- 可选集成能力可以降级。
- 降级必须有明确状态。
- 不得隐式切换外部工具。
- 错误信息应明确依赖缺失项。
- 任务状态应能够区分核心失败与集成失败。

---

## 17. 外部系统集成规范

### 17.1 集成结构

外部系统集成必须经过 Application / Infrastructure Boundary。

```mermaid
flowchart TB
    A[Application Services]
    B[Integration Port]
    C[Integration Adapter]
    D[External System]

    A --> B --> C --> D

    subgraph Boundary["Classveil Integration Boundary"]
        B
        C
    end
```

### 17.2 集成要求

每一个外部系统集成必须定义：

- Integration ID。
- Integration Name。
- Integration Purpose。
- Integration Scope。
- Interface Contract。
- Data Exchange Model。
- Failure Model。
- Timeout Policy。
- Security Policy。
- Availability Requirements。
- Optional / Required Classification。
- Version Compatibility。
- Replacement Strategy。

### 17.3 外部集成禁止直接访问核心内部结构

外部集成不允许：

- 直接访问 Engine 内部对象。
- 修改 IR 内部状态。
- 直接注入 JVM Semantic Model。
- 绕过任务管理。
- 修改核心反编译流程。
- 通过外部工具替换核心算法。

---

## 18. 核心数据流边界

### 18.1 反编译数据流

```mermaid
flowchart TD
    A[External Artifact]
    B[Artifact Boundary]
    C[Validation]
    D[Class File Engine]
    E[Bytecode Engine]
    F[JVM Semantic Engine]
    G[IR Engine]
    H[Analysis Engines]
    I[Decompiler]
    J[Java AST]
    K[Source Generator]
    L[Source Output]

    A --> B --> C --> D --> E --> F --> G --> H --> I --> J --> K --> L
```

### 18.2 数据边界原则

- 外部输入必须经过验证。
- 核心模型必须由 Classveil 自主构建。
- 外部数据不能直接污染核心模型。
- 分析输出必须通过明确的输出模型。
- 文件系统操作不能侵入语义分析。
- 数据库不能成为核心分析的必要计算媒介。
- 外部系统不能绕过应用层控制。

---

## 19. 产品形态边界

### 19.1 Desktop

Desktop 负责：

- 可视化工作空间。
- 工件管理。
- 分析任务操作。
- 结构浏览。
- 源码查看。
- 分析结果呈现。
- 用户交互。

Desktop 不直接实现反编译算法。

### 19.2 CLI

CLI 负责：

- 命令解析。
- 参数验证。
- 任务请求。
- 结果输出。
- 脚本化操作。
- 自动化调用。

CLI 不重复实现 Application Services。

### 19.3 Agent Skill

Skill 负责：

- Agent 使用说明。
- 命令编排。
- 工作流程指导。
- 结果解释。
- 自动化分析流程。

Skill 不重复实现核心业务逻辑。

### 19.4 统一产品能力

```mermaid
flowchart TB
    D[Classveil Desktop]
    C[Classveil CLI]
    S[Classveil Skill]

    A[Application Services]
    E[Autonomous Java Analysis Engine]

    D --> A
    C --> A
    S --> C
    A --> E
```

所有产品形态必须共享统一核心能力。

---

## 20. 边界决策矩阵

| 能力 | Classveil 自主实现 | 外部系统 | 允许依赖 |
|---|---|---|---|
| Class Parsing | 是 | 无 | 否 |
| Bytecode Parsing | 是 | 无 | 否 |
| JVM Semantic Model | 是 | 无 | 否 |
| IR | 是 | 无 | 否 |
| CFG | 是 | 无 | 否 |
| DFG | 是 | 无 | 否 |
| Type Inference | 是 | 无 | 否 |
| Java AST | 是 | 无 | 否 |
| Source Generation | 是 | 无 | 否 |
| Decompilation | 是 | 无 | 否 |
| Archive Processing | 是 | 无 | 可使用通用库 |
| Project Metadata | 是 | Maven / Gradle | 可选 |
| Java Environment Detection | 是 | JDK | 可选 |
| Execution Validation | 否 | JVM | 未来可选 |
| Persistence | 是 | SQLite | 允许 |
| Artifact Storage | 是 | Filesystem | 允许 |
| Version Control | 否 | Git | 可选 |
| Agent Automation | Skill / CLI | Agent Runtime | 可选 |
| Reference Comparison | 否 | CFR / Vineflower / Procyon | 研发限定 |

---

## 21. 架构边界约束

### 21.1 核心引擎约束

核心 Engine：

- 不依赖 Desktop。
- 不依赖 CLI。
- 不依赖 Agent。
- 不依赖 SQLite。
- 不依赖 Maven。
- 不依赖 Gradle。
- 不依赖 JDK。
- 不依赖 JVM。
- 不依赖外部反编译器。
- 不依赖网络服务。

### 21.2 应用层约束

Application Services：

- 负责组织任务。
- 负责用例执行。
- 负责统一入口。
- 负责调用领域模型与引擎。
- 负责管理数据存储接口。
- 负责整合外部系统。

### 21.3 集成层约束

Infrastructure：

- 负责 SQLite。
- 负责文件系统适配。
- 负责外部工具集成。
- 负责进程调用。
- 负责系统环境交互。

外部集成必须通过适配器实现。

---

## 22. 产品边界演进

Classveil 外部系统关系应遵循以下演进策略：

### 阶段一：核心自主

- 完成自主反编译核心。
- 支持基本工件处理。
- 支持离线运行。
- 不依赖外部 Java 工具。

### 阶段二：项目上下文增强

- Maven 静态解析。
- Gradle 静态解析。
- Java 项目结构识别。
- 依赖关系识别。

### 阶段三：逆向分析增强

- Git 集成。
- 分析历史。
- 版本差异。
- 关系追踪。
- 报告能力增强。

### 阶段四：自动化生态

- CLI 扩展。
- Skill 工作流。
- Agent 自动化。
- 批量分析。
- 自动化报告生成。

任何演进不得破坏核心引擎的自主性。

---

## 23. 架构验收标准

本规范完成后，Classveil 产品架构应满足：

- [ ] 核心反编译能力属于 Classveil 自主实现。
- [ ] 正式运行时不依赖 CFR、Vineflower、Procyon。
- [ ] JDK 缺失时能够完成基本反编译。
- [ ] JVM 缺失时能够完成基本反编译。
- [ ] Maven 缺失时能够完成基本反编译。
- [ ] Gradle 缺失时能够完成基本反编译。
- [ ] 不执行待分析 Java 程序。
- [ ] 不执行默认构建脚本。
- [ ] Desktop、CLI、Skill 共用统一应用服务。
- [ ] Engine 不依赖 SQLite。
- [ ] Engine 不依赖操作系统特定实现。
- [ ] 外部集成通过 Adapter 接入。
- [ ] 外部系统故障具有隔离机制。
- [ ] 工件输入具有安全约束。
- [ ] 产品支持离线分析。
- [ ] 外部依赖具有明确的分类和替换策略。

---

## 24. 本规范冻结的架构决策

| 决策编号 | 决策 |
|---|---|
| ADR-JRX-004-01 | Classveil 核心反编译能力必须自主实现 |
| ADR-JRX-004-02 | 外部反编译器仅限研发验证使用 |
| ADR-JRX-004-03 | JDK / JVM 不属于核心运行时依赖 |
| ADR-JRX-004-04 | Maven / Gradle 仅提供可选项目上下文能力 |
| ADR-JRX-004-05 | 默认禁止执行不可信 Java 程序 |
| ADR-JRX-004-06 | Agent Runtime 属于外部环境 |
| ADR-JRX-004-07 | Skill 不得实现核心分析算法 |
| ADR-JRX-004-08 | SQLite 仅属于基础设施层 |
| ADR-JRX-004-09 | 原始工件与大型输出优先使用文件系统 |
| ADR-JRX-004-10 | 外部集成必须通过适配器 |
| ADR-JRX-004-11 | 核心反编译能力支持离线运行 |
| ADR-JRX-004-12 | 外部依赖失效不得影响自主核心能力 |

---

## 25. 与后续规范关系

本规范建立 Classveil 内部能力与外部系统的边界。

后续规范不得重新定义本规范已冻结的产品边界。如确需改变，必须通过架构决策变更进行修订。

下一份规范：

**JRX-ARCH-005《Classveil 产品运行形态与部署规范》**

将定义：

- Desktop 运行形态。
- CLI 运行形态。
- Skill 运行形态。
- 工作空间运行模式。
- 单机运行模式。
- 文件与数据库部署关系。
- 应用生命周期。
- 任务执行环境。
- 多平台部署策略。
- 产品安装与升级边界。

---

## 26. JRX-ARCH 系列进度

| 编号 | 规范 | 状态 |
|---|---|---|
| JRX-ARCH-001 | 产品定义与定位规范 | ✅ 已完成 |
| JRX-ARCH-002 | 产品能力体系与功能域划分规范 | ✅ 已完成 |
| JRX-ARCH-003 | 产品总体架构规范 | ✅ 已完成 |
| JRX-ARCH-004 | 产品边界与外部系统关系规范 | ✅ 已完成 |
| JRX-ARCH-005 | 产品运行形态与部署规范 | ⏳ 下一份 |
| JRX-ARCH-006 | 产品架构约束与演进规范 | ⏳ 待编写 |

**当前系列剩余 2 份规范。**

JRX-ARCH 系列完成后，进入下一阶段架构设计系列，避免无限扩展产品定义规范。 
