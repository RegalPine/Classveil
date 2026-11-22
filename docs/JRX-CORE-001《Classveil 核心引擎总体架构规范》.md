# JRX-CORE-001《Classveil 核心引擎总体架构规范》

| 属性 | 内容 |
|---|---|
| 规范编号 | JRX-CORE-001 |
| 规范名称 | Classveil 核心引擎总体架构规范 |
| 产品名称 | Classveil |
| 规范系列 | JRX-CORE 核心引擎架构设计系列 |
| 版本 | V1.0 |
| 状态 | 正式设计规范 |
| 技术语言 | Rust |
| 核心性质 | 自研 Java 逆向分析与反编译计算引擎 |

---

## 1. 规范目的

本规范定义 Classveil 核心引擎的总体技术架构，建立统一的计算引擎组织方式、模块边界、执行流程、模型体系、协作机制及运行约束。

核心引擎是 Classveil 实现 Java 程序逆向分析、字节码理解、语义恢复与 Java 源码生成的计算基础。

本规范重点解决：

1. 核心引擎的整体结构如何组织。
2. 各计算模块的职责边界如何划分。
3. Class 文件、字节码、语义模型与 IR 之间如何衔接。
4. 反编译计算流程如何统一协调。
5. 分析任务如何支持取消、诊断和资源控制。
6. 核心引擎如何保持独立、可测试及可演进。
7. 如何避免 Engine 层与 UI、CLI、数据库及应用业务逻辑耦合。

本规范不定义具体 JVM 指令集、IR 节点结构、Java AST 结构及算法实现细节，这些内容由后续专项规范定义。

---

## 2. 核心引擎设计目标

### 2.1 基本目标

Classveil Core Engine 必须满足以下目标：

| 目标 | 说明 |
|---|---|
| 自主性 | 核心计算能力由 Classveil 自行实现 |
| 完整性 | 支持从 Class 文件解析到 Java 源码恢复的完整计算链路 |
| 可组合性 | 分析模块能够按任务组合执行 |
| 可验证性 | 每个计算阶段均可独立测试与验证 |
| 可取消性 | 长时间计算任务支持主动取消 |
| 可诊断性 | 计算过程能够产生结构化诊断信息 |
| 可控性 | 支持计算资源限制与执行策略 |
| 可扩展性 | 支持增加新的分析算法及语义恢复能力 |
| 确定性 | 相同输入与相同配置应尽可能产生一致结果 |
| 可移植性 | 不依赖特定操作系统运行环境 |
| 独立性 | 不依赖 GUI、数据库、外部反编译器或 JVM |

### 2.2 非目标

核心引擎不承担：

- 桌面界面渲染。
- CLI 命令解析。
- Agent Skill 协议处理。
- 工作空间管理。
- 数据库读写。
- 用户配置持久化。
- 任务历史管理。
- 网络通信。
- Java 程序运行或执行。
- Maven、Gradle 项目构建。
- 依赖下载。
- 外部反编译器调用。
- LLM 推理或 AI 服务调用。

---

## 3. 核心引擎在 Classveil 中的定位

核心引擎是 Classveil 的独立计算子系统。

它负责将 Java 程序的二进制结构转化为可以理解、分析、重建和输出的语义结构。

### 3.1 系统定位

```mermaid
flowchart TD
    A[Classveil 产品] --> B[应用层 Application]
    B --> C[Classveil Core Engine]
    C --> D[Java Binary Analysis]
    C --> E[JVM Semantic Analysis]
    C --> F[Program Structure Recovery]
    C --> G[Java Source Reconstruction]
    C --> H[Program Relationship Analysis]
```

### 3.2 核心引擎的输入

核心引擎接受标准化分析输入：

- Java Archive 输入数据。
- Class 文件二进制数据。
- 多 Class 文件集合。
- 类路径及依赖信息的抽象表示。
- 分析配置。
- 反编译策略。
- 资源限制。
- 取消控制。

核心引擎不直接获取桌面文件选择器、CLI 参数或数据库中的数据，而是由 Application 层完成输入准备。

### 3.3 核心引擎的输出

核心引擎提供：

- Class File Model。
- Bytecode Model。
- JVM Semantic Model。
- IR Model。
- Control Flow Graph。
- Data Flow Graph。
- Type Inference Results。
- Java Semantic Model。
- Java AST。
- Java Source。
- Program Relationship Model。
- Analysis Diagnostics。
- Analysis Metrics。

---

## 4. 核心引擎总体架构

### 4.1 架构分层

核心引擎内部划分为六个逻辑层次。

| 层级 | 名称 | 职责 |
|---|---|---|
| L1 | Input Processing | 输入解析与标准化 |
| L2 | Binary Analysis | Class 文件与字节码解析 |
| L3 | Semantic Computation | JVM 语义分析与中间表示 |
| L4 | Program Analysis | 控制流、数据流、类型与关系分析 |
| L5 | Semantic Recovery | Java 语义与结构恢复 |
| L6 | Source Reconstruction | AST 构建与 Java 源码生成 |

### 4.2 总体架构图

```mermaid
flowchart TB
    subgraph INPUT["L1 Input Processing"]
        A1[Archive Input]
        A2[Class Input]
        A3[Input Normalization]
    end

    subgraph BINARY["L2 Binary Analysis"]
        B1[Archive Engine]
        B2[Class File Engine]
        B3[Bytecode Engine]
    end

    subgraph SEMANTIC["L3 Semantic Computation"]
        C1[JVM Semantic Engine]
        C2[IR Engine]
    end

    subgraph ANALYSIS["L4 Program Analysis"]
        D1[CFG Engine]
        D2[DFG Engine]
        D3[Type Inference Engine]
        D4[Program Graph Engine]
    end

    subgraph RECOVERY["L5 Semantic Recovery"]
        E1[Decompilation Engine]
        E2[Java Semantic Recovery]
    end

    subgraph SOURCE["L6 Source Reconstruction"]
        F1[Java AST Engine]
        F2[Source Generator]
    end

    A1 --> A3
    A2 --> A3
    A3 --> B1
    A3 --> B2
    B1 --> B2
    B2 --> B3
    B3 --> C1
    C1 --> C2
    C2 --> D1
    C2 --> D2
    D1 --> D3
    D2 --> D3
    D1 --> D4
    D2 --> D4
    D3 --> E1
    D4 --> E1
    E1 --> E2
    E2 --> F1
    F1 --> F2
```

### 4.3 架构说明

该架构采用分阶段计算模型，但并不要求每次任务都执行所有阶段。

例如：

- Class 文件结构查看只需完成 L2。
- 字节码展示可以执行 L2 与部分 L3。
- 方法级反编译需要执行 L2、L3、L4、L5、L6。
- 依赖分析可能只执行 L2、L4。
- 类型分析可以执行 L2、L3、L4。
- 源码恢复需要完整的相关分析链路。

计算阶段必须支持按任务需求裁剪。

---

## 5. Engine 内部模块体系

### 5.1 模块划分

核心引擎由以下计算模块构成。

| 编号 | 模块 | 职责 |
|---|---|---|
| CORE-M01 | Archive Engine | JAR、ZIP 等归档结构解析 |
| CORE-M02 | Class File Engine | Class 文件结构解析与验证 |
| CORE-M03 | Bytecode Engine | JVM 字节码解码 |
| CORE-M04 | JVM Semantic Engine | JVM 指令语义建模 |
| CORE-M05 | IR Engine | 中间表示构建、转换与验证 |
| CORE-M06 | CFG Engine | 控制流图构建与分析 |
| CORE-M07 | DFG Engine | 数据流与表达式依赖分析 |
| CORE-M08 | Type Inference Engine | 类型推断与约束求解 |
| CORE-M09 | Decompilation Engine | 反编译流程协调 |
| CORE-M10 | Java Semantic Recovery Engine | Java 语义恢复 |
| CORE-M11 | Java AST Engine | Java AST 构建与验证 |
| CORE-M12 | Source Generator | Java 源码生成 |
| CORE-M13 | Program Graph Engine | 类、方法、字段及调用关系分析 |
| CORE-M14 | Engine Runtime | 任务执行、取消、资源控制与诊断协调 |

### 5.2 模块逻辑关系

```mermaid
flowchart TD
    ER[Engine Runtime] --> AR[Archive Engine]
    ER --> CF[Class File Engine]
    ER --> BC[Bytecode Engine]
    ER --> JVM[JVM Semantic Engine]
    ER --> IR[IR Engine]
    ER --> CFG[CFG Engine]
    ER --> DFG[DFG Engine]
    ER --> TY[Type Inference Engine]
    ER --> DE[Decompilation Engine]
    ER --> SR[Semantic Recovery Engine]
    ER --> AST[Java AST Engine]
    ER --> SG[Source Generator]
    ER --> PG[Program Graph Engine]

    AR --> CF
    CF --> BC
    BC --> JVM
    JVM --> IR
    IR --> CFG
    IR --> DFG
    CFG --> TY
    DFG --> TY
    CFG --> DE
    DFG --> DE
    TY --> DE
    PG --> DE
    DE --> SR
    SR --> AST
    AST --> SG
```

此图表达逻辑协作关系，不代表各模块必须直接互相依赖具体实现。

---

## 6. 模块依赖原则

### 6.1 基本原则

核心引擎内部模块遵循：

1. 低层数据模型不得依赖高层源码恢复模型。
2. Binary Analysis 不得依赖 Java AST。
3. JVM Semantic Model 不得依赖 Source Generator。
4. IR 不得直接依赖 UI 或 Application。
5. CFG、DFG、Type Inference 通过明确的输入模型进行计算。
6. Decompilation Engine 负责协调算法，不重复实现基础解析能力。
7. Java AST Engine 不直接读取 Class 文件。
8. Source Generator 不负责理解 JVM 字节码。
9. Program Graph Engine 不负责执行反编译。
10. Engine Runtime 负责统一计算生命周期，不包含分析算法。

### 6.2 模块依赖方向

```mermaid
flowchart BT
    A[Archive / Class File]
    B[Bytecode]
    C[JVM Semantics]
    D[IR]
    E[CFG / DFG / Type]
    F[Semantic Recovery]
    G[Java AST]
    H[Source Generator]

    A --> B
    B --> C
    C --> D
    D --> E
    E --> F
    F --> G
    G --> H
```

### 6.3 禁止依赖

Engine 禁止依赖：

```text
egui
eframe
clap
SQLite
Workspace
Desktop Application
CLI Application
Agent Skill
HTTP Client
External Decompiler
LLM Client
Java Runtime
JDK
Maven
Gradle
```

---

## 7. 核心模型体系

### 7.1 模型分区

Engine 模型分为五个逻辑类别。

| 模型类别 | 说明 |
|---|---|
| Binary Models | 原始二进制结构模型 |
| Semantic Models | JVM 语义模型 |
| Intermediate Models | IR、CFG、DFG |
| Recovery Models | Java 语义恢复模型 |
| Output Models | AST、Source、分析结果 |

### 7.2 模型生命周期

```mermaid
flowchart LR
    A[Binary Input] --> B[Binary Model]
    B --> C[Bytecode Model]
    C --> D[Semantic Model]
    D --> E[Intermediate Representation]
    E --> F[Analysis Models]
    F --> G[Recovery Model]
    G --> H[Java AST]
    H --> I[Java Source]
```

### 7.3 模型设计要求

所有模型必须遵循：

- 明确所属阶段。
- 明确数据所有权。
- 不依赖 UI 数据结构。
- 不包含数据库实体映射逻辑。
- 不依赖具体文件路径。
- 支持必要的源位置映射。
- 支持诊断关联。
- 支持模型验证。
- 允许在不同计算阶段创建独立快照。
- 避免跨阶段随意修改同一对象。

### 7.4 模型所有权

模型的创建与使用遵循：

| 模型 | 创建者 | 主要消费者 |
|---|---|---|
| Archive Model | Archive Engine | Class File Engine |
| Class Model | Class File Engine | Bytecode / Program Graph |
| Bytecode Model | Bytecode Engine | JVM Semantic Engine |
| Semantic Model | JVM Semantic Engine | IR Engine |
| IR Model | IR Engine | CFG / DFG / Type |
| CFG Model | CFG Engine | Decompilation Engine |
| DFG Model | DFG Engine | Type / Recovery |
| Type Model | Type Inference Engine | Recovery |
| Recovery Model | Semantic Recovery | Java AST Engine |
| AST Model | Java AST Engine | Source Generator |
| Source Model | Source Generator | Application |

---

## 8. 核心计算流水线

### 8.1 Pipeline 定义

Classveil Engine 使用 Pipeline 组织计算过程。

Pipeline 由多个计算阶段组成，每个阶段具有：

- Stage Identifier。
- Stage Input。
- Stage Output。
- Execution Policy。
- Diagnostic Output。
- Cancellation Awareness。
- Resource Constraints。
- Stage Status。

### 8.2 标准反编译流水线

```mermaid
flowchart TD
    A[Input Acquisition] --> B[Archive Processing]
    B --> C[Class Parsing]
    C --> D[Bytecode Decoding]
    D --> E[JVM Semantic Modeling]
    E --> F[IR Construction]
    F --> G[Control Flow Analysis]
    F --> H[Data Flow Analysis]
    G --> I[Type Inference]
    H --> I
    I --> J[Decompilation Coordination]
    J --> K[Java Semantic Recovery]
    K --> L[Java AST Construction]
    L --> M[Source Generation]
    M --> N[Output Validation]
```

### 8.3 Pipeline 执行策略

引擎支持：

| 策略 | 说明 |
|---|---|
| Sequential | 顺序执行阶段 |
| Conditional | 满足条件才执行 |
| Optional | 允许跳过非必需阶段 |
| Parallel | 无依赖阶段并行执行 |
| Retry-free | 默认不对确定性计算进行无意义重试 |
| Fail-fast | 关键阶段失败时终止依赖链 |
| Partial-result | 允许在部分阶段失败时保留可用结果 |

### 8.4 Pipeline 约束

Pipeline 不允许：

- 隐式执行未知阶段。
- 阶段绕过依赖检查。
- 将错误转换成无诊断的默认值。
- 因某个阶段失败而无条件丢弃全部已有结果。
- 允许阶段任意修改前置阶段的模型。
- 将执行策略与算法实现混为一体。

---

## 9. Engine Runtime

### 9.1 定位

Engine Runtime 是核心引擎的运行时协调组件。

它负责：

- 计算任务上下文管理。
- Pipeline 生命周期。
- Stage 调度。
- 取消控制。
- 资源约束管理。
- 诊断收集。
- 任务状态跟踪。
- 计算结果封装。

它不负责：

- 应用级任务持久化。
- UI 任务状态展示。
- 用户任务队列管理。
- 工作空间管理。
- 数据库事务。
- 业务任务授权。

### 9.2 Runtime 架构

```mermaid
flowchart TD
    A[Engine API] --> B[Engine Runtime]
    B --> C[Execution Context]
    B --> D[Pipeline Executor]
    B --> E[Cancellation Controller]
    B --> F[Resource Controller]
    B --> G[Diagnostic Collector]
    D --> H[Stage Dispatcher]
    H --> I[Analysis Modules]
    I --> J[Engine Result]
    G --> J
```

### 9.3 Execution Context

Execution Context 提供当前计算过程所需的环境。

建议包含：

```rust
pub struct EngineContext {
    // 逻辑上包含：
    // task identity
    // execution configuration
    // cancellation state
    // resource constraints
    // diagnostics context
    // analysis options
}
```

此示例仅表达逻辑结构，具体字段由后续 Runtime 专项规范定义。

Context 不得成为全局可变状态容器。

---

## 10. 任务执行与并发

### 10.1 并发原则

核心引擎应支持：

- 不同 Class 的独立分析任务并发执行。
- 同一 Class 不同方法分析任务并发执行的可能性。
- 无依赖 Pipeline Stage 的并行计算。
- 计算资源上限控制。
- 并发任务取消。
- 共享只读模型。
- 独立任务上下文。

### 10.2 并发模型

```mermaid
flowchart TD
    A[Analysis Task] --> B[Task Runtime]
    B --> C[Class Task Scheduler]
    C --> D[Class A]
    C --> E[Class B]
    C --> F[Class C]

    D --> D1[Method 1]
    D --> D2[Method 2]
    D --> D3[Method 3]

    E --> E1[Method 1]
    E --> E2[Method 2]

    D1 --> G[Result Aggregation]
    D2 --> G
    D3 --> G
    E1 --> G
    E2 --> G
```

### 10.3 并发约束

- 默认不创建无限线程。
- 不以每个 Method 创建 OS Thread 的方式实现并发。
- 采用受控并发执行。
- 共享模型原则上只读。
- 需要变更时创建新模型或独立分析结果。
- 禁止并发修改同一 IR 或 CFG。
- 并发行为必须具备可测试性。
- 并行与串行执行的分析结果应保持语义一致。

Rust 的线程与异步技术选型将在 Runtime 专项规范中确定。

---

## 11. 资源管理与安全

### 11.1 安全模型

Classveil 处理的 Java 二进制文件视为不可信输入。

核心引擎不得执行目标程序。

所有解析与分析均基于静态计算。

### 11.2 资源限制类型

| 资源 | 限制目标 |
|---|---|
| Input Size | 输入文件最大容量 |
| Archive Entry | 归档条目数量 |
| Decompression | 解压资源限制 |
| Class Size | Class 文件大小 |
| Method Size | 方法字节码长度 |
| Recursion Depth | 递归分析深度 |
| Graph Nodes | CFG、DFG 节点规模 |
| Memory | 内存消耗 |
| Execution Time | 计算时间 |
| Parallelism | 并发任务数量 |

### 11.3 安全处理原则

- 防止 ZIP Bomb。
- 防止无限递归。
- 防止异常结构造成资源耗尽。
- 防止图分析规模失控。
- 防止类型推断无限循环。
- 防止不受控的缓存膨胀。
- 防止解析失败引发进程崩溃。
- 避免不可信文件名直接作为输出路径。
- 不加载目标 Class 进入 JVM。
- 不执行目标程序的静态初始化逻辑。

---

## 12. 取消与诊断机制

### 12.1 取消机制

核心引擎必须支持 Cancellation-aware 计算。

取消检查点至少存在于：

- 归档遍历。
- Class 文件解析。
- 字节码解码。
- IR 构建。
- CFG 构建。
- DFG 构建。
- 类型推断。
- 语义恢复。
- AST 构建。
- 源码生成。

取消不应依赖 UI 事件直接控制内部模块。

### 12.2 诊断体系

Diagnostic 必须具有统一的结构。

| 字段 | 说明 |
|---|---|
| Code | 稳定诊断代码 |
| Severity | Info / Warning / Error |
| Stage | 所属计算阶段 |
| Location | 相关 Class / Method / Instruction |
| Message | 可读信息 |
| Detail | 可选技术细节 |
| Recovery | 是否发生降级恢复 |
| Context | 附加上下文 |

### 12.3 诊断级别

```text
INFO
WARNING
ERROR
FATAL
```

### 12.4 失败处理

核心引擎采用分级失败策略：

- 输入级失败：无法继续解析。
- Class 级失败：跳过当前 Class，继续其他 Class。
- Method 级失败：保留 Class 结果，标记失败方法。
- Stage 级失败：依据阶段依赖决定继续或终止。
- Pipeline 级失败：终止当前任务。
- Runtime 级故障：保护 Engine Runtime 稳定性。

---

## 13. 结果模型

### 13.1 Engine Result

每次引擎计算返回统一结果封装。

逻辑结构：

```rust
pub struct EngineResult<T> {
    // result payload
    // execution status
    // diagnostics
    // metrics
}
```

### 13.2 执行状态

```text
Completed
CompletedWithWarnings
Partial
Cancelled
Failed
```

### 13.3 Partial Result

部分结果是 Classveil 的重要能力。

例如：

- 一个 JAR 中部分 Class 解析成功。
- 一个 Class 中部分方法成功反编译。
- 某些方法无法恢复完整控制流。
- 类型推断部分失败。
- Java AST 生成成功，但部分语义采用降级方式。

引擎不得因局部失败而无条件抛弃全部有效结果。

---

## 14. Engine 与 Application 的边界

### 14.1 职责划分

| 事项 | Engine | Application |
|---|---|---|
| Class 解析 | 负责 | 调用 |
| 字节码解析 | 负责 | 调用 |
| 语义分析 | 负责 | 调用 |
| 反编译计算 | 负责 | 调用 |
| Pipeline 选择 | 提供执行能力 | 决定任务策略 |
| 输入读取 | 提供输入抽象 | 负责获取与准备 |
| 文件输出 | 提供结果 | 负责输出管理 |
| 数据库 | 不负责 | 负责 |
| Workspace | 不负责 | 负责 |
| 任务历史 | 不负责 | 负责 |
| 用户任务队列 | 不负责 | 负责 |
| 任务取消 | 支持机制 | 发起请求 |
| UI 状态 | 不负责 | 提供状态 |
| 配置持久化 | 不负责 | 负责 |

### 14.2 边界关系

```mermaid
flowchart LR
    A[Desktop / CLI / Skill] --> B[Application Services]
    B --> C[Engine API]
    C --> D[Engine Runtime]
    D --> E[Core Computation]

    B --> F[Workspace]
    B --> G[Persistence]
    B --> H[Task Management]

    E --> I[Engine Models]
    I --> C
    C --> B
```

### 14.3 数据转换边界

Application 层负责：

- 用户请求转换为 Engine Request。
- Workspace 数据转化为 Engine Input。
- Engine Model 转换为应用层输出模型。
- Engine Result 转换为任务结果。
- Engine Diagnostic 转换为应用级消息。

Engine 不得直接接收 UI ViewModel 或数据库 Entity。

---

## 15. Engine API 设计原则

### 15.1 API 定位

Engine API 是应用层访问核心计算能力的稳定入口。

API 不应暴露所有内部模块的实现细节。

### 15.2 API 设计要求

- 请求与结果类型明确。
- 不依赖 Desktop。
- 不依赖 CLI。
- 不依赖数据库。
- 不依赖文件路径语义。
- 支持取消。
- 支持执行配置。
- 支持诊断。
- 支持部分结果。
- 允许未来增加分析能力。

### 15.3 API 逻辑示意

```rust
pub trait ClassveilEngine {
    // Analyze input
    // Decompile class or method
    // Inspect bytecode
    // Build program relationships
}
```

具体 API 契约将在后续实现设计中细化，不在本规范提前冻结函数签名。

---

## 16. 内部错误体系

### 16.1 Error 分类

```text
EngineError
├── InputError
├── ArchiveError
├── ClassFileError
├── BytecodeError
├── SemanticError
├── IrError
├── AnalysisError
├── RecoveryError
├── SourceGenerationError
├── ResourceLimitError
├── CancelledError
└── InternalError
```

### 16.2 错误原则

- 错误代码稳定。
- 错误类型具备明确分类。
- 错误信息不得取代错误类型。
- 允许携带原始错误上下文。
- 不将所有异常转化为字符串。
- 不使用 Panic 处理可预期的输入错误。
- Panic 应仅用于内部不可恢复的程序错误，且应尽可能避免发生。

---

## 17. 可扩展性设计

核心引擎允许在内部扩展算法，但不将扩展性过度抽象为插件平台。

### 17.1 允许扩展

- 新的字节码分析算法。
- 新的 IR Transformation。
- 新的 CFG 分析。
- 新的数据流分析。
- 新的类型推断规则。
- 新的语义恢复策略。
- 新的源码生成策略。
- 新的质量评估规则。

### 17.2 扩展原则

扩展必须满足：

1. 不破坏既有模型契约。
2. 不改变既有模块职责。
3. 不引入不必要的跨模块依赖。
4. 不引入外部反编译器运行依赖。
5. 不绕过统一 Engine Runtime。
6. 不引入与核心分析无关的基础设施。

---

## 18. 可测试性架构

### 18.1 测试层次

| 测试级别 | 测试对象 |
|---|---|
| Unit Tests | 算法、数据模型、单个模块 |
| Model Tests | 模型构建及约束 |
| Stage Tests | 单个 Pipeline Stage |
| Pipeline Tests | 阶段协作 |
| Integration Tests | Engine 模块协同 |
| Regression Tests | 历史反编译结果 |
| Differential Tests | 与研发对照工具比较 |
| Fuzz Tests | 二进制解析安全性 |
| Resource Tests | 资源限制 |
| Cancellation Tests | 取消机制 |
| Determinism Tests | 结果一致性 |

### 18.2 对照工具原则

CFR、Vineflower、Procyon 可作为：

- 研发期间的结果对比工具。
- 语义恢复质量验证工具。
- Regression Test 对照来源。
- 特殊 Java 语法行为研究工具。

它们不得成为 Classveil 正式运行时引擎依赖。

### 18.3 测试架构

```mermaid
flowchart TD
    A[Engine Test Suite] --> B[Unit Tests]
    A --> C[Model Validation]
    A --> D[Stage Tests]
    A --> E[Pipeline Integration]
    A --> F[Regression]
    A --> G[Differential]
    A --> H[Fuzz]
    A --> I[Resource / Cancellation]
```

---

## 19. 性能设计原则

### 19.1 性能目标

核心引擎应优先保证：

- 大型 JAR 的高效遍历。
- Class 文件解析低开销。
- 字节码模型内存效率。
- IR 构建性能。
- CFG、DFG 分析效率。
- 方法级并发。
- 增量分析可能性。
- 结果复用可能性。

### 19.2 性能原则

- 优先采用适合计算的数据结构。
- 避免不必要的数据复制。
- 避免全局可变状态。
- 避免重复解析相同输入。
- 避免不必要的完整 Pipeline 执行。
- 在可行情况下使用按需计算。
- 对高成本分析提供策略控制。
- 通过测量优化，不依赖主观判断。

### 19.3 增量分析

本规范要求架构允许未来实现增量计算，但 V1 不强制实现完整增量分析机制。

增量分析候选场景：

- 单 Class 重分析。
- 单 Method 重分析。
- CFG 重建。
- 类型推断局部更新。
- 源码局部重新生成。

---

## 20. Rust 工程模块组织建议

核心引擎建议采用独立 Rust Workspace 或独立 Engine Workspace，避免 UI 与分析算法形成单一巨型 Crate。

建议逻辑结构：

```text
classveil/
├── Cargo.toml
├── crates/
│   ├── classveil-engine/
│   ├── classveil-engine-runtime/
│   ├── classveil-archive/
│   ├── classveil-classfile/
│   ├── classveil-bytecode/
│   ├── classveil-jvm/
│   ├── classveil-ir/
│   ├── classveil-cfg/
│   ├── classveil-dfg/
│   ├── classveil-type-inference/
│   ├── classveil-decompiler/
│   ├── classveil-semantic-recovery/
│   ├── classveil-java-ast/
│   ├── classveil-source-generator/
│   └── classveil-program-graph/
```

以上为逻辑模块建议，不代表 V1 必须将每个模块独立发布为 Crate。

### 20.1 Crate 拆分原则

独立 Crate 的判定依据：

- 职责稳定。
- 模型边界明确。
- 存在独立测试需求。
- 具有合理复用价值。
- 独立开发有利于降低耦合。
- 不会因拆分产生过度接口化。

不得仅为了模块数量而创建 Crate。

---

## 21. 核心引擎架构约束

以下约束为本规范冻结内容。

### 21.1 架构约束

- Engine 是独立计算子系统。
- Engine 不依赖 Application。
- Engine 不依赖 Presentation。
- Engine 不依赖 Infrastructure。
- Engine 不依赖数据库。
- Engine 不依赖具体 OS。
- Engine 不依赖 JVM。
- Engine 不执行目标 Java 程序。
- Engine 不依赖外部反编译器。
- Engine 不内嵌 LLM。
- Engine 不承担产品任务管理。
- Engine 不承担数据持久化。
- Engine 通过标准请求、模型和结果契约提供能力。

### 21.2 计算约束

- 所有计算均具有明确阶段。
- 阶段依赖关系可验证。
- 支持任务取消。
- 支持资源限制。
- 支持结构化诊断。
- 支持部分结果。
- 支持独立测试。
- 不允许不受控的并发。
- 不允许隐式全局状态。
- 不允许静默丢弃计算错误。

---

## 22. 核心引擎架构决策记录

| ADR | 决策 | 状态 |
|---|---|---|
| CORE-ADR-001 | 自研 Java 逆向与反编译引擎 | Accepted |
| CORE-ADR-002 | Engine 与 Application 独立 | Accepted |
| CORE-ADR-003 | 分阶段 Pipeline 计算架构 | Accepted |
| CORE-ADR-004 | 分析模型与源码模型分离 | Accepted |
| CORE-ADR-005 | 统一 Engine Runtime | Accepted |
| CORE-ADR-006 | Cancellation-aware 执行 | Accepted |
| CORE-ADR-007 | 结构化诊断机制 | Accepted |
| CORE-ADR-008 | 允许部分分析结果 | Accepted |
| CORE-ADR-009 | 核心计算不执行目标程序 | Accepted |
| CORE-ADR-010 | 不依赖外部反编译器运行时 | Accepted |
| CORE-ADR-011 | 受控并发执行 | Accepted |
| CORE-ADR-012 | 支持增量分析演进 | Accepted |

---

## 23. 本规范验收标准

JRX-CORE-001 完成设计验收应满足：

- [x] 核心引擎定位明确。
- [x] 引擎总体架构明确。
- [x] 内部计算层次明确。
- [x] 模块职责划分明确。
- [x] 模块依赖原则明确。
- [x] 核心模型体系明确。
- [x] Pipeline 架构明确。
- [x] Engine Runtime 职责明确。
- [x] 并发原则明确。
- [x] 资源安全原则明确。
- [x] 取消机制明确。
- [x] 诊断机制明确。
- [x] 结果模型明确。
- [x] Application 边界明确。
- [x] API 设计原则明确。
- [x] 错误体系明确。
- [x] 可测试性明确。
- [x] 性能原则明确。
- [x] 工程组织建议明确。
- [x] 架构决策冻结。

---

## 24. 后续规范

JRX-CORE-001 负责冻结核心引擎总体结构。后续规范进一步深入各计算领域。

| 编号 | 下一规范 | 主要内容 |
|---|---|---|
| JRX-CORE-002 | Java Class 文件处理架构规范 | Class 文件结构、解析、验证、版本兼容 |
| JRX-CORE-003 | 字节码模型与指令体系规范 | Opcode、Instruction、Operand、解码模型 |
| JRX-CORE-004 | JVM 语义模型架构规范 | 指令语义、操作数栈、局部变量、执行状态模型 |
| JRX-CORE-005 | 中间表示 IR 架构规范 | IR、表达式、语句、变换、验证 |
| JRX-CORE-006 | 控制流分析架构规范 | CFG、Basic Block、Edge、控制流重建 |
| JRX-CORE-007 | 数据流分析架构规范 | DFG、变量、表达式、依赖分析 |
| JRX-CORE-008 | 类型推断架构规范 | 类型约束、推断、类型传播 |
| JRX-CORE-009 | Java 语义恢复架构规范 | 结构恢复、语义转换、控制结构识别 |
| JRX-CORE-010 | Java AST 架构规范 | Java AST、语义节点、节点约束 |
| JRX-CORE-011 | Java 源码生成架构规范 | AST 输出、格式化、源码映射 |
| JRX-CORE-012 | 反编译协调与质量评估规范 | Pipeline 协调、质量评价、验证与降级 |

---

## 25. 系列完成计划

JRX-CORE 系列总计 **12 项规范**。

完成本系列后：

1. 核心 Engine 架构与计算边界冻结。
2. 各分析模型的技术结构确定。
3. Java 源码恢复计算链路确定。
4. 反编译算法协作机制确定。
5. 核心引擎测试体系建立。
6. 收敛核心引擎规范，不无限增加子系列。
7. 进入 Classveil 的工程实施与阶段性验证。

**下一步：JRX-CORE-002《Java Class 文件处理架构规范》**
