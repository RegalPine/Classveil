# JRX-CORE-007《数据流分析架构规范》

| 属性 | 内容 |
|---|---|
| 规范编号 | JRX-CORE-007 |
| 规范名称 | 数据流分析架构规范 |
| 产品 | Classveil |
| 规范系列 | JRX-CORE |
| 版本 | V1.0 |
| 状态 | 正式设计规范 |
| 技术语言 | Rust |
| 前置规范 | JRX-CORE-001 ～ JRX-CORE-006 |

---

# 1. 规范目的

建立 Classveil Data Flow Analysis Engine（数据流分析引擎），统一程序值、定义、使用、传播、合并、生命周期及依赖关系的分析机制。

数据流分析是 Classveil 从字节码语义理解向程序语义恢复发展的核心能力之一。

本规范定义：

- Data Flow Analysis Engine 定位。
- Data Flow Graph（DFG）。
- Value Definition 与 Value Use。
- Def-Use Chain。
- Use-Def Chain。
- Reaching Definitions。
- Live Variable Analysis。
- Dead Value / Dead Code Analysis。
- Forward Analysis。
- Backward Analysis。
- Data Flow Lattice。
- Fixed-Point Solver。
- Inter-Block Data Flow。
- Value Provenance。
- 数据依赖关系。
- 分析结果及缓存机制。
- 与 CFG、SSA、Type Inference、Semantic Recovery 的协作契约。

---

# 2. 设计目标

## 2.1 核心目标

| 目标 | 说明 |
|---|---|
| Value Tracking | 追踪程序值 |
| Def-Use | 建立定义与使用关系 |
| Use-Def | 从使用位置追溯定义 |
| DFG Construction | 构建数据依赖图 |
| Reaching Definitions | 识别可能到达的定义 |
| Live Variables | 识别变量生命周期及活跃状态 |
| Data Propagation | 支持数据传播 |
| Forward Analysis | 支持前向数据流分析 |
| Backward Analysis | 支持反向数据流分析 |
| Fixed-Point Solver | 支持迭代收敛 |
| Provenance | 保留值来源 |
| Dependency Analysis | 建立数据依赖 |
| Incremental Analysis | 支持局部重新分析 |

## 2.2 非目标

本引擎不直接负责：

- 目标程序执行。
- JVM Runtime 模拟。
- 完整 Java 变量命名恢复。
- Java AST 构建。
- Java 源码生成。
- 完整跨方法数据流分析。
- 完整对象别名分析。
- 全局程序污点分析。
- 安全漏洞规则体系。

上述能力可基于本规范的数据流基础进一步构建，但不得未经设计直接扩大 Data Flow Analysis Engine 的边界。

---

# 3. 数据流分析引擎定位

## 3.1 核心架构关系

```mermaid
flowchart TD
    A[Bytecode Model] --> B[JVM Semantic Model]
    B --> C[IR Engine]
    C --> D[CFG Engine]
    C --> E[Data Flow Analysis]
    D --> E
    E --> F[Type Inference]
    E --> G[Java Semantic Recovery]
    F --> G
    G --> H[Java AST]
```

## 3.2 输入

- Method IR。
- L0 IR Operations。
- L1 Control Flow IR。
- L2 SSA IR。
- CFG。
- Basic Block。
- Edge。
- Value。
- Operation。
- Type Constraints。
- Semantic Effects。
- Source Origin。

## 3.3 输出

- DFG。
- Def-Use Relations。
- Use-Def Relations。
- Reaching Definitions。
- Live Variables。
- Data Flow Facts。
- Value Provenance。
- Dependency Relations。
- Analysis Diagnostics。
- Analysis Status。

## 3.4 引擎边界

Data Flow Analysis Engine 不依赖：

- Presentation Layer。
- CLI。
- Agent Skill。
- SQLite。
- Workspace。
- 文件系统。
- 网络。
- JDK。
- JVM Runtime。
- 外部反编译器。

所有分析必须通过 IR、CFG、Analysis Context 及内部接口完成。

---

# 4. 数据流分析总体架构

## 4.1 模块组成

| 模块 | 职责 |
|---|---|
| Data Flow Graph | 建立数据依赖图 |
| Value Flow Analyzer | 分析 Value 传播 |
| Def-Use Analyzer | 建立 Definition / Use 关系 |
| Use-Def Analyzer | 建立 Use 到 Definition 反向关系 |
| Reaching Definitions | 计算可到达定义集合 |
| Live Variable Analyzer | 计算变量活跃集合 |
| Data Flow Solver | 通用数据流求解器 |
| Lattice Engine | 管理分析状态及合并 |
| Provenance Analyzer | 追踪值来源 |
| Dependency Analyzer | 分析依赖关系 |
| Dead Value Analyzer | 识别无效值 |
| Dead Code Analyzer | 识别可删除候选代码 |
| Incremental Analyzer | 管理局部重新分析 |
| Validator | 验证数据流结果 |
| Diagnostics | 生成结构化诊断 |

## 4.2 分析流水线

```mermaid
flowchart TD
    A[IR + CFG] --> B[Value Collection]
    B --> C[Definition / Use Extraction]
    C --> D[Def-Use Construction]
    D --> E[DFG Construction]
    E --> F[Data Flow Facts]
    F --> G[Forward / Backward Analysis]
    G --> H[Fixed-Point Solver]
    H --> I[Analysis Result]
    I --> J[Provenance]
    I --> K[Dead Value Detection]
    I --> L[Type Inference]
    I --> M[Semantic Recovery]
```

各分析阶段应保持可独立运行、验证及缓存。

---

# 5. 数据流基础概念

## 5.1 Definition

Definition（定义）表示程序中产生、写入或重新绑定一个数据值的位置。

Definition 来源包括：

- Method Parameter。
- Constant。
- Arithmetic Operation。
- Conversion。
- Field Read。
- Method Invocation Result。
- Array Read。
- Object Allocation。
- Phi Node。
- Exception Value。
- Local Variable Assignment。
- Unknown Operation。

## 5.2 Use

Use（使用）表示程序读取、消费或引用一个已有 Value 的位置。

Use 来源包括：

- Arithmetic Operand。
- Condition Operand。
- Return Operand。
- Method Argument。
- Field Receiver。
- Field Value。
- Array Index。
- Array Receiver。
- Branch Condition。
- Switch Selector。
- Throw Operand。
- Assignment Source。

## 5.3 Definition 与 Use

```mermaid
flowchart LR
    A[Definition] --> B[Value]
    B --> C[Use 1]
    B --> D[Use 2]
    B --> E[Use 3]
```

一个 Definition 可以产生多个 Use。

一个 Operation 可以同时：

- 使用多个 Value。
- 产生多个 Value。
- 具有副作用。
- 影响多个数据关系。

## 5.4 Value Identity

数据流分析必须基于 IR Value Identity，而不是 Java 变量名称或 Slot Index。

原因：

- 同一个 Local Slot 可被不同定义复用。
- 一个变量可存在多个 SSA Definition。
- 一个 Value 可跨多个 Basic Block 使用。
- Phi 会合并多个数据来源。
- Java 变量名称可能不存在或不可靠。

---

# 6. Data Flow Graph（DFG）

## 6.1 定义

Data Flow Graph 表示程序中 Value 与 Operation 之间的数据依赖关系。

定义：

\[
DFG=(V,O,D)
\]

其中：

- \(V\)：Value 集合。
- \(O\)：Operation 集合。
- \(D\)：Data Dependency 集合。

DFG 不替代 CFG。

CFG 描述控制路径，DFG 描述值依赖路径。

## 6.2 DFG 结构

```mermaid
flowchart TD
    A[Value a] --> C[Add Operation]
    B[Value b] --> C
    C --> D[Value c]
    D --> E[Multiply Operation]
    F[Value x] --> E
    E --> G[Value result]
```

## 6.3 DFG Node 类型

| Node | 说明 |
|---|---|
| Value Node | 数据值 |
| Operation Node | 数据计算 |
| Parameter Node | 方法参数 |
| Constant Node | 常量 |
| Phi Node | 多路径值合并 |
| Field Node | 字段语义 |
| Invocation Node | 方法调用 |
| Exception Node | 异常值 |
| Unknown Node | 未知数据 |

## 6.4 DFG Edge 类型

| Edge | 说明 |
|---|---|
| Operand Dependency | 操作数依赖 |
| Definition | 定义关系 |
| Use | 使用关系 |
| Phi Input | 合并输入 |
| Memory Dependency | 内存相关依赖 |
| Invocation Argument | 调用参数 |
| Return Dependency | 返回依赖 |
| Exception Dependency | 异常相关依赖 |
| Unknown Dependency | 未知依赖 |

## 6.5 DFG 构建约束

- Value ID 必须唯一。
- Operation ID 必须唯一。
- Edge 必须具有明确来源及目标。
- 多个依赖必须保留。
- Unknown Dependency 不得丢弃。
- DFG 不得伪造缺失的 Definition。
- DFG 必须支持回溯至原始字节码位置。

---

# 7. Definition Model

## 7.1 Definition 类型

```text
Definition
├── Parameter Definition
├── Constant Definition
├── Operation Definition
├── Local Definition
├── Field Definition
├── Invocation Definition
├── Allocation Definition
├── Phi Definition
├── Exception Definition
└── Unknown Definition
```

## 7.2 Definition Identity

每个 Definition 必须具有唯一身份。

Definition ID 与 Value ID 不应混为一体。

一个 Definition 可以产生一个或多个 Value，具体由 Operation 语义决定。

## 7.3 Definition Metadata

```text
Definition
├── Definition ID
├── Value ID
├── Operation ID
├── Block ID
├── Instruction Offset
├── Definition Kind
├── Type
├── Origin
└── Confidence
```

## 7.4 Local Definition

Local Definition 表达局部变量 Slot 的写入事实。

必须记录：

- Local Slot。
- Written Value。
- Write Operation。
- Bytecode Offset。
- Frame State。
- 类型状态。

Local Definition 不直接等同于最终恢复出的 Java Variable。

## 7.5 Memory Definition

Field Write、Array Write 及其他内存操作必须建立 Memory Definition 或 Memory Effect。

内存定义不能简单使用 Local SSA Value 模型替代。

由于对象别名及内存位置可能不确定，内存数据流需要支持：

- Known Location。
- Abstract Location。
- Unknown Location。
- Potential Alias。
- Memory Effect。

---

# 8. Use Model

## 8.1 Use 类型

```text
Use
├── Arithmetic Use
├── Comparison Use
├── Branch Use
├── Return Use
├── Invocation Argument Use
├── Receiver Use
├── Field Use
├── Array Use
├── Store Use
├── Throw Use
├── Phi Use
└── Unknown Use
```

## 8.2 Use Metadata

```text
Use
├── Use ID
├── Value ID
├── Operation ID
├── Block ID
├── Instruction Offset
├── Operand Index
├── Use Kind
└── Origin
```

## 8.3 Use Constraints

- Use 必须引用合法 Value。
- Operand Index 必须与 Operation 结构匹配。
- Use 必须保留指令位置。
- Use 必须区分直接与间接依赖。
- Phi Use 必须关联前驱路径。
- Unknown Use 必须明确标记。

---

# 9. Def-Use Chain

## 9.1 定义

Def-Use Chain 描述一个 Definition 所产生的 Value 被哪些程序位置使用。

## 9.2 结构

```text
Definition
└── Value
    ├── Use A
    ├── Use B
    ├── Use C
    └── Use D
```

## 9.3 Def-Use 关系

对于 Definition \(d\)，定义：

\[
DU(d)=\{u\mid u\ uses\ value(d)\}
\]

表示由 Definition \(d\) 产生的 Value 对应的 Use 集合。

## 9.4 应用场景

- Value Tracking。
- Variable Recovery。
- Dead Value Detection。
- Data Dependency Analysis。
- Expression Recovery。
- Type Propagation。
- Program Slicing。
- Source Recovery。

## 9.5 Def-Use 构建

```mermaid
flowchart TD
    A[IR Operation] --> B[Extract Definitions]
    A --> C[Extract Uses]
    B --> D[Definition Index]
    C --> E[Use Index]
    D --> F[Value Mapping]
    E --> F
    F --> G[Def-Use Chain]
    G --> H[Validation]
```

---

# 10. Use-Def Chain

## 10.1 定义

Use-Def Chain 描述一个 Use 可能依赖哪些 Definition。

在 SSA IR 中，一个 Value 通常具有唯一 Definition，因此 Use-Def 关系相对明确。

在非 SSA IR 中，一个 Use 可能对应多个到达该位置的 Definition。

## 10.2 Use-Def Relation

\[
UD(u)=\{d\mid d\ may\ reach\ u\}
\]

## 10.3 应用场景

- 变量来源追踪。
- 数据流传播。
- Reaching Definitions。
- Expression Recovery。
- Program Slicing。
- Dependency Analysis。

## 10.4 Use-Def 约束

- Use-Def 不得假定唯一 Definition。
- 多 Definition 必须保留。
- 未确定 Definition 必须表达 Unknown。
- CFG 不完整时，Use-Def 结果必须标记 Incomplete。

---

# 11. Reaching Definitions Analysis

## 11.1 定义

Reaching Definitions 用于确定某个程序位置可能受到哪些 Definition 影响。

某 Definition 如果存在一条从 Definition 到目标位置的路径，且该路径上没有被相同变量的其他 Definition 覆盖，则该 Definition 可能到达目标位置。

## 11.2 应用场景

- 变量来源分析。
- Local Variable Recovery。
- 数据流追踪。
- 赋值关系分析。
- Dead Assignment Detection。
- SSA 构建辅助。
- Program Slicing。

## 11.3 基础模型

对于每个 Basic Block \(B\)，定义：

- \(IN[B]\)：进入 Block 时的 Reaching Definitions。
- \(OUT[B]\)：离开 Block 时的 Reaching Definitions。
- \(GEN[B]\)：Block 内生成的 Definition。
- \(KILL[B]\)：Block 内被覆盖的 Definition。

## 11.4 Transfer Equation

\[
OUT[B]=GEN[B]\cup(IN[B]-KILL[B])
\]

## 11.5 Merge Equation

\[
IN[B]=\bigcup_{P\in Pred(B)}OUT[P]
\]

以上公式描述基础 Reaching Definitions 模型。

对于不同变量、不同内存位置或不同分析域，GEN/KILL 必须按照对应分析规则构建。

## 11.6 算法流程

```mermaid
flowchart TD
    A[CFG] --> B[Collect Definitions]
    B --> C[Compute GEN / KILL]
    C --> D[Initialize IN / OUT]
    D --> E[Worklist]
    E --> F[Transfer Block]
    F --> G[Merge Successor State]
    G --> H{Changed?}
    H -->|Yes| E
    H -->|No| I[Converged]
```

## 11.7 Reaching Definitions 约束

- Definition 必须具有唯一身份。
- KILL 只能基于确定的覆盖关系或分析规则。
- Unknown Memory Location 不得产生不可靠的精确 KILL。
- Exception Edge 必须按分析配置参与。
- 分析结果必须支持逐 Block 查询。
- 必须支持迭代收敛。

---

# 12. Live Variable Analysis

## 12.1 定义

Live Variable Analysis 用于确定某个数据值在程序位置是否可能在未来被使用。

一个变量或值如果存在路径使其在被覆盖之前被读取，则在当前位置可能是 Live。

## 12.2 应用场景

- Dead Assignment Detection。
- Dead Value Detection。
- Variable Recovery。
- Local Variable 生命周期分析。
- Program Slicing。
- 代码质量分析。

## 12.3 基础模型

对于 Basic Block \(B\)：

- \(LIVE_{IN}[B]\)：进入 Block 时活跃的变量。
- \(LIVE_{OUT}[B]\)：离开 Block 时活跃的变量。
- \(USE[B]\)：Block 中在定义前被使用的变量。
- \(DEF[B]\)：Block 中被定义的变量。

## 12.4 Transfer Equation

\[
LIVE_{IN}[B]=USE[B]\cup(LIVE_{OUT}[B]-DEF[B])
\]

## 12.5 Merge Equation

\[
LIVE_{OUT}[B]=\bigcup_{S\in Succ(B)}LIVE_{IN}[S]
\]

## 12.6 分析方向

Live Variable Analysis 是 Backward Analysis。

从方法出口开始，向前驱 Block 传播活跃状态，直到收敛。

## 12.7 Live Variable 约束

- 必须区分变量与 SSA Value。
- Live 状态必须关联分析对象。
- 未解析变量不得静默丢弃。
- Exception Exit 必须根据分析策略处理。
- Unknown Control Flow 必须影响分析可靠性。
- Live 不等同于最终源码中的变量声明范围。

---

# 13. Dead Value 与 Dead Code Analysis

## 13.1 Dead Value

Dead Value 表示某个计算结果不存在有效的可观察使用，或其使用已被证明无效。

## 13.2 Dead Value 分类

| 类型 | 说明 |
|---|---|
| Unused Value | 没有任何 Use |
| Unreachable Value | 仅在不可达路径使用 |
| Redundant Value | 可被其他 Value 替代 |
| Overwritten Value | 被后续 Definition 覆盖 |
| Unknown | 无法确定有效使用情况 |

## 13.3 Dead Code

Dead Code 表示程序操作或代码区域在分析条件下不存在有效作用，或不可能执行。

Dead Code 分析必须区分：

- Unreachable Code。
- Dead Assignment。
- Dead Pure Operation。
- Redundant Computation。
- Potentially Dead Code。
- Unknown。

## 13.4 安全判断

以下情况不能仅因 Value 没有普通 Use 就判定为 Dead：

- Field Write。
- Array Write。
- Method Invocation。
- Object Allocation 可能产生可观察行为。
- Monitor Operation。
- Exception Effect。
- Unknown Operation。

## 13.5 Dead Code 判定原则

```text
Dead Code Candidate
=
Unreachable
OR
Unused Result + Pure Operation + No Observable Effect
```

以上只是候选判定原则。

最终删除资格还必须考虑：

- 异常语义。
- 副作用。
- 控制流影响。
- 目标语言语义。
- 分析完整性。

Classveil 默认执行 Dead Code Analysis，而不是直接修改或删除原始字节码。

---

# 14. Forward Data Flow Analysis

## 14.1 定义

Forward Analysis 从程序入口向后继传播数据流事实。

## 14.2 典型分析

- Reaching Definitions。
- Constant Propagation。
- Type Propagation。
- Value Propagation。
- Available Expressions。
- Initialization Analysis。

## 14.3 Forward Framework

```text
Forward Analysis
├── Entry State
├── Block Transfer Function
├── Successor Merge
├── State Comparison
└── Fixed-Point Solver
```

## 14.4 Transfer

\[
OUT[B]=F_B(IN[B])
\]

## 14.5 Merge

\[
IN[B]=Merge(OUT[P_1],OUT[P_2],...,OUT[P_n])
\]

## 14.6 约束

- Merge 必须符合分析域定义。
- Transfer 必须具有确定的语义契约。
- State 必须能够比较变化。
- Worklist 必须支持重复访问。
- 必须设置资源限制。
- 不得假定单次遍历即可完成所有分析。

---

# 15. Backward Data Flow Analysis

## 15.1 定义

Backward Analysis 从程序出口向前驱传播数据流事实。

## 15.2 典型分析

- Live Variables。
- Live Values。
- Backward Program Slicing。
- Demand Analysis。
- Usage Analysis。
- Return Dependency。

## 15.3 Backward Framework

```text
Backward Analysis
├── Exit State
├── Block Transfer Function
├── Predecessor Merge
├── State Comparison
└── Fixed-Point Solver
```

## 15.4 Transfer

\[
IN[B]=F_B(OUT[B])
\]

## 15.5 Merge

\[
OUT[B]=Merge(IN[S_1],IN[S_2],...,IN[S_n])
\]

其中 \(S_i\) 为 Block 的后继。

## 15.6 约束

- Exit State 必须明确。
- 多出口必须支持统一分析策略。
- Exceptional Exit 可以作为独立出口。
- Transfer Function 必须遵循对应分析规则。
- CFG 变更必须触发相关结果失效。

---

# 16. Data Flow Lattice

## 16.1 定义

Data Flow Lattice 用于表达数据流分析状态及其合并关系。

不同分析使用不同的数据域，但共享统一的 Lattice Framework。

## 16.2 Lattice 基础结构

```text
Data Flow Lattice
├── Domain
├── Bottom
├── Top
├── Partial States
├── Join
├── Meet
├── Ordering
└── Convergence
```

## 16.3 常见状态

| 状态 | 说明 |
|---|---|
| Bottom | 尚未产生信息或不可达初始状态 |
| Known | 确定事实 |
| Partial | 部分事实 |
| Unknown | 不确定 |
| Conflict | 冲突事实 |
| Top | 分析域中的最大抽象状态 |

Bottom 与 Unknown 必须区分。

- Bottom 表示分析尚未到达或尚未产生事实。
- Unknown 表示已到达，但无法确定具体信息。

## 16.4 Join

Join 用于合并不同路径的分析状态。

\[
A\sqcup B
\]

Join 必须满足对应分析域所要求的数学性质。

## 16.5 Meet

Meet 用于反向分析或特定约束交集场景。

\[
A\sqcap B
\]

不是所有分析都必须使用 Meet。

## 16.6 Lattice 实现约束

- Domain 必须显式定义。
- Join 必须具有明确语义。
- State Comparison 必须可执行。
- Unknown 不应被误认为 Bottom。
- Conflict 不应被静默覆盖。
- 分析必须具备收敛策略。

---

# 17. Fixed-Point Solver

## 17.1 定义

Fixed-Point Solver 是统一数据流分析的计算基础。

当一个 Block 的输出变化影响其他 Block 时，相关 Block 必须重新计算，直到整个分析状态稳定。

## 17.2 收敛定义

当所有 Block 的数据流状态满足：

\[
F(S)=S
\]

则分析达到 Fixed Point。

## 17.3 Worklist Algorithm

```mermaid
flowchart TD
    A[Initialize Analysis State] --> B[Initialize Worklist]
    B --> C[Pop Block]
    C --> D[Compute Transfer]
    D --> E[Merge State]
    E --> F{State Changed?}
    F -->|Yes| G[Enqueue Dependent Blocks]
    G --> B
    F -->|No| H{Worklist Empty?}
    H -->|No| B
    H -->|Yes| I[Fixed Point]
```

## 17.4 Solver Responsibilities

- Worklist 管理。
- Block 调度。
- Transfer 执行。
- Merge 执行。
- State Change Detection。
- Dependency Scheduling。
- Convergence Detection。
- Cancellation。
- Resource Budget。
- Diagnostic。
- Partial Result。

## 17.5 Worklist 策略

初期使用简单 Worklist。

后续可根据性能选择：

- FIFO。
- LIFO。
- Reverse Postorder。
- Priority Worklist。
- Loop-aware Scheduling。

Worklist 调度优化不得改变分析语义。

## 17.6 收敛约束

- 迭代必须受预算控制。
- 允许分析取消。
- 允许部分结果。
- 不得假定所有分析均有限次收敛。
- 非有限或异常分析域必须提供限制策略。
- 达到预算时必须返回 Incomplete 状态。

---

# 18. Inter-Block Data Flow

## 18.1 定义

Inter-Block Data Flow 表示数据流事实在 Basic Block 之间传播。

## 18.2 传播关系

```mermaid
flowchart TD
    A[Block A] --> B[Block B]
    A --> C[Block C]
    B --> D[Block D]
    C --> D
    D --> E[Block E]
```

Block D 的输入状态由 B 与 C 的输出状态合并。

## 18.3 Block State

```text
Block Data Flow State
├── Block ID
├── IN State
├── OUT State
├── Transfer Result
├── Predecessor States
├── Successor States
└── Convergence Status
```

## 18.4 Edge-Sensitive Analysis

部分数据流分析需要针对不同 Edge 建立不同状态。

例如：

- True Branch。
- False Branch。
- Switch Case。
- Exception Edge。

因此分析框架必须支持 Edge-Sensitive Transfer，而不能仅使用 Block Output State。

## 18.5 Path Sensitivity

Classveil 初期以 Path-Insensitive Analysis 为默认。

可支持有限的 Edge-Sensitive Analysis。

暂不实施无限制 Path-Sensitive Analysis，避免路径数量指数增长。

---

# 19. Value Provenance

## 19.1 定义

Value Provenance 表示某个值来自哪些数据源、操作、赋值及程序路径。

## 19.2 Provenance 结构

```text
Value Provenance
├── Target Value
├── Origin Sources
├── Intermediate Operations
├── Definition Chain
├── Dependency Chain
├── Control Context
├── Path Conditions
├── Confidence
└── Completeness
```

## 19.3 来源类型

- Parameter。
- Constant。
- Field。
- Method Call。
- Allocation。
- Array。
- Arithmetic。
- Conversion。
- Phi。
- Exception。
- Unknown。

## 19.4 Provenance Graph

```mermaid
flowchart TD
    A[Method Parameter] --> C[Arithmetic Operation]
    B[Constant] --> C
    C --> D[Intermediate Value]
    D --> E[Method Invocation]
    E --> F[Result Value]
```

## 19.5 Provenance 查询

必须支持：

- Value → Origins。
- Value → Definitions。
- Value → Uses。
- Value → Dependency Chain。
- Value → Bytecode Offsets。
- Value → Operations。
- Value → Related Blocks。
- Value → Related Conditions。

## 19.6 Provenance 限制

- 不得无限展开循环依赖。
- 必须支持去重。
- 必须支持截断。
- 必须支持循环标记。
- 必须支持 Unknown Source。
- 必须保留路径关联。
- 必须支持多源值。

---

# 20. Data Dependency Classification

## 20.1 依赖类型

| 依赖 | 说明 |
|---|---|
| Direct Data Dependency | 直接数据依赖 |
| Transitive Data Dependency | 传递数据依赖 |
| Control Dependency | 控制依赖 |
| Memory Dependency | 内存依赖 |
| Invocation Dependency | 调用依赖 |
| Exception Dependency | 异常依赖 |
| Unknown Dependency | 未知依赖 |

## 20.2 Direct Dependency

当 Operation 使用另一个 Operation 的 Value 时，建立直接数据依赖。

## 20.3 Transitive Dependency

通过多个 Operation 传递形成的依赖关系。

不应在构建 DFG 时默认展开所有传递依赖。

## 20.4 Control Dependency

控制依赖由 CFG Engine 提供，Data Flow Engine 可引用该关系，但不重复实现完整 Control Dependency 算法。

## 20.5 Memory Dependency

内存依赖涉及：

- Field。
- Array。
- Object Reference。
- Alias。
- Unknown Memory Location。

初期以显式 Memory Effect 为基础。

不将未知对象引用视为唯一确定内存地址。

---

# 21. Analysis Context

## 21.1 定义

Analysis Context 为 Data Flow Analysis 提供统一分析环境。

## 21.2 Context 内容

```text
Analysis Context
├── Method IR
├── CFG
├── Value Registry
├── Operation Registry
├── Definition Registry
├── Use Registry
├── Type Facts
├── Memory Model
├── Analysis Configuration
├── Resource Budget
└── Diagnostics
```

## 21.3 Context 生命周期

Context 生命周期与 Method Analysis Session 关联。

支持：

- 初始化。
- 分析。
- 结果缓存。
- 局部失效。
- 增量更新。
- 取消。
- 释放。

## 21.4 Analysis Isolation

不同方法的 Data Flow Analysis 默认独立。

跨方法分析必须通过专门的 Call Graph / Interprocedural Analysis Framework 实施，不得将其混入基础方法级数据流引擎。

---

# 22. Analysis Result

## 22.1 Result Model

```text
Data Flow Analysis Result
├── DFG
├── Definitions
├── Uses
├── Def-Use Chains
├── Use-Def Chains
├── Reaching Definitions
├── Live Variables
├── Dead Value Candidates
├── Provenance
├── Dependency Relations
├── Diagnostics
└── Analysis Status
```

## 22.2 Result Status

| 状态 | 说明 |
|---|---|
| Complete | 完整分析 |
| Partial | 部分结果 |
| Incomplete | 数据或计算不完整 |
| Failed | 分析失败 |
| Unsupported | 存在不支持的结构 |

## 22.3 Result Reliability

分析结果必须记录可靠性影响因素：

- CFG 完整性。
- IR Verification Status。
- Unknown Operations。
- Unresolved Types。
- Unresolved Edges。
- Analysis Budget。
- Solver Convergence。
- Exception Modeling Mode。

---

# 23. Incremental Data Flow Analysis

## 23.1 定义

Incremental Analysis 用于当 IR、CFG 或局部分析事实发生变化时，仅重新计算受影响的数据流区域。

## 23.2 失效原因

- Operation 修改。
- Value 修改。
- Definition 修改。
- Use 修改。
- Block 修改。
- Edge 修改。
- CFG 修改。
- Type Constraint 修改。
- Exception Edge 修改。

## 23.3 失效范围

```mermaid
flowchart TD
    A[IR Change] --> B[Change Classification]
    B --> C[Affected Blocks]
    C --> D[Dependency Impact]
    D --> E[Invalidate Analysis]
    E --> F[Recompute Worklist]
    F --> G[Updated Result]
```

## 23.4 Incremental 原则

- 变更必须可追踪。
- 依赖关系必须明确。
- 失效范围不能过度缩小导致错误结果。
- 无法确定影响范围时允许全方法重新分析。
- 缓存必须绑定 IR Version。
- 分析结果必须绑定 CFG Version。

---

# 24. 错误处理与恢复

## 24.1 错误分类

| 错误 | 处理 |
|---|---|
| Missing Definition | Unknown Definition |
| Invalid Use | Diagnostic |
| Value Mapping Conflict | Conflict State |
| Invalid CFG | Partial Analysis |
| Unknown Operation | Unknown Effect |
| Unresolved Memory | Conservative Analysis |
| Solver Budget Exceeded | Incomplete |
| Non-Convergence | Incomplete |
| Unsupported Analysis Domain | Unsupported |
| IR Invalid | Analysis Restricted |

## 24.2 Recovery 原则

- 保留已建立的数据流事实。
- 不伪造 Definition。
- 不忽略 Unknown。
- 不静默覆盖冲突。
- 不因单个 Block 错误终止整个方法分析。
- 允许局部分析降级。
- 允许部分结果返回。
- Diagnostic 必须结构化。

---

# 25. 性能与资源管理

## 25.1 资源指标

- Value Count。
- Definition Count。
- Use Count。
- DFG Edge Count。
- Block Count。
- Worklist Size。
- Iteration Count。
- Provenance Depth。
- Analysis Time。
- Memory Usage。

## 25.2 资源限制

- Method Analysis Budget。
- Solver Iteration Budget。
- Graph Size Budget。
- Provenance Depth Budget。
- Dependency Expansion Budget。
- Memory Budget。
- Cancellation Token。

## 25.3 性能原则

- 使用索引型数据结构。
- 避免全图反复扫描。
- Def-Use 使用索引。
- Use-Def 使用索引。
- DFG 采用稀疏表示。
- 传播采用 Worklist。
- 支持 Analysis Cache。
- 支持按需 Provenance。
- 支持按方法分析。
- 支持局部重新计算。

---

# 26. Rust 工程模块结构

```text
classveil-data-flow/
├── src/
│   ├── lib.rs
│   ├── graph/
│   │   ├── mod.rs
│   │   ├── dfg.rs
│   │   ├── node.rs
│   │   ├── edge.rs
│   │   └── dependency.rs
│   ├── definition/
│   │   ├── mod.rs
│   │   ├── definition.rs
│   │   └── registry.rs
│   ├── usage/
│   │   ├── mod.rs
│   │   ├── use_record.rs
│   │   └── registry.rs
│   ├── chains/
│   │   ├── mod.rs
│   │   ├── def_use.rs
│   │   └── use_def.rs
│   ├── analysis/
│   │   ├── mod.rs
│   │   ├── reaching_definitions.rs
│   │   ├── live_variables.rs
│   │   ├── dead_values.rs
│   │   └── dead_code.rs
│   ├── framework/
│   │   ├── mod.rs
│   │   ├── direction.rs
│   │   ├── lattice.rs
│   │   ├── transfer.rs
│   │   ├── merge.rs
│   │   ├── worklist.rs
│   │   └── solver.rs
│   ├── provenance/
│   │   ├── mod.rs
│   │   ├── origin.rs
│   │   ├── chain.rs
│   │   └── analyzer.rs
│   ├── context/
│   │   ├── mod.rs
│   │   └── analysis_context.rs
│   ├── incremental/
│   │   ├── mod.rs
│   │   └── invalidation.rs
│   ├── validation/
│   │   ├── mod.rs
│   │   └── validator.rs
└── tests/
```

---

# 27. 测试体系

## 27.1 DFG Tests

- Single Definition。
- Multiple Uses。
- Multiple Inputs。
- Operation Chain。
- Phi Dependency。
- Cyclic Dependency。
- Unknown Value。
- Invalid Reference。

## 27.2 Def-Use Tests

- Single Use。
- Multiple Uses。
- Unused Definition。
- Branch Merge。
- Loop Definition。
- Phi。
- Exception Value。

## 27.3 Reaching Definitions Tests

- Sequential Assignment。
- Branch。
- Merge。
- Loop。
- Kill。
- Multiple Definitions。
- Exception Edge。
- Unreachable Block。

## 27.4 Live Variable Tests

- Variable Read。
- Variable Write。
- Overwrite。
- Branch。
- Loop。
- Return。
- Exception Exit。
- Multiple Exit。

## 27.5 Solver Tests

- Forward Analysis。
- Backward Analysis。
- Single Iteration。
- Multi Iteration。
- Convergence。
- Non-Convergence。
- Budget Exceeded。
- Cancellation。
- Incremental Update。

## 27.6 Provenance Tests

- Constant Source。
- Parameter Source。
- Arithmetic Chain。
- Field Read。
- Invocation。
- Phi Merge。
- Multiple Origins。
- Unknown Origin。
- Cyclic Dependency。
- Depth Limit。

---

# 28. 架构决策记录

| ADR | 决策 | 状态 |
|---|---|---|
| DFG-ADR-001 | DFG 独立于 CFG | Accepted |
| DFG-ADR-002 | Data Flow 基于 IR Value Identity | Accepted |
| DFG-ADR-003 | Definition 与 Use 独立建模 | Accepted |
| DFG-ADR-004 | Def-Use 与 Use-Def 双向索引 | Accepted |
| DFG-ADR-005 | Reaching Definitions 采用集合数据流 | Accepted |
| DFG-ADR-006 | Live Variables 采用 Backward Analysis | Accepted |
| DFG-ADR-007 | Unknown 显式表达 | Accepted |
| DFG-ADR-008 | Forward / Backward 统一框架 | Accepted |
| DFG-ADR-009 | Data Flow Lattice 统一抽象 | Accepted |
| DFG-ADR-010 | Fixed-Point Worklist Solver | Accepted |
| DFG-ADR-011 | 初期默认 Path-Insensitive | Accepted |
| DFG-ADR-012 | 支持有限 Edge-Sensitive Analysis | Accepted |
| DFG-ADR-013 | Value Provenance 独立分析 | Accepted |
| DFG-ADR-014 | Memory Effect 显式建模 | Accepted |
| DFG-ADR-015 | Dead Code 默认分析而非删除 | Accepted |
| DFG-ADR-016 | Incremental Analysis 采用保守失效 | Accepted |
| DFG-ADR-017 | 方法级分析为初始边界 | Accepted |

---

# 29. 验收标准

- [x] Data Flow Analysis Engine 定位明确。
- [x] 输入及输出明确。
- [x] DFG 模型明确。
- [x] Definition Model 明确。
- [x] Use Model 明确。
- [x] Def-Use Chain 明确。
- [x] Use-Def Chain 明确。
- [x] Reaching Definitions 明确。
- [x] Live Variable Analysis 明确。
- [x] Dead Value Analysis 明确。
- [x] Dead Code Analysis 明确。
- [x] Forward Analysis 明确。
- [x] Backward Analysis 明确。
- [x] Data Flow Lattice 明确。
- [x] Fixed-Point Solver 明确。
- [x] Inter-Block Data Flow 明确。
- [x] Edge-Sensitive Analysis 明确。
- [x] Path Sensitivity 边界明确。
- [x] Value Provenance 明确。
- [x] Data Dependency 分类明确。
- [x] Analysis Context 明确。
- [x] Analysis Result 明确。
- [x] Incremental Analysis 明确。
- [x] 错误处理与恢复明确。
- [x] 性能与资源约束明确。
- [x] Rust 模块结构明确。
- [x] 测试体系明确。

---

# 30. 后续规范

下一规范：

**JRX-CORE-008《类型推断架构规范》**

重点设计：

1. Type Inference Engine 定位。
2. JVM Verification Type 与 IR Type 的关系。
3. Java Source Type 模型。
4. Type Constraint。
5. Constraint Generation。
6. Constraint Solving。
7. Primitive Type Inference。
8. Reference Type Inference。
9. Array Type Inference。
10. Generic Information Recovery。
11. Type Merge。
12. Type Hierarchy。
13. Nullability Analysis。
14. Type Confidence。
15. Type Inference 与 DFG / CFG / SSA 协同。

