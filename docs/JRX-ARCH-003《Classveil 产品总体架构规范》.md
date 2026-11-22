# JRX-ARCH-003《Classveil 产品总体架构规范》

| 属性 | 内容 |
|---|---|
| 规范编号 | JRX-ARCH-003 |
| 规范名称 | Classveil 产品总体架构规范 |
| 所属系列 | JRX-ARCH |
| 文档版本 | V1.0 |
| 文档状态 | 正式基线 |
| 上位规范 | JRX-ARCH-001、JRX-ARCH-002 |
| 产品名称 | Classveil |
| 核心语言 | Rust |
| GUI 框架 | egui / eframe |
| CLI 框架 | clap |
| 数据存储 | SQLite |

---

## 1. 文档目的

本规范定义 Classveil 的总体软件架构，明确系统分层、核心模块、模块职责、依赖方向、运行时结构及不同产品入口之间的协作关系。

本规范重点解决：

1. Classveil 整体由哪些软件层组成。
2. 自研反编译引擎在总体架构中的位置。
3. 字节码解析、语义恢复、源码生成如何组织。
4. GUI、CLI 和 Agent 如何共享核心能力。
5. 项目管理、任务管理、分析结果和存储如何组织。
6. Rust 工程如何保持模块独立和可测试性。

本规范是后续领域本体、引擎架构、GUI 架构、CLI 架构和技术架构的总体依据。

## 2. 总体架构原则

### 2.1 核心引擎独立原则

反编译引擎是 Classveil 的核心技术资产。

引擎不得依赖：

- egui。
- eframe。
- clap。
- SQLite。
- Agent Skill。
- 终端输出。
- GUI 状态。

核心引擎只接受标准化程序模型，输出反编译结果及诊断信息。

### 2.2 统一应用服务原则

Desktop、CLI 和 Agent 不得分别实现业务逻辑。

所有入口通过统一应用服务访问核心能力。

### 2.3 分层依赖原则

依赖关系必须由外向内。

```text
Presentation
     |
Application
     |
Domain
     |
Infrastructure Adapters
```

基础设施实现通过接口或端口为应用层和领域层提供能力。

领域核心不依赖具体数据库、UI 或外部程序。

### 2.4 领域模型独立原则

Class Model、Bytecode Model、Java IR、Java AST、Program Model 必须保持语义独立。

不同模型之间通过明确的转换过程建立关系。

### 2.5 分析过程可追溯原则

每项分析结果必须能够关联：

- 原始工件。
- Class 文件。
- 方法。
- 字节码位置。
- 分析算法版本。
- 结果生成时间。
- 诊断信息。

## 3. 总体架构

### 3.1 架构分层

Classveil 采用六层逻辑架构。

| 层级 | 名称 | 主要职责 |
|---|---|---|
| L1 | Presentation Layer | GUI、CLI、Agent 接入 |
| L2 | Application Layer | 用例编排、任务管理、应用服务 |
| L3 | Domain Layer | 领域模型、领域规则、领域服务 |
| L4 | Engine Layer | 字节码解析、反编译、程序分析 |
| L5 | Infrastructure Layer | 文件、数据库、索引、缓存 |
| L6 | Platform Layer | 操作系统、运行时和外部基础环境 |

说明：

Engine Layer 是产品的核心计算能力层。它在逻辑上独立于应用编排，在工程依赖上由领域定义的模型和接口约束。

### 3.2 总体架构图

```mermaid
flowchart TB
    subgraph P["L1 Presentation Layer"]
        GUI["Classveil Desktop<br/>egui / eframe"]
        CLI["Classveil CLI<br/>clap"]
        SKILL["Agent Skill"]
    end

    subgraph A["L2 Application Layer"]
        API["Application Facade"]
        PROJECT["Project Services"]
        TASK["Analysis Task Services"]
        DECOMPILE["Decompilation Services"]
        ANALYSIS["Analysis Services"]
        REPORT["Reporting Services"]
    end

    subgraph D["L3 Domain Layer"]
        ARTIFACT["Artifact Domain"]
        CLASS["Class Domain"]
        BYTECODE["Bytecode Domain"]
        PROGRAM["Program Domain"]
        ANALYSIS_DOMAIN["Analysis Domain"]
        RESULT["Result Domain"]
    end

    subgraph E["L4 Engine Layer"]
        PARSER["Class Parser"]
        IR["IR Engine"]
        CFG["Control Flow Engine"]
        DFG["Data Flow Engine"]
        SEMANTIC["Semantic Recovery Engine"]
        AST["Java AST Engine"]
        GENERATOR["Source Generator"]
        GRAPH["Program Graph Engine"]
    end

    subgraph I["L5 Infrastructure Layer"]
        FS["File System Adapter"]
        DB["SQLite Adapter"]
        CACHE["Cache Adapter"]
        INDEX["Search Index"]
        PROCESS["Process Adapter"]
    end

    subgraph OS["L6 Platform Layer"]
        PLATFORM["Operating System / Runtime"]
    end

    GUI --> API
    CLI --> API
    SKILL --> CLI

    API --> PROJECT
    API --> TASK
    API --> DECOMPILE
    API --> ANALYSIS
    API --> REPORT

    PROJECT --> ARTIFACT
    DECOMPILE --> CLASS
    ANALYSIS --> ANALYSIS_DOMAIN

    CLASS --> PARSER
    BYTECODE --> IR
    IR --> CFG
    IR --> DFG
    CFG --> SEMANTIC
    DFG --> SEMANTIC
    SEMANTIC --> AST
    AST --> GENERATOR
    ANALYSIS_DOMAIN --> GRAPH

    PROJECT --> FS
    PROJECT --> DB
    TASK --> DB
    ANALYSIS --> INDEX
    DECOMPILE --> CACHE

    FS --> PLATFORM
    DB --> PLATFORM
    CACHE --> PLATFORM
```

## 4. L1 Presentation Layer

### 4.1 职责

负责将 Classveil 核心能力提供给不同使用者和外部自动化系统。

Presentation Layer 不实现反编译算法和程序分析算法。

### 4.2 模块划分

| 模块 | 技术 | 职责 |
|---|---|---|
| Desktop | egui / eframe | 桌面交互 |
| CLI | clap | 命令行交互 |
| Agent Skill | Markdown Skill | Agent 使用指导 |
| Output Renderer | Rust | 格式化输出 |

### 4.3 Desktop

Desktop 主要包含：

- 项目工作台。
- 工件浏览器。
- Java 源码查看器。
- 字节码查看器。
- 程序结构视图。
- 调用关系视图。
- 依赖关系视图。
- 搜索界面。
- 任务状态界面。
- 报告查看器。

Desktop 使用 Application Facade，不直接调用 Engine 内部实现。

### 4.4 CLI

CLI 提供非交互式操作能力。

主要职责：

- 参数解析。
- 命令路由。
- 输入校验。
- 应用服务调用。
- 输出格式化。
- 退出码处理。

CLI 不负责独立维护分析业务逻辑。

### 4.5 Agent Skill

Agent Skill 负责：

- 描述 Classveil 的能力。
- 提供命令使用指导。
- 组织常见分析流程。
- 解释 JSON 结果结构。
- 指导 Agent 进行多步骤分析。

Agent Skill 通过 CLI 与 Classveil 通信。

## 5. L2 Application Layer

### 5.1 职责

Application Layer 负责将领域能力和引擎能力组合为完整的产品用例。

主要负责：

- 用例编排。
- 任务生命周期。
- 工作空间管理。
- 项目管理。
- 分析流程。
- 结果管理。
- 事务边界。
- 应用级权限和资源约束。

### 5.2 核心模块

| 模块 | 职责 |
|---|---|
| Application Facade | 统一应用入口 |
| Project Service | 项目管理 |
| Artifact Service | 工件管理 |
| Task Service | 任务管理 |
| Decompilation Service | 反编译用例编排 |
| Bytecode Analysis Service | 字节码分析用例编排 |
| Program Analysis Service | 程序分析用例编排 |
| Search Service | 检索用例编排 |
| Report Service | 报告生成 |
| Workspace Service | 工作空间管理 |

### 5.3 Application Facade

Application Facade 是所有产品入口共享的统一应用接口。

示例：

```rust
pub struct ClassveilApplication {
    pub projects: ProjectService,
    pub artifacts: ArtifactService,
    pub decompilation: DecompilationService,
    pub bytecode_analysis: BytecodeAnalysisService,
    pub program_analysis: ProgramAnalysisService,
    pub search: SearchService,
    pub reports: ReportService,
}
```

以上是逻辑接口示意，具体 Rust 类型和依赖注入方式由技术架构规范确定。

### 5.4 用例示例

反编译 JAR：

```text
接收反编译请求
      |
校验输入工件
      |
创建分析任务
      |
解析 JAR
      |
提取 Class
      |
解析 Class
      |
调用自研反编译引擎
      |
收集源码和诊断结果
      |
保存结果
      |
返回执行结果
```

### 5.5 任务管理

所有可能耗时的操作应支持任务化执行。

任务状态至少包括：

- Pending。
- Running。
- Completed。
- Failed。
- Cancelled。

任务应记录执行进度、错误信息、开始时间和结束时间。

## 6. L3 Domain Layer

### 6.1 职责

Domain Layer 定义 Classveil 的核心领域对象、业务规则、领域服务和领域接口。

领域模型不得包含：

- egui 类型。
- clap 类型。
- SQLite 连接对象。
- 操作系统文件句柄。
- UI 展示状态。

### 6.2 领域模块

| 模块 | 核心模型 |
|---|---|
| Artifact Domain | Artifact、ArtifactType |
| Class Domain | ClassFile、ClassInfo、Field、Method |
| Bytecode Domain | Instruction、ConstantPool、Attribute |
| Program Domain | Package、Class、Interface、Method |
| Analysis Domain | AnalysisTask、AnalysisResult |
| Relationship Domain | Call、Reference、Dependency |
| Result Domain | DecompiledSource、Diagnostic、Report |

### 6.3 领域模型关系

```mermaid
classDiagram
    class Artifact {
        +ArtifactId id
        +ArtifactType type
        +Fingerprint fingerprint
    }

    class ClassFile {
        +ClassId id
        +ClassName name
        +ClassVersion version
    }

    class Method {
        +MethodId id
        +MethodName name
        +MethodDescriptor descriptor
    }

    class Instruction {
        +Offset offset
        +Opcode opcode
        +Operand operand
    }

    class DecompiledSource {
        +SourceId id
        +String source
        +RecoveryStatus status
    }

    class AnalysisResult {
        +ResultId id
        +AnalysisType type
        +ResultStatus status
    }

    Artifact "1" --> "*" ClassFile
    ClassFile "1" --> "*" Method
    Method "1" --> "*" Instruction
    ClassFile "1" --> "*" DecompiledSource
    Artifact "1" --> "*" AnalysisResult
```

上述模型为总体关系示意，完整属性、聚合边界和生命周期由领域本体规范定义。

## 7. L4 Engine Layer

### 7.1 职责

Engine Layer 是 Classveil 的自主技术核心。

负责 Java 字节码理解、程序语义恢复、源码生成和程序关系计算。

不承担项目管理、GUI、数据库管理和 CLI 命令处理。

### 7.2 引擎模块

| 模块 | 职责 |
|---|---|
| Archive Engine | 归档结构解析 |
| Class File Engine | Class 文件解析 |
| Bytecode Engine | JVM 指令解析 |
| JVM Semantic Engine | JVM 指令语义 |
| IR Engine | 中间表示构建 |
| CFG Engine | 控制流分析 |
| DFG Engine | 数据流分析 |
| Type Inference Engine | 类型推断 |
| Decompilation Engine | Java 结构恢复 |
| Java AST Engine | Java AST 构建 |
| Source Generator | Java 源码生成 |
| Program Graph Engine | 程序关系图构建 |

### 7.3 引擎处理流程

```mermaid
flowchart TD
    A[CLASS 文件]
    A --> B[Class File Parser]
    B --> C[Bytecode Model]
    C --> D[JVM Semantic Model]
    D --> E[Intermediate Representation]

    E --> F[Control Flow Analysis]
    E --> G[Data Flow Analysis]

    F --> H[Semantic Recovery]
    G --> H

    H --> I[Java AST]
    I --> J[Source Generator]
    J --> K[Java Source]
```

### 7.4 引擎设计约束

1. 引擎不依赖 GUI。
2. 引擎不依赖 CLI。
3. 引擎不依赖 SQLite。
4. 引擎不得依赖第三方反编译器作为运行时后端。
5. 引擎各阶段应支持独立测试。
6. 中间结果应可检查和诊断。
7. 复杂恢复过程应保留不确定性信息。

### 7.5 多阶段处理

反编译不是单次字节码转换操作。

必须采用多阶段处理架构，允许：

- 多轮语义恢复。
- 中间结果修正。
- 控制流结构优化。
- 类型约束传播。
- 源码结构验证。

## 8. L5 Infrastructure Layer

### 8.1 职责

Infrastructure Layer 提供持久化、文件访问、索引、缓存及其他外部资源适配能力。

### 8.2 模块划分

| 模块 | 技术或实现 | 职责 |
|---|---|---|
| File Adapter | Rust std / tokio | 文件读写 |
| Archive Adapter | Rust 归档库或自研实现 | 归档访问 |
| Database Adapter | SQLite | 持久化 |
| Search Adapter | SQLite FTS5 | 全文索引 |
| Cache Adapter | 内存 / 磁盘 | 缓存 |
| Process Adapter | Rust Process API | 外部进程管理 |
| Logging Adapter | tracing | 日志记录 |

### 8.3 SQLite 使用范围

SQLite 主要保存：

- 工作空间。
- 项目元数据。
- 工件元数据。
- 分析任务。
- 分析历史。
- 结构化分析结果。
- 搜索索引元数据。
- 用户界面配置。

不建议将所有反编译源码、原始 Class 文件和大型二进制资源直接存入 SQLite。

大文件优先采用文件系统管理，数据库保存路径、指纹和关联元数据。

## 9. L6 Platform Layer

### 9.1 职责

提供 Classveil 运行所依赖的操作系统和基础环境。

### 9.2 支持范围

初期目标：

- Windows。
- macOS。
- Linux。

### 9.3 平台适配

平台差异应通过 Infrastructure Adapter 隔离。

不得将平台特定代码直接传播到领域模型和反编译引擎中。

## 10. 产品入口与核心能力协作

### 10.1 统一架构

```mermaid
flowchart TB
    GUI[Desktop]
    CLI[CLI]
    SKILL[Agent Skill]

    CLI --> APP[Application Facade]
    GUI --> APP
    SKILL --> CLI

    APP --> DOMAIN[Domain Model]
    APP --> ENGINE[Core Engines]
    APP --> INFRA[Infrastructure]

    ENGINE --> RESULT[Analysis Results]
    DOMAIN --> RESULT
    INFRA --> RESULT

    RESULT --> APP
```

### 10.2 Desktop 执行流程

```text
用户操作
   |
GUI Command
   |
Application Service
   |
Core Engine
   |
Result Model
   |
GUI ViewModel
   |
egui Rendering
```

### 10.3 CLI 执行流程

```text
命令输入
   |
clap Parser
   |
Command Handler
   |
Application Service
   |
Core Engine
   |
Structured Result
   |
JSON / Text Renderer
```

### 10.4 Agent 执行流程

```text
Agent Task
   |
Skill Instructions
   |
CLI Command
   |
Application Service
   |
Core Engine
   |
JSON Result
   |
Agent Interpretation
```

## 11. 数据流架构

### 11.1 主要数据流

Classveil 的主要数据流分为：

1. 工件输入流。
2. 字节码解析流。
3. 反编译处理流。
4. 程序分析流。
5. 结果持久化流。
6. 结果展示和导出流。

### 11.2 反编译数据流

```mermaid
flowchart LR
    A[Input Artifact]
    B[Archive Extraction]
    C[Class File]
    D[Class Model]
    E[Bytecode Model]
    F[Java IR]
    G[Java AST]
    H[Java Source]

    A --> B --> C --> D --> E --> F --> G --> H
```

### 11.3 分析数据流

```mermaid
flowchart TD
    A[Class Model]
    B[Bytecode Model]
    C[Java AST]
    D[Program Model]
    E[Relationship Model]
    F[Analysis Result]

    A --> D
    B --> D
    C --> D
    D --> E
    E --> F
```

## 12. 并发与任务执行架构

### 12.1 设计原则

Classveil 必须支持大规模 JAR 文件的并行分析。

并发执行应满足：

- Class 之间可以并行处理。
- 单个 Class 的反编译阶段具有明确的依赖顺序。
- 跨 Class 分析在必要数据收集完成后执行。
- 数据库写入应受到统一管理。
- 任务应支持取消。
- 任务失败不得导致整个工作空间不可恢复。

### 12.2 任务类型

| 任务类型 | 并发策略 |
|---|---|
| 工件解析 | 按归档条目并行 |
| Class 解析 | 按 Class 并行 |
| 单 Class 反编译 | 按处理阶段顺序执行 |
| 项目结构分析 | 分批并行 |
| 调用图构建 | 全局关系计算 |
| 全文索引 | 分批构建 |
| 报告生成 | 独立任务 |

### 12.3 任务隔离

每个分析任务应具有独立上下文。

至少包含：

- Task ID。
- Workspace ID。
- Project ID。
- Artifact ID。
- 分析参数。
- 执行状态。
- 资源限制。
- 错误信息。
- 结果引用。

## 13. 安全架构

### 13.1 不可信输入

Java Class 和归档文件均视为不可信输入。

### 13.2 基础防护

- 文件大小限制。
- 归档解压大小限制。
- 归档递归深度限制。
- 路径穿越防护。
- 文件数量限制。
- 解析资源限制。
- 任务超时。
- 内存使用限制。
- 异常输入隔离。
- 外部进程安全管理。

### 13.3 执行原则

Classveil 的正常反编译流程不应执行被分析 Java 程序。

如果未来增加动态分析功能，必须设计独立隔离环境，不得直接在主进程中执行不可信代码。

## 14. 部署架构

### 14.1 Desktop

采用 Rust 原生桌面程序。

GUI 与核心引擎在同一进程内通过应用服务协作。

### 14.2 CLI

独立构建为命令行可执行程序。

无 GUI 依赖。

### 14.3 Agent

Skill 以独立文件形式分发。

Agent 调用已安装的 Classveil CLI。

### 14.4 运行模式

| 模式 | 说明 |
|---|---|
| Desktop Mode | 桌面交互式运行 |
| CLI Mode | 命令行运行 |
| Batch Mode | 批量分析 |
| Agent Mode | Agent 通过 CLI 执行 |

初期不要求建设独立服务端或云端分析平台。

## 15. 总体架构约束

1. 产品入口不得直接依赖 Engine 内部实现。
2. Application Layer 负责统一用例编排。
3. Domain Model 不依赖具体基础设施。
4. Engine 不依赖 GUI、CLI 和数据库。
5. CLI 与 Desktop 必须共享应用服务。
6. Agent Skill 必须通过稳定 CLI 接口使用能力。
7. 反编译过程必须支持阶段性诊断。
8. 分析结果必须具备来源追溯能力。
9. 文件和数据库存储必须分离职责。
10. 不可信输入必须受到资源限制。
11. 不得以第三方反编译器替代自研核心引擎。
12. 架构必须支持未来增量分析和大规模项目分析。

## 16. 后续规范

下一份规范：

**JRX-ARCH-004《Classveil 产品边界与外部系统关系规范》**

主要内容：

- 产品内部能力与外部系统边界。
- JDK 与 JVM 的关系。
- Maven、Gradle 项目关系。
- 外部 Java 运行环境。
- 外部分析工具。
- Agent 运行环境。
- 文件系统与数据库边界。
- 第三方库使用原则。
- 外部集成与依赖约束。

---

**文档结束**