# JRX-CORE-012《反编译协调与质量评估规范》

| 属性 | 内容 |
|---|---|
| 规范编号 | JRX-CORE-012 |
| 规范名称 | 反编译协调与质量评估规范 |
| 产品 | Classveil |
| 规范系列 | JRX-CORE |
| 版本 | V1.0 |
| 状态 | 正式设计规范 |
| 技术语言 | Rust |
| 前置规范 | JRX-CORE-001 ～ JRX-CORE-011 |

---

# 1. 规范目的

建立 Classveil Decompilation Orchestrator（反编译协调器），负责组织反编译所需的核心引擎、分析阶段、执行依赖、任务调度、异常处理、结果汇总与质量评估。

本规范定义：

- Decompilation Orchestrator。
- Decompilation Pipeline。
- Engine Coordination。
- Analysis Dependency。
- Task Lifecycle。
- Pipeline Scheduling。
- Execution Context。
- Failure Isolation。
- Recovery Strategy。
- Result Aggregation。
- Partial Result。
- Quality Assessment。
- Quality Metrics。
- Semantic Fidelity。
- Source Quality。
- Diagnostics Aggregation。
- Resource Governance。
- Cancellation。
- Incremental Analysis。
- Cache Strategy。
- Decompilation Report。

本规范是 JRX-CORE 系列的最终规范，建立核心引擎从输入 Artifact 到 Java Source Output 的完整协调体系。

---

# 2. 设计目标

## 2.1 核心目标

| 目标 | 说明 |
|---|---|
| Pipeline Orchestration | 统一协调反编译流水线 |
| Engine Coordination | 组织各 Engine 的执行关系 |
| Dependency Management | 明确阶段依赖 |
| Task Management | 管理反编译任务生命周期 |
| Scheduling | 支持串行与受控并行执行 |
| Failure Isolation | 隔离局部失败 |
| Recovery | 支持降级与重试策略 |
| Partial Result | 保留有效分析成果 |
| Quality Assessment | 评估反编译质量 |
| Resource Governance | 控制 CPU、内存、时间、输出规模 |
| Cancellation | 支持任务取消 |
| Incremental Analysis | 支持增量分析 |
| Diagnostics | 统一诊断 |
| Report | 生成完整反编译分析报告 |

## 2.2 非目标

Orchestrator 不负责：

- 具体 Class 文件解析。
- 字节码解码。
- JVM 语义计算。
- CFG 构建。
- DFG 构建。
- Type Inference。
- Semantic Recovery。
- AST 具体构建逻辑。
- Java Syntax Rendering。
- UI Rendering。
- Agent Prompt 管理。
- LLM 推理。
- 远程任务调度。
- 分布式 Worker。
- 云端分析。

Orchestrator 负责协调，不取代各引擎的职责。

---

# 3. 核心架构定位

## 3.1 Pipeline 体系

```mermaid
flowchart TD
    A[Input Artifact] --> B[Archive Engine]
    B --> C[Class File Engine]
    C --> D[Bytecode Engine]
    D --> E[JVM Semantic Engine]
    E --> F[IR Engine]
    F --> G[CFG Engine]
    F --> H[DFG Engine]
    G --> I[Type Inference Engine]
    H --> I
    I --> J[Java Semantic Recovery]
    J --> K[Java AST Engine]
    K --> L[AST Validation]
    L --> M[Source Generator]
    M --> N[Source Validation]
    N --> O[Quality Assessment]
    O --> P[Decompilation Result]
```

## 3.2 Orchestrator 的职责

Orchestrator 负责：

1. 创建 Decompilation Task。
2. 解析 Task Configuration。
3. 确定 Pipeline Profile。
4. 建立分析依赖。
5. 规划执行阶段。
6. 调度 Engine。
7. 管理阶段状态。
8. 处理 Engine Result。
9. 处理 Diagnostics。
10. 管理 Failure。
11. 执行 Recovery Policy。
12. 保留 Partial Result。
13. 执行 Quality Assessment。
14. 汇总 Decompilation Result。
15. 生成 Report。

## 3.3 Engine 与 Orchestrator 的关系

```mermaid
flowchart TD
    A[Decompilation Orchestrator] --> B[Pipeline Planner]
    A --> C[Task Scheduler]
    A --> D[Execution Coordinator]
    A --> E[Recovery Manager]
    A --> F[Result Aggregator]
    A --> G[Quality Evaluator]
    A --> H[Diagnostics Aggregator]
    A --> I[Resource Manager]
    C --> J[Engine Execution]
    J --> K[Archive Engine]
    J --> L[Class File Engine]
    J --> M[Bytecode Engine]
    J --> N[JVM Semantic Engine]
    J --> O[IR / Analysis Engines]
    J --> P[Recovery Engine]
    J --> Q[AST Engine]
    J --> R[Source Generator]
```

Engine 必须能够独立测试。

Orchestrator 不允许将各 Engine 的内部实现逻辑直接复制到协调层。

---

# 4. Decompilation Task

## 4.1 Task 定义

Decompilation Task 是一次完整或部分反编译分析工作的执行实体。

任务可以针对：

- 单个 Class。
- 多个 Class。
- JAR。
- WAR。
- ZIP 中的 Class Artifact。
- Package。
- Workspace。
- 用户指定的分析范围。

## 4.2 Task Model

```text
Decompilation Task
├── Task ID
├── Input Artifact
├── Task Configuration
├── Pipeline Profile
├── Target Scope
├── Resource Budget
├── Execution State
├── Stage Results
├── Diagnostics
├── Quality Metrics
├── Output Manifest
├── Cancellation State
└── Timestamps
```

## 4.3 Task ID

Task ID 必须：

- 唯一标识任务。
- 支持任务追踪。
- 支持日志关联。
- 支持结果查询。
- 不依赖进程内存地址。

## 4.04 Task Scope

支持：

| Scope | 说明 |
|---|---|
| Class | 单个 Class |
| Method | 单个 Method |
| Package | Package 范围 |
| Archive | Archive 内部 Class |
| Workspace | Workspace 分析范围 |
| Selected | 用户指定对象 |

## 4.05 Task Configuration

```text
Task Configuration
├── Pipeline Profile
├── Target Java Version
├── Analysis Options
├── Recovery Options
├── Generation Options
├── Quality Options
├── Resource Limits
├── Cache Policy
└── Output Policy
```

Task Configuration 创建后应形成不可变配置快照，避免执行期间配置变化导致结果不一致。

---

# 5. Task Lifecycle

## 5.1 Task State

```mermaid
stateDiagram-v2
    [*] --> Created
    Created --> Planned
    Planned --> Running
    Running --> Completed
    Running --> CompletedWithWarnings
    Running --> Partial
    Running --> Failed
    Running --> Cancelling
    Cancelling --> Cancelled
    Planned --> Failed
    Planned --> Cancelled
    Completed --> [*]
    CompletedWithWarnings --> [*]
    Partial --> [*]
    Failed --> [*]
    Cancelled --> [*]
```

## 5.02 状态定义

| 状态 | 说明 |
|---|---|
| Created | Task 创建 |
| Planned | Pipeline Plan 已建立 |
| Running | Pipeline 执行中 |
| Completed | 完整执行完成 |
| CompletedWithWarnings | 完成但存在警告 |
| Partial | 部分结果完成 |
| Failed | Task 失败 |
| Cancelling | 正在取消 |
| Cancelled | Task 已取消 |

## 5.03 状态约束

- Task 状态转换必须合法。
- Terminal State 不允许继续执行。
- Task 取消必须可追踪。
- Partial 必须具有可用结果。
- Failed 必须具有失败原因。
- Completed 不能意味着源码一定正确。
- CompletedWithWarnings 不能丢失 Warning。
- Task State 与 Stage State 必须分离。

---

# 6. Pipeline Architecture

## 6.1 Pipeline Stage

Pipeline Stage 是 Orchestrator 调度的执行阶段。

```text
Pipeline
├── Artifact Preparation
├── Class File Parsing
├── Bytecode Decoding
├── JVM Semantic Analysis
├── IR Construction
├── Control Flow Analysis
├── Data Flow Analysis
├── Type Inference
├── Java Semantic Recovery
├── AST Construction
├── AST Validation
├── Source Generation
├── Output Validation
└── Quality Assessment
```

## 6.02 Stage Model

```text
Pipeline Stage
├── Stage ID
├── Stage Kind
├── Dependencies
├── Input Artifacts
├── Output Artifacts
├── Configuration
├── Resource Budget
├── Execution State
├── Result
├── Diagnostics
├── Retry Policy
└── Duration
```

## 6.03 Stage State

- Pending。
- Ready。
- Running。
- Completed。
- CompletedWithWarnings。
- Partial。
- Failed。
- Skipped。
- Cancelled。

## 6.04 Stage Result

Stage Result 必须包括：

- Stage State。
- Output Artifacts。
- Diagnostics。
- Metrics。
- Duration。
- Resource Usage。
- Failure Information。
- Recovery Information。

---

# 7. Pipeline Dependency

## 7.01 Dependency Model

Pipeline 必须使用显式依赖模型，不能依赖隐式执行顺序。

```mermaid
flowchart TD
    A[Class File Parse] --> B[Bytecode Decode]
    B --> C[JVM Semantic Analysis]
    C --> D[IR Construction]
    D --> E[CFG Analysis]
    D --> F[DFG Analysis]
    E --> G[Type Inference]
    F --> G
    G --> H[Semantic Recovery]
    H --> I[AST Construction]
    I --> J[AST Validation]
    J --> K[Source Generation]
    K --> L[Output Validation]
    L --> M[Quality Assessment]
```

## 7.02 Dependency Constraints

- Stage 必须声明依赖。
- Dependency 必须能够验证。
- 不允许循环依赖。
- Stage 不得访问未声明的结果。
- Pipeline Plan 必须可检查。
- Stage Skip 必须处理依赖影响。
- Dependency Failure 必须可传播或隔离。

## 7.03 Dependency Types

| Dependency | 说明 |
|---|---|
| Required | 必须成功才能执行 |
| Optional | 可在结果缺失时降级执行 |
| Conditional | 满足条件时执行 |
| Alternative | 可由其他阶段结果替代 |
| Independent | 不依赖其他阶段 |

---

# 8. Pipeline Profiles

## 8.01 定义

Pipeline Profile 决定一次反编译任务采用哪些分析阶段、分析强度和输出目标。

## 8.02 Profile 分类

### P0 — Basic Recovery

适用于快速源码恢复。

执行：

- Class File Parsing。
- Bytecode Decoding。
- JVM Semantic Analysis。
- Basic IR。
- Java Semantic Recovery。
- AST。
- Source Generation。
- Basic Validation。

### P1 — Standard Decompilation

默认反编译模式。

执行：

- P0 所有阶段。
- CFG Analysis。
- DFG Analysis。
- Type Inference。
- Full Semantic Recovery。
- AST Validation。
- Source Generation。
- Quality Assessment。

### P2 — Deep Analysis

适用于复杂 Class、控制流恢复困难、质量诊断。

执行：

- P1 所有阶段。
- Extended CFG Analysis。
- Extended DFG Analysis。
- Advanced Type Inference。
- Loop / Region Analysis。
- Exception Structure Analysis。
- Extended Recovery。
- Detailed Quality Assessment。

## 8.03 Profile Comparison

| Capability | P0 | P1 | P2 |
|---|---:|---:|---:|
| Class Parsing | ✓ | ✓ | ✓ |
| Bytecode Decode | ✓ | ✓ | ✓ |
| JVM Semantics | ✓ | ✓ | ✓ |
| Basic IR | ✓ | ✓ | ✓ |
| CFG | Basic/Optional | ✓ | Extended |
| DFG | Optional | ✓ | Extended |
| Type Inference | Basic | Standard | Extended |
| Semantic Recovery | Basic | Standard | Extended |
| AST | ✓ | ✓ | ✓ |
| Source Generation | ✓ | ✓ | ✓ |
| Quality Report | Basic | Standard | Detailed |
| Resource Cost | Low | Medium | High |

Profile 是执行策略，不是引擎实现分支。各 Engine 应复用统一实现，通过配置调整分析范围和精度。

---

# 9. Pipeline Planning

## 9.01 Planning Pipeline

```mermaid
flowchart TD
    A[Task Configuration] --> B[Input Inspection]
    B --> C[Profile Selection]
    C --> D[Dependency Resolution]
    D --> E[Stage Selection]
    E --> F[Resource Estimation]
    F --> G[Scheduling Plan]
    G --> H[Pipeline Plan]
    H --> I[Plan Validation]
```

## 9.02 Pipeline Plan

```text
Pipeline Plan
├── Task ID
├── Profile
├── Stage Graph
├── Stage Order
├── Dependencies
├── Parallel Groups
├── Resource Allocation
├── Recovery Policy
├── Cache Plan
├── Expected Outputs
└── Plan Diagnostics
```

## 9.03 Planning Requirements

- Pipeline Plan 必须在执行前建立。
- Plan 必须可验证。
- Plan 必须可追踪。
- Plan 必须具有资源限制。
- Plan 必须支持 Stage Skip。
- Plan 必须支持 Conditional Stage。
- Plan 必须支持 Partial Execution。
- Plan 必须记录 Profile。
- Plan 必须记录配置快照。

---

# 10. Scheduling Architecture

## 10.01 Scheduler Responsibilities

Scheduler 负责：

- Stage Ready 判定。
- Dependency Completion 判定。
- Resource Availability 判定。
- Stage Dispatch。
- Stage Completion。
- Failure Propagation。
- Cancellation。
- Parallelism Control。

## 10.02 Scheduling Model

```mermaid
flowchart TD
    A[Pending Stages] --> B{Dependencies Ready?}
    B -->|No| C[Remain Pending]
    B -->|Yes| D{Resources Available?}
    D -->|No| E[Remain Ready]
    D -->|Yes| F[Dispatch]
    F --> G[Running]
    G --> H[Result Collection]
    H --> I{Success?}
    I -->|Yes| J[Completed]
    I -->|No| K[Recovery / Failure]
```

## 10.03 Parallel Execution

允许并行执行：

- 不同 Class 的 Class Parsing。
- 不同 Method 的 CFG Analysis。
- 不同 Method 的 DFG Analysis。
- 独立类型分析任务。
- 独立 Semantic Recovery Task。

并行必须遵循：

- Dependency Graph。
- Resource Budget。
- Thread Safety。
- Deterministic Result Aggregation。
- Cancellation Propagation。

## 10.04 Serial Execution

必须串行或受依赖约束的阶段：

- 同一 Class 的必要解析依赖。
- 同一 Method 的 Semantic Recovery 依赖。
- AST Transformation Pipeline。
- Import Planning 与最终 Rendering。
- Output Validation 与结果提交。

## 10.05 Scheduler Constraints

- 不允许无限并行。
- 不允许无限排队。
- 不允许无资源限制执行。
- 不允许 Stage 竞争破坏共享状态。
- 不允许以线程数量代替资源治理。
- 不允许将所有 Stage 强制串行。

---

# 11. Engine Coordination

## 11.01 Engine Contract

所有 Engine 应通过明确的 Input / Output Contract 与 Orchestrator 协作。

```text
Engine Execution
├── Engine ID
├── Engine Version
├── Input Contract
├── Execution Configuration
├── Resource Budget
├── Cancellation Token
├── Output Contract
├── Diagnostics
└── Metrics
```

## 11.02 Engine Result

```text
Engine Result
├── Status
├── Output
├── Diagnostics
├── Metrics
├── Resource Usage
├── Duration
├── Failure
└── Recovery
```

## 11.03 Engine Isolation

Engine 必须：

- 独立测试。
- 输入可验证。
- 输出可验证。
- 不直接依赖 UI。
- 不直接依赖 CLI。
- 不直接依赖 SQLite。
- 不直接依赖 Workspace。
- 不直接依赖 Agent。
- 不直接依赖网络。
- 不执行目标 Java 程序。

## 11.04 Engine Version

Engine Version 用于：

- Cache Validity。
- Reproducibility。
- Quality Comparison。
- Result Tracking。
- Report Metadata。

Engine 升级不得导致历史结果被错误视为当前版本结果。

---

# 12. Failure Isolation

## 12.01 Failure Categories

```mermaid
flowchart TD
    A[Failure] --> B[Input Failure]
    A --> C[Parse Failure]
    A --> D[Decode Failure]
    A --> E[Semantic Failure]
    A --> F[Analysis Failure]
    A --> G[Recovery Failure]
    A --> H[AST Failure]
    A --> I[Generation Failure]
    A --> J[Validation Failure]
    A --> K[Resource Failure]
    A --> L[Internal Failure]
```

## 12.02 Failure Classification

| Category | 示例 |
|---|---|
| Input | Artifact 不合法 |
| Parse | Class File 无法解析 |
| Decode | Instruction 无法解码 |
| Semantic | JVM Semantic Validation 失败 |
| Analysis | CFG / DFG 失败 |
| Recovery | Java Structure 恢复失败 |
| AST | AST Construction 失败 |
| Generation | Source Rendering 失败 |
| Validation | 输出验证失败 |
| Resource | 超时、内存、数量限制 |
| Internal | Engine 内部错误 |

## 12.03 Failure Scope

Failure Scope：

- Node。
- Instruction。
- Method。
- Class。
- Archive。
- Task。

默认采取最小失败范围原则。

## 12.04 Isolation Rules

| Failure Scope | 默认处理 |
|---|---|
| Instruction | 保留上下文，尝试局部恢复 |
| Basic Block | 降级 CFG / IR |
| Method | 保留 Class 其他 Method |
| Class | 保留 Archive 其他 Class |
| Archive Entry | 隔离单个 Entry |
| Task | 终止任务 |

## 12.05 Failure Propagation

Failure 必须明确：

- 是否影响依赖阶段。
- 是否允许继续。
- 是否可以恢复。
- 是否可以产生 Partial Result。
- 是否影响 Quality Score。

不得将所有失败一律转换为成功。

---

# 13. Recovery Strategy

## 13.01 Recovery Model

Recovery 由 Orchestrator 负责策略协调，具体恢复实现由 Engine 执行。

```mermaid
flowchart TD
    A[Stage Failure] --> B[Failure Classification]
    B --> C[Impact Analysis]
    C --> D{Recoverable?}
    D -->|Yes| E[Recovery Policy]
    E --> F[Retry]
    E --> G[Fallback]
    E --> H[Reduced Analysis]
    E --> I[Partial Output]
    D -->|No| J[Stage Failed]
    F --> K[Re-evaluation]
    G --> K
    H --> K
    I --> L[Partial Result]
```

## 13.02 Recovery Options

- Retry。
- Reduced Analysis。
- Fallback Model。
- Skip Optional Stage。
- Partial Recovery。
- Conservative Rendering。
- Unknown Node。
- Isolated Failure。
- Abort。

## 13.03 Retry Policy

Retry 只适用于：

- Temporary Internal Failure。
- 可恢复资源调度失败。
- 非确定性外部环境失败（若未来有相关组件）。

不适用于：

- Deterministic Parse Error。
- Malformed Class File。
- Unsupported Opcode。
- 固定语义冲突。
- 已明确违反资源限制的输入。

## 13.04 Recovery Constraints

- Recovery 必须记录。
- Recovery 不得伪装成完整成功。
- Recovery 不得静默删除行为。
- Recovery 不得违反 Resource Budget。
- Recovery Result 必须参与 Quality Assessment。
- Recovery 必须可以被用户查看。

---

# 14. Partial Result

## 14.01 定义

Partial Result 是 Task 在部分阶段失败、跳过或降级后仍然保留的有效分析结果。

## 14.02 Partial Result Structure

```text
Partial Result
├── Completed Stages
├── Partial Stages
├── Failed Stages
├── Skipped Stages
├── Available Artifacts
├── Recovered Classes
├── Recovered Methods
├── Generated Sources
├── Diagnostics
└── Quality Assessment
```

## 14.03 Partial Result Principles

- 保留有效结果。
- 失败范围明确。
- 不伪装完整性。
- 支持继续查看。
- 支持重新分析。
- 支持局部重试。
- 支持质量评估。

## 14.04 Partial Completion

例如，一个 Archive 包含 100 个 Class：

- 90 个成功完成源码恢复。
- 6 个仅完成字节码分析。
- 3 个 Semantic Recovery 部分完成。
- 1 个 Class 解析失败。

Task 可以返回 Partial Result，而不是丢弃全部 100 个结果。

---

# 15. Result Aggregation

## 15.01 Aggregator Responsibilities

Result Aggregator 负责：

- Stage Result 汇总。
- Artifact Result 汇总。
- Class Result 汇总。
- Method Result 汇总。
- Source Result 汇总。
- Diagnostics 汇总。
- Metrics 汇总。
- Quality Assessment 汇总。
- Manifest 生成。

## 15.02 Result Hierarchy

```mermaid
flowchart TD
    A[Decompilation Result] --> B[Archive Result]
    A --> C[Task Diagnostics]
    A --> D[Quality Report]
    B --> E[Class Result]
    E --> F[Method Result]
    E --> G[AST Result]
    E --> H[Source Result]
    E --> I[Class Diagnostics]
    F --> J[Method Analysis]
```

## 15.03 Result Model

```text
Decompilation Result
├── Task Metadata
├── Input Artifact
├── Pipeline Profile
├── Stage Results
├── Archive Results
│   ├── Class Results
│   │   ├── Parse Result
│   │   ├── Bytecode Result
│   │   ├── Analysis Result
│   │   ├── Recovery Result
│   │   ├── AST Result
│   │   ├── Source Result
│   │   └── Quality Metrics
├── Diagnostics
├── Resource Usage
├── Quality Assessment
├── Generation Manifest
└── Completion Status
```

## 15.04 Aggregation Constraints

- Result Aggregation 不得丢失 Stage Result。
- 不得覆盖原始 Diagnostics。
- Class Result 必须独立。
- Method Result 必须独立。
- Source Result 必须关联 AST。
- Quality Metrics 必须保留原始分项。
- Partial Result 必须明确。

---

# 16. Decompilation Quality Model

## 16.01 质量评价原则

Classveil 不应使用单一“反编译成功”状态描述输出质量。

质量评价必须从多个维度独立测量，区分：

1. Artifact Integrity。
2. Parsing Quality。
3. Bytecode Coverage。
4. JVM Semantic Quality。
5. Analysis Coverage。
6. Type Recovery Quality。
7. Semantic Recovery Quality。
8. AST Structural Quality。
9. Source Generation Quality。
10. Semantic Fidelity。

## 16.02 Quality Dimensions

```mermaid
flowchart TD
    A[Decompilation Quality] --> B[Input Integrity]
    A --> C[Parsing]
    A --> D[Bytecode]
    A --> E[JVM Semantics]
    A --> F[Control / Data Flow]
    A --> G[Type Recovery]
    A --> H[Semantic Recovery]
    A --> I[AST]
    A --> J[Source Generation]
    A --> K[Semantic Fidelity]
```

## 16.03 Quality Separation

| 维度 | 评估对象 |
|---|---|
| Input Integrity | 输入结构与完整性 |
| Parsing | Class File 解析 |
| Bytecode | Instruction 解码覆盖 |
| JVM Semantics | 指令语义一致性 |
| CFG | 控制流恢复 |
| DFG | 数据流分析 |
| Type | 类型恢复 |
| Semantic Recovery | Java 结构恢复 |
| AST | AST 合法性 |
| Source | 源码生成质量 |
| Fidelity | 语义保持情况 |

---

# 17. Quality Metrics

## 17.01 Metric Categories

### Coverage Metrics

- Class Coverage。
- Method Coverage。
- Instruction Coverage。
- CFG Coverage。
- DFG Coverage。
- Semantic Recovery Coverage。
- AST Coverage。
- Source Generation Coverage。

### Recovery Metrics

- Recovered Declaration Count。
- Recovered Statement Count。
- Recovered Expression Count。
- Unknown Node Count。
- Partial Node Count。
- Unsupported Feature Count。

### Validation Metrics

- Structural Validation Errors。
- Type Validation Warnings。
- AST Validation Errors。
- Source Validation Errors。
- Import Conflict Count。

### Resource Metrics

- CPU Time。
- Wall Clock Time。
- Peak Memory。
- Analysis Nodes。
- Instruction Count。
- Generated Source Size。

## 17.02 Metric Definition

所有 Metrics 必须明确：

- Metric Name。
- Metric Scope。
- Numerator。
- Denominator。
- Calculation。
- Validity。
- Confidence。
- Limitations。

## 17.03 Coverage Calculation

对于可计算的 Coverage：

\[
Coverage=\frac{Successful\ Items}{Total\ Eligible\ Items}
\]

例如：

\[
MethodCoverage=\frac{RecoveredMethods}{EligibleMethods}
\]

不适用于没有明确分母的场景。

## 17.04 Unknown Ratio

\[
UnknownRatio=\frac{UnknownNodes}{TotalNodes}
\]

必须按 Node Category 分别统计，避免表达式 Unknown 与声明 Unknown 混为一谈。

## 17.05 Partial Ratio

\[
PartialRatio=\frac{PartialNodes}{TotalNodes}
\]

## 17.06 Metrics Constraints

- Metrics 不得虚构。
- Metrics 必须提供统计范围。
- 不可计算的 Metric 应标记 N/A。
- 分母为 0 时不能输出错误比例。
- Coverage 不等于 Correctness。
- Unknown Ratio 不等于错误率。
- Metrics 不得替代 Diagnostics。

---

# 18. Semantic Fidelity Assessment

## 18.01 定义

Semantic Fidelity Assessment 用于评估生成源码是否尽可能保持原始 Java Class 的行为语义。

该评估与源码格式质量分离。

## 18.02 Fidelity Dimensions

| Dimension | 说明 |
|---|---|
| Control Flow Fidelity | 控制流保持 |
| Data Flow Fidelity | 数据依赖保持 |
| Invocation Fidelity | 调用目标及调用行为保持 |
| Type Fidelity | 类型语义保持 |
| Exception Fidelity | 异常行为保持 |
| State Fidelity | 状态变化保持 |
| Side Effect Fidelity | 副作用保持 |
| Evaluation Order Fidelity | 求值顺序保持 |

## 18.03 Evidence Sources

Fidelity 评估可以依据：

- Bytecode。
- JVM Semantic Model。
- IR。
- CFG。
- DFG。
- Type Inference。
- Semantic Recovery。
- AST。
- Source Mapping。
- Validation Result。

## 18.04 Fidelity Level

```text
Fidelity Assessment
├── F0 Unknown
├── F1 Low Evidence
├── F2 Partial Evidence
├── F3 Strong Evidence
└── F4 Verified Evidence
```

说明：

- F0：无法评价。
- F1：仅存在少量结构证据。
- F2：部分结构与行为证据一致。
- F3：主要语义证据一致。
- F4：通过独立验证获得较强证据。

F4 不应仅依赖内部 AST Validation。需要独立验证，例如可控的外部编译、语义测试或其他明确验证手段。

## 18.05 Fidelity Constraints

- 不得将可编译视为语义等价。
- 不得将 AST 合法视为行为正确。
- 不得将 CFG 相似视为完全一致。
- 不得将 Type Inference 成功视为语义正确。
- Fidelity Assessment 必须提供证据与限制。

---

# 19. Source Quality Assessment

## 19.01 质量维度

| Metric | 说明 |
|---|---|
| Syntax Compliance | Java Syntax 合法性 |
| Readability | 源码可读性 |
| Structure | Java Structure 恢复质量 |
| Naming | 名称质量 |
| Formatting | 格式一致性 |
| Completeness | 输出完整度 |
| Diagnostics | 不确定性表达 |
| Source Mapping | 映射完整度 |

## 19.02 Readability Metrics

可以采用：

- Nesting Depth。
- Method Length。
- Statement Density。
- Unknown Expression Density。
- Generated Name Ratio。
- Parentheses Density。
- Formatting Consistency。

## 19.03 Quality Constraints

- 可读性指标不能替代语义评价。
- Generated Name Ratio 不直接等于错误率。
- Nesting Depth 不能单独决定代码质量。
- Formatting Consistency 不能证明正确性。
- 评分模型必须可解释。

---

# 20. Quality Score

## 20.01 设计原则

Classveil 可以提供综合 Quality Score，但必须保留分项指标，避免将复杂反编译质量压缩成一个无法解释的数值。

## 20.02 Score Categories

| Score | 评估内容 |
|---|---|
| Analysis Score | 分析覆盖与完整度 |
| Recovery Score | Java 结构恢复质量 |
| AST Score | AST 结构质量 |
| Source Score | 源码输出质量 |
| Fidelity Score | 语义保持证据 |

## 20.03 Score Normalization

如果采用 0～100 评分：

\[
Score=100\times\sum_{i=1}^{n}w_i m_i
\]

其中：

- \(m_i\)：归一化指标。
- \(w_i\)：指标权重。
- \(\sum w_i=1\)。

权重必须由质量模型配置确定，并且允许版本化。

## 20.04 Score Limitations

- 不同 Class 类型可能不适合相同权重。
- 不同 Java 版本可能影响指标。
- 不同分析 Profile 可能影响可比较性。
- Unknown / Partial 不能被默认当作零错误。
- Score 必须附带解释。
- 不允许仅用 Score 排序而不显示分项指标。
- Score 不代表源码与原始程序百分之百等价。

## 20.05 Score Status

| Status | 说明 |
|---|---|
| Not Evaluated | 未评价 |
| Insufficient Evidence | 证据不足 |
| Evaluated | 已完成评价 |
| Evaluation Partial | 部分评价 |
| Evaluation Failed | 评价失败 |

---

# 21. Diagnostics Aggregation

## 21.01 Diagnostic Sources

- Archive Engine。
- Class File Engine。
- Bytecode Engine。
- JVM Semantic Engine。
- IR Engine。
- CFG Engine。
- DFG Engine。
- Type Inference Engine。
- Java Semantic Recovery。
- AST Engine。
- Source Generator。
- Validation。
- Resource Governance。

## 21.02 Diagnostic Model

```text
Decompilation Diagnostic
├── Diagnostic ID
├── Task ID
├── Stage ID
├── Class ID
├── Method ID
├── Node ID
├── Category
├── Severity
├── Message
├── Context
├── Origin
├── Recovery Action
└── Timestamp
```

## 21.03 Diagnostic Severity

- Info。
- Warning。
- Error。
- Critical。

## 21.04 Diagnostic Grouping

支持：

- By Task。
- By Stage。
- By Class。
- By Method。
- By Severity。
- By Category。
- By Recovery Action。

## 21.05 Diagnostic Constraints

- Diagnostic 不得静默丢失。
- Diagnostic 必须关联来源。
- 同类 Diagnostic 可聚合展示。
- 聚合不得丢失原始条目。
- 用户界面可以折叠重复信息。
- 原始 Diagnostic 必须可查询。

---

# 22. Resource Governance

## 22.01 定义

Resource Governance 负责限制反编译分析过程的资源使用，防止恶意、异常或过大 Artifact 导致资源耗尽。

## 22.02 Resource Dimensions

```mermaid
flowchart TD
    A[Resource Governance] --> B[CPU]
    A --> C[Memory]
    A --> D[Time]
    A --> E[Artifact Size]
    A --> F[Entry Count]
    A --> G[Class Count]
    A --> H[Instruction Count]
    A --> I[Node Count]
    A --> J[Output Size]
    A --> K[Recursion Depth]
```

## 22.03 Resource Budget

```text
Resource Budget
├── Max Input Size
├── Max Archive Entries
├── Max Class Count
├── Max Class Size
├── Max Method Count
├── Max Instruction Count
├── Max Analysis Nodes
├── Max AST Nodes
├── Max Recursion Depth
├── Max Memory
├── Max Execution Time
├── Max Generated Output Size
└── Max Parallel Tasks
```

## 22.04 Budget Scope

支持：

- Task Budget。
- Stage Budget。
- Class Budget。
- Method Budget。
- Archive Budget。

## 22.05 Resource Enforcement

- 资源限制必须在执行阶段生效。
- Stage 必须支持 Budget。
- 超限必须产生 Diagnostic。
- 超限可以触发 Partial Result。
- 超限可以触发 Cancellation。
- 不允许无界递归。
- 不允许无界内存增长。
- 不允许无限工作队列。
- 不允许恶意 Archive Entry 绕过限制。

## 22.06 Default Profile

资源限制必须配置化。

默认值应根据目标平台、可用资源、输入规模进行后续技术实现确定，本规范不固化具体内存、时间或文件大小数值。

---

# 23. Cancellation

## 23.01 Cancellation Model

```mermaid
flowchart TD
    A[Cancellation Request] --> B[Task Cancellation State]
    B --> C[Scheduler Stop Dispatch]
    C --> D[Running Stage Notification]
    D --> E[Engine Cooperative Cancellation]
    E --> F[Resource Release]
    F --> G[Partial Result Collection]
    G --> H[Cancelled Task Result]
```

## 23.02 Cancellation Requirements

- Task 必须支持取消。
- Scheduler 必须停止派发新任务。
- Running Stage 必须收到取消通知。
- Engine 必须尽可能协作取消。
- Resource 必须释放。
- 已完成结果必须保留。
- Cancellation 必须可诊断。
- Cancellation 不得被误标为 Failure。
- Cancellation 不得被误标为 Completed。

## 23.03 Cancellation Granularity

支持：

- Task。
- Archive。
- Class。
- Method。
- Stage。

## 23.04 Cancellation Boundary

Cancellation 必须在安全检查点执行。

不得为了响应取消而损坏：

- Shared State。
- AST Snapshot。
- Cache。
- Result Manifest。
- 已完成分析结果。

---

# 24. Incremental Analysis

## 24.01 定义

Incremental Analysis 根据输入变更、配置变更、依赖变化或 Engine Version 变化，重新执行受影响的分析阶段。

## 24.02 Invalidation Model

```mermaid
flowchart TD
    A[Change Detection] --> B{Change Type}
    B --> C[Input Artifact Change]
    B --> D[Configuration Change]
    B --> E[Engine Version Change]
    B --> F[Dependency Change]
    C --> G[Artifact Invalidation]
    D --> H[Stage Invalidation]
    E --> H
    F --> H
    G --> I[Rebuild Pipeline]
    H --> I
    I --> J[Incremental Execution]
    J --> K[Result Aggregation]
```

## 24.03 Invalidation Rules

| Change | 失效范围 |
|---|---|
| Class File Change | 对应 Class 全部分析 |
| Method Bytecode Change | 对应 Method 及依赖分析 |
| Type Inference Configuration | 类型推断及后续阶段 |
| Recovery Configuration | Semantic Recovery 及后续阶段 |
| Formatting Configuration | Source Generation |
| Import Policy | Compilation Unit Generation |
| Quality Policy | Quality Assessment |
| Engine Version | 受版本影响的阶段及其下游 |

## 24.04 Incremental Constraints

- Invalidation 必须有依据。
- Dependency Graph 必须参与计算。
- 不得复用不兼容的 Cache。
- 不得复用已失效结果。
- 结果必须记录使用的版本。
- 无法确定依赖影响时必须 Full Reanalysis。

---

# 25. Cache Strategy

## 25.01 Cache Goals

Cache 用于降低重复分析成本，不改变分析语义。

## 25.02 Cache Layers

```mermaid
flowchart TD
    A[Analysis Cache] --> B[Artifact Cache]
    A --> C[Class File Cache]
    A --> D[Bytecode Cache]
    A --> E[IR Cache]
    A --> F[CFG Cache]
    A --> G[DFG Cache]
    A --> H[Type Cache]
    A --> I[Recovery Cache]
    A --> J[AST Cache]
    A --> K[Source Cache]
    A --> L[Quality Cache]
```

## 25.03 Cache Key

Cache Key 应包括：

- Input Artifact Fingerprint。
- Class Fingerprint。
- Method Fingerprint。
- Engine Version。
- Stage Version。
- Relevant Configuration。
- Dependency Fingerprint。

## 25.04 Cache Validity

- Artifact 变化必须失效对应 Cache。
- Engine Version 变化必须按兼容策略失效。
- Configuration 变化必须影响对应 Stage。
- Dependency 变化必须传递 Invalidation。
- Cache 不得导致不一致结果。
- Cache 必须可清理。

## 25.05 Cache Policy

支持：

- Disabled。
- Session。
- Workspace。
- Persistent。

具体 Cache 存储由 Infrastructure Architecture 决定。

SQLite 可以保存 Cache Metadata；大型分析数据和 Artifact 不应默认全部存入 SQLite。

---

# 26. Decompilation Report

## 26.01 Report Purpose

Decompilation Report 用于描述一次反编译任务的执行过程、分析结果、质量、失败及资源使用情况。

## 26.02 Report Structure

```text
Decompilation Report
├── Task Summary
├── Input Artifact
├── Execution Configuration
├── Pipeline Summary
├── Stage Summary
├── Class Summary
├── Method Summary
├── Source Summary
├── Quality Assessment
├── Semantic Fidelity
├── Diagnostics
├── Recovery Summary
├── Resource Usage
├── Cache Summary
└── Output Manifest
```

## 26.03 Task Summary

包含：

- Task ID。
- Task Status。
- Start Time。
- End Time。
- Duration。
- Profile。
- Input Artifact。
- Completion Summary。

## 26.04 Pipeline Summary

包含：

- Stage Count。
- Completed Count。
- Partial Count。
- Failed Count。
- Skipped Count。
- Recovery Count。

## 26.05 Class Summary

包含：

- Total Classes。
- Parsed Classes。
- Recovered Classes。
- Generated Classes。
- Partial Classes。
- Failed Classes。

## 26.06 Method Summary

包含：

- Total Methods。
- Analyzed Methods。
- Recovered Methods。
- Partial Methods。
- Failed Methods。
- Unknown Methods。

## 26.07 Quality Summary

包含：

- Analysis Coverage。
- Semantic Recovery Coverage。
- AST Coverage。
- Source Generation Coverage。
- Unknown Ratio。
- Partial Ratio。
- Semantic Fidelity Assessment。
- Source Quality Metrics。

## 26.08 Report Formats

V1 支持：

- Structured Internal Result。
- Markdown Report。
- JSON Report。

HTML Report 可在后续 Presentation 层实现，不属于核心引擎强制输出格式。

---

# 27. Rust Module Architecture

```text
classveil-decompilation/
├── src/
│   ├── lib.rs
│   ├── task/
│   │   ├── mod.rs
│   │   ├── task.rs
│   │   ├── task_config.rs
│   │   ├── task_state.rs
│   │   └── task_lifecycle.rs
│   ├── pipeline/
│   │   ├── mod.rs
│   │   ├── pipeline.rs
│   │   ├── pipeline_plan.rs
│   │   ├── stage.rs
│   │   ├── dependency.rs
│   │   └── profile.rs
│   ├── planning/
│   │   ├── mod.rs
│   │   ├── planner.rs
│   │   ├── dependency_resolver.rs
│   │   └── resource_estimator.rs
│   ├── scheduler/
│   │   ├── mod.rs
│   │   ├── scheduler.rs
│   │   ├── dispatch.rs
│   │   ├── parallelism.rs
│   │   └── scheduling_policy.rs
│   ├── coordination/
│   │   ├── mod.rs
│   │   ├── engine_coordinator.rs
│   │   └── execution_context.rs
│   ├── execution/
│   │   ├── mod.rs
│   │   ├── stage_executor.rs
│   │   └── engine_contract.rs
│   ├── failure/
│   │   ├── mod.rs
│   │   ├── failure_classification.rs
│   │   ├── failure_scope.rs
│   │   └── propagation.rs
│   ├── recovery/
│   │   ├── mod.rs
│   │   ├── recovery_manager.rs
│   │   ├── recovery_policy.rs
│   │   └── fallback.rs
│   ├── result/
│   │   ├── mod.rs
│   │   ├── result_aggregator.rs
│   │   ├── decompilation_result.rs
│   │   ├── class_result.rs
│   │   ├── method_result.rs
│   │   └── partial_result.rs
│   ├── quality/
│   │   ├── mod.rs
│   │   ├── quality_evaluator.rs
│   │   ├── quality_model.rs
│   │   ├── quality_metrics.rs
│   │   ├── fidelity_assessment.rs
│   │   ├── source_quality.rs
│   │   └── quality_score.rs
│   ├── diagnostics/
│   │   ├── mod.rs
│   │   ├── aggregator.rs
│   │   ├── diagnostic.rs
│   │   └── diagnostic_group.rs
│   ├── resources/
│   │   ├── mod.rs
│   │   ├── resource_budget.rs
│   │   ├── resource_monitor.rs
│   │   └── enforcement.rs
│   ├── cancellation/
│   │   ├── mod.rs
│   │   ├── cancellation_token.rs
│   │   └── cancellation_manager.rs
│   ├── incremental/
│   │   ├── mod.rs
│   │   ├── invalidation.rs
│   │   ├── dependency_tracking.rs
│   │   └── incremental_executor.rs
│   ├── cache/
│   │   ├── mod.rs
│   │   ├── cache_policy.rs
│   │   ├── cache_key.rs
│   │   ├── cache_manager.rs
│   │   └── cache_invalidation.rs
│   ├── report/
│   │   ├── mod.rs
│   │   ├── report_model.rs
│   │   ├── markdown_report.rs
│   │   └── json_report.rs
│   └── tests/
```

---

# 28. Testing Strategy

## 28.01 Task Lifecycle Tests

- Created。
- Planned。
- Running。
- Completed。
- Partial。
- Failed。
- Cancelled。
- Invalid Transition。

## 28.02 Pipeline Planning Tests

- Basic Profile。
- Standard Profile。
- Deep Analysis Profile。
- Dependency Resolution。
- Optional Stage。
- Conditional Stage。
- Invalid Dependency。
- Circular Dependency。

## 28.03 Scheduling Tests

- Serial Execution。
- Parallel Execution。
- Resource Exhaustion。
- Stage Ordering。
- Dependency Blocking。
- Cancellation During Dispatch。

## 28.04 Failure Tests

- Parse Failure。
- Decode Failure。
- Semantic Failure。
- CFG Failure。
- DFG Failure。
- Type Failure。
- Recovery Failure。
- AST Failure。
- Generation Failure。
- Validation Failure。

## 28.05 Recovery Tests

- Retry。
- Fallback。
- Reduced Analysis。
- Partial Recovery。
- Skip Optional Stage。
- Recovery Failure。
- Recovery Diagnostics。

## 28.06 Partial Result Tests

- Partial Method。
- Partial Class。
- Partial Archive。
- Failed Class Isolation。
- Failed Method Isolation。
- Result Preservation。

## 28.07 Quality Tests

- Metric Calculation。
- Invalid Denominator。
- Unknown Ratio。
- Partial Ratio。
- Fidelity Assessment。
- Quality Score。
- Score Explainability。
- Profile Comparability。

## 28.08 Resource Tests

- Input Size。
- Archive Entry Count。
- Class Size。
- Method Count。
- Instruction Count。
- Node Count。
- Memory Budget。
- Time Budget。
- Output Budget。
- Recursion Limit。

## 28.09 Incremental Tests

- Class Changed。
- Method Changed。
- Configuration Changed。
- Engine Version Changed。
- Dependency Changed。
- Cache Hit。
- Cache Invalidated。
- Full Reanalysis。

## 28.10 Report Tests

- Complete Task。
- Partial Task。
- Failed Task。
- Cancelled Task。
- Diagnostics。
- Quality Metrics。
- Resource Usage。
- Cache Summary。

---

# 29. Architecture Decision Records

| ADR | 决策 | 状态 |
|---|---|---|
| ORC-ADR-001 | 统一 Decompilation Orchestrator | Accepted |
| ORC-ADR-002 | Engine 与 Orchestrator 分离 | Accepted |
| ORC-ADR-003 | Pipeline 使用显式 Dependency Graph | Accepted |
| ORC-ADR-004 | Task Lifecycle 独立管理 | Accepted |
| ORC-ADR-005 | Stage Lifecycle 独立管理 | Accepted |
| ORC-ADR-006 | Pipeline Profile 配置化 | Accepted |
| ORC-ADR-007 | 支持受控并行调度 | Accepted |
| ORC-ADR-008 | Failure Isolation | Accepted |
| ORC-ADR-009 | Recovery Policy 独立管理 | Accepted |
| ORC-ADR-010 | Partial Result 正式支持 | Accepted |
| ORC-ADR-011 | Result Aggregation 独立 | Accepted |
| ORC-ADR-012 | Quality Metrics 独立 | Accepted |
| ORC-ADR-013 | Semantic Fidelity 与 Source Quality 分离 | Accepted |
| ORC-ADR-014 | Quality Score 可解释 | Accepted |
| ORC-ADR-015 | Diagnostics 统一汇总 | Accepted |
| ORC-ADR-016 | Resource Governance | Accepted |
| ORC-ADR-017 | Cooperative Cancellation | Accepted |
| ORC-ADR-018 | Incremental Analysis | Accepted |
| ORC-ADR-019 | Cache Versioning 与 Invalidation | Accepted |
| ORC-ADR-020 | Decompilation Report | Accepted |
| ORC-ADR-021 | Deterministic Result Aggregation | Accepted |
| ORC-ADR-022 | Offline-First Execution | Accepted |
| ORC-ADR-023 | No External Decompiler Runtime Dependency | Accepted |
| ORC-ADR-024 | No Target Program Execution | Accepted |

---

# 30. Acceptance Criteria

- [x] Decompilation Orchestrator 定位明确。
- [x] Task Model 明确。
- [x] Task Lifecycle 明确。
- [x] Pipeline Stage 明确。
- [x] Pipeline Dependency 明确。
- [x] Pipeline Profile 明确。
- [x] Pipeline Planning 明确。
- [x] Scheduler 明确。
- [x] Engine Coordination 明确。
- [x] Failure Isolation 明确。
- [x] Recovery Strategy 明确。
- [x] Partial Result 明确。
- [x] Result Aggregation 明确。
- [x] Quality Model 明确。
- [x] Quality Metrics 明确。
- [x] Semantic Fidelity 明确。
- [x] Source Quality 明确。
- [x] Quality Score 明确。
- [x] Diagnostics Aggregation 明确。
- [x] Resource Governance 明确。
- [x] Cancellation 明确。
- [x] Incremental Analysis 明确。
- [x] Cache Strategy 明确。
- [x] Decompilation Report 明确。
- [x] Rust Module Architecture 明确。
- [x] Testing Strategy 明确。
- [x] Architecture Decisions 明确。

---

# 31. JRX-CORE 系列总结

JRX-CORE 系列完成 Classveil 自研 Java 反编译引擎的核心架构定义。

核心引擎由以下能力组成：

| Engine | 核心职责 |
|---|---|
| Archive Engine | Archive / JAR 处理 |
| Class File Engine | Class 文件解析 |
| Bytecode Engine | 字节码解码与指令模型 |
| JVM Semantic Engine | JVM 指令语义分析 |
| IR Engine | 中间表示 |
| CFG Engine | 控制流分析 |
| DFG Engine | 数据流分析 |
| Type Inference Engine | 类型推断 |
| Java Semantic Recovery | Java 语义恢复 |
| Java AST Engine | Java 语言结构建模 |
| Source Generator | Java 源码生成 |
| Decompilation Orchestrator | 全流程协调与质量评估 |

核心原则：

1. Engine 独立于 UI、CLI、Agent。
2. 所有分析均为静态分析。
3. 不执行目标 Java 程序。
4. 不依赖安装 JDK/JVM。
5. 不依赖第三方反编译器 Runtime。
6. 不集成 LLM 至核心 Engine。
7. 支持 Partial Result。
8. 支持 Failure Isolation。
9. 支持 Resource Governance。
10. 支持 Quality Assessment。
11. 支持 Deterministic Analysis。
12. 支持 Offline-First。

---

# 32. 下一阶段规划

JRX-CORE 系列完成后，核心引擎规范不再继续拆分扩展。

下一阶段进入 **Classveil 技术架构与工程实现设计**，将现有 12 篇 CORE 规范转化为实际可执行的工程体系。

建议下一系列：

## JRX-TECH《技术架构与工程实现系列》

规划内容：

1. 技术架构总体设计。
2. Rust Workspace 总体结构。
3. Crate 边界与依赖治理。
4. Core Engine API。
5. Engine Contract 与数据交换。
6. Application Services。
7. Task Runtime。
8. Pipeline Execution Runtime。
9. Resource & Cancellation Runtime。
10. Cache & Persistence Architecture。
11. SQLite 数据架构。
12. Artifact Storage Architecture。
13. Desktop Architecture（egui/eframe）。
14. CLI Architecture（clap）。
15. Agent Skill Integration。
16. Logging & Diagnostics。
17. Testing Architecture。
18. Packaging & Distribution。
19. Cross-platform Architecture。
20. Engineering Roadmap & Milestones。

以上规划为下一阶段的工程落地范围，进入技术设计后应以整体工程闭环为目标，避免继续产生重复的核心 Engine 规范。

